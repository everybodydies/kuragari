import KuragariKit
import Observation
import SwiftUI
import UIKit

/// Who is signed in, and the Rust side everything goes through.
@Observable
final class AppModel {
    enum Stage: Equatable {
        case starting
        /// `notice`: why the sign-in screen shows, if nobody asked for it.
        case signedOut(notice: String?)
        case signedIn(Account)
        case broken(String)
    }

    enum Place { case home, library, calendar, downloads, search }

    /// Asked before marking what can't be put back.
    struct Question {
        let id: String
        let played: Bool
        let title: String
        let message: String
    }

    /// iOS may start the app without a screen, only to hear of its downloads.
    static let shared = AppModel()

    private(set) var stage: Stage = .starting {
        // Another account has other libraries.
        didSet {
            readHome()
            readWaiting()
            trust.read()
            // The next account starts on Home, with nothing open of the last.
            guard case .signedOut = stage else { return }
            (tab, opened, wishedLibrary, question) = (.home, nil, nil, nil)
            // Library is gone too soon to say so itself.
            (parts, toasts.lift) = (LibraryParts(), 0)
            together.signedOut()
            trust.signedOut()
        }
    }
    /// Said once on the first screen after signing in.
    var warning: String?
    private(set) var rust: Kuragari?
    let toasts: Toasts
    let reach = ReachModel()
    let trust: TrustModel
    let tracking: TrackingModel
    let seerr: SeerrModel
    let downloads: DownloadsModel
    let deletes: ServerDeletes
    let together: TogetherModel
    let ahead = PagesAhead()
    /// Counts sign-ins and sign-outs, so an answer from before one is told
    /// from the current session's.
    private(set) var session = 0
    var tab = Place.home
    /// Counts taps on each tab while it already shows.
    private(set) var taps: [Place: Int] = [:]

    /// A tap on the bar of tabs, also on the one that shows.
    func tapped(_ place: Place) {
        if place == tab { taps[place, default: 0] += 1 }
        tab = place
    }

    /// The library to show, the newest titles first.
    var wishedLibrary: String?

    func showNewest(in library: String) {
        (wishedLibrary, tab) = (library, .library)
    }
    /// What Library's switch in the tab bar goes between.
    var parts = LibraryParts()
    /// The title a notification was about, until Home shows it.
    var opened: Route?
    /// What to notify of. Changed with `setNews`.
    private(set) var news = NewsSettings(episodes: false, requests: false, downloads: false)
    /// How videos play. Changed with `setPlayer`.
    private(set) var playerSettings = defaultPlayerSettings()
    /// Colours and sizes. Changed with `setLook`.
    private(set) var look = LookSettings.first {
        didSet { if look.accent != oldValue.accent { tintAlerts() } }
    }
    /// What Home shows. Changed with `changeHome`.
    private(set) var homeSettings = HomeSettings(banner: true, rows: [], custom: false)
    /// Counts changes to the order of Search's sections.
    private(set) var searchOrder = 0
    /// What the player shows.
    var playing: PlayerModel? {
        // However it was closed.
        didSet {
            guard playing == nil, let oldValue else { return }
            oldValue.closes()
            // Its menus change some of them.
            if let rust { playerSettings = rust.playerSettings() }
        }
    }
    /// The last one it showed, until its resume point is saved.
    private(set) var played: PlayerModel?
    /// Counts what changed on the server, so pages load again.
    private(set) var changes = 0
    /// The marks for which Undo was offered.
    @ObservationIgnored private var markOffers: Set<UInt64> = []
    /// What the marks that wait for the server make of titles, by id: pages
    /// that can't load again show it all the same (`marked`).
    private(set) var waiting: [String: WaitingMark] = [:]
    /// Counts pages loaded again, by a change or by hand.
    private(set) var reloads = 0
    /// The changes go to the server one after the other, in the order they
    /// were made.
    private var changing: Task<Bool, Never>?
    private var rereading: Task<Void, Never>?
    /// What `waiting` was when the pages were asked to load again for it.
    private var reloadedFor: [String: WaitingMark]?
    private var unsent = 0
    var question: Question?
    private var signingOut = false
    private var opening: Task<Void, Never>?

    /// `rust`: a made-up one, for the tests.
    init(rust: Kuragari? = nil) {
        self.rust = rust
        let toasts = Toasts()
        self.toasts = toasts
        trust = TrustModel(toasts: toasts)
        tracking = TrackingModel(toasts: toasts)
        seerr = SeerrModel(toasts: toasts)
        downloads = DownloadsModel(toasts: toasts)
        together = TogetherModel(toasts: toasts)
        deletes = ServerDeletes(toasts: toasts)
        trust.moved = { [weak self] in
            self?.downloads.connectAnew()
            self?.reload()
        }
        seerr.linkChanged = { [weak self] in self?.trust.read() }
        downloads.app = self
        deletes.app = self
        together.app = self
        ahead.app = self
        reach.hasDownloads = { [weak self] in self?.hasDownloads == true }
    }

    /// Opens the database and signs back in to the saved account. Until the
    /// iPhone was unlocked after a restart the sign-in can't be read: then it only
    /// gets the downloads going, and is called again once there is a screen. Asked
    /// again meanwhile, it waits for the one that runs.
    func start() async {
        if let opening { return await opening.value }
        let task = Task { await restore() }
        opening = task
        await task.value
        opening = nil
    }

    private func restore() async {
        defer { sayDamage() }
        #if DEBUG
        if let demo = Demo.asked {
            rust = demo
            reach.start(demo)
            trust.start(demo)
            look = demo.lookSettings()
            news = demo.newsSettings()
            toasts.settings = demo.messageSettings()
            stage = .signedIn(Demo.account)
            tracking.start(demo)
            seerr.start(demo)
            downloads.start(demo)
            together.start(demo)
            return
        }
        #endif
        do {
            let rust = try rust ?? open()
            self.rust = rust
            reach.start(rust)
            trust.start(rust)
            playerSettings = rust.playerSettings()
            look = rust.lookSettings()
            news = rust.newsSettings()
            toasts.settings = rust.messageSettings()
            readHome()
            downloads.start(rust)
            guard let saved = await signIn(saved: rust) else { return }
            defer {
                tracking.start(rust)
                seerr.start(rust)
                together.start(rust)
            }
            if let account = try saved.get() {
                await hearOfConnection()
                stage = .signedIn(account)
                downloads.wake()
                seeNews()
            } else {
                stage = .signedOut(notice: nil)
            }
        } catch let KuragariError.SignIn(message, _) {
            stage = .signedOut(notice: message)
        } catch {
            stage = .broken(Self.message(of: error))
        }
    }

    /// Without a connection Home starts with the downloads. Heard of a moment
    /// later, it would change to them while it is still coming in. iOS says it
    /// as soon as it is asked; should it ever not, the app starts all the same.
    private func hearOfConnection() async {
        let end = ContinuousClock.now + .milliseconds(300)
        while downloads.online != reach.online, !Task.isCancelled, ContinuousClock.now < end { try? await Task.sleep(for: .milliseconds(10)) }
    }

    /// `nil` while the iPhone is locked and the sign-in can't be read yet.
    private func signIn(saved rust: Kuragari) async -> Result<Account?, any Error>? {
        while true {
            let locked = !UIApplication.shared.isProtectedDataAvailable
            do {
                return .success(try await rust.restore())
            } catch {
                guard UIApplication.shared.isProtectedDataAvailable else { return nil }
                // Unlocked meanwhile: once more.
                if !locked { return .failure(error) }
            }
        }
    }

    private func open() throws -> Kuragari {
        var folder = URL.applicationSupportDirectory.appending(path: "Kuragari", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // It holds the id the server knows this iPhone by. On a second one,
        // restored from a backup, the two would sign each other out.
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try folder.setResourceValues(values)
        startLog(folder: folder.appending(path: "logs").path(percentEncoded: false), about: "Kuragari \(Self.version) on \(UIDevice.current.systemName) \(UIDevice.current.systemVersion)")
        return try Kuragari(
            dataDir: folder.path(percentEncoded: false),
            cacheDir: URL.cachesDirectory.path(percentEncoded: false),
            deviceName: UIDevice.current.name,
            thisDevice: "this \(UIDevice.current.model)",
            appVersion: Self.version
        )
    }

    static var version: String { Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0" }

    func signedIn(_ result: SignedIn) {
        session += 1
        warning = result.notRemembered
        stage = .signedIn(result.account)
        downloads.wake()
        seeNews()
    }

    func signOut() async {
        signingOut = true
        defer { signingOut = false }
        together.signedOut()
        playing = nil
        // Signing out ends the session the resume point is saved with.
        await played?.savedSoon()
        played = nil
        // The same goes for what was just marked.
        for _ in 0 ..< 50 where unsent > 0 { try? await Task.sleep(for: .milliseconds(100)) }
        session += 1
        var notice: String?
        do {
            try await rust?.signOut()
        } catch {
            notice = Self.message(of: error)
        }
        stage = .signedOut(notice: notice)
    }

    func reload() {
        changes += 1
    }

    /// The server has something else now than the pages show: what was watched
    /// offline arrived there, or something was watched on another device.
    func serverMoved() {
        // The pages load again anyway once the player is closed.
        if playing == nil { reload() }
    }

    private func readWaiting() {
        let new = rust?.marksWaiting() ?? [:]
        reloadedFor = nil
        if new != waiting { withAnimation(Theme.appear) { waiting = new } }
    }

    /// The downloads changed, and maybe with them the marks that wait: some
    /// were sent, or what was marked was played since.
    func waitingMoved() {
        guard !waiting.isEmpty, unsent == 0, let rust else { return }
        let new = rust.marksWaiting()
        guard new != waiting, new != reloadedFor else { return }
        // Those that are gone still show until the pages have loaded again, or
        // a check would go for a moment.
        guard !rust.serverIsAway() else { return readWaiting() }
        reloadedFor = new
        serverMoved()
    }

    /// A page got its answer: pictures it couldn't get before are tried again.
    func reloaded() {
        reloads += 1
        guard !waiting.isEmpty else { return }
        // Others may still be on their way.
        rereading?.cancel()
        rereading = Task {
            try? await Task.sleep(for: .seconds(1))
            if !Task.isCancelled { readWaiting() }
        }
    }

    // MARK: Watching

    /// `change` is made to what is saved now, as the player saves its sync too.
    func setPlayer(_ change: (inout PlayerSettings) -> Void) {
        guard let rust else { return }
        var new = rust.playerSettings()
        change(&new)
        do {
            try rust.setPlayerSettings(settings: new)
        } catch {
            toasts.say("Couldn't save that setting.", error: true)
        }
        playerSettings = rust.playerSettings()
    }

    // MARK: Look

    func setLook(_ change: (inout LookSettings) -> Void) {
        guard let rust else { return }
        var new = look
        change(&new)
        do {
            try rust.setLookSettings(settings: new)
            look = new
        } catch {
            toasts.say("Couldn't save that setting.", error: true)
        }
    }

    /// Alerts aren't drawn by SwiftUI and don't follow `tint`.
    func tintAlerts() {
        UIView.appearance(whenContainedInInstancesOf: [UIAlertController.self]).tintColor = UIColor(Theme.accent)
        // What iOS shows itself, such as Files, goes by the window's.
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        scenes.flatMap(\.windows).forEach { $0.tintColor = UIColor(Theme.accent) }
    }

    // MARK: Notifications

    func setNews(_ change: (inout NewsSettings) -> Void) {
        guard let rust else { return }
        var new = news
        change(&new)
        do {
            try rust.setNewsSettings(settings: new)
            news = new
            BackgroundLook.plan()
            // What is there now is what the next look compares with.
            seeNews()
        } catch {
            toasts.say("Couldn't save that setting.", error: true)
        }
    }

    /// Which messages show in the app.
    func setMessages(_ change: (inout MessageSettings) -> Void) {
        guard let rust else { return }
        var new = toasts.settings
        change(&new)
        do {
            try rust.setMessageSettings(settings: new)
            toasts.settings = new
        } catch {
            toasts.say("Couldn't save that setting.", error: true)
        }
    }

    /// Damage to the saved data is told once, so not when iOS started the app
    /// and nobody sees it.
    func sayDamage() {
        guard UIApplication.shared.applicationState != .background, let rust else { return }
        switch stage {
        case .signedIn:
            if let damage = rust.damageNotice() { toasts.say(damage, error: true) }
        case let .signedOut(notice):
            guard let damage = rust.damageNotice() else { return }
            stage = .signedOut(notice: [damage, notice].compactMap(\.self).joined(separator: " "))
        default: break
        }
    }

    /// The app is open: what's new shows on Home, so it isn't news later.
    /// Not when iOS started it to look.
    func seeNews() {
        guard case .signedIn = stage, UIApplication.shared.applicationState != .background, let rust else { return }
        Task {
            _ = await rust.lookForNews()
            await rust.newsTold()
        }
    }

    /// A notification was tapped.
    func open(id: String?, title: String, downloads: Bool) {
        if case .signedOut = stage { return }
        playing = nil
        uncover()
        if let id {
            tab = .home
            opened = Route(id: id, source: "news \(id)", title: title, logoIsOpen: true)
        } else {
            tab = downloads ? .downloads : .home
        }
    }

    /// Closes what is over the pages, but not a sheet with changes in it.
    private func uncover() {
        guard let sheet = Self.overPages, !sheet.isModalInPresentation else { return }
        sheet.presentingViewController?.dismiss(animated: true)
    }

    /// What is open over the pages: a sheet, or the player.
    static var overPages: UIViewController? {
        let scenes = UIApplication.shared.connectedScenes.lazy.compactMap { $0 as? UIWindowScene }
        return scenes.first?.keyWindow?.rootViewController?.presentedViewController
    }

    // MARK: Settings file

    func importSettings(_ file: ImportedSettings) {
        guard let rust else { return }
        do {
            try rust.importSettings(name: file.name, bytes: file.bytes)
            toasts.say("Settings imported", error: false)
        } catch {
            toasts.say(Self.message(of: error), error: true)
        }
        readSettings()
    }

    /// Every setting to what it was at first, with an Undo.
    func resetSettings() {
        guard let rust else { return }
        do {
            guard let before = try rust.resetSettings() else { return toasts.say("Your settings are already the defaults", error: false, info: true) }
            toasts.say(before.butDownloads ? "Settings reset, except for downloads" : "Settings reset", error: false, offer: Toasts.Offer(id: .random(in: 0 ... .max), label: "Undo") { [weak self] in
                self?.restoreSettings(before)
            })
        } catch {
            toasts.say(Self.message(of: error), error: true)
        }
        readSettings()
    }

    private func restoreSettings(_ before: OldSettings) {
        do {
            try rust?.restoreSettings(old: before)
        } catch {
            toasts.say(Self.message(of: error), error: true)
        }
        readSettings()
    }

    /// They were all changed at once.
    private func readSettings() {
        guard let rust else { return }
        playerSettings = rust.playerSettings()
        look = rust.lookSettings()
        news = rust.newsSettings()
        toasts.settings = rust.messageSettings()
        downloads.readSettings()
        seeNews()
        // Turned on by the file, they need leave as much as by hand.
        if news.episodes || news.requests || news.downloads { Task { await Notifications.ask() } }
        readHome()
        tracking.changeDiscover { _ in }
        searchOrder += 1
        // Rows come or go.
        changes += 1
    }

    // MARK: Home

    var showsSeerrOnHome: Bool { seerr.connected && homeSettings.rows.contains { $0.seerr && $0.shown } }

    /// The service it comes from is connected.
    func canShow(_ row: HomeChoice) -> Bool {
        (!row.seerr || seerr.connected) && (!row.lists || tracking.connected)
    }

    /// The libraries' rows are known once Home has loaded.
    func readHome() {
        if let rust { homeSettings = rust.homeSettings() }
    }

    /// `loads`: other rows show now, not only another order.
    func changeHome(loads: Bool = true, _ change: (Kuragari) throws -> Void) {
        guard let rust else { return }
        do {
            try change(rust)
            if loads { reload() }
        } catch {
            toasts.say("Couldn't save that setting.", error: true)
        }
        withAnimation(Theme.move) { readHome() }
    }

    // MARK: Search

    /// Its sections, in the user's order.
    var searchSettings: SearchSettings {
        // Read again after a change, and with another service.
        _ = (searchOrder, tracking.state, seerr.state)
        return rust?.searchSettings() ?? SearchSettings(sections: [], custom: false, split: nil)
    }

    func changeSearch(_ change: (Kuragari) throws -> Void) {
        guard let rust else { return }
        do {
            try change(rust)
        } catch {
            toasts.say("Couldn't save that setting.", error: true)
        }
        withAnimation(Theme.move) { searchOrder += 1 }
    }

    /// In a group, it plays for everyone there.
    func play(_ id: String, fromStart: Bool = false) {
        guard let rust, playing == nil, !signingOut else { return }
        if together.group != nil { return startForGroup(id, fromStart: fromStart) }
        playing = PlayerModel(rust: rust, id: id, fromStart: fromStart, before: played, readsAhead: ahead.isOnWifi)
        played = playing
    }

    /// Goes on with another title without leaving the player.
    func playNext(_ next: NextEpisode) {
        guard let rust, let before = playing, !signingOut else { return }
        if together.group != nil { return startForGroup(next.id, fromStart: false) }
        before.close()
        playing = PlayerModel(rust: rust, next: next, after: before, readsAhead: ahead.isOnWifi)
        played = playing
    }

    /// Opens once more what couldn't be played. `converted`: by the server.
    func playAgain(converted: Bool = false) {
        guard let rust, together.group == nil, let before = playing, !signingOut else { return }
        playing = PlayerModel(rust: rust, again: before, converted: converted, readsAhead: ahead.isOnWifi)
        played = playing
    }

    /// Goes on with another audio track of a video the server converts.
    func switchAudio(to index: Int32) {
        guard let rust, together.group == nil, let before = playing, !signingOut else { return }
        let asked = session
        Task {
            do {
                guard let playback = try await before.withAudio(index) else { return }
                guard playing === before, together.group == nil, asked == session, !signingOut else { return }
                let again = PlayerModel(rust: rust, switchedAudioOf: before, to: playback, readsAhead: ahead.isOnWifi)
                before.close(goesOn: true)
                playing = again
                played = again
            } catch {
                if let message = failure(error, asked: asked) {
                    toasts.say("Couldn't switch the audio. \(message)", error: true)
                }
            }
        }
    }

    /// Plays the end that was skipped by itself after all.
    func watchSkippedEnd() {
        guard let rust, together.group == nil, let before = playing, !signingOut,
              let again = PlayerModel(rust: rust, skippedEndOf: before, readsAhead: ahead.isOnWifi)
        else { return }
        before.close()
        playing = again
        played = again
    }

    /// The group's server tells every player to open it, this one too.
    private func startForGroup(_ id: String, fromStart: Bool) {
        guard let rust else { return }
        toasts.say("Starting for the group…", error: false, info: true, about: .latest("group start"))
        let asked = session
        Task {
            do {
                try await rust.playForGroup(id: id, fromStart: fromStart)
            } catch {
                if let message = failure(error, asked: asked) { toasts.say(message, error: true, about: .latest("group start")) }
            }
        }
    }

    /// Opens what the group watches, or takes it along if it plays already.
    func playForGroup(_ id: String, at seconds: Double) {
        guard let rust, !signingOut else { return }
        if let playing, playing.joinGroup(id, at: seconds) { return }
        let before = playing
        before?.makesWay()
        playing = PlayerModel(rust: rust, groupTitle: id, at: seconds, after: before ?? played, sitting: before?.sitting, readsAhead: ahead.isOnWifi)
        played = playing
    }

    /// Has the pages load again once the server knows what was watched.
    func closedPlayer() async {
        // Another was opened while this one slid away. It sees to saving the
        // one before, and comes by here itself.
        guard playing == nil else { return }
        let closed = played
        await closed?.saved()
        // Another may have been opened meanwhile.
        if played === closed { played = nil }
        changes += 1
    }

    /// Asks before marking a whole season, or before one marked unwatched loses
    /// its resume point. Marked watched, that has Undo, and so has a show.
    /// `nil`: nothing to ask.
    static func question(id: String, kind: String, played: Bool, started: Bool) -> Question? {
        let title = played ? "watched" : "unwatched"
        if kind == "season" {
            return Question(
                id: id, played: played, title: "Mark the whole season as \(title)?",
                message: "This changes all its episodes and can't be undone."
            )
        }
        guard started, !played, kind != "series" else { return nil }
        return Question(id: id, played: played, title: "Mark as \(title)?", message: "This forgets where you stopped.")
    }

    func askPlayed(_ id: String, kind: String, _ played: Bool, started: Bool) {
        question = Self.question(id: id, kind: kind, played: played, started: started)
        guard question == nil else { return }
        Task {
            if kind == "series" { await markEpisodes(of: id, played) } else { await setPlayed(id, played) }
        }
    }

    /// Marks a whole show, or all of it up to and with an episode, and offers
    /// to undo that.
    func markEpisodes(of series: String, upTo episode: String? = nil, _ played: Bool) async {
        let asked = session
        await change { [self] in
            say(try await $0.markEpisodes(series: series, upTo: episode, played: played, undoSeconds: Toasts.offerSeconds), asked: asked)
        }
    }

    /// Marks several episodes of a show, and offers to undo that.
    func markPicked(_ ids: [String], of series: String, _ played: Bool) async {
        let asked = session
        await change { [self] in
            say(try await $0.markPicked(series: series, ids: ids, played: played, undoSeconds: Toasts.offerSeconds), asked: asked)
        }
    }

    /// Marks every season, Specials aside, and offers to undo that.
    func markSeasons(of series: String, _ played: Bool) async {
        let asked = session
        await change { [self] in
            say(try await $0.markSeasons(series: series, played: played, undoSeconds: Toasts.offerSeconds), asked: asked)
        }
    }

    /// Marks one season, and offers to undo that.
    func markSeason(_ season: String, of series: String, _ played: Bool) async {
        let asked = session
        await change { [self] in
            say(try await $0.markSeason(series: series, season: season, played: played, undoSeconds: Toasts.offerSeconds), asked: asked)
        }
    }

    /// Starts a finished show, or one of its seasons, over, and offers to undo
    /// that. Whether it worked; if not, a message says why.
    func rewatch(_ series: String, title: String, _ choice: RewatchChoice) async -> Bool {
        let asked = session
        return await change(reloadsAnyway: true) { [self] in
            say(try await $0.rewatch(series: series, title: title, season: choice, undoSeconds: Toasts.offerSeconds), asked: asked)
        }
    }

    /// The same from the player, over which only a message can show.
    func rewatch(_ offer: RewatchOffer, _ choice: RewatchChoice) async -> Bool {
        let asked = session
        return await change(reloadsAnyway: true, tell: { [self] in toasts.say("Couldn't start the rewatch. \($0)", error: true) }) { [self] in
            say(
                try await $0.rewatch(series: offer.series, title: offer.title, season: choice, undoSeconds: Toasts.offerSeconds),
                asked: asked
            )
        }
    }

    func rewatchFilm(_ id: String) {
        rust?.rewatchFilm(id: id)
        play(id, fromStart: true)
    }

    /// A later mark of the same title ends the Undo of the one before.
    private func endOffers(_ rust: Kuragari) {
        for id in markOffers where !rust.canUndo(id: id) {
            markOffers.remove(id)
            toasts.end(offer: id)
        }
    }

    /// `asked`: the `session` it was marked in. Signed out since, nobody
    /// needs to hear of it, and that account can't be reached.
    private func say(_ done: MarkDone, asked: Int) {
        guard asked == session else { return }
        if let undo = done.undo { markOffers.insert(undo) }
        toasts.say(done.message, error: done.error, offer: done.undo.map { id in
            Toasts.Offer(id: id, label: "Undo") { [weak self] in
                guard let self, asked == session else { return }
                rust?.takeUndo(id: id)
                Task { await self.change(reloadsAnyway: true) { self.say(try await $0.undoMark(id: id, undoSeconds: Toasts.offerSeconds), asked: asked) } }
            }
        })
    }

    /// Takes a title out of Continue Watching, and offers to undo that.
    /// Whether it was kept. If not, a message says why.
    func pickVersion(_ version: Version, of versions: Versions) async -> Bool {
        await change { try await $0.pickVersion(id: versions.of, version: version.id) }
    }

    func removeFromResume(_ id: String) async {
        let asked = session
        await change { [self] in
            say(try await $0.removeFromResume(id: id, undoSeconds: Toasts.offerSeconds), asked: asked)
        }
    }

    /// Marks a title, and offers to undo that where it can be: for a film or an
    /// episode. Whether the server took it, or will once it can be reached. If
    /// not, a message says why.
    @discardableResult func setPlayed(_ id: String, _ played: Bool) async -> Bool {
        let asked = session
        return await change { [self] in
            let done = try await $0.setPlayed(id: id, played: played, undoSeconds: Toasts.offerSeconds)
            if !done.message.isEmpty { say(done, asked: asked) }
        }
    }

    @discardableResult func setFavourite(_ id: String, _ favourite: Bool) async -> Bool {
        await change { try await $0.setFavourite(id: id, favourite: favourite) }
    }

    /// `reloadsAnyway`: also when it fails, as the server may have done part of it.
    /// `tell`: says why it failed, in place of the plain message.
    @discardableResult private func change(
        reloadsAnyway: Bool = false, tell: ((String) -> Void)? = nil, _ work: @escaping (Kuragari) async throws -> Void
    ) async -> Bool {
        guard let rust else { return false }
        let asked = session
        let before = changing
        // Its resume point would undo the mark if it came later.
        let closed = playing == nil ? played : nil
        unsent += 1
        // A long show takes many requests, and leaving the app would stop them.
        let app = UIApplication.shared
        var time = UIBackgroundTaskIdentifier.invalid
        time = app.beginBackgroundTask(withName: "Save a change") {
            app.endBackgroundTask(time)
            time = .invalid
        }
        let task = Task {
            defer {
                unsent -= 1
                app.endBackgroundTask(time)
            }
            _ = await before?.value
            await closed?.saved()
            guard asked == session else { return false }
            do {
                try await work(rust)
                endOffers(rust)
                readWaiting()
                changes += 1
                return true
            } catch {
                let message = failure(error, asked: asked)
                if let tell { message.map(tell) } else if let message { toasts.say(message, error: true) }
                if reloadsAnyway {
                    readWaiting()
                    changes += 1
                }
                return false
            }
        }
        changing = task
        return await task.value
    }

    /// What to show for a request that failed. `asked`: the `session` it was
    /// made in. `nil` when there's nothing to show, because that session is
    /// over; if it just ended by itself, the sign-in screen takes over.
    func failure(_ error: any Error, asked: Int) -> String? {
        guard asked == session else { return nil }
        if case KuragariError.SignedOut = error {
            // Signed out by hand: that isn't an expired session.
            guard case .signedIn = stage, !signingOut else { return nil }
            session += 1
            playing = nil
            stage = .signedOut(notice: "Your session has expired. Sign in again.")
            return nil
        }
        return Self.message(of: error)
    }

    static func message(of error: any Error) -> String {
        switch error {
        case let KuragariError.Failed(message, _, _), let KuragariError.SignIn(message, _), let KuragariError.Untrusted(message, _): message
        default: error.localizedDescription
        }
    }
}

/// Titles as the marks that wait for the server make them.
extension AppModel {
    func marked(_ card: Card) -> Card {
        guard let mark = waiting[card.id] else { return card }
        var new = card
        if mark.clears || mark.played != card.played { (new.progress, new.started) = (0, false) }
        new.played = mark.played
        if mark.played { new.unplayed = 0 }
        return new
    }

    func marked(_ episode: Episode) -> Episode {
        guard let mark = waiting[episode.id] else { return episode }
        var new = episode
        if mark.clears || mark.played != episode.played { (new.progress, new.started) = (0, false) }
        new.played = mark.played
        return new
    }

    func marked(_ details: Details) -> Details {
        guard !waiting.isEmpty else { return details }
        var new = details
        if let mark = waiting[details.id] {
            if details.kind != "series", mark.clears || mark.played != details.played {
                (new.progress, new.progressLabel, new.safeProgressLabel) = (0, "", "")
                (new.playLabel, new.canRestart, new.secondsLeft) = ("Play", false, nil)
            }
            new.played = mark.played
        }
        // What Play starts there.
        if details.kind == "series", let id = details.nextEpisode, let mark = waiting[id] {
            if mark.clears || mark.played {
                (new.progress, new.secondsLeft) = (0, nil)
                // Which one is next then, only the server knows.
                if mark.played, details.opened == nil { (new.playLabel, new.progressLabel, new.safeProgressLabel) = ("Play", "", "") }
                else if details.playLabel.hasPrefix("Resume") { new.playLabel = "Play" + details.playLabel.dropFirst("Resume".count) }
            }
            if details.opened?.id == id { new.opened?.played = mark.played }
        }
        new.seasons = details.seasons.map { season in
            guard let mark = waiting[season.id] else { return season }
            var new = season
            new.played = mark.played
            if mark.played { new.unplayed = 0 }
            return new
        }
        return new
    }
}
