import KuragariKit
import Network
import Observation
import SwiftUI

/// The downloads, as the Rust side last said.
@Observable
final class DownloadsModel {
    /// `nil` until the Rust side is up. How far the running ones are is as of
    /// the last change: `mark`, `card` and `summary` have it now. So a page
    /// isn't drawn again, nor an open menu closed, with each step of one.
    private(set) var page: DownloadsPage?
    /// "8.1 GB of 50 GB used · 120.0 GB free", or "".
    private(set) var summary = ""
    private(set) var settings = DownloadSettings(
        notOnCellular: true, quality: 0, limitGb: 0, atOnce: 2, afterWatching: .keep, deleteWhenRated: false, stopAutoOnDelete: true,
        autoWatching: false, watchingPerShow: 3, watchingTotal: 20, watchingNextSeason: true, autoWatchingSimkl: false
    )
    /// A finished show to ask about.
    private(set) var finished: FinishedQuestion?
    /// The bar for picked downloads is where the question would be.
    var isSelecting = false
    /// Counts changes, for what is asked beside the page.
    private(set) var changes = 0
    /// Counts these and the steps of the running ones. Only for a small view
    /// that shows how far one is.
    private(set) var steps = 0

    /// Their folder couldn't be made.
    private(set) var isBroken = false

    /// The iPhone has a connection, as the Rust side was told. `nil` until iOS has said.
    @ObservationIgnored private(set) var online: Bool?

    private var rust: Kuragari?
    /// What starts them, until that worked.
    private var waiting: Kuragari?
    private var transfers: BackgroundTransfers?
    private let toasts: Toasts
    /// Where an ended session shows the sign-in screen.
    @ObservationIgnored weak var app: AppModel?
    /// Something moved since the page was last read.
    private var stale = false
    private var isReading = false
    /// How many changes Rust has told of, and how many of them `page` has.
    private var told = 0
    private var shown = 0
    /// Counts the times the page was read, as an earlier one can answer later.
    private var reads = 0
    /// Places offered while the app was closed, for when it is opened.
    @ObservationIgnored private var unseen: [(String, PlacesOffer)] = []
    private var free: (at: ContinuousClock.Instant, bytes: UInt64?)?
    /// The downloads and cards that were asked for, each watched on its own.
    @ObservationIgnored private var marks: [String: Live<DownloadMark>] = [:]
    @ObservationIgnored private var cards: [String: Live<DownloadCard>] = [:]
    /// The page as last read, for those not asked for yet.
    @ObservationIgnored private var last: DownloadsPage?

    nonisolated static let folder = URL.applicationSupportDirectory.appending(path: "Downloads", directoryHint: .isDirectory)

    init(toasts: Toasts) { self.toasts = toasts }

    /// Opens the downloads. Does nothing once that worked.
    func start(_ rust: Kuragari) {
        guard self.rust == nil else { return }
        waiting = rust
        startAgain()
    }

    func startAgain() {
        guard let rust = waiting else { return }
        let (heard, listener) = AsyncStream.makeStream(of: Heard.self)
        Task { [weak self] in
            for await one in heard { self?.hear(one) }
        }
        let transfers = BackgroundTransfers(folder: Self.folder)
        do {
            try Self.makeFolder()
            try rust.startDownloads(folder: Self.folder.path(percentEncoded: false), transfers: transfers, listener: Listener(heard: listener))
        } catch {
            isBroken = true
            say("Downloads couldn't start.", true)
            return
        }
        isBroken = false
        waiting = nil
        self.rust = rust
        self.transfers = transfers
        if UIApplication.shared.applicationState == .active { transfers.opened() }
        settings = rust.downloadSettings()
        refresh()
        watchConnection(rust)
        #if DEBUG
        if rust is Demo { return }
        #endif
        transfers.start(rust)
    }

    /// Videos the server has are no reason for a backup of many gigabytes.
    private static func makeFolder() throws {
        var folder = Self.folder
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try folder.setResourceValues(values)
    }

    private func watchConnection(_ rust: Kuragari) {
        Task { [weak self] in
            for await path in NWPathMonitor() {
                // SwiftUI has a Link too.
                let link: KuragariKit.Link = path.status != .satisfied ? .offline
                    : path.isExpensive || path.usesInterfaceType(.cellular) ? .cellular : .other
                rust.connectionChanged(link: link)
                self?.online = link != .offline
            }
        }
    }

    private func say(_ message: String, _ offer: PlacesOffer) {
        offer.shown()
        toasts.say(message, error: false, offer: Toasts.Offer(id: .random(in: 0 ... .max), label: offer.label()) { offer.take() })
    }

    private func hear(_ heard: Heard) {
        switch heard {
        case let .said(message, error, group, about): toasts.say(message, error: error, group: group, about: about)
        case let .offered(message, offer):
            // Its time would run out before anybody could read it.
            if UIApplication.shared.applicationState == .background { unseen.append((message, offer)) } else { say(message, offer) }
        case let .finished(news): Task { await Notifications.show([news]) }
        case .changed:
            told += 1
            app?.waitingMoved()
            readSoon()
        case .progressed: readSoon()
        case .serverMoved: app?.serverMoved()
        }
    }

    /// Several at once are read once, and one after the other.
    private func readSoon() {
        stale = true
        guard !isReading else { return }
        isReading = true
        Task {
            while stale {
                // How far they are is told several times a second, for each.
                // While nobody looks, iOS wants the app to do little.
                let steps = UIApplication.shared.applicationState == .background ? 2000 : 500
                try? await Task.sleep(for: .milliseconds(told > shown || page == nil ? 100 : steps))
                stale = false
                await read()
            }
            isReading = false
        }
    }

    /// Reads the page off the main thread, which this would hold up.
    private func read() async {
        guard let rust else { return }
        reads += 1
        let (mine, upTo) = (reads, told)
        let known = free.flatMap { ContinuousClock.now - $0.at < .seconds(10) ? $0 : nil }
        let (new, asked, space) = await Task.detached {
            // Asked now and then only, as iOS takes a while to answer.
            let space = known ?? (at: ContinuousClock.now, bytes: Self.freeSpace())
            return (rust.downloads(free: space.bytes), rust.finishedQuestion(), space)
        }.value
        free = space
        // `refresh` was later: it knows more, and has seen to these changes too.
        guard mine == reads else { return }
        if upTo > shown || differs(new) { show(new, asked, upTo: upTo) } else { step(new) }
    }

    /// Reads it at once, for what the user just did.
    private func refresh(_ animation: Animation = Theme.appear) {
        guard let rust else { return }
        reads += 1
        show(rust.downloads(free: free?.bytes), rust.finishedQuestion(), upTo: told, animation)
        // iOS hasn't said yet how much space is free.
        if free == nil { readSoon() }
    }

    private func show(_ new: DownloadsPage, _ asked: FinishedQuestion?, upTo: Int, _ animation: Animation = Theme.appear) {
        shown = upTo
        changes += 1
        if asked != finished { finished = asked }
        withAnimation(page == nil ? nil : animation) {
            step(new)
            if new != page { page = new }
        }
    }

    /// More than how far they are, as one began a moment after its change was told.
    private func differs(_ new: DownloadsPage) -> Bool {
        guard let page, page.marks.count == new.marks.count else { return true }
        return new.marks.contains { page.marks[$0.key]?.state != $0.value.state }
    }

    /// Only what moved is drawn again.
    private func step(_ new: DownloadsPage) {
        steps += 1
        last = new
        if #available(iOS 26, *), rust != nil { WaitingDownloads.shared.see(new, self) }
        if new.summary != summary { summary = new.summary }
        for (id, mark) in marks { mark.set(new.marks[id]) }
        let now = Dictionary((new.shows + new.films).map { ($0.key, $0) }) { first, _ in first }
        for (key, card) in cards { card.set(now[key]) }
    }

    private nonisolated static func freeSpace() -> UInt64? {
        BackgroundTransfers.freeSpace(in: folder)
    }

    /// Where a download is now. Whoever asks is drawn again with each step of
    /// this one: a menu's content should ask `page`.
    func mark(_ id: String) -> DownloadMark? {
        if let known = marks[id] { return known.now }
        let new = Live(last?.marks[id])
        marks[id] = new
        return new.now
    }

    /// The same for a card of the page.
    func now(_ card: DownloadCard) -> DownloadCard {
        if let known = cards[card.key] { return known.now ?? card }
        let new = Live(last.flatMap { ($0.shows + $0.films).first { $0.key == card.key } } ?? card)
        cards[card.key] = new
        return new.now ?? card
    }

    /// Also one that the filters hide.
    func show(_ key: String) -> DownloadedShow? {
        _ = changes
        return rust?.downloadedShow(key: key)
    }

    // MARK: What shows are set to

    /// `nil` while the downloads aren't up.
    func rules(of show: String) -> ShowDownloads? {
        // They have no copy here, so what shows them hears of a change by this.
        _ = changes
        return rust?.showDownloads(key: show)
    }

    /// By its own number, as in Settings, or with a Watching list.
    func isAuto(_ show: String) -> Bool {
        guard let rules = rules(of: show) else { return false }
        return rules.next.map { $0 > 0 } ?? true
    }

    /// The shows set to keep their next episodes downloaded, and those left
    /// out of the Watching list.
    var auto: [ShowDownloads] {
        _ = changes
        return rust?.autoDownloads() ?? []
    }

    /// How auto-download of a service's Watching list stands.
    func watchingStatus(_ service: TrackingService) -> String {
        _ = changes
        return rust?.watchingStatus(service: service) ?? ""
    }

    /// How much of the lists' total is taken.
    var watchingTotalStatus: String {
        _ = changes
        return rust?.watchingTotalStatus() ?? ""
    }

    /// `next`: `nil` for as the Watching list has it. `says`: what that means, in a message.
    func setAuto(_ next: UInt32?, of show: String, title: String, says: Bool) {
        save { rust in
            let message = try rust.setAutoDownload(key: show, title: title, next: next)
            if says, !message.isEmpty { toasts.say(message, error: false, group: .downloads) }
        }
        BackgroundLook.plan()
    }

    func setQuality(_ mbit: UInt32?, of show: String, title: String) {
        save { try $0.setShowQuality(key: show, title: title, quality: mbit) }
    }

    func setAfterWatching(_ choice: AfterWatching?, of show: String, title: String) {
        save { try $0.setShowAfterWatching(key: show, title: title, after: choice) }
    }

    /// What to ask before a choice that deletes something at once. `show`:
    /// `nil` for the one in Settings.
    func question(show: String?, after choice: AfterWatching?) -> String? { rust?.cleanupQuestion(show: show, after: choice) }

    /// What to ask before "Delete when completed" goes on.
    var ratedQuestion: String? { rust?.ratedQuestion() }

    private func save(_ change: (Kuragari) throws -> Void) {
        guard let rust = ready() else { return }
        do { try change(rust) } catch { say(AppModel.message(of: error), true) }
        refresh()
    }

    // MARK: The app comes and goes

    func wake() { rust?.wakeDownloads() }

    /// The app is on screen.
    func opened() {
        transfers?.opened()
        if #available(iOS 26, *) { WaitingDownloads.shared.opened() }
        wake()
        for (message, offer) in unseen { say(message, offer) }
        unseen = []
    }

    /// The app is left: iOS gets what may start now.
    func leave() {
        transfers?.left()
        BackgroundLook.plan()
        // One watched just now can mean a new one.
        guard let rust, page?.auto == true || isComing else { return }
        Task { await Self.leave(rust) }
    }

    func connectAnew() { transfers?.connectAnew() }

    /// Why iOS didn't keep the app awake for waiting downloads the last time it
    /// was asked, in short. Kept, as one looks for it later.
    var heldBack = UserDefaults.standard.string(forKey: "downloads.held-back") {
        didSet { if heldBack != oldValue { UserDefaults.standard.set(heldBack, forKey: "downloads.held-back") } }
    }

    /// Until `sleep`, the app does itself what starts in the background.
    func stayAwake() { transfers?.stayAwake() }

    /// iOS goes on with what the app was doing, and has it at `done`.
    func sleep(done: () -> Void) async {
        await Self.awake {
            await transfers?.handOver()
            done()
            // One that was only being made ready isn't with iOS yet.
            await Self.leave(rust)
        }
    }

    static func leave(_ rust: Kuragari?) async {
        guard let rust, UIApplication.shared.applicationState != .active else { return }
        await awake {
            await rust.leaveDownloads()
            // Back before that was done.
            if UIApplication.shared.applicationState == .active { rust.wakeDownloads() }
        }
    }

    /// iOS leaves the app awake until `work` is done, if that takes seconds.
    static func awake(_ work: () async -> Void) async {
        var held = UIBackgroundTaskIdentifier.invalid
        func release() {
            UIApplication.shared.endBackgroundTask(held)
            held = .invalid
        }
        held = UIApplication.shared.beginBackgroundTask(withName: "Downloads") { release() }
        await work()
        release()
    }

    /// iOS lets the app look for new episodes for a moment.
    /// Something downloads by itself: next episodes, or newer files.
    var hasAuto: Bool { settings.watchesList || settings.autoNewer || page?.auto == true }

    /// Some are still to come.
    var isComing: Bool { page?.marks.values.contains { ["queued", "downloading"].contains($0.state) } == true }

    func lookForEpisodes() async {
        await rust?.checkDownloads()
        await transfers?.settled()
        // Opened meanwhile: no more than usual at once.
        if UIApplication.shared.applicationState == .active { wake() }
    }

    func woken(for session: String, done: @escaping @MainActor () -> Void) {
        guard let transfers else { return done() }
        transfers.woken(for: session, done: done)
    }

    // MARK: What the user does

    /// Says so if there are no downloads to change.
    private func ready() -> Kuragari? {
        if let rust { return rust }
        toasts.say(
            "Downloads couldn't start.", error: true,
            offer: Toasts.Offer(id: .random(in: 0 ... .max), label: "Try Again") { [weak self] in self?.startAgain() }
        )
        return nil
    }

    func download(_ id: String) {
        guard let rust = ready() else { return }
        Task { await add { try await rust.download(id: id) } }
    }

    /// Several of a season.
    func download(_ ids: [String], season: String, of show: String) {
        guard let rust = ready() else { return }
        Task { await add { try await rust.downloadEpisodes(seriesId: show, seasonId: season, ids: ids) } }
    }

    func download(_ option: DownloadOption) {
        guard let rust = ready() else { return }
        Task { await add { try rust.downloadOption(option: option) } }
    }

    private func add(_ work: () async throws -> Added) async {
        let session = app?.session ?? 0
        do {
            let added = try await work()
            asked()
            refresh()
            if added.ids.isEmpty { return say(added.message, false) }
            offerUndo(added.message) { [weak self] in
                self?.rust?.removeDownloads(ids: added.ids)
                self?.refresh()
            }
        } catch {
            // `nil` if the sign-in screen says it.
            if let message = app?.failure(error, asked: session) { say(message, true) }
        }
    }

    func pause(_ ids: [String]) { rust?.pauseDownloads(ids: ids) }

    func resume(_ ids: [String]) {
        rust?.resumeDownloads(ids: ids)
        asked()
        refresh()
    }

    /// The user wants downloads now.
    private func asked() {
        if #available(iOS 26, *) { WaitingDownloads.shared.asked() }
    }

    /// Gets the newer files the server has of these.
    func downloadAgain(_ ids: [String]) {
        guard let rust = ready() else { return }
        let session = app?.session ?? 0
        Task {
            do {
                if let said = try await rust.downloadAgain(ids: ids) { toasts.say(said.message, error: false, group: said.group) }
                asked()
                refresh()
            } catch {
                // `nil` if the sign-in screen says it.
                if let message = app?.failure(error, asked: session) { say(message, true) }
            }
        }
    }

    /// `shows`: whole shows and films, which then don't auto-download either.
    func delete(_ ids: [String], shows: Bool = false) {
        guard let rust, let deleted = rust.deleteDownloads(ids: ids, shows: shows) else { return }
        offerUndo(deleted, rust)
    }

    /// The answer to what is asked about a finished show.
    func answer(_ question: FinishedQuestion, delete: Bool) {
        guard let rust else { return }
        let deleted = rust.answerFinished(question: question, delete: delete)
        if let deleted { offerUndo(deleted, rust) } else { refresh() }
    }

    private func offerUndo(_ deleted: Deleted, _ rust: Kuragari) {
        // The deleted ones fade first, or those that stay would glide over them.
        refresh(Theme.move.delay(0.15))
        let going = Task {
            // A moment more than Undo shows. Then the files go for good.
            try? await Task.sleep(for: .seconds(Int(Toasts.offerSeconds) + 1))
            if !Task.isCancelled { rust.finishDelete(batch: deleted.batch) }
        }
        offerUndo(deleted.message) { [weak self] in
            going.cancel()
            rust.undoDelete(batch: deleted.batch)
            self?.asked()
            self?.refresh(Theme.move)
        }
    }

    func filter(_ filters: DownloadFilters) {
        rust?.setDownloadFilters(filters: filters)
        // Those that stay glide to their new places.
        refresh(Theme.move)
    }

    func clearFilters() {
        guard var filters = page?.filters else { return }
        filters.seen = nil
        filters.auto = nil
        filter(filters)
    }

    /// `nil` if they couldn't be loaded.
    func options(of show: String) async -> [DownloadOption]? {
        let session = app?.session ?? 0
        do {
            return try await rust?.downloadOptions(seriesId: show)
        } catch {
            _ = app?.failure(error, asked: session)
            return nil
        }
    }

    /// For the menus of the cards, which say it once it's known.
    func knowFavourites() async {
        let session = app?.session ?? 0
        do { try await rust?.knowFavourites() } catch { _ = app?.failure(error, asked: session) }
    }

    func optionsNow(of show: String) -> [DownloadOption]? { rust?.downloadOptionsNow(seriesId: show) }

    func set(_ change: (inout DownloadSettings) -> Void) {
        guard let rust = ready() else { return }
        var new = settings
        change(&new)
        do {
            try rust.setDownloadSettings(settings: new)
            settings = new
            BackgroundLook.plan()
        } catch {
            say("That couldn't be saved.", true)
        }
    }

    /// They were changed by a settings file.
    func readSettings() {
        guard let rust = ready() else { return }
        settings = rust.downloadSettings()
        BackgroundLook.plan()
    }

    // MARK: Undo

    private func offerUndo(_ message: String, undo: @escaping () -> Void) {
        toasts.say(message, error: false, offer: Toasts.Offer(id: .random(in: 0 ... .max), label: "Undo", action: undo))
    }

    private func say(_ message: String, _ error: Bool) { toasts.say(message, error: error) }
}

/// One value that a view can watch without the others.
@Observable
private final class Live<Value: Equatable> {
    private(set) var now: Value?

    init(_ now: Value?) { self.now = now }

    func set(_ new: Value?) { if new != now { now = new } }
}

private nonisolated enum Heard: Sendable {
    case changed
    case progressed
    case serverMoved
    case said(String, error: Bool, group: MessageGroup?, about: MessageAbout?)
    case offered(String, PlacesOffer)
    case finished(News)
}

/// Hears the Rust side on its threads and passes it on in order.
private nonisolated final class Listener: DownloadsListener {
    let heard: AsyncStream<Heard>.Continuation

    init(heard: AsyncStream<Heard>.Continuation) { self.heard = heard }

    func changed() { heard.yield(.changed) }
    func progressed() { heard.yield(.progressed) }
    func serverMoved() { heard.yield(.serverMoved) }
    func said(message: String, error: Bool, group: MessageGroup?, about: MessageAbout?) {
        heard.yield(.said(message, error: error, group: group, about: about))
    }
    func offered(message: String, offer: PlacesOffer) { heard.yield(.offered(message, offer)) }
    func finished(news: News) { heard.yield(.finished(news)) }
}
