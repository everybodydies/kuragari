import KuragariKit
import Observation
import SwiftUI

extension View {
    /// Opens a part of AniList's or Simkl's catalogue.
    func opensCatalogues(zoom: Namespace.ID, textSize: DynamicTypeSize) -> some View {
        navigationDestination(for: CatalogueLink.self) { CatalogueView(link: $0, zoom: zoom).dynamicTypeSize(textSize) }
    }
}

/// A part of a catalogue, as far as it was read.
@Observable
final class CatalogueModel {
    private(set) var filters: CatalogueFilters?
    private(set) var choices: CatalogueChoices?
    /// `nil` until the first page is there.
    private(set) var titles: [ListCard]?
    private(set) var next: UInt32?
    /// Counts first pages, so the next one is asked for again after one.
    private(set) var starts = 0
    /// Counts the walls: one left further down gets one of its own, which comes
    /// in at its top. Else the posters that stay glide.
    private(set) var walls = 0
    @ObservationIgnored private(set) var places = PosterPlaces()
    /// Where the wall is scrolled to.
    @ObservationIgnored let place = KeptPlace()
    private let loading = Loading()
    var problem: String? { loading.problem }
    var missed: Again? { loading.missed }
    /// The next page.
    private let loadingMore = Loading()
    var moreProblem: String? { loadingMore.problem }
    var moreMissed: Again? { loadingMore.missed }
    /// Some titles couldn't be looked up in the library, and may be later.
    private(set) var unmatched: Again?
    /// What `titles` answer. While that isn't `filters`, others are on their
    /// way.
    private(set) var shown: CatalogueFilters?
    @ObservationIgnored private let latest = Latest<(asked: [String], cards: [ListCard])>()
    /// The filters from before the search.
    private var before: CatalogueFilters?

    func start(_ link: CatalogueLink, _ app: AppModel) {
        guard filters == nil, let rust = app.rust else { return }
        set(rust.catalogueFilters(service: link.service, key: link.key), app)
    }

    func set(_ new: CatalogueFilters, _ app: AppModel) {
        // Nothing would ask again for what is on its way.
        guard new != filters else { return }
        filters = new
        choices = app.rust?.catalogueChoices(filters: new)
        loading.clear()
    }

    /// Searches for `text`, or ends the search.
    func search(_ text: String, _ app: AppModel) {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let filters, text != filters.search, let rust = app.rust else { return }
        if filters.search.isEmpty { before = filters }
        set(rust.catalogueSearch(filters: filters, before: before, text: text), app)
    }

    /// Reads the first page. Stepping through the seasons asks once, where it
    /// stops.
    func load(_ app: AppModel, rests: Bool = true) async {
        guard let filters else { return }
        if rests, shown != nil || !filters.search.isEmpty { try? await Task.sleep(for: .milliseconds(250)) }
        guard !Task.isCancelled else { return }
        await loading.load(app, wants: { filters == self.filters }) { try await $0.cataloguePage(filters: filters, page: 1) } show: { page in
            loadingMore.clear()
            starts += 1
            let glides = canGlide(to: filters)
            withAnimation(glides ? Theme.move : Theme.appear) {
                if let shown, shown != filters, !glides {
                    walls += 1
                    places = PosterPlaces(isNext: !UIAccessibility.isReduceMotionEnabled)
                }
                (titles, next, shown) = (page.titles.unique, page.next, filters)
            }
            unmatched = page.again
        } failed: { _ in
            // What was there isn't the answer to another question.
            if shown != filters { (titles, next, shown) = (nil, nil, nil) }
        }
    }

    /// Try Again where nothing is there: the page shows that it loads.
    func startAgain(_ app: AppModel) async {
        loading.clear()
        await load(app, rests: false)
    }

    private func canGlide(to new: CatalogueFilters) -> Bool {
        guard let shown, shown != new, !UIAccessibility.isReduceMotionEnabled else { return false }
        return place.isAtTop
    }

    func loadMore(_ app: AppModel) async {
        guard let filters, filters == shown, let page = next, moreProblem == nil else { return }
        await loadingMore.load(app, animation: nil, pictures: false, wants: { filters == self.filters && filters == shown }) {
            try await $0.cataloguePage(filters: filters, page: page)
        } show: { new in
            titles = ((titles ?? []) + new.titles).unique
            next = new.next
            unmatched = unmatched ?? new.again
        }
    }

    /// The next page is asked for when it is needed.
    func retryMore() { loadingMore.clear() }

    func matchAgain(_ app: AppModel) async {
        guard let rust = app.rust else { return }
        unmatched = await rust.matchFound()
        await refresh(app)
    }

    /// Something was learned of the titles, or put on a list.
    func refresh(_ app: AppModel) async {
        guard let rust = app.rust, titles != nil else { return }
        let new = await latest.read { [self] in
            let entries = titles?.map(\.entry) ?? []
            return { (entries, rust.foundTitles(entries: entries)) }
        }
        // Others may have come in meanwhile. Of those that were asked for, some
        // may be gone.
        let (asked, known) = (Set(new.asked), Dictionary(new.cards.map { ($0.entry, $0) }) { _, last in last })
        titles = titles?.compactMap { known[$0.entry] ?? (asked.contains($0.entry) ? nil : $0) }
    }
}

extension [ListCard] {
    /// Titles can move between two pages while they load.
    var unique: [ListCard] { unique(by: \.entry) }
}

/// AniList's or Simkl's catalogue as a wall of posters, narrowed to a season,
/// a genre or something else.
struct CatalogueView: View {
    let link: CatalogueLink
    let zoom: Namespace.ID

    @Environment(AppModel.self) private var app
    @State private var model = CatalogueModel()
    @State private var opener = ListOpener()
    @State private var text = ""
    /// The end of the list is close.
    @State private var nearEnd = false
    @State private var saysStale = false

    /// When the next page is to load.
    private struct More: Equatable {
        var page: UInt32?
        var starts: Int
        var nearEnd: Bool
        var waits: Bool
    }

    private var isOld: Bool { model.shown != model.filters }
    private var isWrong: Bool { model.titles != nil && model.problem != nil }
    private var more: More { More(page: model.next, starts: model.starts, nearEnd: nearEnd, waits: isOld || model.moreProblem != nil) }

    private var wall: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                if let filters = model.filters, filters.service != "AniList" { kinds(filters) }
                if let titles = model.titles {
                    // Other titles were asked for, and didn't come.
                    if saysStale || isOld, let problem = model.problem { StaleStrip(message: problem) { await model.load(app, rests: false) } }
                    PosterGrid(items: titles, id: \.entry, filters: String(describing: model.shown), places: model.places) { one, size in
                        ListTitleCard(one: one, size: size, source: "\(link.service) \(link.key) \(one.entry)", zoom: zoom, tall: true, opener: opener)
                    }
                    // The old answer stays, dimmed, until the new one is in.
                    .dims(isOld, then: Theme.move)
                    if let problem = model.moreProblem { StaleStrip(title: "Couldn't load more", message: problem) { model.retryMore() } }
                    if model.next != nil, model.moreProblem == nil { ProgressView().frame(maxWidth: .infinity).padding() }
                } else if model.problem == nil {
                    GridSkeleton()
                }
            }
            .padding(.top, 8)
            .padding(.bottom, Theme.pageEnd)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .tellsNearEnd($nearEnd)
        .overlay { placeholder }
        .pullsToRefresh {
            await model.load(app, rests: false)
            withAnimation(Theme.appear) { saysStale = isWrong }
        }
        .keepsPlace(in: model.shown, kept: model.place)
    }

    var body: some View {
        wall
            // Other titles start at their first one.
            .id(model.walls)
            .transition(.wall(arrives: model.places.isNext && model.titles?.isEmpty == false))
            .background(Theme.background)
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                // Gets smaller where the bar's own title is cut off: Simkl's name
                // comes last.
                ToolbarItem(placement: .principal) {
                    Text(title)
                        .font(.headline)
                        .lineLimit(1)
                        .minimumScaleFactor(0.7)
                        .accessibilityAddTraits(.isHeader)
                }
                if let filters = model.filters, let choices = model.choices {
                    ToolbarItemGroup(placement: .topBarTrailing) {
                        if filters.service == "AniList" {
                            SeasonMenu(filters: filters, choices: choices) { model.set($0, app) }.equatable()
                        }
                        CatalogueFilterMenu(filters: filters, choices: choices) { model.set($0, app) }.equatable()
                    }
                }
            }
            .searchInBar($text, prompt: prompt)
            .onChange(of: text) { model.search(text, app) }
            .opensListed(opener)
            .onAppear { model.start(link, app) }
            // Only once they are set: they are when the page appears, which starts
            // this again.
            .task(id: model.filters) { [filters = model.filters] in if filters != nil, isOld { await model.load(app) } }
            .keepsTrying(model.missed) { await model.load(app, rests: false) }
            .saysLate(isWrong, $saysStale)
            .keepsTrying(model.moreMissed) { model.retryMore() }
            .keepsTrying(model.unmatched) { await model.matchAgain(app) }
            .task(id: more) { if more.nearEnd, !more.waits, await laidOut() { await model.loadMore(app) } }
            .onChange(of: app.tracking.lists) { Task { await model.refresh(app) } }
            .onChange(of: app.seerr.connected) { Task { await model.refresh(app) } }
    }

    private var title: String { (model.choices?.title ?? link.title).titleCased }

    private var prompt: String {
        guard let filters = model.filters, filters.service != "AniList" else { return "Search \(link.service)" }
        return "Search \(filters.kind == "shows" ? "series" : filters.kind) on \(filters.service)"
    }

    private func kinds(_ filters: CatalogueFilters) -> some View {
        Picker("Type", selection: Binding { filters.kind } set: { kind in
            guard filters.kind != kind else { return }
            var new = filters
            // Each has its own.
            (new.kind, new.genres, new.formats) = (kind, [], [])
            model.set(new, app)
        }) {
            Text("Movies").tag("movies")
            Text("Series").tag("shows")
            Text("Anime").tag("anime")
        }
        .pickerStyle(.segmented)
        .padding(.horizontal, Theme.margin)
    }

    @ViewBuilder private func nothing(_ filters: CatalogueFilters) -> some View {
        if filters.isOn {
            NothingMatches(hides: filters.search.isEmpty ? "every title here" : "whatever was found") {
                if let now = model.filters { model.set(now.cleared, app) }
            }
        } else if !filters.search.isEmpty {
            ContentUnavailableView.search(text: filters.search)
        } else {
            ContentUnavailableView("No Titles Here", systemImage: "sparkles")
        }
    }

    @ViewBuilder private var placeholder: some View {
        if let titles = model.titles {
            // As the titles do, it stays until the new answer is in. Dimmed in
            // here, or it would light up again as it goes.
            if titles.isEmpty, let filters = model.shown { nothing(filters).dims(isOld) }
        } else if let problem = model.problem {
            LoadFailure(title: "Couldn't Load These Titles", message: problem, offersDownloads: app.isCutOff) { await model.startAgain(app) }
        }
    }
}

nonisolated extension CatalogueFilters {
    /// AniList's year is where you are, as its season is.
    var isOn: Bool { self != cleared }

    var cleared: CatalogueFilters {
        var new = self
        (new.genres, new.formats, new.unlisted) = ([], [], false)
        if service != "AniList" { new.year = nil }
        return new
    }
}

/// The season AniList's titles are from, with the ones before and after it.
private struct SeasonMenu: View, Equatable {
    let filters: CatalogueFilters
    let choices: CatalogueChoices
    let set: (CatalogueFilters) -> Void

    @Environment(AppModel.self) private var app

    static func == (one: Self, other: Self) -> Bool { one.filters == other.filters && one.choices == other.choices }

    private static let seasons = [("", "Any Season"), ("winter", "Winter"), ("spring", "Spring"), ("summer", "Summer"), ("fall", "Fall")]

    var body: some View {
        Menu("Season", systemImage: "calendar") {
            ControlGroup {
                step("Earlier", "chevron.left", choices.earlier)
                step("Later", "chevron.right", choices.later)
            }
            Picker("Season", selection: Binding { filters.season } set: { season in
                guard season != filters.season, let new = app.rust?.withSeason(filters: filters, season: season) else { return }
                set(new)
            }) {
                ForEach(Self.seasons, id: \.0) { Text($1).tag($0) }
            }
            .pickerStyle(.inline)
        }
        .menuActionDismissBehavior(.disabled)
        .tint(.primary)
        .accessibilityValue(choices.title)
    }

    private func step(_ name: String, _ symbol: String, _ to: CatalogueFilters?) -> some View {
        Button(name, systemImage: symbol) { if let to { set(to) } }
            .disabled(to == nil)
            .accessibilityValue(to.flatMap { app.rust?.catalogueChoices(filters: $0).title } ?? "")
    }
}

/// The order of a catalogue, and what shows.
private struct CatalogueFilterMenu: View, Equatable {
    let filters: CatalogueFilters
    let choices: CatalogueChoices
    let set: (CatalogueFilters) -> Void

    static func == (one: Self, other: Self) -> Bool { one.filters == other.filters && one.choices == other.choices }

    private var onAniList: Bool { filters.service == "AniList" }
    private var searches: Bool { !filters.search.isEmpty }
    /// Simkl searches by text alone.
    private var narrows: Bool { onAniList || !searches }

    var body: some View {
        let picks = MenuPicks(filters: filters, set: set)
        Menu {
            MenuGroup("Sort by", picked: sorts.filter { $0.key == filters.sort }.map(\.name) + (hasOrder ? [order.name(filters.descending)] : [])) {
                Section { ForEach(sorts, id: \.key) { sort($0.name, $0.key) } }
                if hasOrder { OrderSection(words: order, descending: filters.descending) { new in picks.change { $0.descending = new } } }
            }
            // One alone needs no list of its own.
            Section("Only") { picks.only("Not on my lists", \.unlisted) }
            if narrows {
                Section {
                    MenuGroup("Genre", picked: names(choices.genres, filters.genres)) { several(picks, choices.genres, \.genres) }
                    if !choices.formats.isEmpty {
                        MenuGroup("Format", picked: names(choices.formats, filters.formats)) { several(picks, choices.formats, \.formats) }
                    }
                    MenuGroup("Year", picked: filters.year.map { [String($0)] } ?? [], otherwise: "Any") {
                        Toggle("Any", isOn: Binding { filters.year == nil } set: { _ in year(nil) })
                        ForEach(choices.years, id: \.self) { one in
                            Toggle(String(one), isOn: Binding { filters.year == one } set: { _ in year(one) })
                        }
                    }
                }
            }
            // Always there and never off: when it came or turned off, the open menu would go back to its top.
            Button("Clear Filters") { set(filters.cleared) }
        } label: {
            FilterGlyph(isOn: filters.isOn)
        }
        .filterMenu(isOn: filters.isOn)
    }

    private var sorts: [(key: String, name: String)] {
        var all: [(key: String, name: String)] = searches ? [("match", "Best match")] : []
        if narrows { all += [("popular", "Popularity"), ("trending", "Trending"), ("score", "Score"), ("released", "Release date")] }
        if onAniList { all.append(("title", "Title")) }
        return all
    }

    private var hasOrder: Bool { onAniList && filters.sort != "match" }
    private var order: OrderWords { filters.sort == "title" ? .title : filters.sort == "released" ? .date : .number }

    private func names(_ all: [CatalogueChoice], _ picked: [String]) -> [String] {
        all.filter { picked.contains($0.key) }.map(\.name)
    }

    /// AniList takes several, Simkl one at a time.
    @ViewBuilder private func several(_ picks: MenuPicks<CatalogueFilters>, _ all: [CatalogueChoice], _ key: WritableKeyPath<CatalogueFilters, [String]>) -> some View {
        if !onAniList { picks.one("Any", key, []) }
        ForEach(all, id: \.key) { choice in
            if onAniList { picks.several(choice.name, key, choice.key) } else { picks.one(choice.name, key, [choice.key]) }
        }
    }

    private func sort(_ title: String, _ by: String) -> some View {
        Toggle(title.titleCased, isOn: Binding { filters.sort == by } set: { _ in
            guard filters.sort != by else { return }
            var new = filters
            // The order people mean first: A to Z, but newest and best.
            (new.sort, new.descending) = (by, by != "title")
            set(new)
        })
    }

    /// Without a year there is no season.
    private func year(_ year: Int32?) {
        guard filters.year != year else { return }
        var new = filters
        new.year = year
        if year == nil { new.season = "" }
        set(new)
    }
}
