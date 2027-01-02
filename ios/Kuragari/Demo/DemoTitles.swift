#if DEBUG
import Foundation
import KuragariKit

/// Home, the library, and the pages of what is in it.
nonisolated class DemoTitles: DemoAccount, @unchecked Sendable {
    override func home(showing: Home?) async throws -> Home {
        try await answer()
        return kind == .empty ? Home(heroes: [], rows: []) : whole
    }

    private var whole: Home {
        let heroes = (0 ..< 3).map { n in
            Hero(id: "h\(n)", kind: "episode", title: names[n], meta: "S2 · E5 · Low Water · 24 min left", safeMeta: "S2 · E5 · 24 min left", overview: "", backdropUrl: "demo:\(n)", still: n == 2, posterUrl: nil, logoUrl: n == 1 ? "demo:logo" : nil, progress: n == 2 ? 0 : 0.62)
        }
        return Home(heroes: heroes, rows: [
            HomeRow(key: "continue", title: "Continue Watching", wide: true, cards: (0 ..< 5).map { card($0, wide: true) }),
            HomeRow(key: "next-up", title: "Next Up", wide: true, cards: (5 ..< 9).map { card($0, wide: true) }),
            HomeRow(key: "latest:Shows", title: "Recently Added in \(kind == .worst ? names[0] : "Shows")", wide: false, cards: (0 ..< 12).map { card($0) }),
        ])
    }

    /// Only offline: the other demos show how Home loads.
    override func lastHome() -> LastHome? { kind == .offline ? LastHome(home: whole, at: .now.addingTimeInterval(-24 * 60 * 60)) : nil }
    override func homeWithUnsent(home: Home) -> Home { home }

    override func libraries() async throws -> [Library] {
        if !remembers { try await answer() }
        guard kind != .empty else { return [] }
        return ["Movies", "Shows", "Anime", "Collections"].map { Library(id: $0, name: $0, kind: ["Movies": "movies", "Shows": "tvshows", "Collections": "boxsets"][$0] ?? "mixed", films: $0 == "Movies" || $0 == "Anime") }
    }

    private var libraryPicks: [String: LibraryFilters] = [:]

    override func libraryFilters(library: String) -> LibraryFilters { libraryPicks[library] ?? .all }

    override func setLibraryFilters(library: String, filters: LibraryFilters) { libraryPicks[library] = filters }

    override func libraryChoices(library: Library) async throws -> LibraryChoices {
        try await answer()
        let genres = ["Action", "Animation", "Comedy", "Crime", "Drama", "Fantasy", "Mystery", "Science Fiction", "Thriller"]
        return kind == .worst
            ? LibraryChoices(genres: (names + (1 ... 60).map { "Genre \($0)" }).sorted(), decades: (0 ..< 13).map { 2020 - 10 * $0 })
            : LibraryChoices(genres: genres, decades: [2020, 2010, 2000, 1990])
    }

    /// Every pick halves the library, and In progress leaves nothing.
    override func libraryPage(library: Library, filters: LibraryFilters, start: UInt32, most: UInt32) async throws -> LibraryPage {
        try await answer()
        guard filters.watched != "progress" else { return LibraryPage(cards: [], next: nil) }
        let picks = [!filters.watched.isEmpty, filters.favourites, filters.rating > 0, filters.uhd, filters.hdr].filter { $0 }.count
        let total = UInt32(2000 >> (picks + filters.genres.count + filters.decades.count))
        let end = min(start + most, total)
        return LibraryPage(cards: (min(start, end) ..< end).map { card(Int($0)) }, next: end < total ? end : nil, total: filters.hdr ? nil : total)
    }

    override func rememberedLibraryPage(library: Library, filters: LibraryFilters, start: UInt32, most: UInt32) async -> LibraryPage? {
        remembers && start == 0 ? LibraryPage(cards: (0 ..< 60).map { card($0) }, next: 60, total: 2000) : nil
    }

    /// As if each letter had as many; "X" has none.
    override func libraryLetter(library: Library, filters: LibraryFilters, letter: String) async throws -> LetterPlace? {
        try await answer()
        guard letter != "X", let at = Array("ABCDEFGHIJKLMNOPQRSTUVWXYZ").firstIndex(of: Character(letter)) else { return nil }
        let n = (filters.descending ? 25 - at : at) * 20
        return LetterPlace(id: card(n).id, before: UInt32(n))
    }

    private var searches = ["long dusk", "copper sky", "frieren"]
    override func recentSearches() -> [String] { searches }
    override func rememberSearch(text: String) { searches = Array(([text] + searches.filter { $0 != text }).prefix(5)) }
    override func forgetSearch(text: String?) { searches.removeAll { text == nil || $0 == text } }

    override func search(text: String) async throws -> [Card] {
        try await answer()
        guard text != "none" else { return [] }
        let episode = Card(
            id: "x12", kind: "episode", title: "Low Water", subtitle: "\(names[12 % names.count]) · S2 · E4", safeTitle: names[12 % names.count], safeSubtitle: "S2 · E4",
            imageUrl: "demo:4", still: true, backdropUrl: "demo:12", progress: 0, started: false, played: false, unplayed: 0, favourite: false, series: names[12 % names.count]
        )
        return (0 ..< 4).map { card($0) } + [episode] + (4 ..< 8).map { card($0) }
    }

    override func removeFromResume(id: String, undoSeconds: UInt32) async throws -> MarkDone {
        try await answer()
        return MarkDone(message: "Removed from Continue Watching", error: false, undo: 1 << 32)
    }

    /// With `-demo-seen`, films were open before the server went away, and shows were only in lists.
    private let remembers = ProcessInfo.processInfo.arguments.contains("-demo-seen")

    override func rememberedDetails(id: String) async -> Details? {
        guard remembers else { return nil }
        var page = page(id)
        guard page.kind == "series" else { return page }
        (page.seasons, page.cast, page.directors, page.writers, page.facts, page.versions) = ([], [], "", "", [], nil)
        page.rest = restWaits()
        return page
    }

    override func rememberedEpisodes(seriesId: String, seasonId: String) async -> [Episode]? { nil }

    override func details(id: String) async throws -> Details {
        try await answer()
        return page(id)
    }

    private func page(_ id: String) -> Details {
        let number = Int(id.drop { !$0.isNumber }) ?? 0
        let film = id.hasPrefix("m")
        let isEpisode = id.hasPrefix("x")
        opened = names[number % names.count]
        // Shows have even numbers: some are finished, and some watched again.
        let seen = !film && number % 8 == 4
        let again = !film && number % 8 == 6
        let story = "A coastal town that the maps forgot, a ferry crew that never quite gets paid, and a radio station that broadcasts to no one. Meridian follows the people who stayed when the river changed its course, and the one who came back to find out why."
        return Details(
            id: isEpisode ? "s\(number)" : id, kind: film ? "movie" : "series", title: names[number % names.count], subtitle: "",
            meta: film ? "2023 · 1 h 52 min · ★ 7.9 · Drama" : "2019–2024 · 4 seasons · TV-14 · ★ 8.4 · Drama, Mystery",
            genres: film ? "Drama" : "Drama, Mystery",
            overview: kind == .worst ? String(repeating: story + " ", count: 6) : story, posterUrl: nil, backdropUrl: "demo:\(number)", logoUrl: logo(number),
            played: seen, favourite: true, progress: isEpisode ? 0 : 0.62, progressLabel: film ? "42 min left" : isEpisode ? "S2 · E4 · Low Water" : "S2 · E5 · Undercurrent",
            safeProgressLabel: film ? "42 min left" : isEpisode ? "S2 · E4" : "S2 · E5", playLabel: film ? "Resume" : isEpisode ? "Play S2 · E4" : "Resume S2 · E5", canPlay: true, canRestart: film,
            seasons: film ? [] : (1 ... (kind == .worst ? 40 : 4)).map { Season(id: "\($0)", name: "Season \($0)", number: Int32($0), played: seen || $0 == 1, unplayed: seen ? 0 : 3, behind: !seen && $0 > 2) },
            rewatch: seen ? [RewatchChoice(season: nil, name: "All seasons", detail: "48 episodes")] + (1 ... (kind == .worst ? 40 : 4)).map { RewatchChoice(season: "\($0)", name: "Season \($0)", detail: "12 episodes") } : [],
            rewatchLabel: again ? kind == .worst ? "Rewatching \(names[0]) · 3 of 1200" : "Rewatching · 3 of 28" : "",
            initialSeason: film ? 0 : 1, opened: isEpisode ? Opened(id: "e4", overview: "The ferry runs late, and nobody on the pier will say why. Someone has been in the lighthouse.", played: false) : nil, items: [],
            directors: kind == .empty ? "" : "Ada Marsh", writers: kind == .empty ? "" : "Ada Marsh, Tom Vale",
            cast: kind == .empty ? [] : (0 ..< (kind == .worst ? 24 : 9)).map { n in
                let name = kind == .worst && n % 3 == 1 ? names[n % names.count] : ["Elena Marsh", "Jun Ito", "Mia Holt"][n % 3]
                return Face(id: n == 8 ? "" : "p\(n)", name: name, role: n % 4 == 3 ? "" : kind == .worst ? names[(n + 1) % names.count] : "Captain Reyes", initials: String(name.prefix(1)), photoUrl: n % 3 == 1 ? nil : "demo:\(n)")
            },
            seerrId: film ? "movie:\(number)" : "tv:\(number)",
            badges: film ? badges : [], secondsLeft: film ? 2520 : nil, facts: facts(film: film), basedOn: film && kind != .empty ? BasedOn(icon: "book", kind: "Book", score: "", said: "Based on a book", line: "Book") : nil, nextEpisode: film ? nil : isEpisode ? "e4" : "e5", nextCode: film ? "" : isEpisode ? "S2 · E4" : "S2 · E5",
            versions: kind == .empty ? nil : versions(film: film),
            trailer: kind == .empty ? nil : film ? .file : .link(url: "https://www.youtube.com"), canDelete: true, hasSongs: kind != .empty
        )
    }

    override func songs(of: SongsOf) async throws -> [SongSection] {
        try await answer()
        guard kind != .empty else { return [] }
        func song(_ label: String, _ episodes: String, _ title: String, _ artist: String) -> Song {
            Song(
                label: label, episodes: episodes, title: title, artist: artist, name: "\(title) · \(artist)", copy: "\(title) - \(artist)",
                spotify: "https://open.spotify.com/search/Meridian", youtube: "https://www.youtube.com/results?search_query=Meridian"
            )
        }
        let here = [song("Opening 2", "Episodes 13–24", "Undercurrent", "Elena Marsh"), song("Ending", "Episodes 1–24", "Low Water", "Jun Ito, Mia Holt")]
        let other = (0 ..< (kind == .worst ? 40 : 1)).map { n in
            song("Opening 1", kind == .worst ? "Episodes 1–3, 5–12, 14, 17–25" : "Episodes 1–12", names[n % names.count], kind == .worst ? names[(n + 1) % names.count] : "The Ferry Crew")
        }
        return [SongSection(heading: "In this season", songs: here), SongSection(heading: "Other songs", songs: other)]
    }

    // MARK: Deleting from the server, which only looks as if

    /// The title whose page was opened last.
    private var opened = "Meridian"
    private var beingDeleted: Set<UInt64> = []

    override func serverDeleteChoices(itemId: String) async throws -> [ServerDelete] {
        try await answer()
        let everyone = "The files are deleted for everyone who uses this server."
        let again = "If Sonarr looks after the series, it may download it again."
        if itemId.hasPrefix("m") {
            return [ServerDelete(id: 0, label: "Movie", question: "Delete \(opened) from the server?", text: "3 versions, 82.5 GB. \(everyone) The movie also leaves Radarr, so it isn't downloaded again.", button: "Delete movie", toType: "")]
        }
        if itemId.hasPrefix("e") {
            return [ServerDelete(id: 0, label: "Episode", question: "Delete \(opened) S2 · E4 from the server?", text: "1.4 GB. \(everyone) \(again)", button: "Delete episode", toType: "")]
        }
        let show = ServerDelete(
            id: 0, label: "Whole series", question: "Delete \(opened) from the server?",
            text: "48 episodes, 61.0 GB. \(everyone) The series also leaves Sonarr, so it isn't downloaded again.", button: "Delete 48 episodes", toType: opened
        )
        return [show] + (1 ... (kind == .worst ? 40 : 4)).map { n in
            ServerDelete(id: UInt64(n), label: "Season \(n)", question: "Delete Season \(n) of \(opened) from the server?", text: "12 episodes, 15.2 GB. \(everyone) \(again)", button: "Delete 12 episodes", toType: "")
        }
    }

    override func deleteFromServer(id: UInt64) throws -> ServerDeleteOffer {
        beingDeleted.insert(id)
        return ServerDeleteOffer(id: id, message: "Deleting \(opened) from the server", seconds: 10)
    }

    override func undoServerDelete(id: UInt64) -> Bool { beingDeleted.remove(id) != nil }

    override func finishServerDelete(id: UInt64, undoSeconds: UInt32) async -> ServerDeleted? {
        try? await Task.sleep(for: .seconds(Int(undoSeconds)))
        guard beingDeleted.remove(id) != nil else { return nil }
        return ServerDeleted(message: "Deleted \(opened) from the server", error: false, gone: nil)
    }

    override func finishServerDeletes(seconds: UInt32) async {}

    private var version: UInt32 = 0
    override func pickVersion(id: String, version: String) async throws {
        try await answer()
        self.version = UInt32(version) ?? 0
    }

    private func versions(film: Bool) -> Versions {
        let files = [("2160p HDR", "4K · Dolby Vision · 62.0 GB"), ("1080p", "8.1 GB · Downloaded"), (kind == .worst ? names[0] : "Director's Cut", "1080p · 12.4 GB")]
        return Versions(
            of: film ? "0" : "e5", episode: film ? "" : "S2 · E5", note: film ? "Plays and downloads this version." : "Plays and downloads this version, in every episode that has it.",
            files: files.enumerated().map { Version(id: "\($0)", name: $1.0, detail: $1.1) }, chosen: version
        )
    }

    var badges: [String] { kind == .empty ? [] : ["4K", "Dolby Vision", "Atmos", "7.1"] }

    func facts(film: Bool, next: Bool = false) -> [Fact] {
        guard kind != .empty else { return [] }
        let languages = "English, Japanese, Spanish, French, German, Italian, Portuguese, Korean, Chinese, Dutch, Swedish, Norwegian"
        let lines = film
            ? [("Released", "15 Sep 2023", ""), ("Studio", kind == .worst ? names[0] : "Low Water Pictures", ""), ("Ratings", "83% from critics", ""), ("Video", "4K · HEVC · Dolby Vision", ""), ("Audio", "English · TrueHD · Atmos · 7.1 (+2 more: Spanish, French)", ""), ("Subtitles", "English, Japanese and 10 more", languages), ("File", "MKV · 24.3 GB", "")]
            : [("Status", "Running · Tuesdays at 21:00", "")] + (next ? [("Next episode", "S3 · E4 · \(names[1]) · Tue 29 Dec", "")] : []) + [("Episodes", "28 episodes across 3 seasons", ""), ("First aired", "2 Apr 2019", ""), ("Network", "HBO", "")]
        return lines.map { Fact(label: $0.0, value: $0.1, safeValue: $0.1.replacing(" · \(names[1])", with: ""), full: $0.2) }
    }

    override func quality(episode: String) async throws -> [String] {
        try await answer()
        return badges
    }

    override func showFacts(id: String) async throws -> [Fact]? {
        try await answer()
        return seerr().connected ? facts(film: false, next: true) : nil
    }

    override func nextAiring(show: String, episode: String?) async throws -> AiringEpisode? {
        try await answer()
        guard kind != .empty else { return nil }
        let now = Int64(Date.now.timeIntervalSince1970)
        if kind == .worst { return AiringEpisode(episode: 1234, airsAt: now + 40 * 60, total: 1250, endsAt: now + 400 * 86400) }
        return AiringEpisode(episode: 8, airsAt: now + 3 * 86400, total: 12, endsAt: now + 31 * 86400)
    }

    override func seasonEnd(show: String) async throws -> String? {
        try await answer()
        return kind == .empty ? nil : "S3 · E8 · Tue 26 Jan"
    }

    override func simklAverage(entry: String) async throws -> String? {
        try await answer()
        return "8.2"
    }

    override func friends(entry: String, scope: String, shown: [String]) async throws -> Friends? {
        try await answer()
        guard kind != .empty else { return Friends(note: "On AniList", people: []) }
        let people = (0 ..< (kind == .worst ? 50 : 4)).map { n in
            let name = kind == .worst ? "\(names[n % names.count]) \(n)" : ["mika", "oriole", "Tomo", "s_ren"][n]
            return Friend(name: name, initials: String(name.prefix(1)), photoUrl: n % 3 == 1 ? nil : "demo:\(n)", url: n == 3 ? "" : "https://anilist.co", standing: ["Watching\n5 of 12", "Completed", "Dropped\n1071 watched", "Planning"][n % 4], score: ["85", "100", "", ""][n % 4])
        }
        return Friends(note: "\(scope.isEmpty ? "On" : "\(scope) on") AniList\(kind == .worst ? " · the latest 50" : "")", people: people)
    }

    override func airingRow(again: Bool) async throws -> HomeRow? {
        try await answer()
        let times = ["In 40 min", "Today 23:30", "Tomorrow 17:00", "Wed 18:30"]
        let cards = (0 ..< (kind == .empty ? 0 : kind == .worst ? 20 : 4)).map { n in
            var card = card(n * 2)
            // Every other one is a show with seasons, from Simkl.
            let episode = kind == .worst ? 1071 + n : n + 3
            card.subtitle = "\(n % 2 == 1 ? "S\(kind == .worst ? 40 : 2) · E" : "Ep ")\(episode) · \(times[n % 4])"
            card.finale = n % 3 == 0
            return card
        }
        return HomeRow(key: "airing", title: "Airing This Week", wide: false, cards: cards)
    }

    override func filmCollection(id: String) async throws -> FilmCollection? {
        try await answer()
        guard kind != .empty, id.hasPrefix("m") else { return nil }
        var own = card(3)
        own.id = id
        let films = [SeerrCard(card: own, stand: .inLibrary), SeerrCard(card: card(5), stand: .inLibrary)] + (0 ..< (kind == .worst ? 30 : 2)).map { seerrCard($0 * 2 + 101, Self.stands[$0 % 6]) }
        return FilmCollection(name: kind == .worst ? names[0] : "The Meridian Collection", note: "2 of \(films.count) in your library", films: films)
    }

    override func trailerFile(id: String) async throws -> String? {
        try await answer()
        return "trailer"
    }

    override func titleExtras(id: String, shown: [Card]) async throws -> TitleExtras? {
        try await answer()
        guard kind != .empty else { return nil }
        let some = [("The missing hour", "Deleted scene · 3 min"), ("Drawing the coast", "Behind the scenes · 32 min"), ("Ada Marsh and Tom Vale", "Interview · 11 min left"), ("Creditless opening", "2 min · Season 1")]
        return TitleExtras(cards: (0 ..< (kind == .worst ? 60 : some.count)).map { n in
            let (title, line) = kind == .worst ? (names[n % names.count], "Behind the scenes · 1 h 48 min · Season 12: \(names[0])") : some[n]
            return Card(
                id: "extra\(n)", kind: "extra", title: title, subtitle: line, safeTitle: title, safeSubtitle: line, imageUrl: n % 4 == 3 && kind == .worst ? nil : "demo:\(n + 3)",
                still: false, progress: n == 2 ? 0.55 : 0, started: n == 2, played: n == 1, unplayed: 0, favourite: false
            )
        })
    }

    override func similar(id: String, shown: [String]) async throws -> [Card] {
        try await answer()
        return kind == .empty ? [] : (20 ..< 32).map { card($0) }
    }

    override func person(id: String) async throws -> Person {
        try await answer()
        let story = "Grew up beside a harbour and still acts like someone who has a ferry to catch. Began on the stage, then turned to film."
        return Person(
            life: kind == .empty ? "" : "Born 14 Mar 1979 (47) · Lisbon, Portugal", overview: kind == .empty ? "" : kind == .worst ? String(repeating: story + " ", count: 8) : story,
            photoUrl: kind == .empty || id == "p1" ? nil : "demo:\(id.dropFirst())", tmdb: 287, known: true, library: kind == .empty ? [] : (0 ..< (kind == .worst ? 200 : 5)).map { card($0) }
        )
    }

    override func personTitles(id: String, name: String, tmdb: UInt64?, from: String?) async throws -> PersonTitles? {
        try await answer()
        guard seerr().connected else { return nil }
        guard kind != .empty else { return PersonTitles(library: [], missing: [], capped: false, note: "Seerr has no match for \(name), so titles to request can't be shown.") }
        let library = (0 ..< (kind == .worst ? 200 : 5)).map { n in
            var card = card(n)
            card.subtitle = "2021 · \(kind == .worst ? names[n % names.count] : "Elena")"
            return card
        }
        let missing = seerr().settings.inLibrary ? (0 ..< (kind == .worst ? 60 : 7)).map { seerrCard($0 + 80, Self.stands[$0 % 6]) } : []
        return PersonTitles(library: library, missing: missing, capped: missing.count == 60, note: "")
    }

    override func episodes(seriesId: String, seasonId: String) async throws -> [Episode] {
        try await answer()
        return (1 ... (kind == .worst ? 300 : 8)).map { n in
            Episode(
                id: "e\(n)", number: "E\(n)", title: names[n % names.count], safeTitle: "Episode \(n)",
                overview: "The ferry runs late, and nobody on the pier will say why. Someone has been in the lighthouse.",
                runtime: "48 min", filler: Self.filler(n), imageUrl: "demo:\(n)", progress: n == 5 ? 0.62 : 0, started: n == 5, played: n < 5, behind: n > 5, apart: false, missing: n == 8
            )
        }
    }

    static func filler(_ n: Int) -> String { [3: "Filler", 6: "Filler", 7: "Recap"][n % 10] ?? "" }

    override func fillerLabels(seriesId _: String, ids _: [String]) async -> [String: String]? { nil }

    override func canUndo(id: UInt64) -> Bool { true }

    override func setPlayed(id: String, played: Bool, undoSeconds: UInt32) async throws -> MarkDone {
        try await answer()
        if played {
            let told = [Told(services: [.simkl], text: "Marked watched"), Told(services: [.aniList], text: "Ep 17")]
            trackingListener?.said(
                message: "\(names[0]): Marked watched on Simkl · Ep 17 on AniList", error: false, group: .sync, about: nil,
                told: ToldOf(title: names[0], told: told)
            )
        }
        return played ? MarkDone(message: "Marked \(names[0]) as watched", error: false, undo: 1 << 32) : MarkDone(message: "", error: false, undo: nil)
    }

    override func marksWaiting() -> [String: WaitingMark] { [:] }

    override func setFavourite(id: String, favourite: Bool) async throws { try await answer() }

    override func markEpisodes(series: String, upTo: String?, played: Bool, undoSeconds: UInt32) async throws -> MarkDone {
        try await answer()
        let state = played ? "watched" : "unwatched"
        return MarkDone(message: upTo == nil ? "Marked \(names[0]) as \(state)" : "Marked 14 episodes as \(state), up to S2 · E6", error: false, undo: 1 << 32)
    }

    override func markPicked(series: String, ids: [String], played: Bool, undoSeconds: UInt32) async throws -> MarkDone {
        try await answer()
        return MarkDone(message: "Marked \(ids.count) episodes as \(played ? "watched" : "unwatched")", error: false, undo: 1 << 32)
    }

    override func markSeasons(series: String, played: Bool, undoSeconds: UInt32) async throws -> MarkDone {
        try await answer()
        return MarkDone(message: "Marked \(names[0]) as \(played ? "watched" : "unwatched")", error: false, undo: 1 << 32)
    }

    override func markSeason(series: String, season: String, played: Bool, undoSeconds: UInt32) async throws -> MarkDone {
        try await answer()
        return MarkDone(message: "Marked Season \(season) as \(played ? "watched" : "unwatched")", error: false, undo: 1 << 32)
    }

    override func rewatch(series: String, title: String, season: RewatchChoice?, undoSeconds: UInt32) async throws -> MarkDone {
        try await answer()
        return MarkDone(message: "Rewatching \(title). Auto-download gets the episodes again", error: false, undo: 1 << 32)
    }

    override func rewatchFilm(id: String) {}

    override func takeUndo(id: UInt64) {}

    override func undoMark(id: UInt64, undoSeconds: UInt32) async throws -> MarkDone {
        try await answer()
        return MarkDone(message: "Put back as it was", error: false, undo: nil)
    }
}
#endif
