import KuragariKit
import SwiftUI

/// What airs or arrives, day after day, with a week of days across the top
/// to jump by.
struct CalendarView: View {
    let account: Account

    @Environment(AppModel.self) private var app
    @Environment(\.scenePhase) private var phase
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var zoom
    @State private var page: CalendarPage?
    @State private var agenda: [AgendaItem] = []
    /// Follows the day or week at the top of the list, and moves it there.
    @State private var top = ScrollPosition(idType: Int32.self)
    /// The last there was.
    @State private var place: Int32?
    /// A day outside the loaded weeks to go to once it is there.
    @State private var goal: Int32?
    /// Counts lists that start somewhere else.
    @State private var lists = 0
    /// The last of them that got to its place.
    @State private var settled = 0
    /// What was loaded before the page was opened is on it.
    @State private var hasLooked = false
    /// The first list is at its place.
    @State private var stands = false
    /// Counts loads, so further weeks are asked for again after one.
    @State private var loads = 0
    @State private var returns = 0
    @State private var loading = Loading()
    /// The weeks after those.
    @State private var loadingLater = Loading()
    @State private var loadsEarlier = false
    @State private var pick: SeerrPick?
    @State private var opener = ListOpener()
    @State private var showsSettings = false
    /// The pages open over it.
    @State private var path = NavigationPath()
    /// How far below its place the list still is, less than 0 for above it.
    @State private var shift: CGFloat = 0
    /// As high as the list, with what is under the bar of tabs.
    @State private var room: CGFloat = 0
    /// The list a new one pushes away. Without one, a new list fades in.
    @State private var leaving: Leaving?
    @State private var fading = Fading()
    @State private var jumps = 0
    @State private var sight = Sight()
    /// Room under the last row, so that today gets to the top even with
    /// little after it.
    @State private var spare: CGFloat = 0
    /// Room that what is wrong leaves above the list when it goes to today's
    /// row. It closes smoothly, or the days would jump up.
    @State private var gap: CGFloat = 0
    @State private var saysWrong = false
    /// The one that shows, with today.
    @State private var notice: Notice?
    /// The one that was closed. It stays so until all is there, or something else
    /// is wrong.
    @State private var closed: Notice?

    private struct Notice: Equatable {
        /// Who didn't answer. Empty when nothing could be loaded again.
        var who: [Party] = []
        var isAway = false
        let why: String

        /// Closing one is meant for both, away or not.
        func isLike(_ other: Notice?) -> Bool { who == other?.who && why == other?.why }
    }

    private struct Leaving {
        let number: Int
        let page: CalendarPage
        let agenda: [AgendaItem]
        let top: ScrollPosition
        /// How far from the top each of its rows on the screen was. Kept from
        /// before, as iOS lays the list out elsewhere for a moment as it leaves.
        let tops: [Int32: CGFloat]
        /// How far the new one pushes it up, less than 0 for down.
        var push: CGFloat
        /// The way is as short as it really is: the new one ends right where
        /// this one starts, so together they look like one.
        var fits = false
    }

    /// The rows on the screen. Not a state: nothing looks different for it.
    @MainActor private final class Sight {
        var rows: [Int32] = []
        /// How far each is from the top, or was last, in each list.
        var tops: [Int: [Int32: CGFloat]] = [:]

        /// The day the list was put at, until it is scrolled by hand. It
        /// stays there, whatever changes above it.
        var aim: Int32?
        /// The day it is on its way to.
        var bound: Int32?
        /// It was put at today, and goes along when that is another day.
        var isAtToday = true
        var scrolls = false
        /// When the list was last put back at `aim`.
        var held = ContinuousClock.now
        /// When the list came.
        var came = ContinuousClock.now
        /// It is still being put at its day. Anything animated now would take
        /// the way there along, with the rows flying over each other.
        var comes: Bool { came.duration(to: .now) < .milliseconds(150) }

        /// Where each day starts and the last row ends, from the first row on.
        var starts: [Int32: CGFloat] = [:]
        var end: CGFloat?
        /// How high what is wrong is above the list, with its room.
        var strip: CGFloat = 0
        /// How much of the list the screen shows.
        var view: CGFloat = 0

        /// Those on the screen of a list.
        func shown(in list: Int) -> [Int32: CGFloat] { (tops[list] ?? [:]).filter { rows.contains($0.key) } }
    }

    /// With another, the day at the top may have moved.
    private nonisolated struct Extent: Equatable {
        var length: CGFloat
        var view: CGFloat
        var offset: CGFloat
    }

    private nonisolated static let days = "days"
    /// Room between the week and what the list starts with.
    private static let top: CGFloat = 16

    /// Another of these, and the page may have to be loaded again.
    private struct Wanted: Equatable {
        var changes: Int
        var requests: [UInt32]
        var lists: Int
        var returns: Int
    }

    private struct Later: Equatable {
        var last: Int32?
        var loads: Int
    }

    private var wanted: Wanted {
        Wanted(
            changes: app.changes, requests: [app.seerr.state?.changes ?? 0, app.seerr.state?.sent ?? 0],
            lists: app.tracking.standings, returns: returns
        )
    }

    private var week: CalendarWeek? {
        guard let page else { return nil }
        let day = place ?? page.today
        return page.weeks.last { $0.id <= day } ?? page.weeks.first
    }

    /// Of the day the list is at: a week can be in two months.
    private var month: String? {
        let day = place ?? page?.today
        return (week?.days.first { $0.id == day } ?? week?.days.first)?.month
    }

    private var wrong: Notice? {
        if let problem = loading.problem { return page == nil ? nil : Notice(why: problem) }
        guard let page, !page.failed.isEmpty else { return nil }
        return Notice(who: page.silent, isAway: page.away, why: page.failed)
    }

    private func strip(_ notice: Notice) -> some View {
        let says: (title: String, message: String) = notice.who.isEmpty ? ("Couldn't refresh", notice.why) : app.reach.missing(notice.who, isAway: notice.isAway, why: "They are missing for now.")
        return StaleStrip(title: says.title, message: says.message, close: {
            closed = notice
            withAnimation(Theme.appear) { self.notice = nil }
        }) {
            await load(again: true)
        }
        .transition(.opacity)
    }

    /// Puts what is wrong with today, or takes it away. Not while that is above
    /// the screen: the days on it would move.
    private func tell() {
        guard let today = page?.today else { return }
        let new = saysWrong && wrong?.isLike(closed) != true ? wrong : nil
        guard new != notice, !hasToday || (place ?? today) <= today && (sight.tops[lists]?[today] ?? 0) > -40 else { return }
        withAnimation(hasToday && sight.comes ? nil : Theme.appear) { notice = new }
    }

    /// The list has a row for today, where it says what is wrong. Without one,
    /// that is above the list.
    private var hasToday: Bool { page.map { hasToday($0, agenda) } ?? false }

    private func hasToday(_ page: CalendarPage, _ agenda: [AgendaItem]) -> Bool { !isEmpty(page) && agenda.contains { $0.id == page.today } }

    /// There is nothing in it, and won't be by scrolling either.
    private var isEmpty: Bool { page.map(isEmpty) ?? false }

    private func isEmpty(_ page: CalendarPage) -> Bool {
        !page.hasEarlier && !page.hasLater && page.weeks.allSatisfy { $0.days.allSatisfy(\.entries.isEmpty) }
    }

    var body: some View {
        NavigationStack(path: $path) {
            VStack(spacing: 0) {
                if let page {
                    // Around it, or one that takes the place of another would fade too.
                    ZStack {
                        // With other weeks before its own it would keep its offset, and
                        // show another one. As a new one it starts at its week.
                        WeekStrip(weeks: page.weeks, week: week?.id, selected: place ?? page.today) { go(to: $0) }
                            .id(page.weeks.first?.id)
                            .transition(.identity)
                    }
                    .transition(.opacity.animation(Theme.appear))
                    Divider()
                    if !hasToday, let notice {
                        strip(notice).padding(.top, Self.top)
                            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { sight.strip = $0 }
                    }
                    Color.clear.frame(height: gap)
                    ZStack {
                        // Known by its number, so the one that leaves stays as it is.
                        ForEach([leaving?.number, lists].compactMap(\.self), id: \.self) { number in
                            // Not one call for each: that would build it anew as it leaves.
                            let old = leaving.flatMap { $0.number == number ? $0 : nil }
                            list(old?.page ?? page, old?.agenda ?? agenda, number: number, held: old?.top ?? top, by: shift - (old?.push ?? 0), height: height(of: number))
                        }
                    }
                    .overlay(alignment: .top) {
                        if let leaving, !leaving.fits { Seam(at: shift + (leaving.push < 0 ? room : 0), room: room) }
                    }
                    .onGeometryChange(for: CGFloat.self) { $0.size.height + $0.safeAreaInsets.bottom } action: { room = $0 }
                    // Pushed up, it would go over the week.
                    .clipShape(OpenShape(open: .bottom))
                } else if hasLooked, loading.problem == nil {
                    // Taller than a small screen, it goes on below it.
                    CalendarSkeleton().frame(minHeight: 0, maxHeight: .infinity, alignment: .top)
                        .transition(.opacity.animation(Theme.appear))
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .overlay { placeholder }
            .toolbar {
                if let page {
                    ToolbarItem(placement: .topBarTrailing) {
                        CalendarFilterMenu(filters: page.filters) { filter($0) }.equatable()
                    }
                    BarGap()
                    ToolbarItem(placement: .topBarTrailing) {
                        Button("Today") { goToday() }.tint(.primary)
                    }
                }
            }
            .background(Theme.background)
            .navigationTitle(month ?? "Calendar")
            .toolbarTitleDisplayMode(.inlineLarge)
            .opensTitles(zoom: zoom)
            .opens($pick)
            .opensListed(opener)
            .sheet(isPresented: $showsSettings) { SettingsView(account: account) }
        }
        .environment(\.openPages, $path)
        // Before it is drawn, or the placeholders would show for a moment.
        .onAppear {
            guard !hasLooked else { return }
            show()
            hasLooked = true
        }
        .onSecondTap(.calendar, $path) { goToday() }
        .task(id: wanted) { await load() }
        .keepsTrying(loading.missed) { await load() }
        .keepsTrying(loadingLater.missed) { await loadLater() }
        .saysLate(wrong != nil, shows: page != nil, $saysWrong)
        .onChange(of: wrong) { _, wrong in
            if wrong == nil { closed = nil }
            tell()
        }
        .onChange(of: saysWrong) { tell() }
        .onChange(of: place) { tell() }
        .task {
            // "In 40 min" goes on, and midnight comes.
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(60))
                // Not behind the player, which can go on for hours.
                if page != nil, app.playing == nil { show() }
            }
        }
        .onChange(of: phase) { _, phase in
            guard phase == .active else { return }
            returns += 1
            // iOS lays the page out in other sizes for its pictures of the app.
            hold()
        }
    }

    private func list(_ page: CalendarPage, _ agenda: [AgendaItem], number: Int, held: ScrollPosition, by: CGFloat, height: CGFloat?) -> some View {
        // One that fades out for a new one stays where it is.
        let position = Binding { number == lists ? top : held } set: { if number == lists { top = $0 } }
        return ScrollView {
            VStack(spacing: 0) {
                // Not among the days, or it could be what's at the top.
                if page.hasEarlier { earlier }
                LazyVStack(alignment: .leading, spacing: 24) {
                    ForEach(agenda) { item in
                        Group {
                            switch item {
                            case let .day(day):
                                VStack(alignment: .leading, spacing: 16) {
                                    // It goes away with the list. At the very top, above
                                    // the days gone by, nobody would see it.
                                    if item.id == page.today, let notice { strip(notice) }
                                    DayView(day: day, hiding: page.hiding, zoom: zoom, opener: opener) { open($0) }
                                }
                            case let .week(week): QuietWeek(week: week)
                            }
                        }
                        .onGeometryChange(for: CGFloat.self) { $0.frame(in: .scrollView).minY } action: {
                            sight.tops[number, default: [:]][item.id] = $0
                        }
                        .onGeometryChange(for: CGFloat.self) { $0.frame(in: .named(Self.days)).minY } action: {
                            guard number == lists else { return }
                            sight.starts[item.id] = $0
                            if item.id == page.today { makeRoom() }
                        }
                    }
                    Group { if page.hasLater { later } else { end(page) } }
                        .onGeometryChange(for: CGFloat.self) { $0.frame(in: .named(Self.days)).maxY } action: {
                            guard number == lists else { return }
                            sight.end = $0
                            makeRoom()
                        }
                }
                .coordinateSpace(.named(Self.days))
                .scrollTargetLayout()
                .padding(.bottom, Theme.pageEnd + spare)
            }
            // Not the list itself: iOS would make the title small for one
            // that comes from behind it. Nor for the layout to know: the days
            // above would load, and move those on the screen.
            .modifier(Shifted(by: by).ignoredByLayout())
        }
        // Each keeps to its side of where they meet.
        .clipShape(Side(by: by, room: height))
        .clearsFinishedCard()
        .contentMargins(.top, Self.top, for: .scrollContent)
        .scrollPosition(position, anchor: .top)
        .onScrollTargetVisibilityChange(idType: Int32.self, threshold: 0.01) { if number == lists { sight.rows = $0 } }
        // Still running on, it would come apart from the one that pushes it.
        .scrollDisabled(number != lists)
        .onScrollPhaseChange { _, phase in if number == lists { scrolls(phase) } }
        .onScrollGeometryChange(for: Extent.self) {
            Extent(length: $0.contentSize.height.rounded(), view: $0.visibleRect.height - $0.contentInsets.top - $0.contentInsets.bottom, offset: $0.contentOffset.y)
        } action: { old, extent in
            guard number == lists else { return }
            if extent.length == old.length, extent.view == old.view {
                // A tap on the status bar goes to the top without a phase.
                if sight.aim != nil, !sight.scrolls, leaving == nil, extent.offset < old.offset - 1, sight.held.duration(to: .now) > .milliseconds(100) { leaves() }
                return
            }
            sight.view = extent.view
            makeRoom()
            hold()
        }
        // Gone with a finger still on it, it isn't told of the end.
        .onDisappear { if number == lists { sight.scrolls = false } }
        .onChange(of: top.viewID(type: Int32.self)) { _, top in
            // On the way, others are there. And one that slipped in above
            // the day the list was put at is about to go again.
            guard let top, leaving == nil else { return }
            // For these iOS scrolls without a word. Not while the list is still
            // being put at its day, when others are there for a moment.
            if UIAccessibility.isVoiceOverRunning || UIAccessibility.isSwitchControlRunning,
               sight.bound == nil, top != sight.aim, sight.held.duration(to: .now) > .milliseconds(100) { leaves() }
            if sight.aim == nil { place = top }
        }
        // Again once it is laid out: in large text it starts off beside it.
        // Only then, and not when a page over it closes.
        .task {
            guard settled != lists else { return }
            settled = lists
            if let place { top.scrollTo(id: place, anchor: .top) }
            stands = true
            // One that takes another's place can still end up beside it, without
            // a change in length that would put it back.
            for _ in 0 ..< 6 {
                try? await Task.sleep(for: .milliseconds(50))
                hold()
            }
        }
        .pullsToRefresh {
            closed = nil
            await load(again: true)
            saysWrong = wrong != nil
            tell()
            // As the spinner leaves, iOS would put the list back at the day it
            // holds, for one frame in the middle of the way up.
            if sight.bound == nil, leaving == nil { top = ScrollPosition(idType: Int32.self) }
        }
        // The first one would show days before today until then.
        .animation(Theme.appear) { $0.opacity(stands ? 1 : 0) }
        .opacity(isEmpty ? 0 : 1)
        .accessibilityHidden(isEmpty)
        .overlay { if isEmpty { nothing(page) } }
        // One that starts elsewhere is a new list, at its place from the start.
        .transition(Fade(fading: fading))
    }

    /// How much of a list shows while another one leaves.
    private func height(of number: Int) -> CGFloat? {
        guard let leaving else { return nil }
        return leaving.fits && number == lists ? -leaving.push : room
    }

    /// Not a state: a list keeps the transition it came with, and only looks
    /// here as it leaves.
    @MainActor private final class Fading {
        /// The new one fades in.
        var comes = true
        /// The old one fades out.
        var leaves = true
    }

    private struct Fade: Transition {
        let fading: Fading

        func body(content: Content, phase: TransitionPhase) -> some View {
            content.animation(Theme.appear) { $0.opacity((phase == .willAppear ? fading.comes : fading.leaves) && !phase.isIdentity ? 0 : 1) }
        }
    }

    private nonisolated struct Shifted: GeometryEffect {
        var by: CGFloat

        var animatableData: CGFloat {
            get { by }
            set { by = newValue }
        }

        func effectValue(size: CGSize) -> ProjectionTransform {
            ProjectionTransform(CGAffineTransform(translationX: 0, y: by))
        }
    }

    /// Over where two lists meet, which cuts through a row of each. Gone at
    /// both ends of the way, where only one list is left.
    private struct Seam: View, @MainActor Animatable {
        var at: CGFloat
        let room: CGFloat

        private static let height: CGFloat = 150

        var animatableData: CGFloat {
            get { at }
            set { at = newValue }
        }

        var body: some View {
            let clear = Theme.background.opacity(0)
            LinearGradient(
                stops: [
                    .init(color: clear, location: 0), .init(color: Theme.background, location: 0.35),
                    .init(color: Theme.background, location: 0.65), .init(color: clear, location: 1),
                ], startPoint: .top, endPoint: .bottom
            )
            .frame(height: Self.height)
            .opacity(min(max(min(at, room - at) / (Self.height / 3), 0), 1))
            .offset(y: at - Self.height / 2)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }

    /// What of a list shows while it is `by` from its place: `room` from its
    /// top on, all of it without.
    private nonisolated struct Side: Shape {
        var by: CGFloat
        let room: CGFloat?

        var animatableData: CGFloat {
            get { by }
            set { by = newValue }
        }

        func path(in rect: CGRect) -> Path {
            Path(CGRect(x: rect.minX, y: rect.minY + (room == nil ? -2000 : by), width: rect.width, height: room ?? rect.height + 4000))
        }
    }

    private var earlier: some View {
        Button { Task { await loadEarlier() } } label: {
            HStack(spacing: 8) {
                if loadsEarlier { ProgressView() } else { Image(systemName: "chevron.up") }
                Text("Show Earlier Weeks")
            }
            .font(.subheadline.weight(.semibold))
            .frame(maxWidth: .infinity, minHeight: 44)
            .contentShape(.rect)
        }
        .disabled(loadsEarlier)
    }

    @ViewBuilder private var later: some View {
        if let laterProblem = loadingLater.problem {
            StaleStrip(title: "Couldn't load more", message: laterProblem) {
                loadingLater.clear()
            }
        } else {
            ProgressView()
                .frame(maxWidth: .infinity, minHeight: 88)
                .task(id: Later(last: page?.weeks.last?.id, loads: loads)) { await loadLater() }
        }
    }

    private func end(_ page: CalendarPage) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(page.endTitle).font(.headline).foregroundStyle(Theme.text)
            Text(page.endText).font(.subheadline).foregroundStyle(Theme.secondary)
            Group {
                // 44 points high with what the style adds.
                if page.hiding { Button { clear(page) } label: { Text("Clear Filters").frame(minHeight: 30) } }
                if let connect = connect(page) { Button { showsSettings = true } label: { Text(connect).frame(minHeight: 30) } }
            }
            .buttonStyle(SecondaryButtonStyle(fills: false, size: .regular))
            .padding(.top, 8)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Theme.margin)
        .padding(.vertical, 12)
    }

    private func clear(_ page: CalendarPage) {
        filter(CalendarFilters(sources: [], kinds: [], statuses: [], byTitle: page.filters.byTitle))
    }

    /// The services that could put more on the page.
    private func connect(_ page: CalendarPage) -> String? {
        page.missing.isEmpty ? nil : "Connect \(page.missing.joined(separator: " or "))"
    }

    /// Under the week, and to scroll where large text needs more room.
    private func nothing(_ page: CalendarPage) -> some View {
        let words = Group {
            if page.hiding {
                NothingMatches(hides: "everything on your calendar") { clear(page) }
            } else {
                ContentUnavailableView {
                    Label(page.failed.isEmpty ? "Nothing on Your Calendar Yet" : "Nothing to Show Right Now", systemImage: "calendar")
                } description: {
                    Text(!page.failed.isEmpty ? "Some titles couldn't be loaded." : "Airing anime you follow on AniList, new episodes of your library's series and your Seerr requests show up here.")
                } actions: {
                    if let connect = connect(page) {
                        Button(connect) { showsSettings = true }.buttonStyle(PrimaryButtonStyle(fills: false))
                    }
                }
            }
        }
        return ViewThatFits(in: .vertical) {
            words
            ScrollView { words }
        }
    }

    @ViewBuilder private var placeholder: some View {
        if page == nil, let problem = loading.problem {
            LoadFailure(title: "Couldn't Load Your Calendar", message: problem, offersDownloads: app.isCutOff) {
                loading.clear()
                await load()
            }
            .transition(.opacity.animation(Theme.appear))
        }
    }

    // MARK: Loading

    /// Loads what is out of date, around the week that shows, or around
    /// `day` to go there.
    private func load(again: Bool = false, day: Int32? = nil) async {
        // Overtaken by another, that one goes there.
        if let day { goal = day }
        // Loaded before the page was opened.
        if page == nil, loading.problem == nil { show() }
        var there: Int32?
        // `show()` knows what may move. An animation around it would take a new
        // list's way to its day along.
        await loading.load(app, animation: nil, pictures: again) {
            try await $0.openCalendar(day: goal ?? (sight.isAtToday ? nil : place), again: again)
            // One that asked nobody may have been quicker, with what was there before.
            if again { show() }
        } show: {
            loads += 1
            there = goal.flatMap { goal in app.rust?.calendar()?.weeks.contains { $0.has(goal) } == true ? goal : nil }
            loadingLater.clear()
            if there == nil { show() }
        } failed: { _ in
            goal = nil
            // The day that was tapped doesn't come, and nothing else moves.
            if day != nil, let problem = loading.problem { app.toasts.say(problem, error: true) }
            // It may have thrown out further weeks that were on their way.
            loads += 1
        }
        if let there {
            goal = nil
            jump(to: there)
        }
    }

    private func loadLater() async {
        await loadingLater.load(app, pictures: false) {
            try await $0.moreCalendar(before: false)
            // Also when its row has gone out of sight meanwhile.
            show()
        } show: {}
    }

    private func loadEarlier() async {
        guard let rust = app.rust, let first = agenda.first?.id, !loadsEarlier else { return }
        loadsEarlier = true
        defer { loadsEarlier = false }
        let session = app.session
        do {
            try await rust.moreCalendar(before: true)
            leaves()
            show(above: true)
            // Loaded again meanwhile, around another day.
            guard agenda.contains(where: { $0.id == first }) else { return }
            // Held where it was, so the new ones come in above.
            top.scrollTo(id: first, anchor: .top)
            // Once it is there, or the list would run past all of them.
            try? await Task.sleep(for: .milliseconds(50))
            // The nearest of them, or it would look as if nothing happened.
            if let next = agenda.last(where: { $0.id < first }) { scroll(to: next.id) }
        } catch {
            if let message = app.failure(error, asked: session) { app.toasts.say(message, error: true) }
        }
    }

    /// Takes over what is loaded now. `day`: in a new list that starts there.
    /// `above`: weeks came in above, and the list is about to be moved.
    private func show(at day: Int32? = nil, above: Bool = false) {
        guard let new = app.rust?.calendar() else { return }
        // A reload that failed has its own wait.
        if loading.problem == nil { loading.misses(new.again) }
        let rows = new == page ? agenda : new.agenda
        // With more or less above it, the list wouldn't stay where it is.
        // One left at today is at today on a later day too.
        if let day { sight.isAtToday = day == new.today }
        // Its week may not be loaded yet.
        let follows = page != nil && sight.isAtToday && sight.aim != new.today && sight.bound != new.today && new.weeks.contains { $0.has(new.today) }
        // What is wrong goes from the list to above it, or back. Fading with a
        // list, it would show twice.
        let hadToday = hasToday, hasTodayNow = hasToday(new, rows)
        let switches = notice != nil && page != nil && hasTodayNow != hadToday && (loading.problem != nil || !new.failed.isEmpty)
        // Weeks that come in by scrolling can bring today too: that list stays.
        let isNew = page == nil || day != nil || switches && isEmpty(new) != isEmpty || !above && rows.titles(before: place) != agenda.titles(before: place)
        let moves = switches && isNew
        // A reload in the middle of a jump ends that, and fades in.
        if isNew, day == nil, leaving != nil {
            jumps += 1
            (leaving, shift) = (nil, 0)
        }
        // The same again right after a new one doesn't change how that comes.
        if isNew || !sight.comes {
            fading.leaves = leaving == nil && !moves
            fading.comes = leaving == nil && !(moves && hasTodayNow)
        }
        // A new list fades in as a whole, without its rows moving into place.
        withAnimation(isNew || above || sight.comes ? nil : Theme.appear) {
            if new != page {
                page = new
                agenda = rows
            }
            // What was missing is there again, and today isn't any more: told
            // later, that would flash above the list.
            if hadToday, !hasTodayNow, loading.problem == nil, new.failed.isEmpty { notice = nil }
            if switches, !isNew, hasTodayNow { closeGap() } else if isNew { gap = 0 }
            if isNew {
                lists += 1
                (sight.scrolls, sight.starts, sight.end, sight.held, sight.came) = (false, [:], nil, .now, .now)
            }
            // The one at the top may be gone, with a filter or an empty week.
            if isNew || !rows.contains(where: { $0.id == place }) {
                place = rows.place(of: day ?? (follows ? new.today : nil) ?? place ?? new.today)
                if let place { top.scrollTo(id: place, anchor: .top) }
                // Within the same list it may still be moving there.
                (sight.aim, sight.bound) = (isNew ? place : nil, nil)
                if isNew, place == new.today { sight.isAtToday = true }
                if !isNew, let place { arrives(at: place) }
            }
        }
        // It may be a row that is only there now, and needs its room.
        if follows, !isNew { followToday() }
    }

    /// What is wrong is in today's row now. Its place above the list stays for
    /// a moment, until the list stands or scrolls.
    private func closeGap() {
        gap = sight.strip
        Task {
            try? await Task.sleep(for: .milliseconds(50))
            withAnimation(reduceMotion ? nil : Theme.move) { gap = 0 }
        }
    }

    /// Goes from the day that was today to the one that is.
    private func followToday() {
        makeRoom()
        Task {
            try? await Task.sleep(for: .milliseconds(50))
            guard let today = page?.today, sight.isAtToday, sight.aim != today, sight.bound != today else { return }
            go(to: today)
        }
    }

    private func filter(_ filters: CalendarFilters) {
        app.rust?.setCalendarFilters(filters: filters)
        show()
    }

    // MARK: Going places

    private func goToday() {
        // It may be another day than when the page was last looked at.
        show()
        if let page { go(to: page.today) }
    }

    private func go(to day: Int32) {
        guard let page else { return }
        if page.weeks.contains(where: { $0.has(day) }) {
            guard let goal = agenda.place(of: day), let new = agenda.firstIndex(where: { $0.id == goal }) else { return }
            // Still on its way, it can't be scrolled.
            guard leaving == nil else {
                if goal != place { jump(to: goal) }
                return
            }
            // Further than what is on the screen, rows that weren't there yet
            // would be missing or lie over each other on the way: another list
            // pushes this one away.
            if sight.rows.contains(goal) || agenda.firstIndex(where: { $0.id == place }).map({ abs(new - $0) <= 1 }) == true {
                scroll(to: goal)
            } else {
                jump(to: goal)
            }
        } else {
            Task { await load(day: day) }
        }
    }

    private func jump(to day: Int32) {
        jumps += 1
        let jump = jumps
        let tops = sight.shown(in: lists)
        sight.tops = [:]
        // While one is still being pushed, the next one fades in over it.
        let pushes = leaving == nil && !reduceMotion && day != place
        let push = day > place ?? .min ? room : -room
        leaving = pushes ? page.map { Leaving(number: lists, page: $0, agenda: agenda, top: top, tops: tops, push: push) } : nil
        shift = leaving == nil ? 0 : push
        show(at: day)
        guard leaving != nil else { return }
        Task {
            // Laid out and at its day before it moves.
            try? await Task.sleep(for: .milliseconds(30))
            guard jump == jumps else { return }
            shorten()
            // Drawn there first.
            try? await Task.sleep(for: .milliseconds(20))
            guard jump == jumps else { return }
            withAnimation(Theme.move) { shift = 0 } completion: {
                guard jump == jumps else { return }
                leaving = nil
                makeRoom()
                hold()
                if sight.aim == nil, let top = top.viewID(type: Int32.self) { place = top }
            }
        }
    }

    /// Going up less than a screen, only as far as it is: else the days on both
    /// lists would pass twice.
    private func shorten() {
        guard let old = leaving, old.push < 0, let after = sight.tops[lists] else { return }
        // Any row that is in both says how far they are apart.
        guard let (row, from) = old.tops.filter({ after[$0.key] != nil }).min(by: { $0.key < $1.key }), let to = after[row] else { return }
        let way = to - from
        guard way > 1, way < room else { return }
        leaving?.push = -way
        leaving?.fits = true
        shift = -way
    }

    private func scrolls(_ phase: ScrollPhase) {
        sight.scrolls = phase != .idle
        switch phase {
        case .idle:
            tell()
            if let bound = sight.bound {
                settle(at: bound)
            } else if sight.aim == nil, let today = page?.today, isAtTop(today) {
                // Pulled to refresh, or scrolled back.
                sight.isAtToday = true
                settle(at: today)
            } else {
                // What moved it while a finger was on it.
                hold()
            }
        case .interacting: leaves()
        case .animating: if sight.bound == nil { leaves() } else { sight.aim = nil }
        // A finger on the list stops it on its way.
        case .tracking:
            if let bound = sight.bound { if isAtTop(bound) { settle(at: bound) } else { leaves() } }
        default: break
        }
    }

    /// The list is somewhere else from now on, and nothing holds it.
    private func leaves() { (sight.aim, sight.bound, sight.isAtToday) = (nil, nil, false) }

    /// With the room above the first row or without.
    private func isAtTop(_ day: Int32) -> Bool { sight.tops[lists]?[day].map { abs($0) < 1.5 || abs($0 - 16) < 1.5 } == true }

    /// Puts the list back at its day: rows above it are only as high as iOS
    /// guesses until they show, more can come in there, and before there is
    /// enough below, it doesn't get to the top.
    private func hold() {
        guard let aim = sight.aim, !sight.scrolls, leaving == nil else { return }
        sight.held = .now
        top.scrollTo(id: aim, anchor: .top)
    }

    /// The list is at `day` and stays there.
    private func settle(at day: Int32) {
        (sight.aim, sight.bound) = (day, nil)
        place = day
        hold()
    }

    /// The list is on its way to `day`.
    private func arrives(at day: Int32) {
        sight.bound = day
        Task {
            // Already there, or without an animation, nothing says that it ends.
            try? await Task.sleep(for: .milliseconds(500))
            if sight.bound == day, !sight.scrolls { settle(at: day) }
        }
    }

    private func makeRoom() {
        guard let end = sight.end, sight.view > 0 else { return }
        // Without a place it is far above, and there is enough.
        let room = page.flatMap { sight.starts[$0.today] }.map { max(sight.view - Theme.pageEnd - (end - $0), 0).rounded(.up) } ?? 0
        if room != spare { spare = room }
    }

    private func scroll(to day: Int32) {
        // Not held where it was any more.
        (sight.aim, sight.isAtToday) = (nil, day == page?.today)
        place = day
        withAnimation(reduceMotion ? nil : Theme.move) { top.scrollTo(id: day, anchor: .top) }
        arrives(at: day)
    }

    /// Something that isn't in the library.
    private func open(_ entry: CalendarEntry) {
        if entry.card.kind == "request" {
            pick = SeerrPick(entry.card, size: CalendarEntry.poster, source: entry.key)
        } else {
            opener.open(entry.card, entry: entry.card.id, CalendarEntry.poster, source: entry.key)
        }
    }
}

/// A row of the list: a day, or a week nothing happens in.
enum AgendaItem: Identifiable {
    case day(CalendarDay)
    case week(CalendarWeek)

    var id: Int32 {
        switch self {
        case let .day(day): day.id
        case let .week(week): week.id
        }
    }
}

extension CalendarWeek {
    func has(_ day: Int32) -> Bool { id <= day && day < id + 7 }
}

extension CalendarPage {
    /// The days that have something, and today.
    var agenda: [AgendaItem] {
        weeks.flatMap { week -> [AgendaItem] in
            let days = week.days.filter { $0.today || !$0.entries.isEmpty }
            return days.isEmpty ? [.week(week)] : days.map { .day($0) }
        }
    }
}

extension [AgendaItem] {
    /// What is in the list above a day.
    func titles(before day: Int32?) -> [Int32: Set<String>] {
        var titles: [Int32: Set<String>] = [:]
        for item in self where item.id < day ?? .min {
            if case let .day(day) = item { titles[day.id] = Set(day.entries.map(\.key)) } else { titles[item.id] = [] }
        }
        return titles
    }

    /// Where to look for a day: itself, its empty week, or the next that shows.
    func place(of day: Int32) -> Int32? {
        let found = first { item in
            if case .week = item { return item.id + 7 > day }
            return item.id >= day
        }
        return (found ?? last)?.id
    }
}
