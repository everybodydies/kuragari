#if DEBUG
import Foundation
import KuragariKit

/// My list.
nonisolated class DemoLists: DemoTracking, @unchecked Sendable {
    private var listFilters = ListFilters(sort: "updated", descending: true, show: "all", kind: "all", from: "both")
    private let listNames = [("watching", "Watching"), ("planning", "Planning"), ("completed", "Completed"), ("paused", "Paused"), ("dropped", "Dropped")]
    private var listsOpened = false

    var planned: Set<String> = []
    /// Those of AniList's that Seerr was asked for and has.
    var onSeerr: Set<String> = []

    override func setSimklRewatches(on: Bool) throws {
        rewatches = on
        trackingListener?.changed(tracking: tracking())
    }

    override func setAnimeOn(service: TrackingService, on: Bool) throws {
        anime = tracking().anime
        switch service {
        case .simkl: anime.simkl = on
        case .aniList: anime.aniList = on
        case .myAnimeList: anime.myAnimeList = on
        }
        trackingListener?.changed(tracking: tracking())
    }

    override func setAnimeTogether(on: Bool) throws {
        anime.together = on
        trackingListener?.changed(tracking: tracking())
    }

    override func openMyList(again: Bool) async throws {
        try await answer()
        listsOpened = true
    }

    override func setListFilters(filters: ListFilters) { listFilters = filters }

    override func listPlace(entry: String) async throws -> ListPlace {
        try await answer()
        let number = Int(entry.split(separator: ":").last ?? "") ?? 1
        // Seerr lacks some.
        guard number % 5 != 2 else { return ListPlace(library: nil, seerr: nil, url: "https://anilist.co") }
        if onSeerr.insert(entry).inserted { trackingListener?.listsChanged() }
        return ListPlace(library: nil, seerr: seerrCard(number, .missing).card, url: "https://anilist.co")
    }

    override func foundPage(entry: String) async throws -> FoundTitle {
        try await answer()
        return foundPageNow(entry: entry)!
    }

    override func foundPageNow(entry: String) -> FoundTitle? {
        let number = Int(entry.split(separator: ":").last ?? "") ?? 1
        let onAniList = entry.hasPrefix("al:")
        let story = "A lighthouse keeper's log turns up in a second-hand shop, with entries for days that haven't happened yet."
        var main = listCard(number, here: false, found: true)
        main.entry = entry
        main.canPlan = !planned.contains(entry)
        let bare = kind == .empty
        let hard = kind == .worst
        let face = { (n: Int) -> Face in
            let name = self.names[n % self.names.count]
            return Face(id: "", name: name, role: n % 4 == 3 ? "" : "Mia Holt", initials: String(name.prefix(1)), photoUrl: n % 3 == 1 ? nil : "demo:\(n)")
        }
        let genres = bare ? [] : hard ? ["Action", "Adventure", "Comedy", "Drama", "Ecchi", "Fantasy", "Horror", "Mahou Shoujo", "Mecha", "Music", "Mystery"] : ["Drama", "Mystery"]
        return FoundTitle(
            main: main, film: entry.hasPrefix("sk:movie:"), meta: bare ? "" : "2026 · TV · Airing · \(hard ? "1234" : "12") episodes · ★ \(onAniList ? "84" : "8.4")",
            genres: genres.joined(separator: ", "),
            genreLinks: genres.map { CatalogueLink(title: $0, service: onAniList ? "AniList" : "Simkl", key: "genre:\($0)") },
            overview: bare ? "" : hard ? String(repeating: story + " ", count: 8) : story, backdropUrl: bare ? nil : "demo:\(number)",
            cast: onAniList && !bare ? (1 ... (hard ? 18 : 6)).map(face) : [],
            trailerUrl: bare ? nil : "https://www.youtube.com/watch?v=abc",
            streams: onAniList && !bare ? [StreamPlace(name: "Crunchyroll", url: "https://www.crunchyroll.com"), StreamPlace(name: "Netflix", url: "https://www.netflix.com")] : [], streamsLine: onAniList && !bare ? "On Crunchyroll and Netflix" : "",
            facts: factsWith(facts: facts(film: false), basedOn: onAniList && !bare ? madeFrom : nil), basedOn: onAniList && !bare ? madeFrom : nil, next: onAniList && !bare ? AiringEpisode(episode: hard ? 1234 : 8, airsAt: Int64(Date.now.timeIntervalSince1970) + 3 * 86400, total: hard ? 1250 : 12, endsAt: Int64(Date.now.timeIntervalSince1970) + (hard ? 400 : 31) * 86400) : nil,
            related: bare ? [] : (0 ..< (hard ? 20 : 3)).map { foundCard($0 + 80) }, more: bare ? [] : (0 ..< 12).map { foundCard($0 + 120) },
            note: hard ? "AniList splits this series into parts. This is the one you're at." : "", again: nil
        )
    }

    override func foundStandings(entry: String, shown _: [Standing]) async throws -> EntryStandings {
        try await answer()
        guard entry.hasPrefix("al:") else { return EntryStandings(standings: [Standing(service: "Simkl", state: "none", label: "Not on your list", score: "", url: "https://simkl.com", entry: entry, scope: "")], again: nil) }
        let isPlanned = planned.contains(entry)
        let standings = ["AniList", "Simkl"].map { service in
            Standing(service: service, state: isPlanned ? "planned" : "none", label: isPlanned ? "Planning" : "Not on your list", score: "", url: "https://anilist.co", entry: service == "Simkl" ? "sk:anime:1" : entry, scope: "")
        }
        return EntryStandings(standings: standings, again: nil)
    }

    override func editEntry(id: String, title: String) async throws -> ListEditor {
        try await answer()
        return DemoEditor(hard: kind == .worst, name: names[0], simkl: id.hasPrefix("sk:"))
    }

    /// `found`: in a catalogue, on no list.
    func listCard(_ n: Int, here: Bool, found: Bool = false) -> ListCard {
        var card = card(n)
        let onAniList = n % 3 == 1
        if !here {
            card.id = onAniList ? "al:\(n)" : n % 2 == 0 ? "tv:\(n)" : "movie:\(n)"
            card.kind = onAniList ? "anime" : "request"
            if onSeerr.contains("al:\(n)") { (card.id, card.kind) = (n % 2 == 0 ? "tv:\(n)" : "movie:\(n)", "request") }
        }
        card.subtitle = here ? "S2 · Ep 5 of 12" : kind == .worst ? "Rewatching · Watched 1071 of 1234" : "Watched 4 of 12"
        if found { card.subtitle = onAniList ? "TV · 2026" : n % 2 == 0 ? "Series · 2026" : "Movie · 2026" }
        card.unplayed = 0
        card.played = false
        card.progress = here && !found ? 0.42 : 0
        card.favourite = false
        return ListCard(
            entry: "\(onAniList ? "al" : "sk"):\(n)", card: card, service: onAniList ? "AniList" : "Simkl", url: onAniList ? "https://anilist.co/anime/1" : "https://simkl.com/tv/1",
            average: n % 5 == 4 ? "" : onAniList ? (kind == .worst ? "100" : "84") : "8.4", score: found || n % 3 == 2 ? "" : onAniList ? (kind == .worst ? "100" : "90") : "9",
            canPlan: found && !planned.contains("\(onAniList ? "al" : "sk"):\(n)")
        )
    }

    /// Every fourth is in the library.
    func foundCard(_ n: Int) -> ListCard { listCard(n, here: n % 4 == 0, found: true) }

    override func myList(open: String?) -> MyList? {
        guard listsOpened, tracking().simkl.connected else { return nil }
        let counts: [String: UInt32] = ["watching": 14, "planning": 9, "completed": kind == .worst ? 2412 : 5, "paused": 2, "dropped": 1]
        let tabs = listNames.map { ListTab(key: $0.0, name: $0.1, count: counts[$0.0] ?? 0) }
        guard let tab = tabs.first(where: { $0.key == open }) ?? tabs.first else { return nil }
        let half = Int(tab.count) / 2
        // One kind of title leaves nothing, to see that too.
        let some = listFilters.kind != "movie"
        return MyList(
            lists: tabs, open: tab.key,
            inLibrary: some && listFilters.show != "missing" ? (0 ..< half).map { listCard($0, here: true) } : [],
            missing: some && listFilters.show != "have" ? (half ..< Int(tab.count)).map { listCard($0, here: false) } : [],
            total: tab.count, summary: "\(kind == .worst ? names[3] : "mika") on AniList and Simkl · \(half) of \(tab.count) in your library",
            note: kind == .worst ? "Couldn't refresh your AniList titles. They are from 21:04. AniList is busy right now. Kuragari keeps trying." : "",
            filters: listFilters, both: true
        )
    }
}

/// `hard`: AniList is down, the names are long, and a save is refused.
private nonisolated final class DemoEditor: ListEditor, @unchecked Sendable {
    private let hard: Bool
    private let simkl: Bool
    private let start: EntryPage
    /// What was typed when a save was refused.
    private var refused: EntryForm?
    private var same = false

    init(hard: Bool, name: String, simkl: Bool) {
        self.hard = hard
        self.simkl = simkl
        let lists = [
            ("watching", "Watching"), ("planning", "Planning"), ("completed", "Completed"), ("rewatching", "Rewatching"),
            ("paused", simkl ? "On hold" : "Paused"), ("dropped", "Dropped"),
        ].filter { !simkl || $0.0 != "rewatching" }
        let notes = hard ? String(repeating: "Watch the film first. ", count: simkl ? 8 : 20) : ""
        start = EntryPage(
            title: "\(name) Season 2", service: simkl ? "Simkl" : "AniList", services: simkl ? "Simkl" : "AniList, MyAnimeList and Simkl", facts: hard ? "TV Short · 1234 episodes" : "TV · 12 episodes",
            url: simkl ? "https://simkl.com" : "https://anilist.co",
            stands: simkl ? [] : [
                Standing(service: "AniList", state: "watching", label: hard ? "Watching · 1071 of 1234" : "Watching · 5 of 12", score: "84", url: "https://anilist.co", entry: "", scope: ""),
                Standing(service: "MyAnimeList", state: "watching", label: hard ? "Watching · 1071 of 1234" : "Watching · 5 of 12", score: "8", url: "https://myanimelist.net", entry: "", scope: ""),
                Standing(service: "Simkl", state: "paused", label: "On hold · 3 of 12", score: "8", url: "https://simkl.com", entry: "", scope: ""),
            ],
            form: EntryForm(status: "watching", score: simkl ? 80 : 84, progress: hard ? 1071 : 5, repeat: 0, started: hard ? "2026-10" : "2026-10-03", finished: "", notes: notes),
            statuses: lists.map { EntryStatus(key: $0.0, name: $0.1) }, total: hard ? 1234 : 12, movie: false, listed: true, partial: false,
            note: hard ? "\(simkl ? "Simkl" : "AniList") isn't answering, so this is what Kuragari last knew. What you save goes there when it's back." : "",
            noteLimit: simkl ? 140 : nil, both: !simkl, differing: simkl ? "" : hard ? "MyAnimeList and Simkl" : "Simkl", differingListed: !simkl, goesAlong: !simkl,
            removal: simkl
                ? "Take it off your list? Your score, notes and watch history go with it."
                : "Take it off all three lists? Your scores, dates and notes go with it, and Simkl deletes its watch history too."
        )
        super.init(noHandle: NoHandle())
    }

    required init(unsafeFromHandle handle: UInt64) { fatalError("a demo has no handle") }

    override func page() -> EntryPage {
        var now = start
        if let refused { now.form = refused }
        return now
    }
    override func pick(form: EntryForm, status: String) -> EntryForm {
        var new = form
        new.status = status
        if status == "completed" { (new.progress, new.finished) = (start.total, "2026-12-23") }
        return new
    }
    override func line(form: EntryForm) -> String {
        simkl ? "" : isChanged(form: form) || same ? "When you save, MyAnimeList changes too.\nWhen you save, Simkl changes from On hold · 3 of 12 to Watching · \(form.progress) of 12." : "Simkl has it as On hold · 3 of 12."
    }
    override func canSave(form: EntryForm) -> Bool { isChanged(form: form) || same }
    override func isChanged(form: EntryForm) -> Bool { form != start.form }
    override func showsFinished(status: String) -> Bool { !simkl || status == "completed" }
    override func setSame(same: Bool) { self.same = same }
    override func save(form: EntryForm) async throws {
        try? await Task.sleep(for: .seconds(1))
        if hard {
            refused = form
            throw KuragariError.Failed(message: "Simkl takes at most 5 line breaks in a note, and no more than 2 in a row.", offline: false, again: nil)
        }
    }
    override func remove(form: EntryForm) async throws { try? await Task.sleep(for: .seconds(1)) }
}
#endif
