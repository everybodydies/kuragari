import KuragariKit
import SwiftUI
import UIKit.UIGestureRecognizerSubclass

/// What to go on watching across the top, then the server's rows.
struct HomeView: View {
    let account: Account

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize
    @Environment(\.accessibilityVoiceOverEnabled) private var readsAloud
    @Environment(\.accessibilitySwitchControlEnabled) private var switches
    @Namespace private var zoom
    @State private var home: Home?
    /// "Airing This Week", which AniList and Simkl are asked for; `nil` until it answers.
    @State private var airing: HomeRow?
    /// It did, or couldn't.
    @State private var airingAnswered = false
    @State private var loadingAiring = Loading()
    /// When it was loaded, while it is the one from before the app was started.
    @State private var lastAt: Date?
    /// `home` as it loaded. What was watched here since is laid over it, and
    /// may be taken back.
    @State private var loaded: Home?
    @State private var loading = Loading()
    @State private var saysStale = false
    @State private var saysSeerr = false
    /// What is downloaded, in the place of a Home that can't be loaded.
    @State private var downloaded: [HomeRow] = []
    @State private var path = NavigationPath()
    @State private var chooses = false
    @State private var showsSettings = false
    /// Scrolled past the banner, or at all without one.
    @State private var scrolled = false
    @State private var spinner = SpinnerRoom()
    @State private var motion = PageMotion()
    @State private var upright = UprightRoom()

    private static let hasBadges = if #available(iOS 26, *) { true } else { false }

    var body: some View {
        NavigationStack(path: $path) {
            GeometryReader { room in
                ScrollView {
                    VStack(alignment: .leading, spacing: 32) {
                        if let home {
                            content(home, room: room)
                                .transition(.opacity)
                        } else if !downloaded.isEmpty {
                            downloads(room: room)
                                .transition(.opacity)
                        } else if loading.problem == nil {
                            HomeSkeleton(hero: app.homeSettings.banner ? heroHeight(room) : nil, top: room.safeAreaInsets.top)
                        }
                    }
                    .padding(.bottom, Theme.pageEnd)
                    // With nothing in it, it would take the message over it along to no width.
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(alignment: .top) {
                        SpinnerOverPicture(top: room.safeAreaInsets.top)
                    }
                }
                .ignoresSafeArea(edges: .top)
                .onScrollGeometryChange(for: CGFloat.self) { $0.contentInsets.top } action: { _, height in spinner.height = height }
                .onScrollGeometryChange(for: Bool.self) { [least = hasBanner ? max(heroHeight(room) - room.safeAreaInsets.top - HeroPage.words, 8) : 8] in
                    $0.contentOffset.y > least
                } action: { _, gone in
                    scrolled = gone
                }
                .overlay { placeholder }
                .clearsFinishedCard()
                .onScrollPhaseChange { _, phase in motion.goes(on: phase) }
                // Gone with the finger still on it, it isn't told of the end.
                .onDisappear { motion.goes(on: .idle) }
                .pullsToRefresh {
                    // The page swings back after this without a finger on it,
                    // long before the banner's next turn.
                    motion.refreshes = true
                    defer { motion.refreshes = false }
                    async let seerr: Void = app.seerr.loadRows(app, again: true)
                    async let week: Void = loadAiring(again: true)
                    await load()
                    await seerr
                    await week
                    withAnimation(Theme.appear) { (saysStale, saysSeerr) = (isWrong, seerrFailed) }
                }
                .keepsPlace()
            }
            // The one of Settings, over the page: the banner would shrink with its room.
            .goesBehindKeyboard()
            .background(Theme.background)
            .navigationTitle("Home")
            // On the banner, as in Apple's TV app.
            .toolbarTitleDisplayMode(.inlineLarge)
            // Over the banner the bar would be a grey band.
            .plainTopBar(!scrolled)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) { TogetherButton().tint(.primary) }
                if app.seerr.connected {
                    ToolbarItem(placement: .topBarTrailing) {
                        // The bar's buttons don't grow with the text, but the badge does, and
                        // would cover this one. Before iOS 26 the bar has no badges.
                        let isFull = app.seerr.waiting > 0 && (textSize.isAccessibilitySize || !Self.hasBadges)
                        NavigationLink(value: RequestsRoute()) { Label("Requests", systemImage: isFull ? "tray.full.fill" : "tray.full") }
                            .tint(.primary)
                            .badge(isFull ? 0 : app.seerr.waiting)
                            .accessibilityValue(app.seerr.waiting > 0 ? "\(app.seerr.waiting) waiting for approval" : "")
                    }
                }
                ToolbarItem(placement: .topBarTrailing) { Button("Account and Settings", systemImage: "person.crop.circle") { showsSettings = true }.tint(.primary) }
            }
            .opensTitles(zoom: zoom)
            .sheet(isPresented: $chooses) { HomeRowsSheet() }
            // On their buttons, both would lose their place whenever the app is left.
            .sheet(isPresented: $showsSettings) { SettingsView(account: account) }
            // The player has this one itself.
            .sheet(isPresented: Binding(get: { app.together.shows && app.playing == nil }, set: { app.together.shows = $0 })) { TogetherSheet() }
        }
        .environment(\.openPages, $path)
        .animation(Theme.appear, value: home == nil)
        // One was watched or deleted.
        .onChange(of: app.downloads.changes) {
            showUnsent()
            guard !downloaded.isEmpty else { return }
            let rows = app.rust?.downloadedHome() ?? []
            if rows != downloaded { withAnimation(Theme.move) { downloaded = rows } }
        }
        .onChange(of: app.opened, initial: true) { _, opened in
            guard let opened else { return }
            path = NavigationPath([opened])
            app.opened = nil
        }
        .task(id: app.changes) { await load() }
        .keepsTrying(loading.missed) { await load() }
        // The strip said that Home may be out of date. What it misses is
        // asked for already, and closing the player loads it too.
        .onChange(of: serverIsAway || !app.reach.online) { _, away in
            if !away, app.playing == nil, loading.problem == nil, loading.missed == nil { Task { await load() } }
        }
        .keepsTrying(loadingAiring.missed) { await loadAiring() }
        .keepsTrying(app.seerr.rowsMissed) { await app.seerr.loadRows(app) }
        .saysLate(isWrong, shows: home != nil, $saysStale)
        .saysLate(seerrFailed, $saysSeerr)
        .task(id: SeerrWanted(rows: app.seerr.rowsWanted(app), changes: app.changes)) {
            await app.seerr.loadRows(app)
        }
        .task(id: SeerrCount(connected: app.seerr.connected, changes: app.seerr.state?.changes ?? 0, answers: app.seerr.answers, reloads: app.changes)) {
            await app.seerr.countWaiting()
        }
        .task(id: AiringWanted(on: wantsAiring, changes: app.changes)) { await followAiring() }
        // Before the page is drawn, or its grey blocks would flash.
        .onAppear(perform: showFirst)
        .loadsPagesAhead(leading)
        .loadsTabsAhead()
    }

    /// The first cards of Continue Watching and Next Up, as many as show
    /// without scrolling and one more.
    private var leading: [String] {
        let shown = Set(app.homeSettings.rows.filter(\.shown).map(\.key))
        return (home?.rows ?? []).filter { $0.wide && shown.contains($0.key) }.flatMap { $0.cards.prefix(3).map(\.id) }
    }

    /// When requests may have come or been answered.
    private struct SeerrCount: Equatable {
        var connected: Bool
        var changes: UInt32
        var answers: Int
        var reloads: Int
    }

    private struct AiringWanted: Equatable {
        var on: Bool
        var changes: Int
    }

    private var wantsAiring: Bool { app.homeSettings.rows.contains { $0.lists && $0.shown && app.canShow($0) } }

    /// Its cards say when: "In 40 min" is wrong a minute later.
    private func followAiring() async {
        guard wantsAiring else {
            withAnimation(Theme.move) { airing = nil }
            loadingAiring.clear()
            return
        }
        while !Task.isCancelled {
            // Not behind the player, which can go on for hours.
            if app.playing == nil { await loadAiring() }
            try? await Task.sleep(for: .seconds(60))
        }
    }

    private func loadAiring(again: Bool = false) async {
        guard wantsAiring else { return }
        await loadingAiring.load(app, animation: Theme.move, pictures: false) { try await $0.airingRow(again: again) } show: { new in
            // Without an answer, what was there stays.
            if let new, new != airing { airing = new }
            airingAnswered = true
        } failed: { _ in
            airingAnswered = true
        }
    }

    private struct SeerrWanted: Equatable {
        var rows: SeerrModel.RowsWanted
        var changes: Int
    }

    private var hasBanner: Bool { app.homeSettings.banner && home?.heroes.isEmpty == false }

    private func heroHeight(_ room: GeometryProxy) -> CGFloat {
        // Just after a video, the page can be measured on its side once more:
        // the banner would jump up and back.
        let full = upright.height(room.size.height + room.safeAreaInsets.top, isUpright: room.size.height > room.size.width, plays: app.playing != nil)
        // Large text needs the room above it, or it ends up behind the bar.
        if textSize.isAccessibilitySize { return max(full * 0.75, 560) }
        // On its side, an iPhone has no more than what's over the tab bar.
        return min(max(full * 0.6, 340), max(full, 260), 560)
    }

    @ViewBuilder private func content(_ home: Home, room: GeometryProxy) -> some View {
        if home.heroes.isEmpty || !app.homeSettings.banner {
            Color.clear.frame(height: room.safeAreaInsets.top)
        } else {
            // Going through what is on the screen one by one, it has to end.
            let ends = home.heroes.count < 2 || readsAloud || switches
            ZStack {
                HeroPager(heroes: home.heroes, ends: ends, width: room.size.width, height: heroHeight(room), sides: room.safeAreaInsets, spinner: spinner, motion: motion, zoom: zoom, isAway: scrolled || !path.isEmpty || chooses || showsSettings)
                    // Other titles start at their first one, each banner at its own page:
                    // the one that goes would turn to another title as it fades. It waits
                    // until the new one is there, or what both have would turn dim.
                    .id(home.heroes.map(\.id) + [String(ends)])
                    .transition(.asymmetric(insertion: .opacity, removal: .opacity.animation(Theme.appear.delay(0.25))))
            }
            // On its side, the picture goes under the iPhone's rounded ends.
            .padding(.leading, -room.safeAreaInsets.leading)
            .padding(.trailing, -room.safeAreaInsets.trailing)
            // With no other to come, it goes at once.
            .transition(.opacity)
        }
        if let warning = app.warning {
            Label(warning, systemImage: "exclamationmark.triangle")
                .font(.footnote)
                .foregroundStyle(Theme.secondary)
                .padding(.horizontal, Theme.margin)
        }
        // Home from before the app was started doesn't wait to say so.
        let says = saysStale || lastAt != nil
        if says, isAway {
            StaleStrip(title: awayTitle, message: lastAt == nil ? "This page may be out of date." : "\(staleTitle).", offersDownloads: true, retry: load)
                .transition(.opacity)
        } else if says, let problem = loading.problem {
            StaleStrip(title: staleTitle, message: problem, offersDownloads: true, retry: load)
        } else if says, home.kept {
            StaleStrip(title: staleTitle, message: "Some rows couldn't be loaded and may be out of date.", retry: load)
                .transition(.opacity)
        }
        ForEach(app.homeSettings.rows.filter(\.shown), id: \.key) { choice in
            if choice.seerr {
                if let row = app.seerr.rows.first(where: { $0.key == choice.key }) {
                    SeerrHomeRow(row: row, leads: row.key == firstOfSeerr, zoom: zoom)
                        .transition(.opacity)
                } else if saysSeerr, seerrFailed, choice.key == firstOfSeerr {
                    SeerrRowsFailure().transition(.opacity)
                }
            } else if choice.lists {
                if app.canShow(choice) {
                    if let airing {
                        if !airing.cards.isEmpty { CardRow(row: airing, zoom: zoom).transition(.opacity) }
                    } else if !airingAnswered {
                        // The rows under it don't move when it comes.
                        CardRowSkeleton(title: choice.title).transition(.opacity)
                    }
                }
            } else if let row = home.rows.first(where: { $0.key == choice.key }) {
                CardRow(row: row, zoom: zoom)
            }
        }
    }

    /// Without the server: what can be watched all the same.
    @ViewBuilder private func downloads(room: GeometryProxy) -> some View {
        Color.clear.frame(height: room.safeAreaInsets.top)
        if let problem = loading.problem, !isAway {
            StaleStrip(title: "Only your downloads show", message: problem, retry: load)
        } else {
            StaleStrip(title: awayTitle, message: "Only your downloads show.", retry: load)
        }
        ForEach(downloaded, id: \.key) { CardRow(row: $0, zoom: zoom) }
    }

    /// Of those that are there, or that should be when none are.
    private var firstOfSeerr: String? {
        let wanted = app.homeSettings.rows.filter { $0.seerr && $0.shown }.map(\.key)
        let there = Set(app.seerr.rows.map(\.key))
        return wanted.first { there.isEmpty || there.contains($0) }
    }

    /// Something shows, or Seerr's rows and what airs may still.
    private func draws(_ home: Home) -> Bool {
        if app.homeSettings.banner, !home.heroes.isEmpty { return true }
        if app.showsSeerrOnHome, !app.seerr.rowsAnswered { return true }
        if wantsAiring, airing.map({ !$0.cards.isEmpty }) ?? !airingAnswered { return true }
        let there = Set(home.rows.map(\.key) + app.seerr.rows.map(\.key))
        return app.homeSettings.rows.contains { $0.shown && there.contains($0.key) && app.canShow($0) }
    }

    /// Nothing is there because it was turned off, as far as anyone can tell.
    private var turnedOff: Bool { !app.homeSettings.banner || app.homeSettings.rows.contains { !$0.shown } }

    @ViewBuilder private var placeholder: some View {
        if let home {
            if draws(home) {
                EmptyView()
            } else if turnedOff {
                ContentUnavailableView {
                    Label("Nothing on Home", systemImage: "rectangle.stack")
                } description: {
                    Text(app.homeSettings.rows.contains(where: \.shown) ? "The rows that are on have nothing in them." : "Every row is turned off.")
                } actions: {
                    Button("Choose Rows") { chooses = true }
                        .buttonStyle(PrimaryButtonStyle(fills: false))
                }
            } else {
                ContentUnavailableView(
                    "Nothing Here Yet", systemImage: "film",
                    description: Text("Add media to a library on \(serverName), or start watching something, and it shows up here.")
                )
            }
        } else if let problem = loading.problem, downloaded.isEmpty {
            LoadFailure(title: "Couldn't Load Home", message: problem, offersDownloads: true) {
                loading.clear()
                await load()
            }
        }
    }

    /// What shows may be out of date.
    private var isWrong: Bool { home.map { isAway || loading.problem != nil || $0.kept } == true }
    /// Without the server, the strip at the top says enough.
    private var seerrFailed: Bool { home != nil && app.seerr.rowsFailed && !isAway }

    private var serverIsAway: Bool { app.reach.away.contains(.jellyfin) }

    /// Also without a connection and right after a try has failed: the check
    /// whether the server is away can take longer.
    private var isAway: Bool { serverIsAway || !app.reach.online || loading.isOffline }

    /// Short, as the strip's text has little room beside its buttons.
    private var awayTitle: String {
        guard app.reach.online else { return "This \(UIDevice.current.model) is offline" }
        return "\(account.serverName.isEmpty ? "Your server" : account.serverName) can't be reached"
    }

    private var serverName: String { account.serverName.isEmpty ? "your server" : account.serverName }

    /// Says since when, if what shows is from before the app was started.
    private var staleTitle: String {
        guard let lastAt else { return "Couldn't refresh" }
        let time = lastAt.formatted(date: .omitted, time: .shortened)
        if Calendar.current.isDateInToday(lastAt) { return "Not refreshed since \(time)" }
        return "Not refreshed since \(lastAt.formatted(.dateTime.day().month(.abbreviated).year().locale(.words))) at \(time)"
    }

    /// What is there before the server answers.
    private func showFirst() {
        guard home == nil, downloaded.isEmpty, loading.problem == nil, let first = app.rust?.firstHome else { return }
        // Not faded in over the blocks: it is there from the first frame.
        var transaction = Transaction()
        transaction.disablesAnimations = true
        withTransaction(transaction) {
            // Its libraries' rows are known only now.
            app.readHome()
            switch first {
            case let .downloads(rows): downloaded = rows
            case let .last(last): (home, loaded, lastAt) = (last.home, last.home, last.at)
            }
        }
    }

    /// What was watched here shows before the server knows of it: that can take long.
    private func showUnsent() {
        guard let rust = app.rust else { return }
        // Once the server may have been told, how it loaded is out of date.
        if !rust.serverIsAway() { loaded = home }
        guard let loaded else { return }
        let new = rust.homeWithUnsent(home: loaded)
        guard new != home else { return }
        withAnimation(Theme.move) { self.home = new }
    }

    /// Nothing was loaded since the app was started.
    private var isBefore: Bool { home == nil || lastAt != nil }

    /// What can play now goes before a Home from before the app was started.
    /// That one stays if there is nothing.
    private func showDownloads(_ rust: Kuragari) {
        let rows = rust.downloadedHome()
        // They may show from the start.
        guard rows != downloaded else { return }
        withAnimation(Theme.appear) {
            downloaded = rows
            if !rows.isEmpty { (home, loaded, lastAt) = (nil, nil, nil) }
        }
    }

    private func load() async {
        guard let rust = app.rust else { return }
        showFirst()
        // An answer that it isn't there can take long.
        if isBefore, downloaded.isEmpty, rust.serverIsAway() { showDownloads(rust) }
        let shown = home
        await loading.load(app, animation: Theme.move) { try await $0.home(showing: shown) } show: { new in
            app.ahead.renew()
            if app.homeSettings != rust.homeSettings() { app.readHome() }
            // The same again needn't be drawn again.
            loaded = new
            if home != new { home = new }
            if !downloaded.isEmpty { downloaded = [] }
            lastAt = nil
            loading.misses(new.again)
        } failed: { error in
            if isBefore, error.isOffline { showDownloads(rust) }
        }
    }
}

/// What Home starts with.
enum FirstHome {
    /// What can play without the server.
    case downloads([HomeRow])
    /// As it was before the app was started.
    case last(LastHome)
}

extension Kuragari {
    /// Without the server the downloads at once, and not Home from before,
    /// which would change to them a moment later. `nil`: neither is there.
    var firstHome: FirstHome? {
        // Also for the downloads: with it Rust knows the libraries' rows.
        let last = lastHome()
        if serverIsAway() {
            let rows = downloadedHome()
            if !rows.isEmpty { return .downloads(rows) }
        }
        return last.map { FirstHome.last($0) }
    }
}

/// Settings' page about Home, on its own.
private struct HomeRowsSheet: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            HomeSettingsView().toolbar {
                ToolbarItem(placement: .cancellationAction) { CloseButton { dismiss() } }
            }
        }
        .tint(Theme.accent)
        .showsToasts()
    }
}

/// How much room Home had when it was last upright. Nothing is drawn anew for it.
private final class UprightRoom {
    private var last: CGFloat?
    private var played = false
    private var closed: ContinuousClock.Instant?

    /// The room to go by: just after a video the last upright one. Later, a page
    /// that is wider than high is meant to be, as on an iPhone that unfolds.
    func height(_ now: CGFloat, isUpright: Bool, plays: Bool) -> CGFloat {
        if played, !plays { closed = .now }
        played = plays
        if plays { return now }
        if isUpright { last = now }
        guard !isUpright, let last, let closed, ContinuousClock.now - closed < .seconds(1.5) else { return now }
        return last
    }
}

/// The titles in progress, one screen wide each. After the last one comes the
/// first again, and before it the last.
private struct HeroPager: View {
    let heroes: [Hero]
    /// It stops at the last title.
    let ends: Bool
    let width: CGFloat
    let height: CGFloat
    /// What to keep the text clear of.
    let sides: EdgeInsets
    let spinner: SpinnerRoom
    let motion: PageMotion
    let zoom: Namespace.ID
    /// Something else is over it, or it is scrolled away.
    let isAway: Bool

    @State private var touch = HeroTouch()
    /// The page that shows, of far more than anyone swipes through. Only
    /// those beside it are made.
    @State private var current: Int?

    @Environment(\.displayScale) private var scale

    /// Each title 400 times.
    private var pages: Int { ends ? heroes.count : heroes.count * 400 }
    /// In the middle, at the first title.
    private var start: Int { ends ? 0 : pages / 2 / heroes.count * heroes.count }
    /// Exactly there: from half a page beside it, the words would slide in
    /// while Home fades in.
    private var anchor: UnitPoint { ends ? .leading : UnitPoint(x: CGFloat(start) / CGFloat(pages - 1), y: 0.5) }

    var body: some View {
        ScrollView(.horizontal) {
            LazyHStack(spacing: 0) {
                ForEach(0 ..< pages, id: \.self) { page in
                    HeroPage(hero: heroes[page % heroes.count], page: page, height: height, sides: sides, spinner: spinner, zoom: zoom)
                        .containerRelativeFrame(.horizontal)
                }
            }
            .scrollTargetLayout()
        }
        .scrollTargetBehavior(.paging)
        .modifier(HeroPlace(current: $current, first: anchor))
        .scrollIndicators(.hidden)
        .scrollClipDisabled()
        // Turned, it would stay as far along as before, which is at another title.
        .id(width)
        .transition(.identity)
        // Also one that rests still, or is about to press a button: a scroll
        // view only tells of one that has moved.
        .gesture(HeroTouchWatch(touch: touch))
        .frame(height: height)
        .overlay(alignment: .bottom) {
            if heroes.count > 1 { HeroDots(count: heroes.count, current: $current, start: start) }
        }
        .overlay(alignment: .top) { SpinnerShadow(top: sides.top, spinner: spinner) }
        .onAppear { if current == nil { current = start } }
        // What watches for a finger may be made anew, too.
        .onChange(of: width) { touch.isOn = false }
        // All of them before they are swiped to: one that is only loaded then
        // comes in late, and holds up the swipe.
        .task {
            for hero in heroes {
                if let logo = hero.logoUrl { _ = await ArtworkLoader.shared.image(logo, pixels: TitleLogo.pixels(scale)) }
                if let picture = hero.backdropUrl ?? hero.posterUrl {
                    _ = await ArtworkLoader.shared.image(picture, pixels: Int(HeroPage.side * scale))
                }
            }
        }
        .background { if !ends { HeroTurns(current: $current, pages: pages, isAway: isAway, touch: touch, motion: motion) } }
        .background { HeroesAhead(heroes: heroes, current: $current, start: start) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Go on watching")
    }
}

/// Goes to the page that shows. On its own: if the banner itself read `current`,
/// all of it would be drawn again in the middle of a turn, and the old page be
/// gone before it has slid away.
private struct HeroPlace: ViewModifier {
    @Binding var current: Int?
    /// Where to begin.
    let first: UnitPoint

    func body(content: Content) -> some View {
        // Made anew as the iPhone turns, it would begin there again.
        content.scrollPosition(id: $current).defaultScrollAnchor(current == nil ? first : nil)
    }
}

/// What the page under the banner does. On its own, as the finger's.
@Observable
private final class PageMotion {
    /// It is scrolled or pulled, or glides on after that.
    private(set) var scrolls = false
    /// It was pulled to load again, and that isn't done.
    var refreshes = false
    @ObservationIgnored private var end: Task<Void, Never>?

    func goes(on phase: ScrollPhase) {
        end?.cancel()
        scrolls = phase != .idle
        guard scrolls, phase != .tracking, phase != .interacting else { return }
        // Should iOS ever not say that a glide stopped, it did by then.
        end = Task { [weak self] in
            try? await Task.sleep(for: .seconds(5))
            if !Task.isCancelled { self?.scrolls = false }
        }
    }
}

/// A finger is on the banner. On its own, so that only what waits for it is
/// drawn again.
@Observable
private final class HeroTouch {
    var isOn = false
}

/// Tells `touch` of a finger, and takes nothing from the swipe and the buttons:
/// it never recognises anything, so it has nothing to stop them with.
private struct HeroTouchWatch: UIGestureRecognizerRepresentable {
    let touch: HeroTouch

    func makeUIGestureRecognizer(context _: Context) -> Watch {
        let watch = Watch()
        watch.cancelsTouchesInView = false
        watch.delaysTouchesEnded = false
        watch.touch = touch
        return watch
    }

    final class Watch: UIGestureRecognizer {
        var touch: HeroTouch?
        /// Those on the banner now.
        private var fingers: Set<UITouch> = []

        override func touchesBegan(_ touches: Set<UITouch>, with _: UIEvent) {
            fingers.formUnion(touches)
            touch?.isOn = true
        }

        override func touchesEnded(_ touches: Set<UITouch>, with _: UIEvent) { lift(touches) }
        override func touchesCancelled(_ touches: Set<UITouch>, with _: UIEvent) { lift(touches) }

        private func lift(_ touches: Set<UITouch>) {
            fingers.subtract(touches)
            if fingers.isEmpty { state = .failed }
        }

        override func reset() {
            super.reset()
            fingers = []
            touch?.isOn = false
        }

        // A swipe that starts leaves it watching.
        override func canPrevent(_: UIGestureRecognizer) -> Bool { false }
        override func canBePrevented(by _: UIGestureRecognizer) -> Bool { false }
    }
}

/// Goes on to the next title after a while, unless someone is at it or it
/// can't be seen. On its own, as the dots are.
private struct HeroTurns: View {
    @Binding var current: Int?
    let pages: Int
    let isAway: Bool
    let touch: HeroTouch
    let motion: PageMotion

    @Environment(AppModel.self) private var app
    @Environment(\.scenePhase) private var phase
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// As long as on a computer.
    private static let pause = Duration.seconds(8)

    /// Another of these, and the time starts anew.
    private struct Turn: Equatable {
        var page: Int?
        var runs: Bool
    }

    private var runs: Bool {
        // Turning while the page moves, it would go two ways at once.
        !isAway && !touch.isOn && !motion.scrolls && !motion.refreshes && !reduceMotion && phase == .active
            && app.tab == .home && app.playing == nil && !app.together.shows
    }

    var body: some View {
        Color.clear.task(id: Turn(page: current, runs: runs)) {
            guard runs, let page = current, page + 1 < pages else { return }
            try? await Task.sleep(for: Self.pause)
            guard !Task.isCancelled else { return }
            withAnimation(Theme.turn) { current = page + 1 }
        }
    }
}

/// Has the pages of the banner's titles there before they are opened, that of
/// the one that shows first. On its own, as the dots are.
private struct HeroesAhead: View {
    let heroes: [Hero]
    @Binding var current: Int?
    let start: Int

    private var titles: [String] {
        guard !heroes.isEmpty else { return [] }
        let at = (current ?? start) % heroes.count
        return (heroes[at...] + heroes[..<at]).map(\.id)
    }

    var body: some View { Color.clear.loadsPagesAhead(titles) }
}

/// On its own, so that the pages aren't drawn again with each step.
private struct HeroDots: View {
    let count: Int
    @Binding var current: Int?
    let start: Int

    var body: some View {
        PageDots(count: count, at: (current ?? start) % count)
            .frame(height: 26)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}

/// iOS's own row of dots.
private struct PageDots: UIViewRepresentable {
    let count: Int
    let at: Int

    func makeUIView(context _: Context) -> UIPageControl {
        let dots = UIPageControl()
        dots.hidesForSinglePage = true
        return dots
    }

    func updateUIView(_ dots: UIPageControl, context _: Context) {
        dots.numberOfPages = count
        dots.currentPage = at
    }
}

/// What iOS keeps free above the page for its spinner while it refreshes. It
/// leaves it out of every place it tells (`GeometryProxy.frame`, on the screen
/// too), so what reaches the top of the screen has to add it. On its own, so
/// that only the banner is drawn again.
@Observable
private final class SpinnerRoom {
    var height: CGFloat = 0
}

/// Behind the spinner, which is white and partly see-through, and lost on a
/// bright picture. Comes and goes with the pull.
private struct SpinnerShadow: View {
    /// Where the spinner's part of the screen begins.
    let top: CGFloat
    let spinner: SpinnerRoom

    private static let size: CGFloat = 112
    /// Of what iOS keeps free for it.
    private static let room: CGFloat = 60

    var body: some View {
        // Where the spinner is on the screen, however far the page is pulled.
        let y = top + (Self.room - Self.size) / 2
        ZStack {
            // As the page is pulled, iOS draws its lines one by one, and only
            // once there is room for all of it.
            shadow.visualEffect { [room = spinner.height, first = Self.room] shadow, place in
                let pull = max(place.frame(in: .scrollView(axis: .vertical)).minY + room, 0)
                return shadow.opacity(min(max(pull / first - 1, 0), 1)).offset(y: y - pull)
            }
            shadow
                .opacity(spinner.height > 0 ? 1 : 0)
                .animation(Theme.appear, value: spinner.height > 0)
                .visualEffect { [room = spinner.height] shadow, place in
                    shadow.offset(y: y - max(place.frame(in: .scrollView(axis: .vertical)).minY + room, 0))
                }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private var shadow: some View {
        RadialGradient(colors: [.black.opacity(0.55), .black.opacity(0)], center: .center, startRadius: 10, endRadius: Self.size / 2)
            .frame(width: Self.size, height: Self.size)
    }
}

private struct HeroPage: View {
    let hero: Hero
    /// Which page of the banner it is on: a title is on several.
    let page: Int
    let height: CGFloat
    let sides: EdgeInsets
    let spinner: SpinnerRoom
    let zoom: Namespace.ID

    /// About how high its words and buttons are.
    static let words: CGFloat = 200
    /// The longer side of its picture. The same upright and turned, where the banner
    /// is lower: in another size the picture would be missing at first.
    static let side: CGFloat = 560 * 1.78

    @Environment(AppModel.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var textSize

    /// Hide spoilers, for the picture of an episode that wasn't started.
    private var blurs: Bool { app.look.hideSpoilers && hero.still && hero.backdropUrl != nil }

    private var picture: Route.Picture? {
        blurs ? nil : (hero.backdropUrl ?? hero.posterUrl).map { Route.Picture(address: $0, side: Self.side, isLarge: hero.backdropUrl != nil) }
    }

    private var route: Route { Route(id: hero.id, source: "hero \(page)", title: hero.title, picture: picture, logo: hero.logoUrl, line: hero.kind == "episode" ? app.look.hideSpoilers ? hero.safeMeta : hero.meta : "", keepsLine: hero.kind == "series", progress: hero.progress) }

    var body: some View {
        ZStack(alignment: .bottom) {
            NavigationLink(value: route) {
                Artwork(address: hero.backdropUrl ?? hero.posterUrl, side: Self.side, blurs: blurs)
                    .frame(height: height)
                    .overlay { shade }
                    // Pulled down, it grows instead of leaving a gap. Swiped, it
                    // goes slower than its page, as if it were further away.
                    .visualEffect { [reduceMotion, room = spinner.height] picture, place in
                        // With Reduce Motion too: it only follows the finger, and would leave a gap.
                        let pull = max(place.frame(in: .scrollView(axis: .vertical)).minY + room, 0)
                        let aside = reduceMotion ? 0 : place.frame(in: .scrollView(axis: .horizontal)).minX
                        return picture
                            .scaleEffect(1 + pull / place.size.height, anchor: .bottom)
                            .offset(x: aside * -0.35)
                    }
                    // Never over the page beside it.
                    .clipShape(OpenShape(open: .top))
                    // Nor for a finger: clipped, it still took the taps on the right
                    // third of the page before it, "i" among them.
                    .allowsHitTesting(false)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .matchedTransitionSource(id: route.source, in: zoom)
            .accessibilityHidden(true)
            text
        }
        .frame(height: height)
    }

    private var shade: some View {
        LinearGradient(
            stops: [
                .init(color: Theme.background.opacity(0.5), location: 0),
                .init(color: Theme.background.opacity(0), location: 0.25),
                .init(color: Theme.background.opacity(0), location: 0.4),
                // Words in the picture itself mustn't show through these.
                .init(color: Theme.background.opacity(0.8), location: 0.62),
                .init(color: Theme.background.opacity(0.92), location: 0.8),
                .init(color: Theme.background, location: 1),
            ],
            startPoint: .top, endPoint: .bottom
        )
    }

    private var text: some View {
        VStack(spacing: 14) {
            VStack(spacing: 6) {
                TitleLogo(title: hero.title, address: hero.logoUrl)
                    .layoutPriority(1)
                Text(app.look.hideSpoilers ? hero.safeMeta : hero.meta)
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(.white.opacity(0.8))
                    .lineLimit(textSize.isAccessibilitySize ? 4 : 2)
            }
            .allowsHitTesting(false)
            HStack(spacing: 12) {
                Button { app.play(hero.id) } label: { PlayLabel(title: playLabel, progress: hero.progress) }
                    .buttonStyle(PlayButtonStyle(fills: false))
                    .disabled(app.waits(hero.id))
                    .accessibilityLabel("\(playLabel) \(hero.title)")
                NavigationLink(value: route) { Label("Details", systemImage: "info") }
                    .roundButton(floats: true)
                    .tint(.white)
                    .accessibilityLabel("Details of \(hero.title)")
            }
            .lineLimit(1)
            .minimumScaleFactor(0.7)
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Theme.margin)
        .padding(.leading, sides.leading)
        .padding(.trailing, sides.trailing)
        // The dots are under them.
        .padding(.bottom, 34)
        // Very large text stays below the buttons at the top.
        .frame(maxHeight: height - sides.top, alignment: .bottom)
    }

    private var playLabel: String {
        hero.progress > 0 || hero.resumes ? "Resume" : "Play"
    }
}

/// One of the server's rows, scrolling sideways.
private struct CardRow: View {
    let row: HomeRow
    let zoom: Namespace.ID

    @Environment(AppModel.self) private var app
    @ScaledMetric(relativeTo: .subheadline) private var grow = 1.0

    /// The one whose newest these are.
    private var library: String? { row.key.hasPrefix("latest:") ? String(row.key.dropFirst(7)) : nil }

    /// Bigger text gets wider cards, within reason.
    private var size: CGSize {
        row.wide ? .still(grow: grow) : app.look.cardSize.poster(grow: grow)
    }

    var body: some View {
        SideScroller(title: row.title, open: library.map { id in { app.showNewest(in: id) } }) {
            ForEach(row.cards, id: \.id) { card in
                CardView(card: card, size: size, source: "\(row.key) \(card.id)", zoom: zoom, plays: row.wide, timed: row.key == "airing", resumes: row.key == "continue")
            }
        }
    }
}

/// "Airing This Week" while it is still asked for.
private struct CardRowSkeleton: View {
    let title: String

    @Environment(AppModel.self) private var app
    @ScaledMetric(relativeTo: .subheadline) private var grow = 1.0

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionHeading(title: title)
            HStack(alignment: .top, spacing: 12) {
                ForEach(0 ..< 6, id: \.self) { _ in PosterSkeleton(size: app.look.cardSize.poster(grow: grow), timed: true) }
            }
            .padding(.leading, Theme.margin)
            .frame(maxWidth: 1, alignment: .leading)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .clipped()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Loading \(title)")
    }
}

/// Laid out like the page, so nothing jumps when it arrives.
private struct HomeSkeleton: View {
    /// `nil`: the banner is off.
    let hero: CGFloat?
    let top: CGFloat

    var body: some View {
        VStack(alignment: .leading, spacing: 32) {
            if let hero {
                VStack(spacing: 12) {
                    Spacer()
                    Skeleton().frame(width: 220, height: 34)
                    Skeleton().frame(width: 150, height: 16)
                    Skeleton().frame(width: 150, height: 50)
                }
                .frame(maxWidth: .infinity)
                .padding(.bottom, 34)
                .frame(height: hero)
            } else {
                Color.clear.frame(height: top)
            }
            VStack(alignment: .leading, spacing: 12) {
                Skeleton().frame(width: 170, height: 20)
                HStack(spacing: 12) {
                    ForEach(0 ..< 3, id: \.self) { _ in Skeleton().frame(width: 248, height: 139.5) }
                }
            }
            .padding(.leading, Theme.margin)
            .frame(maxWidth: 1, alignment: .leading)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
