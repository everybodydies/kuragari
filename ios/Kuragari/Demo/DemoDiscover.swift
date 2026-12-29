#if DEBUG
import Foundation
import KuragariKit

/// Discover, the catalogues, and searching outside the library.
nonisolated class DemoDiscover: DemoLists, @unchecked Sendable {
    private var discoverOpened = false
    private let usualRows = [
        ("al:season", "This season", "AniList"), ("al:for-you", "For you", "AniList"), ("al:trending", "Trending anime", "AniList"),
        ("sk:movies", "Trending movies on Simkl", "Simkl"), ("sk:shows", "Trending shows on Simkl", "Simkl"),
    ].map { DiscoverChoice(key: $0.0, title: $0.1, service: $0.2, shown: true) }
    private var changedRows: [DiscoverChoice]?
    private var discoverRows: [DiscoverChoice] {
        get { changedRows ?? usualRows }
        set { changedRows = newValue }
    }

    override func openDiscover(again: Bool) async throws {
        try await answer()
        discoverOpened = true
    }

    override func discover() -> Discover? {
        guard discoverOpened, tracking().anilist.connected || tracking().simkl.connected else { return nil }
        let rows = kind == .empty ? [] : discoverRows.filter(\.shown)
        return Discover(
            links: [("Fall 2026", "AniList"), ("Winter 2027", "AniList"), ("Top rated", "AniList"), ("Trending movies on Simkl", "Simkl"), ("Trending shows on Simkl", "Simkl")]
                .map { CatalogueLink(title: $0.0, service: $0.1, key: $0.0) },
            rows: rows.enumerated().map { at, row in
                DiscoverRow(
                    key: row.key, title: row.title, more: row.key == "al:for-you" ? nil : CatalogueLink(title: row.title, service: row.service, key: row.key),
                    cards: (0 ..< 12).map { foundCard(row.service == "AniList" ? 60 * at + 3 * $0 + 1 : 60 * at + 3 * $0) }
                )
            },
            note: kind == .worst ? "Couldn't load Simkl. Simkl can't be reached. Check that this iPhone is online." : "", forYou: "",
            none: rows.isEmpty ? "Every row is turned off." : ""
        )
    }

    override func addToPlanning(entry: String) async throws {
        try await answer()
        planned.insert(entry)
        trackingListener?.said(message: "Added to \(entry.hasPrefix("al") ? "Planning on AniList" : "Plan to watch on Simkl").", error: false, group: .lists, about: nil, told: nil)
        trackingListener?.listsChanged()
        trackingListener?.standingsChanged()
    }

    override func foundTitles(entries: [String]) -> [ListCard] {
        entries.compactMap { Int($0.split(separator: ":").last ?? "") }.map(foundCard)
    }

    override func matchFound() async -> Again? { nil }

    override func discoverSettings() -> DiscoverSettings { DiscoverSettings(rows: discoverRows, custom: discoverRows != usualRows) }

    override func setDiscoverRow(key: String, shown: Bool) throws {
        if let at = discoverRows.firstIndex(where: { $0.key == key }) { discoverRows[at].shown = shown }
    }

    override func moveDiscoverRow(key: String, target: String) throws {
        guard let from = discoverRows.firstIndex(where: { $0.key == key }), let to = discoverRows.firstIndex(where: { $0.key == target }) else { return }
        discoverRows.insert(discoverRows.remove(at: from), at: to)
    }

    override func resetDiscoverRows() throws { discoverRows = usualRows }

    override func catalogueFilters(service: String, key: String) -> CatalogueFilters {
        let anilist = service == "AniList"
        let season = anilist ? ["fall", "winter"].first { key.lowercased().hasPrefix($0) } ?? (key == "al:season" ? "fall" : "") : ""
        return CatalogueFilters(
            service: service, kind: anilist ? "anime" : key.contains("shows") ? "shows" : "movies", search: "", season: season,
            year: season.isEmpty ? nil : season == "winter" ? 2027 : 2026, sort: key == "Top rated" ? "score" : "popular", descending: true,
            genres: [], formats: [], unlisted: false
        )
    }

    override func withSeason(filters: CatalogueFilters, season: String) -> CatalogueFilters {
        var new = filters
        new.season = season
        if !season.isEmpty { new.year = new.year ?? 2026 }
        return new
    }

    override func catalogueSearch(filters: CatalogueFilters, before: CatalogueFilters?, text: String) -> CatalogueFilters {
        var new = text.isEmpty ? before ?? filters : filters
        new.search = text
        if !text.isEmpty, filters.search.isEmpty { (new.season, new.year, new.sort) = ("", nil, "match") }
        return new
    }

    override func catalogueChoices(filters: CatalogueFilters) -> CatalogueChoices {
        let anilist = filters.service == "AniList"
        let choices = { (all: [String]) in all.map { CatalogueChoice(key: $0.lowercased(), name: $0) } }
        let seasons = ["winter", "spring", "summer", "fall"]
        let step = { (by: Int32) -> CatalogueFilters? in
            guard anilist, let year = filters.year else { return nil }
            var new = filters
            if let at = seasons.firstIndex(of: filters.season) {
                let next = at + Int(by)
                new.season = seasons[(next + 4) % 4]
                new.year = next < 0 ? year - 1 : next > 3 ? year + 1 : year
            } else {
                new.year = year + by
            }
            return new
        }
        let title = [filters.season.capitalized, filters.year.map { String($0) } ?? ""].filter { !$0.isEmpty }.joined(separator: " ")
        return CatalogueChoices(
            title: !title.isEmpty ? title : anilist ? "Anime" : filters.kind == "movies" ? "Movies" : filters.kind == "shows" ? "Shows" : "Anime",
            genres: choices(["Action", "Adventure", "Comedy", "Drama", "Fantasy", "Mystery"]), formats: anilist ? choices(["TV", "Movie", "OVA"]) : [],
            years: (1990 ... 2027).reversed(), earlier: step(-1), later: step(1)
        )
    }

    override func cataloguePage(filters: CatalogueFilters, page: UInt32) async throws -> CataloguePage {
        try await answer()
        guard kind != .empty, !filters.genres.contains("mystery"), filters.search != "nothing" else { return CataloguePage(titles: [], next: nil) }
        let start = Int(page - 1) * 30
        let cards = (start ..< start + 30).map { foundCard(filters.service == "AniList" ? 3 * $0 + 1 : 3 * $0) }
        return CataloguePage(titles: cards, next: page < 4 ? page + 1 : nil)
    }

    private let usualSections = [
        SearchSection(key: "library", title: "In your library", source: ""), SearchSection(key: "lists", title: "On your lists", source: ""),
        SearchSection(key: "request", title: "Request", source: "Seerr"), SearchSection(key: "anilist", title: "On AniList", source: ""),
        SearchSection(key: "simkl", title: "On Simkl", source: ""),
    ]
    private var splitsSearch = true
    private var movedSections: [SearchSection]?

    override func searchSettings() -> SearchSettings {
        let (anilist, simkl) = (tracking().anilist.connected, tracking().simkl.connected)
        let both = anilist && simkl
        let there = (movedSections ?? usualSections).compactMap { one -> SearchSection? in
            switch one.key {
            case "library": one
            case "request": seerr().connected && seerr().settings.inSearch ? one : nil
            case "lists": anilist || simkl ? one : nil
            case "anilist" where both && !splitsSearch: SearchSection(key: "services", title: "On AniList and Simkl", source: "")
            case "anilist": anilist ? SearchSection(key: both ? one.key : "services", title: one.title, source: "") : nil
            default: simkl && (splitsSearch || !both) ? SearchSection(key: both ? one.key : "services", title: one.title, source: "") : nil
            }
        }
        return SearchSettings(sections: there, custom: (movedSections ?? usualSections) != usualSections, split: both ? splitsSearch : nil)
    }

    override func setSearchSplit(split: Bool) throws { splitsSearch = split }

    override func moveSearchSection(key: String, target: String) throws {
        var sections = movedSections ?? usualSections
        let place = { (key: String) in sections.firstIndex { $0.key == (key == "services" ? "anilist" : key) } }
        guard let from = place(key), let to = place(target) else { return }
        sections.insert(sections.remove(at: from), at: to)
        movedSections = sections
    }

    override func resetSearchSections() throws { movedSections = nil }

    override func searchLists(text: String) -> [ListCard] {
        kind == .empty ? [] : (0 ..< (kind == .worst ? 14 : 3)).map { listCard(200 + $0, here: false) }
    }

    override func titleSearch(text: String, section: String) throws -> TitleSearch {
        // Every third is Simkl's, as in Browse.
        let numbers = { (page: Int) -> [Int] in
            let all = 300 * page ..< 300 * page + 24
            return switch section {
            case "anilist": all.map { 3 * $0 + 1 }
            case "simkl": all.map { 3 * $0 }
            default: Array(all)
            }
        }
        return DemoSearch(empty: kind == .empty, down: section == "services" ? ["AniList", "Simkl"] : [section == "simkl" ? "Simkl" : "AniList"], wait: answer) { numbers($0).map(self.foundCard) }
    }
}

private nonisolated final class DemoSearch: TitleSearch, @unchecked Sendable {
    private let empty: Bool
    /// The services that don't answer when it fails.
    private let down: [String]
    private let wait: () async throws -> Void
    private let cards: (Int) -> [ListCard]
    private var pages = 0
    private var error = ""

    init(empty: Bool, down: [String], wait: @escaping () async throws -> Void, cards: @escaping (Int) -> [ListCard]) {
        (self.empty, self.down, self.wait, self.cards) = (empty, down, wait, cards)
        super.init(noHandle: NoHandle())
    }

    required init(unsafeFromHandle handle: UInt64) { fatalError("a demo has no handle") }

    override func load() async throws {
        do {
            try await wait()
            pages += 1
        } catch {
            self.error = down.map { "\($0) can't be reached." }.joined(separator: " ")
        }
    }

    override func found(request: [SeerrCard]) -> FoundTitles {
        FoundTitles(titles: empty ? [] : (0 ..< pages).flatMap { cards($0 + 1) }, instead: [], error: error, note: "", waiting: false, more: !empty && error.isEmpty && pages < 3)
    }
}
#endif
