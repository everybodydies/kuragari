import KuragariKit
import SwiftUI

/// One library's titles as a wall of posters, and one tap away the user's
/// lists, and what there is to discover on AniList and Simkl. The title opens a
/// menu of all libraries, or of all lists.
struct LibraryView: View {
    @Environment(AppModel.self) private var app
    @Namespace private var zoom
    @State private var libraries: [Library]?
    @State private var chosen: Library?
    @State private var filters = LibraryFilters.all
    /// What the chosen library can be filtered by.
    @State private var choices: LibraryChoices?
    @State private var cards: [Card]?
    /// What `cards` are of. Those of another library or other filters stay,
    /// dimmed, until the new ones are in.
    @State private var listing: Listing?
    /// Counts the walls: another library or a list left further down gets one of
    /// its own, which comes in over the old one at its top. With other filters or
    /// another order at the top, the posters that stay glide to their places.
    @State private var walls = 0
    @State private var posterPlaces = PosterPlaces()
    /// How many titles the filters leave, if the server can tell.
    @State private var total: UInt32?
    /// The pages open over it.
    @State private var path = NavigationPath()
    /// The last page over it is closing. `path` still has it until the
    /// end.
    @State private var isComingBack = false
    /// On the way to a letter.
    @State private var going: Going?
    @State private var next: UInt32?
    /// The end of the list is close.
    @State private var nearEnd = false
    /// What the posters were last loaded for.
    @State private var loaded: Wanted?
    @State private var reloads = 0
    /// How Home wanted them sorted, which isn't how the user has them.
    @State private var isWish = false
    /// Counts how often the page is to go to its top.
    @State private var tops = 0
    @State private var loading = Loading()
    /// The next page.
    @State private var loadingMore = Loading()
    @State private var saysStale = false
    @State private var loadingChoices = Loading()
    /// These stay as they were left while a library shows.
    @State private var lists = MyListModel()
    @State private var discover = DiscoverModel()
    /// Where each is scrolled to while another one shows.
    @State private var places: [Part: KeptPlace] = [.library: KeptPlace(), .lists: KeptPlace(), .discover: KeptPlace()]
    @Environment(\.coveredByCard) private var covered
    @Environment(\.displayScale) private var scale
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// As `PosterGrid` has them.
    @ScaledMetric(relativeTo: .subheadline) private var grow = 1.0
    /// Of the posters' page, with what the bars cover.
    @State private var height: CGFloat = 0
    @State private var wholeBar = WholeBar()
    @State private var switchHeight: CGFloat = 0
    @AppStorage("library.shows") private var picked = Part.library
    /// The library picked last.
    @AppStorage("library.chosen") private var last = ""

    enum Part: String, CaseIterable { case library, lists, discover }

    /// What the tab bar takes with the switch over it, before it shrinks, on a
    /// page of this width.
    private nonisolated struct WholeBar: Equatable {
        var width: CGFloat = 0
        var height: CGFloat = 0
        var hasSwitch = false
    }

    private struct Listing: Equatable {
        var library: Library?
        var filters: LibraryFilters
    }

    private struct Going: Equatable {
        let letter: String
        let id = UUID()
    }

    private struct Wanted: Equatable {
        var library: Library?
        var filters: LibraryFilters
        var changes: Int
    }

    /// When the next page is to load. A reload stops that, and starts it anew.
    private struct More: Equatable {
        var start: UInt32?
        var nearEnd: Bool
        var waits: Bool
    }

    /// When to ask for the choices: once the library shows, so again after
    /// being offline.
    private struct Asks: Equatable {
        var library: String?
        var loaded: Bool
    }

    private var more: More { More(start: next, nearEnd: nearEnd, waits: reloads > 0 || loadingMore.problem != nil || going != nil || part != .library) }

    private var asked: Listing { Listing(library: chosen, filters: filters) }
    private var isStale: Bool { cards != nil && listing != asked }
    private var isWrong: Bool { cards != nil && loading.problem != nil }

    private var wanted: Wanted { Wanted(library: chosen, filters: filters, changes: app.changes) }

    var body: some View {
        NavigationStack(path: $path) {
            Group {
                switch part {
                case .library:
                    wall
                        // With the switch, that has the menu.
                        .titleMenu((libraries?.count ?? 0) > 1 && !app.tracking.connected) { libraryChoice }
                        .transition(.opacity)
                case .lists:
                    MyListView(model: lists, zoom: zoom, place: places[.lists]) { turn(to: .discover) }
                        .transition(.opacity)
                case .discover: DiscoverView(model: discover, zoom: zoom, place: places[.discover]).transition(.opacity)
                }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if app.tracking.connected, !TabBar.holdsSwitch {
                    FloatingSwitch()
                        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { switchHeight = $0 }
                }
            }
            .clearsFinishedCard()
            .onSight { isComingBack = $0 && !path.isEmpty }
            .background {
                Color.clear
                    .onGeometryChange(for: WholeBar.self) { [holds = app.tracking.connected && TabBar.holdsSwitch] in
                        WholeBar(width: $0.size.width, height: $0.safeAreaInsets.bottom, hasSwitch: holds)
                    } action: { new in
                        // Lower on the same page, the tabs only shrank. They
                        // do that with the switch alone.
                        let isSame = new.width == wholeBar.width && new.hasSwitch == wholeBar.hasSwitch
                        if !new.hasSwitch || !isSame || new.height > wholeBar.height { wholeBar = new }
                    }
                    // The one of a sheet over the page.
                    .ignoresSafeArea(.keyboard)
            }
            .background(Theme.background)
            .titled(title, line, opensMenu: !app.tracking.connected)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if part == .library, let chosen {
                    ToolbarItem(placement: .topBarTrailing) {
                        LibraryFilterMenu(filters: filters, films: chosen.films, choices: choices, set: filter)
                            // The open menu goes back to its top each time it's made anew.
                            .equatable()
                    }
                } else if part == .lists, let page = lists.page {
                    ToolbarItem(placement: .topBarTrailing) {
                        ListFilterMenu(filters: page.filters, both: page.both, animeList: app.tracking.animeList) { lists.filter($0, app) }.equatable()
                    }
                }
            }
            .opensTitles(zoom: zoom)
        }
        .environment(\.openPages, $path)
        .onChange(of: lift, initial: true) { app.toasts.lift = lift }
        .onChange(of: switches, initial: true) { app.parts.show = switches }
        // Closed, or another one was tapped meanwhile.
        .onChange(of: path.count) { isComingBack = false }
        .onChange(of: choice, initial: true) { app.parts.choice = choice }
        .onChange(of: app.parts.wished) {
            guard let part = app.parts.wished else { return }
            turn(to: part)
            app.parts.wished = nil
        }
        .onChange(of: app.parts.wishedChoice) {
            guard let id = app.parts.wishedChoice else { return }
            app.parts.wishedChoice = nil
            switch part {
            case .library: pick(id)
            case .lists: lists.open(id, app)
            case .discover: break
            }
        }
        .task(id: wanted) {
            // It runs again each time the tab comes back.
            if loaded != wanted { await reload() }
        }
        .onChange(of: app.tab) {
            // The next time, it's as the user has it.
            guard isWish, app.tab != .library else { return }
            isWish = false
            show { filters = saved(chosen) }
        }
        .onChange(of: app.wishedLibrary, initial: true) {
            guard app.wishedLibrary != nil else { return }
            path = NavigationPath()
            if part != .library { places[part]?.hold() }
            picked = .library
            grantWish()
        }
        .task(id: more) { if more.nearEnd, !more.waits, await laidOut() { await loadMore() } }
        // My list and Discover do so themselves.
        .keepsTrying(part == .library ? loading.missed : nil) { await reload(quietly: true) }
        .saysLate(isWrong, $saysStale)
        .keepsTrying(part == .library ? loadingMore.missed : nil) { loadingMore.clear() }
        .keepsTrying(part == .library ? loadingChoices.missed : nil) { await loadChoices() }
        .task(id: Asks(library: chosen?.id, loaded: cards != nil)) { await loadChoices() }
    }

    private var switches: Bool { app.tab == .library && app.tracking.connected && (path.isEmpty || isComingBack) }

    /// Messages stay clear of the switch while that is in sight.
    private var lift: CGFloat {
        guard switches else { return 0 }
        guard TabBar.holdsSwitch else { return switchHeight }
        return app.parts.isInRow ? 0 : TabBar.switchHeight
    }

    private func turn(to new: Part) {
        guard new != part else { return }
        places[part]?.hold()
        withAnimation(Theme.appear) { picked = new }
    }

    private var part: Part { app.tracking.connected ? picked : .library }

    /// Also what the back button of a title's page says.
    private var title: String {
        switch part {
        case .library: chosen?.name ?? "Library"
        case .lists: lists.page.flatMap { page in page.lists.first { $0.key == page.open }?.name } ?? "Lists"
        case .discover: "Discover"
        }
    }

    /// How many titles there are, under the title.
    private var line: String {
        switch part {
        case .library:
            // "214 movies" would need the plural of what each library holds.
            // Its place, or the title would go down and up again.
            if isStale { return " " }
            guard let total, total > 0 else { return "" }
            return Self.count(Int(total))
        case .lists:
            guard let page = lists.page else { return "" }
            let shown = page.filters.isOn ? page.inLibrary.count + page.missing.count : Int(page.total)
            return Self.count(shown)
        case .discover: return ""
        }
    }

    private static func count(_ titles: Int) -> String {
        titles == 1 ? "1 title" : "\(titles.formatted(.number.locale(.words))) titles"
    }

    @ViewBuilder private var libraryChoice: some View {
        if let libraries {
            Picker("Library", selection: Binding { chosen?.id ?? "" } set: { pick($0) }) {
                ForEach(libraries, id: \.id) { Label($0.name, systemImage: $0.symbol).tag($0.id) }
            }
        }
    }

    /// What the part that shows can be: one of the libraries, or of the lists.
    private var choice: LibraryParts.Choice? {
        switch part {
        case .library:
            guard let libraries, libraries.count > 1 else { return nil }
            return .init(title: "Library", picked: chosen?.id ?? "", all: libraries.map { .init(id: $0.id, name: $0.name, symbol: $0.symbol) })
        case .lists:
            guard let page = lists.page else { return nil }
            return .init(title: "List", picked: page.open, all: page.lists.map { .init(id: $0.key, name: "\($0.name) · \($0.count.formatted(.number.locale(.words)))") })
        case .discover: return nil
        }
    }

    private func pick(_ library: String) {
        choose(libraries?.first { $0.id == library })
        last = library
    }

    private var wall: some View {
        ScrollViewReader { page in
            posters
                .id(walls)
                .transition(.wall(arrives: posterPlaces.isNext && cards?.isEmpty == false))
                .overlay(alignment: .trailing) { letters }
                .task(id: going) { await go(page) }
                .onChange(of: tops) { page.scrollTo(Self.top, anchor: .top) }
                .onSecondTap(.library, $path) { withAnimation(Theme.move) { page.scrollTo(Self.top, anchor: .top) } }
        }
    }

    /// Only in a long list by title, which they lead through.
    @ViewBuilder private var letters: some View {
        if filters.sort == .title, !isStale, let total, total >= 60 {
            LetterStrip(descending: filters.descending) { going = Going(letter: $0) }
                .disabled(app.isCutOff)
                .padding(.vertical, 8)
                // They stay where they are when the tabs shrink.
                .padding(.bottom, wholeBar.height + covered + (app.tracking.connected && !TabBar.holdsSwitch ? switchHeight : 0))
                .ignoresSafeArea(.container, edges: .bottom)
                .transition(.opacity)
        }
    }

    private static let top = "top"

    private var posters: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                // Others were asked for, and didn't come.
                if saysStale || isStale, let problem = loading.problem, cards != nil { StaleStrip(message: problem) { await reload() } }
                if let cards {
                    CardGrid(cards: cards, zoom: zoom, filters: listing.map { String(describing: $0.filters) }, places: posterPlaces)
                        .dims(isStale, then: Theme.move)
                        .allowsHitTesting(!isStale)
                    if next != nil, !isStale, app.isCutOff || loadingMore.isOffline {
                        // It goes on by itself.
                        WaitsLine(text: moreWaits()).padding(.vertical).transition(.opacity)
                    } else if let problem = loadingMore.problem {
                        StaleStrip(title: "Couldn't load more", message: problem) { loadingMore.clear() }
                    } else if next != nil, !isStale {
                        ProgressView().frame(maxWidth: .infinity).padding()
                    }
                } else if loading.problem == nil, libraries?.isEmpty != true {
                    GridSkeleton()
                }
            }
            .padding(.top, 8)
            .padding(.bottom, Theme.pageEnd)
            .frame(maxWidth: .infinity, alignment: .leading)
            .id(Self.top)
        }
        .overlay {
            if going != nil {
                ProgressView()
                    .controlSize(.large)
                    .padding(20)
                    .background(.regularMaterial, in: .rect(cornerRadius: Theme.radius))
                    .transition(.opacity)
                    .accessibilityLabel("Going to the letter")
            }
        }
        .animation(Theme.appear, value: going == nil)
        // Whoever scrolls by hand meanwhile isn't thrown to the letter.
        .onScrollPhaseChange { _, phase in if phase == .interacting, going != nil { going = nil } }
        .onScrollGeometryChange(for: CGFloat.self) { $0.containerSize.height } action: { _, new in height = new }
        .tellsNearEnd($nearEnd)
        .overlay { placeholder }
        .pullsToRefresh {
            await reload()
            withAnimation(Theme.appear) { saysStale = isWrong }
        }
        .keepsPlace(in: Wanted(library: chosen, filters: filters, changes: 0), kept: places[.library])
    }

    @ViewBuilder private var placeholder: some View {
        if cards == nil, let problem = loading.problem {
            LoadFailure(title: "Couldn't Load \(chosen?.name ?? "Your Library")", message: problem, offersDownloads: true) { await reload() }
        } else if libraries?.isEmpty == true {
            ContentUnavailableView("No Libraries", systemImage: "square.grid.2x2", description: Text("Add a library for movies or series on your server, and it shows up here."))
        } else if cards?.isEmpty == true, listing?.filters.isOn == true {
            // Dimmed in here, or it would light up again as it goes.
            NothingMatches(hides: "everything in this library") { filter(filters.cleared) }.dims(isStale)
        } else if cards?.isEmpty == true {
            ContentUnavailableView("Nothing in Here Yet", systemImage: "film", description: Text("Add something to this library on your server, and it shows up here.")).dims(isStale)
        }
    }

    private func choose(_ library: Library?) {
        guard library?.id != chosen?.id else { return }
        show {
            chosen = library
            choices = nil
            loadingChoices.clear()
            filters = saved(library)
        }
        isWish = false
    }

    private func saved(_ library: Library?) -> LibraryFilters {
        library.flatMap { app.rust?.libraryFilters(library: $0.id) } ?? .all
    }

    /// Home asked for the newest of a library. That isn't kept as how it was
    /// sorted last.
    private func grantWish() {
        guard let library = libraries?.first(where: { $0.id == app.wishedLibrary }) else { return }
        app.wishedLibrary = nil
        choose(library)
        var newest = LibraryFilters.all
        (newest.sort, newest.descending) = (.added, true)
        show { filters = newest }
        isWish = true
        places[.library]?.forget()
        // Also when they show already.
        tops += 1
    }

    private func filter(_ new: LibraryFilters) {
        guard let chosen else { return }
        app.rust?.setLibraryFilters(library: chosen.id, filters: new)
        isWish = false
        show { filters = new }
    }

    /// Another list: the old one's posters stay until it is there.
    private func show(_ change: () -> Void) {
        let before = wanted
        change()
        // Tapping what's chosen already changes nothing.
        guard wanted != before else { return }
        places[.library]?.forget()
        // What an empty library says isn't true of another one.
        if cards?.isEmpty == true, wanted.library != before.library { cards = nil }
        // Also back to what was there last: the rest of that list is gone.
        (next, going, loaded) = (nil, nil, nil)
        loading.clear()
        loadingMore.clear()
    }

    /// The posters of a library, as many as were asked for.
    private struct Wall {
        var cards: [Card] = []
        var total: UInt32?
        var next: UInt32?
    }

    /// `quietly`: nobody asked, so what shows stays until there is more.
    private func reload(quietly: Bool = false) async {
        let asked = wanted
        if cards == nil, !quietly { loading.clear() }
        reloads += 1
        defer { reloads -= 1 }
        app.ahead.libraryShows()
        let ahead = cards == nil ? app.ahead.wall : nil
        var isIn = false
        /// As the server had it last, if it is away.
        var remembered: Wall?
        await loading.load(app, wants: { asked == wanted }) { rust in
            // Known to be away: what it said before is there at once.
            @MainActor func standIn() async {
                guard cards == nil || isStale, let before = await self.remembered(asked, rust), !Task.isCancelled, asked == wanted, cards == nil || isStale else { return }
                show(before)
            }
            if rust.serverIsAway() { await standIn() }
            // And as soon as it looks so, which can be while it is asked for its libraries.
            let silent = cards == nil || isStale ? app.whenSilent(standIn) : nil
            defer { silent?.cancel() }
            let known = if let ahead { ahead.libraries } else { try await rust.libraries() }
            guard !Task.isCancelled, asked == wanted else { throw CancellationError() }
            try take(known, for: asked)
            do {
                return known.isEmpty ? nil : try await wall(for: asked, ahead: ahead, rust)
            } catch {
                if error.isOffline, cards == nil || isStale { remembered = await self.remembered(asked, rust) }
                throw error
            }
        } show: { (new: Wall?) in
            isIn = true
            loadingMore.clear()
            guard let new else {
                choose(nil)
                (cards, listing, total, next) = (nil, nil, nil, nil)
                return
            }
            let glides = canGlide(to: self.asked)
            withAnimation(glides ? Theme.move : Theme.appear) {
                if listing != self.asked, !glides {
                    nearEnd = false
                    walls += 1
                    // The old wall keeps its own while it fades. In place of
                    // the placeholders, the posters are just there.
                    posterPlaces = PosterPlaces(isNext: listing != nil && !reduceMotion)
                }
                (cards, next) = (new.cards.unique, new.next)
                (listing, total) = (self.asked, new.total)
            }
        } failed: { _ in
            if let remembered {
                show(remembered)
            } else if isStale {
                // What was asked for isn't these.
                (cards, listing, total) = (nil, nil, nil)
            }
        }
        guard isIn else { return }
        // Left before that has answered, it asks again the next time.
        if let ahead, ahead.isOld { await reload(quietly: true) } else { loaded = wanted }
    }

    /// What is remembered of a list, in the place of another one.
    private func show(_ remembered: Wall) {
        // So that the old posters fade here as well.
        withAnimation(Theme.appear) {
            if listing != asked {
                nearEnd = false
                walls += 1
                posterPlaces = PosterPlaces(isNext: listing != nil && !reduceMotion)
            }
            (cards, next) = (remembered.cards.unique, remembered.next)
            (listing, total) = (asked, remembered.total)
        }
    }

    /// The same library, and the posters are at their top.
    private func canGlide(to new: Listing) -> Bool {
        guard let listing, listing != new, listing.library == new.library, !reduceMotion else { return false }
        return places[.library]?.isAtTop == true
    }

    /// Takes over which libraries there are. Throws when another one is to show
    /// than was `asked` for: that loads by itself.
    private func take(_ known: [Library], for asked: Wanted) throws {
        // With a menu on its title, the page is made anew.
        if part == .library, !app.tracking.connected, (known.count > 1) != ((libraries?.count ?? 0) > 1) { places[.library]?.hold() }
        libraries = known
        if app.wishedLibrary != nil {
            let before = wanted
            grantWish()
            // Gone since; or this loads what's in it.
            app.wishedLibrary = nil
            if wanted != before { throw CancellationError() }
        }
        guard !known.isEmpty else { return }
        guard let library = known.first(where: { $0.id == asked.library?.id }) else {
            // The first time, or it's gone.
            choose(known.first { $0.id == last } ?? known.first)
            throw CancellationError()
        }
        guard library == asked.library else {
            chosen = library
            throw CancellationError()
        }
    }

    /// As much as is showing, so the place on the page stays.
    private func wall(for asked: Wanted, ahead: PagesAhead.Wall?, _ rust: Kuragari) async throws -> Wall? {
        guard let library = asked.library else { return nil }
        let showing = isStale ? 0 : UInt32(cards?.count ?? 0)
        var wall = Wall(next: 0)
        while let from = wall.next, wall.cards.isEmpty || UInt32(wall.cards.count) < showing {
            let left = showing > UInt32(wall.cards.count) ? showing - UInt32(wall.cards.count) : 0
            let page = if from == 0, let ahead, ahead.library == library, ahead.filters == asked.filters {
                ahead.page
            } else {
                try await rust.libraryPage(library: library, filters: asked.filters, start: from, most: max(60, min(left, 1000)))
            }
            guard !Task.isCancelled, asked == wanted else { throw CancellationError() }
            wall.cards += page.cards
            (wall.total, wall.next) = (page.total, page.next)
        }
        return wall
    }

    /// What was loaded of the list since the app was started.
    private func remembered(_ asked: Wanted, _ rust: Kuragari) async -> Wall? {
        guard let library = asked.library else { return nil }
        var wall = Wall(next: 0)
        while let from = wall.next, let page = await rust.rememberedLibraryPage(library: library, filters: asked.filters, start: from, most: 60) {
            wall.cards += page.cards
            (wall.total, wall.next) = (page.total, page.next)
        }
        return wall.cards.isEmpty ? nil : wall
    }

    /// Without them the menu still sorts and filters by the rest.
    private func loadChoices() async {
        guard let library = chosen, cards != nil, choices == nil else { return }
        await loadingChoices.load(app, pictures: false, wants: { library.id == chosen?.id }) { try await $0.libraryChoices(library: library) } show: { choices = $0 }
    }

    private func loadMore() async {
        guard more.nearEnd, !more.waits, let start = next, let library = chosen else { return }
        let asked = wanted
        await loadingMore.load(app, animation: nil, pictures: false, wants: { asked == wanted }) {
            try await $0.libraryPage(library: library, filters: asked.filters, start: start, most: 60)
        } show: { page in
            cards = ((cards ?? []) + page.cards).unique
            next = page.next
        }
    }

    /// Goes to the first title with a letter. The list only grows at its end,
    /// so those before it are loaded too.
    private func go(_ page: ScrollViewProxy) async {
        guard let rust = app.rust, let going, let library = chosen, !isStale else { return }
        let asked = wanted
        let session = app.session
        defer { if self.going == going { self.going = nil } }
        do {
            guard let place = try await rust.libraryLetter(library: library, filters: filters, letter: going.letter) else {
                if !Task.isCancelled, asked == wanted { app.toasts.say("Nothing here starts with \(going.letter)", error: false, info: true, about: .latest("letter")) }
                return
            }
            var all = cards ?? []
            // Some after it too, or it couldn't be at the top.
            while !all.contains(where: { $0.id == place.id }) || UInt32(all.count) < place.before + 30, let start = next {
                let page = try await rust.libraryPage(library: library, filters: filters, start: start, most: max(60, min(place.before + 60 - min(start, place.before), 1000)))
                guard !Task.isCancelled, asked == wanted else { return }
                all = (all + page.cards).unique
                (cards, next) = (all, page.next)
            }
            guard !Task.isCancelled, asked == wanted else { return }
            if !all.contains(where: { $0.id == place.id }) {
                app.toasts.say("Nothing here starts with \(going.letter)", error: false, info: true, about: .latest("letter"))
            } else {
                async let isLaidOut = laidOut()
                await gatherPosters(around: place.id, in: all)
                if await isLaidOut, !Task.isCancelled, asked == wanted { page.scrollTo(posterPlaces.id(of: place.id), anchor: .top) }
            }
        } catch {
            guard !Task.isCancelled, asked == wanted else { return }
            if let why = app.failure(error, asked: session) { app.toasts.say("Couldn't go to \(going.letter): \(why)", error: true) }
        }
    }
}

private extension LibraryView {
    /// Has the posters there that the page lands on, or it would cut to a
    /// screen of empty ones. Not for long: with a slow server they come in there.
    func gatherPosters(around id: String, in cards: [Card]) async {
        guard let at = cards.firstIndex(where: { $0.id == id }) else { return }
        let grid = GridSize(width: GridSize.lastWidth, least: app.look.cardSize.least(grow: grow))
        // From the start of its row, and at the end of the list the last ones.
        let most = grid.columns * Int((height / grid.poster.height).rounded(.up))
        let end = min(at / grid.columns * grid.columns + most, cards.count)
        await ArtworkLoader.shared.gather(
            cards[max(end - most, 0) ..< end].compactMap(\.imageUrl), pixels: Int(grid.poster.height * scale), most: .seconds(1)
        )
    }
}

private extension Library {
    var symbol: String {
        switch kind {
        case "movies": "film"
        case "tvshows": "tv"
        case "boxsets": "square.stack"
        case "homevideos": "video"
        case "musicvideos": "music.note.tv"
        default: "play.square.stack"
        }
    }
}

extension [Card] {
    /// Titles can move between two pages while they load.
    var unique: [Card] { unique(by: \.id) }
}

extension Array {
    func unique(by id: KeyPath<Element, String>) -> [Element] {
        var seen = Set<String>()
        return filter { seen.insert($0[keyPath: id]).inserted }
    }
}

extension View {
    /// Whether less than a screen of the page is left, so more is to load once
    /// it is `laidOut`.
    func tellsNearEnd(_ nearEnd: Binding<Bool>) -> some View {
        onScrollGeometryChange(for: Bool.self) {
            $0.contentOffset.y + 2 * $0.containerSize.height > $0.contentSize.height
        } action: { _, near in
            nearEnd.wrappedValue = near
        }
    }
}

/// Waits until what was just added counts in `tellsNearEnd`. False when it was
/// cancelled, as it then may not be near the end any more.
func laidOut() async -> Bool {
    try? await Task.sleep(for: .milliseconds(100))
    return !Task.isCancelled
}

/// Posters in as many columns as fit.
struct CardGrid: View {
    let cards: [Card]
    let zoom: Namespace.ID
    var limit: PosterLimit?
    var filters: String?
    var places: PosterPlaces?

    var body: some View {
        PosterGrid(items: cards, id: \.id, limit: limit, filters: filters, places: places) { card, size in
            CardView(card: card, size: size, source: card.id, zoom: zoom, tall: true)
        }
    }
}

/// The first rows of a grid, where more follows under it.
struct PosterLimit {
    let rows: Int
    /// There are more than the grid was given.
    var hasMore = false
    var isLoading = false
    /// Whose they are, for VoiceOver.
    var name = ""
    /// Takes how many posters fit side by side. `nil`: nothing says that
    /// there are more.
    var showMore: ((Int) -> Void)?
}

/// As many posters side by side as fit.
struct PosterGrid<Item, Poster: View>: View {
    let items: [Item]
    let id: KeyPath<Item, String>
    var limit: PosterLimit?
    /// What the posters are filtered and sorted by, where that can change: those
    /// that stay near glide then, and the others arrive anew.
    var filters: String?
    /// For whoever jumps to a poster, or has several walls.
    var places: PosterPlaces?
    /// How many rows are there at once, with `filters`. The rest is lazy, and when
    /// a poster on the screen leaves that part, iOS moves the page after it, by a
    /// row and without gliding.
    var rows = PosterPlaces.rows
    @ViewBuilder let poster: (Item, CGSize) -> Poster

    @Environment(AppModel.self) private var app
    /// Until it is measured, that of the last one, or the first frame would be empty.
    @State private var width = GridSize.lastWidth
    @State private var own = PosterPlaces()
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ScaledMetric(relativeTo: .subheadline) private var grow = 1.0

    private struct Placed: Identifiable {
        let id: String
        let item: Item
    }

    private func placed(_ filters: String, _ grid: GridSize) -> [Placed] {
        let places = places ?? own
        places.settle(items.map { $0[keyPath: id] }, filters: filters, columns: grid.columns, stays: reduceMotion)
        return items.map { Placed(id: places.id(of: $0[keyPath: id]), item: $0) }
    }

    var body: some View {
        let grid = GridSize(width: width, least: app.look.cardSize.least(grow: grow))
        if let limit {
            let fit = limit.rows * grid.columns
            VStack(alignment: .leading, spacing: 16) {
                // All at once: with other sections that come and go above it, a lazy
                // grid can stay empty though it has its height.
                measured(allAtOnce(items.prefix(fit), grid))
                if let showMore = limit.showMore, width > 0, items.count > fit || limit.hasMore {
                    Button { showMore(grid.columns) } label: {
                        Text("Show More")
                            .opacity(limit.isLoading ? 0 : 1)
                            .overlay { if limit.isLoading { ProgressView() } }
                    }
                    .buttonStyle(SecondaryButtonStyle(fills: false, size: .regular))
                    .disabled(limit.isLoading)
                    .accessibilityLabel("Show more: \(limit.name)")
                    .padding(.horizontal, Theme.margin)
                }
            }
        } else {
            measured(asTheyShow(grid))
        }
    }

    @ViewBuilder private func asTheyShow(_ grid: GridSize) -> some View {
        if let filters {
            // What the screen shows is there at once: in a lazy grid, all that
            // comes after the last poster that stays slides in from below.
            let all = width > 0 ? placed(filters, grid) : [], first = rows * grid.columns
            VStack(alignment: .leading, spacing: 20) {
                GridRows(columns: grid.columns, side: grid.poster.width) {
                    ForEach(all.prefix(first)) { poster($0.item, grid.poster).modifier(Arrival(id: $0.id, places: places ?? own)) }
                }
                if all.count > first {
                    // Each at its own time, as in the rows above: those that stay
                    // may wait until the others are gone.
                    lazily(grid) { ForEach(all.dropFirst(first)) { poster($0.item, grid.poster).transition(.opacity.animation(Theme.appear)) } }
                        // The last of them take it along.
                        .transition(.asymmetric(insertion: .opacity, removal: .opacity.animation(Theme.appear)))
                }
            }
        } else {
            lazily(grid) { if width > 0 { ForEach(items, id: id) { poster($0, grid.poster) } } }
        }
    }

    private func lazily(_ grid: GridSize, @ViewBuilder posters: () -> some View) -> some View {
        LazyVGrid(columns: Array(repeating: GridItem(.fixed(grid.poster.width), spacing: GridSize.gap, alignment: .top), count: grid.columns), alignment: .leading, spacing: 20, content: posters)
    }

    private func allAtOnce(_ items: ArraySlice<Item>, _ grid: GridSize) -> some View {
        GridRows(columns: grid.columns, side: grid.poster.width) {
            if width > 0 {
                ForEach(items, id: id) { poster($0, grid.poster) }
            }
        }
    }

    private func measured(_ posters: some View) -> some View {
        posters
            // Without a least width, the columns from before the iPhone was turned
            // upright would keep it too wide.
            .frame(minWidth: 0, maxWidth: .infinity)
            .padding(.horizontal, Theme.margin)
            .onGeometryChange(for: Double.self) { $0.size.width } action: {
                // A page is first laid out with less room than one poster takes.
                guard width == 0 || $0 >= app.look.cardSize.least(grow: 1) + 2 * Theme.margin else { return }
                width = $0
                GridSize.lastWidth = $0
            }
    }
}

/// `LazyVGrid`'s places, for posters that are all there from the start.
nonisolated struct GridRows: Layout {
    let columns: Int
    let side: CGFloat

    private static let gap = 20.0

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = heights(subviews)
        return CGSize(
            width: Double(columns) * side + Double(columns - 1) * GridSize.gap,
            height: rows.reduce(0, +) + Double(max(rows.count - 1, 0)) * Self.gap
        )
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for (row, height) in heights(subviews).enumerated() {
            for column in 0 ..< min(columns, subviews.count - row * columns) {
                let x = bounds.minX + Double(column) * (side + GridSize.gap)
                subviews[row * columns + column].place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(width: side, height: nil))
            }
            y += height + Self.gap
        }
    }

    /// Each row is as high as its highest poster.
    private func heights(_ subviews: Subviews) -> [CGFloat] {
        stride(from: 0, to: subviews.count, by: columns).map { first in
            subviews[first ..< min(first + columns, subviews.count)].map { $0.sizeThatFits(ProposedViewSize(width: side, height: nil)).height }.max() ?? 0
        }
    }
}

/// How many posters fit side by side, and how large they are.
struct GridSize {
    nonisolated static let gap = 12.0
    /// Of the grid that was measured last, or of the screen before any was.
    static var lastWidth = 0.0
    let columns: Int
    let poster: CGSize

    init(width: Double, least: Double) {
        let room = max(width - 2 * Theme.margin, least)
        // One column would be a poster as wide as the screen.
        columns = max(Int((room + Self.gap) / (least + Self.gap)), 2)
        let side = ((room - Self.gap * Double(columns - 1)) / Double(columns)).rounded(.down)
        poster = CGSize(width: side, height: side * 1.5)
    }
}

struct GridSkeleton: View {
    /// `nil`: about a screen full.
    var rows: Int?
    /// "Show More" mostly comes under them, and has its place too.
    var hasMore = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            PosterGrid(items: (0 ..< 12).map(String.init), id: \.self, limit: rows.map { PosterLimit(rows: $0) }) { _, size in
                PosterSkeleton(size: size, tall: true, isLong: rows != nil)
            }
            if hasMore {
                Button("Show More") {}
                    .buttonStyle(SecondaryButtonStyle(fills: false, size: .regular))
                    .padding(.horizontal, Theme.margin)
                    .hidden()
            }
        }
    }
}
