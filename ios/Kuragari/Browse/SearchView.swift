import KuragariKit
import SwiftUI

struct SearchView: View {
    @Environment(\.dynamicTypeSize) private var textSize
    @Environment(AppModel.self) private var app
    @Namespace private var zoom
    @State private var text = ""
    @State private var path = NavigationPath()
    @State private var isOpen = false
    @FocusState private var isTyping: Bool
    /// What was found, and for which words.
    @State private var found: (words: String, cards: [Card])?
    /// Without the server, only the downloads were searched.
    @State private var isOffline = false
    @State private var loading = Loading()
    /// What Seerr found.
    @State private var others: (words: String, cards: [SeerrCard], note: String)?
    /// Those of them that are hidden for being in the library show too.
    @State private var showsHidden = false
    @State private var loadingOthers = Loading()
    @State private var loadingLists = Loading()
    /// What the library lacks of the user's lists, for `words`.
    @State private var listed: (words: String, cards: [ListCard])?
    /// What AniList and Simkl have for them, together or each on its own.
    @State private var catalogues = ["services", "anilist", "simkl"].map { TitleSearchModel(section: $0) }
    @State private var opener = ListOpener()
    /// Went on with before, newest first.
    @State private var recent: [String] = []
    /// What of the library shows, "" for all.
    @State private var kind = ""
    /// How many rows show of the sections where that isn't the usual few.
    @State private var rows: [String: Int] = [:]
    @State private var nearEnd = false
    /// The sections there can be, in the user's order.
    @State private var sections: [SearchSection] = []
    /// Those that show blocks while they wait.
    @State private var blocked: Set<String> = []

    /// Of a section with others under it, so those aren't far down.
    private static let few = 2
    private static let all = 100_000

    private struct ListsWanted: Equatable {
        var words: String
        var on: Bool
        var changes: Int
    }

    private struct Wanted: Equatable {
        var words: String
        var changes: Int
    }

    private struct OthersWanted: Equatable {
        var words: String
        var on: Bool
        var changes: UInt32
    }

    private var words: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var asksSeerr: Bool { app.seerr.showsInSearch }

    /// Seerr's, without those that the library's results or the lists have.
    private var requestable: [SeerrCard] {
        guard asksSeerr, let others else { return [] }
        let (here, own) = (here, Set(own.map(\.card.id)))
        // One that is on the server after all says so here.
        return others.cards.filter { $0.stand == .inLibrary ? !isHidden($0, here) : !own.contains($0.card.id) }
    }

    /// What the library's results have.
    private var here: Set<String> { Set((found?.cards ?? []).map(\.id)) }

    /// There is nothing to request of it, and the library's results have it. A
    /// show with seasons to request never is.
    private func isHidden(_ card: SeerrCard, _ here: Set<String>) -> Bool {
        card.stand == .inLibrary && !here.isDisjoint(with: card.libraryIds)
    }

    private var hidden: [SeerrCard] {
        guard asksSeerr, let others else { return [] }
        let here = here
        return above(others.cards.filter { isHidden($0, here) })
    }

    /// Those of them that AniList's and Simkl's sections, above, have not.
    private var missing: [SeerrCard] { above(requestable) }

    private func above(_ cards: [SeerrCard]) -> [SeerrCard] {
        let instead = Set(catalogues.filter { !names($0).isEmpty && $0.found?.words == others?.words }.flatMap { $0.found?.titles.instead ?? [] })
        return instead.isEmpty ? cards : cards.filter { !instead.contains($0.card.id) }
    }

    private var own: [ListCard] { app.tracking.connected ? listed?.cards ?? [] : [] }

    /// The services that are searched too. AniList has only anime, which can
    /// be on Simkl alone.
    private var services: [String] {
        // MyAnimeList's anime are looked up on AniList.
        let anime = app.tracking.animeServices
        let anilist = anime.contains(.aniList) || anime.contains(.myAnimeList)
        return [(anilist, "AniList"), (app.tracking.state?.simkl.connected == true, "Simkl")].filter(\.0).map(\.1)
    }

    /// Those of them in the section of `titles`, by name. Empty while there is
    /// no such section.
    private func names(_ titles: TitleSearchModel) -> String {
        guard sections.contains(where: { $0.key == titles.section }) else { return "" }
        return services.filter { titles.section == "services" || $0.lowercased() == titles.section }.joined(separator: " and ")
    }

    private func wanted(_ titles: TitleSearchModel) -> TitleSearchModel.Wanted {
        .init(words: words, services: names(titles), anime: app.tracking.state?.anime)
    }

    private func cards(_ titles: TitleSearchModel) -> [ListCard] { names(titles).isEmpty ? [] : titles.found?.titles.titles ?? [] }

    /// Why there is nothing from the services. Without the server, that the
    /// downloads were searched says enough.
    private func trouble(_ titles: TitleSearchModel) -> String? {
        guard !names(titles).isEmpty, !isOffline else { return nil }
        if let failed = titles.failed, failed.words == words { return failed.why }
        guard let found = titles.found, found.words == words else { return nil }
        // One of them may have answered, with nothing.
        let why = found.titles.error.isEmpty ? found.titles.note : found.titles.error
        return why.isEmpty ? nil : why
    }

    private var isEmpty: Bool { missing.isEmpty && hidden.isEmpty && own.isEmpty && catalogues.allSatisfy { cards($0).isEmpty } && found?.cards.isEmpty != false }

    private var libraryWaits: Bool { found?.words != words && loading.problem == nil }
    private var seerrWaits: Bool { asksSeerr && others?.words != words && loadingOthers.problem == nil }
    private func waits(_ titles: TitleSearchModel) -> Bool {
        guard !names(titles).isEmpty, titles.failed?.words != words else { return false }
        guard let found = titles.found, found.words == words else { return true }
        // The next page can have some where the first had none.
        return found.titles.titles.isEmpty && (found.titles.waiting || found.titles.more)
    }

    private func hasResults(_ key: String) -> Bool {
        switch key {
        case "library": found?.cards.isEmpty == false
        case "lists": !own.isEmpty
        case "request": !missing.isEmpty || !hidden.isEmpty
        default: catalogues.contains { $0.section == key && !cards($0).isEmpty }
        }
    }

    /// Blocks in a section push down what is under it. Over results that were
    /// there first, they would come and go with every letter. Blocks that were
    /// there first stay until the section has its answer.
    private func showsBlocks(_ key: String) -> Bool {
        let waits = switch key {
        case "library": libraryWaits
        case "request": seerrWaits
        default: catalogues.contains { $0.section == key && waits($0) }
        }
        guard waits, !hasResults(key) else { return false }
        return blocked.contains(key) || !sections.drop { $0.key != key }.dropFirst().contains { hasResults($0.key) }
    }

    private var blocks: Set<String> { Set(sections.map(\.key).filter(showsBlocks)) }

    /// All have answered for these words, or failed.
    private var isDone: Bool { !libraryWaits && !seerrWaits && !catalogues.contains { waits($0) } }

    var body: some View {
        NavigationStack(path: $path) {
            ZStack { if words.isEmpty, !recent.isEmpty { again } else { results } }
                .scrollDismissesKeyboard(.immediately)
                .onAppear { recent = app.rust?.recentSearches() ?? [] }
                // A title was opened, or another tab.
                .onDisappear { if !isEmpty { remember() } }
                .overlay { placeholder }
                .clearsFinishedCard()
                .background(Theme.background)
                .navigationTitle("Search")
                .toolbarTitleDisplayMode(.inlineLarge)
                .opensTitles(zoom: zoom)
                .opensListed(opener)
                .dynamicTypeSize(textSize)
        }
        .environment(\.openPages, $path)
        .searchable(text: $text, isPresented: $isOpen, placement: Self.place, prompt: "Movies and series")
        .dynamicTypeSize(textSize.inField)
        .searchFocused($isTyping)
        .autocorrectionDisabled()
        // Its tab was tapped while it shows.
        .onChange(of: app.taps[.search]) {
            path = NavigationPath()
            isOpen = true
            isTyping = true
        }
        .onSubmit(of: .search, remember)
        .task(id: Wanted(words: words, changes: app.changes)) { await search() }
        .keepsTrying(words.isEmpty ? nil : loading.missed) { await search() }
        .task(id: words.isEmpty) { await loadLists() }
        .keepsTrying(words.isEmpty ? nil : loadingLists.missed) { await loadLists() }
        .keepsTrying(words.isEmpty || !asksSeerr ? nil : loadingOthers.missed) { await searchSeerr() }
        .task(id: ListsWanted(words: words, on: app.tracking.connected, changes: app.tracking.lists)) { await searchLists() }
        .background {
            ForEach(catalogues, id: \.section) { titles in
                CatalogueSearch(titles: titles, wanted: wanted(titles), nearEnd: nearEnd && sections.last?.key == titles.section) { requestable }
            }
        }
        .onChange(of: words) { (rows, showsHidden) = ([:], false) }
        .onChange(of: blocks, initial: true) { blocked = $1 }
        .onChange(of: app.searchSettings.sections, initial: true) { sections = $1 }
        .task(id: OthersWanted(words: words, on: asksSeerr, changes: app.seerr.state?.changes ?? 0)) { await searchSeerr() }
    }

    private var results: some View {
        ScrollView {
            // Keeps the page's width while nothing is found.
            Color.clear.frame(maxWidth: .infinity).frame(height: 0)
            if !words.isEmpty, !isEmpty || !isDone || !failsAltogether {
                VStack(alignment: .leading, spacing: 28) {
                    ForEach(sections, id: \.key) { one in
                        if failures.count > 1, failures.first?.key == one.key { strip(failures, retry: searchAll) }
                        section(one.key)
                    }
                }
                .padding(.top, 8)
                .padding(.bottom, Theme.pageEnd)
            }
        }
        .tellsNearEnd($nearEnd)
        .keepsPlace(in: words)
    }

    /// Nothing to show but why.
    private var failsAltogether: Bool { isEmpty && found == nil && loading.problem != nil }

    @ViewBuilder private func section(_ key: String) -> some View {
        switch key {
        case "library": library
        case "lists": lists
        case "request": requests
        default: if let titles = catalogues.first(where: { $0.section == key }) { catalogue(titles) }
        }
    }

    /// The last section shows all it has. That has a limit too, as the sections
    /// above it come and go (`PosterGrid`).
    private func limit(_ key: String, name: String, of titles: TitleSearchModel? = nil) -> PosterLimit {
        guard sections.last?.key != key else { return PosterLimit(rows: Self.all) }
        let shown = rows[key] ?? Self.few
        let hasMore = titles?.found?.titles.more == true
        return PosterLimit(rows: shown, hasMore: hasMore, isLoading: hasMore && titles?.isLoadingMore == true, name: name) { columns in
            withAnimation(Theme.appear) { rows[key] = shown + 4 }
            if let titles, hasMore, (shown + 4) * columns > cards(titles).count { Task { await titles.load(app) { requestable } } }
        }
    }

    /// Keeps the place of a section that is on its way, so the ones under it
    /// stay where they are.
    private func waiting(_ title: String, hasMore: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            if sections.count > 1 { SectionHeading(title: title) }
            GridSkeleton(rows: sections.count > 1 ? Self.few : nil, hasMore: hasMore)
        }
        .transition(.opacity)
    }

    /// At the bottom, where iOS 26 has it. Before that always in sight: with
    /// recent searches to scroll, it would start hidden.
    private static var place: SearchFieldPlacement {
        if #available(iOS 26, *) { .automatic } else { .navigationBarDrawer(displayMode: .always) }
    }

    /// Searched before, as iOS lists it: a tap searches again, a swipe forgets.
    private var again: some View {
        List {
            Section {
                ForEach(recent, id: \.self) { one in
                    Button { text = one } label: {
                        Label { Text(one).foregroundStyle(Theme.text).lineLimit(2) } icon: { Image(systemName: "clock").foregroundStyle(Theme.secondary) }
                    }
                    .listRowBackground(Color.clear)
                    .accessibilityLabel("Search for \(one)")
                    .swipeActions { Button("Delete", systemImage: "trash", role: .destructive) { forget(one) }.tint(Theme.danger) }
                }
            } header: {
                HStack(alignment: .firstTextBaseline) {
                    Text("Recent Searches").font(.title2.bold()).foregroundStyle(Theme.text)
                    Spacer(minLength: 8)
                    Button { forget(nil) } label: { Text("Clear").frame(minWidth: 44, minHeight: 44, alignment: .trailing).contentShape(.rect) }
                        .font(.body)
                        .accessibilityLabel("Clear recent searches")
                }
                .textCase(nil)
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
    }

    private func remember() {
        guard !words.isEmpty else { return }
        app.rust?.rememberSearch(text: words)
        recent = app.rust?.recentSearches() ?? []
    }

    private func forget(_ one: String?) {
        app.rust?.forgetSearch(text: one)
        withAnimation(Theme.move) { recent = app.rust?.recentSearches() ?? [] }
    }

    /// The kinds the library's results are of, once there are several.
    private var kinds: [(key: String, name: String)] {
        let here = Set((found?.cards ?? []).map(\.kind))
        let kinds = [("movie", "Movies"), ("series", "Series"), ("episode", "Episodes")].filter { here.contains($0.0) }
        return kinds.count > 1 ? [("", "All")] + kinds : []
    }

    /// Those of the picked kind, or all when none are of it.
    private func shown(_ cards: [Card]) -> [Card] {
        kinds.contains { $0.key == kind } && !kind.isEmpty ? cards.filter { $0.kind == kind } : cards
    }

    private var libraryTitle: String { found == nil ? "Couldn't search" : isOffline ? "Only your downloads were searched" : "Couldn't refresh" }

    private struct Failure {
        let key: String
        /// Whose results are missing. Empty when only what comes after, or the
        /// newest, is.
        let who: [Party]
        /// They can't be reached.
        let isAway: Bool
        let why: String
    }

    /// The sections that a strip is about, in their order. With several there
    /// is one for all of them. When only the downloads were searched, that says enough.
    private var failures: [Failure] {
        sections.compactMap { section in
            switch section.key {
            case "library": return isEmpty ? nil : loading.problem.map { Failure(key: section.key, who: found == nil ? [.jellyfin] : [], isAway: loading.isOffline, why: $0) }
            case "lists": return nil
            case "request":
                guard !isOffline, missing.isEmpty, hidden.isEmpty else { return nil }
                return loadingOthers.problem.map { Failure(key: section.key, who: [.seerr], isAway: loadingOthers.isOffline, why: $0) }
            default:
                guard let titles = catalogues.first(where: { $0.section == section.key }) else { return nil }
                if !cards(titles).isEmpty, let note = titles.found?.titles.note { return note.isEmpty || isOffline ? nil : Failure(key: section.key, who: silent(titles), isAway: isAway(titles), why: note) }
                return trouble(titles).map { Failure(key: section.key, who: silent(titles), isAway: isAway(titles), why: $0) }
            }
        }
    }

    /// Those that didn't answer. One that failed as a whole doesn't say which.
    private func silent(_ titles: TitleSearchModel) -> [Party] {
        guard titles.failed?.words == words else { return titles.found?.titles.silent ?? [] }
        return TrackingService.all.filter { names(titles).contains($0.name) }.map(\.party)
    }

    private func isAway(_ titles: TitleSearchModel) -> Bool { titles.failed?.words != words && titles.found?.titles.away == true }

    private func strip(_ failures: [Failure], retry: @escaping () async -> Void) -> some View {
        // Said once, for all that it is true of.
        let keepsTrying = " Kuragari keeps trying."
        let whys = failures.map { $0.why.replacingOccurrences(of: keepsTrying, with: "") }.unique(by: \.self).joined(separator: " ")
        let who = failures.flatMap(\.who).unique(by: \.name)
        let why = failures.contains { $0.why.hasSuffix(keepsTrying) } ? whys + keepsTrying : whys
        let says = app.reach.missing(who, isAway: failures.allSatisfy { $0.who.isEmpty || $0.isAway }, "results", verb: "search", why: why)
        let title = !who.isEmpty ? says.title : failures.first?.key == "library" ? libraryTitle : "Couldn't load more"
        // For some of them there is more to say than that all is missing.
        return StaleStrip(title: title, message: failures.contains(where: \.who.isEmpty) ? why : says.message, retry: retry)
    }

    /// The strip about one section, if no other has one.
    @ViewBuilder private func strip(for key: String, retry: @escaping () async -> Void) -> some View {
        if failures.count == 1, let failure = failures.first, failure.key == key { strip([failure], retry: retry) }
    }

    @ViewBuilder private var library: some View {
        if failures.count < 2, let problem = loading.problem, !isEmpty { StaleStrip(title: libraryTitle, message: problem, retry: search) }
        if let found, !found.cards.isEmpty {
            VStack(alignment: .leading, spacing: 12) {
                // Not only once they have found something, or the posters would move.
                if isOffline { SectionHeading(title: "Downloaded") } else if sections.count > 1 { SectionHeading(title: "In Your Library") }
                if !kinds.isEmpty {
                    Picker("Show", selection: Binding { kinds.contains { $0.key == kind } ? kind : "" } set: { new in withAnimation(Theme.appear) { kind = new } }) {
                        ForEach(kinds, id: \.key) { Text($0.name).tag($0.key) }
                    }
                    .pickerStyle(.segmented)
                    .padding(.horizontal, Theme.margin)
                    .padding(.bottom, 4)
                }
                CardGrid(cards: shown(found.cards), zoom: zoom, limit: limit("library", name: "In Your Library"))
            }
            // The old answer stays, dimmed, until the new one is in.
            .dims(found.words != words)
            .transition(.opacity)
        } else if showsBlocks("library") {
            waiting("In Your Library")
        }
    }

    @ViewBuilder private var lists: some View {
        if !own.isEmpty {
            VStack(alignment: .leading, spacing: 12) {
                SectionHeading(title: "On Your Lists", note: "Not in your library.")
                PosterGrid(items: own, id: \.entry, limit: limit("lists", name: "On Your Lists")) { one, size in
                    ListTitleCard(one: one, size: size, source: "listed \(one.entry)", zoom: zoom, tall: true, opener: opener)
                }
            }
            .dims(listed?.words != words)
            .transition(.opacity)
        }
    }

    @ViewBuilder private func catalogue(_ titles: TitleSearchModel) -> some View {
        let (key, all) = (titles.section, cards(titles))
        let name = "On \(names(titles))"
        if !all.isEmpty, let found = titles.found {
            VStack(alignment: .leading, spacing: 12) {
                SectionHeading(title: name)
                strip(for: key) { await titles.again(wanted(titles), app) { requestable } }
                PosterGrid(items: all, id: \.entry, limit: limit(key, name: name, of: titles)) { one, size in
                    ListTitleCard(one: one, size: size, source: "\(key) \(one.entry)", zoom: zoom, tall: true, opener: opener)
                }
                if sections.last?.key == key, found.titles.waiting || found.titles.more {
                    ProgressView().frame(maxWidth: .infinity).padding()
                }
            }
            .dims(found.words != words)
            .transition(.opacity)
        } else if trouble(titles) != nil {
            strip(for: key) { await titles.again(wanted(titles), app) { requestable } }
        } else if showsBlocks(key) {
            waiting(name, hasMore: sections.last?.key != key)
        }
    }

    @ViewBuilder private var requests: some View {
        let (missing, hidden) = (missing, hidden)
        if !missing.isEmpty || !hidden.isEmpty {
            VStack(alignment: .leading, spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    SectionHeading(title: "Request", note: others?.note ?? "")
                    if !hidden.isEmpty { HiddenLine(count: hidden.count, shows: $showsHidden) }
                }
                // Right under their line.
                PosterGrid(items: (showsHidden ? hidden : []) + missing, id: \.card.id, limit: limit("request", name: "Request")) { card, size in
                    SeerrCardView(card: card, size: size, source: "seerr \(card.card.id)", zoom: zoom, tall: true)
                }
            }
            .dims(others?.words != words)
            .transition(.opacity)
        } else if loadingOthers.problem != nil {
            strip(for: "request") { await searchSeerr() }
        } else if showsBlocks("request") {
            waiting("Request")
        }
    }

    @ViewBuilder private var placeholder: some View {
        if words.isEmpty, !recent.isEmpty {
            EmptyView()
        } else if words.isEmpty {
            ContentUnavailableView(
                "Search Your Server", systemImage: "magnifyingglass",
                description: Text("Movies, series and single episodes\(elsewhere.isEmpty ? "" : ", and titles on \(elsewhere.formatted(.list(type: .and)))").")
            )
        } else if !isEmpty {
            EmptyView()
        } else if failsAltogether, let problem = loading.problem, isDone {
            LoadFailure(title: isOffline ? "Not in Your Downloads" : "Couldn't Search", message: problem) {
                await searchAll()
            }
        } else if found != nil, isDone {
            // With a problem in the page, that says enough.
            if (loadingOthers.problem == nil || !asksSeerr) && catalogues.allSatisfy({ trouble($0) == nil }) { nothing }
        }
    }

    /// What else is searched.
    private var elsewhere: [String] {
        (asksSeerr ? ["Seerr"] : []) + services
    }

    private var nothing: some View {
        ContentUnavailableView {
            Label("No Results for “\(words)”", systemImage: "magnifyingglass")
        } description: {
            Text("Check the spelling or try a new search.")
        }
    }

    private func searchAll() async {
        async let seerr: Void = searchSeerr()
        async let services: Void = searchCatalogues()
        await search()
        await seerr
        await services
    }

    private func searchCatalogues() async {
        let all = catalogues.map { titles in Task { await titles.again(wanted(titles), app) { requestable } } }
        for one in all { await one.value }
    }

    private func searchLists() async {
        guard let rust = app.rust, app.tracking.connected, !words.isEmpty else {
            listed = nil
            return
        }
        let words = words
        // Nobody is asked, so they are there before the others and don't push
        // them down.
        try? await Task.sleep(for: .milliseconds(100))
        guard !Task.isCancelled else { return }
        await readLists(words, rust)
    }

    /// Loads the lists once a search begins. My list says what's wrong with
    /// them.
    private func loadLists() async {
        guard let rust = app.rust, app.tracking.connected, !words.isEmpty else { return }
        await loadingLists.load(app, pictures: false) { rust in
            try await rust.openMyList(again: false)
            // One of the services may not have answered.
            return await Task.detached { rust.myList(open: nil)?.again }.value
        } show: {
            loadingLists.misses($0)
        }
        guard !Task.isCancelled else { return }
        await readLists(words, rust)
    }

    private func readLists(_ words: String, _ rust: Kuragari) async {
        // They can be long.
        let cards = await Task.detached { rust.searchLists(text: words) }.value
        guard !Task.isCancelled, words == self.words, listed?.words != words || listed?.cards != cards else { return }
        withAnimation(Theme.appear) { listed = (words, cards) }
    }

    private func search() async {
        guard let rust = app.rust else { return }
        let words = words
        guard !words.isEmpty else {
            loading.clear()
            found = nil
            return
        }
        // Wait for a pause in the typing.
        try? await Task.sleep(for: .milliseconds(250))
        guard !Task.isCancelled else { return }
        // An answer that it isn't there can take long.
        if found?.words != words, rust.serverIsAway() { searchDownloads(words, rust) }
        // The first ones take the place of the blocks; later ones, that of others.
        await loading.load(app, animation: found == nil ? Theme.appear : nil, wants: { words == self.words }) { try await $0.search(text: words) } show: { cards in
            found = (words, cards.unique)
            isOffline = false
        } failed: { error in
            // The same words again: what was found still shows.
            if found?.words != words || isOffline { found = nil }
            if error.isOffline, found == nil { searchDownloads(words, rust) } else { isOffline = false }
        }
    }

    private func searchDownloads(_ words: String, _ rust: Kuragari) {
        let cards = rust.searchDownloads(text: words)
        found = cards.isEmpty ? nil : (words, cards)
        isOffline = !cards.isEmpty || !rust.downloadedHome().isEmpty
    }

    private func searchSeerr() async {
        let words = words
        guard asksSeerr, !words.isEmpty else {
            loadingOthers.clear()
            others = nil
            return
        }
        try? await Task.sleep(for: .milliseconds(250))
        guard !Task.isCancelled else { return }
        await loadingOthers.load(app, wants: { words == self.words }) { try await $0.searchSeerr(text: words) } show: { found in
            others = (words, found.cards, found.note)
        } failed: { _ in
            if others?.words != words { others = nil }
        }
    }
}

/// Says that titles are left out under "Request", and shows them.
private struct HiddenLine: View {
    let count: Int
    @Binding var shows: Bool

    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(hiddenTitlesNote(count: UInt32(count), shown: shows))
                .font(.subheadline)
                .foregroundStyle(Theme.secondary)
            Spacer(minLength: 0)
            Button { withAnimation(Theme.appear) { shows.toggle() } } label: {
                Text(shows ? "Hide" : "Show").frame(minWidth: 44, minHeight: 44, alignment: .trailing).contentShape(.rect)
            }
            .font(.subheadline)
            .foregroundStyle(Theme.accent)
            .fixedSize()
            // Its room to tap reaches past the text, or it would push the lines apart.
            .padding(.vertical, textSize.isAccessibilitySize ? 0 : -12)
            .accessibilityLabel(shows ? "Hide titles in your library" : "Show titles in your library")
        }
        .padding(.horizontal, Theme.margin)
        // Text that is taller than the button leaves no room above it.
        .padding(.top, textSize.isAccessibilitySize ? 16 : 0)
    }
}

/// Keeps one of AniList's and Simkl's sections asking for what it needs, also
/// while it shows nothing.
private struct CatalogueSearch: View {
    @Environment(AppModel.self) private var app
    let titles: TitleSearchModel
    let wanted: TitleSearchModel.Wanted
    /// The page is at its end, and this section with it.
    let nearEnd: Bool
    let request: () -> [SeerrCard]

    private struct More: Equatable {
        var nearEnd: Bool
        var count: Int
        /// There is more to ask for, and nothing on its way.
        var ready: Bool
    }

    /// Whether to ask for more: at the end of the page, or while the other
    /// sections have all there is so far.
    private var more: More {
        let found = titles.found.flatMap { $0.words == wanted.words ? $0.titles : nil }
        return More(nearEnd: nearEnd, count: found?.titles.count ?? 0, ready: found.map { $0.more && !$0.waiting && $0.error.isEmpty } ?? false)
    }

    var body: some View {
        let next = more
        Color.clear
            .task(id: wanted) { await titles.start(wanted, app, request: request) }
            .keepsTrying(wanted.words.isEmpty || wanted.services.isEmpty ? nil : titles.found?.titles.again) { await titles.tryAgain(app, request: request) }
            .onChange(of: request()) { Task { await titles.read(app, request: request) } }
            .onChange(of: app.tracking.lists) { Task { await titles.read(app, request: request) } }
            .onChange(of: app.searchOrder) { Task { await titles.read(app, request: request) } }
            .task(id: next) {
                guard next.ready, next.nearEnd || next.count == 0, await laidOut() else { return }
                await titles.load(app, request: request)
            }
    }
}
