#if DEBUG
import Foundation
import KuragariKit

/// Seerr.
nonisolated class DemoSeerr: DemoDiscover, @unchecked Sendable {
    private var seerrListener: SeerrListener?
    private var seerrState: Seerr?
    private var onlyMine = false
    private var deleted: Set<UInt64> = []
    private var approved: Set<UInt64> = []
    private var undoing: (offer: UInt64, id: String)?

    override func startSeerr(listener: SeerrListener) throws {
        seerrListener = listener
        guard ProcessInfo.processInfo.arguments.contains("-demo-season") else { return }
        listener.seasonOffered(offer: SeasonOffer(
            show: 50, season: 3, title: "Request Season 3 of \(names[kind == .worst ? 3 : 0])?", what: "2 episodes left in Season 2",
            posterUrl: kind == .worst ? nil : "demo:3"
        ))
    }
    override func undoLasts(seconds: UInt32) {}
    override func answerSeason(show: Int32, season: UInt32, yes: Bool) {
        seerrListener?.seasonOffered(offer: nil)
        if yes { try? requestTitle(id: "tv:\(show)", title: "\(names[0]) Season \(season)", seasons: [season], quality: nil, undoSeconds: 6, entry: nil) }
    }
    override func leaveSeasonOpen(show: Int32, season: UInt32) { seerrListener?.seasonOffered(offer: nil) }
    override func resumeSeerr() {}
    override func finishSeerr(seconds: UInt32) async {}

    override func seerr() -> Seerr {
        if let seerrState { return seerrState }
        let on = !ownApps && kind != .empty
        return Seerr(
            connected: on, busy: false,
            label: on ? isAway("Seerr") ?? "Connected to requests.example.com as \(kind == .worst ? names[3] : "mika") · Seerr 2.7.3" : "Not connected",
            address: "", settings: SeerrSettings(inSearch: true, inLibrary: true, seasons: 1, nextSeason: 1, nextSeasonBefore: 2), requested: [], changes: 0, sent: 0
        )
    }

    override func seerrWaiting() async throws -> UInt32 { 3 }

    private func change(_ change: (inout Seerr) -> Void) {
        var state = seerr()
        change(&state)
        seerrState = state
        seerrListener?.changed(seerr: state)
    }

    override func connectSeerr(address: String, apiKey: String) {
        change { $0.label = "Seerr rejected the API key: You do not have permission to access this endpoint" }
    }

    override func disconnectSeerr() {
        change {
            $0.connected = false
            $0.label = "Not connected"
        }
    }

    override func setSeerrSettings(settings: SeerrSettings) throws { change { $0.settings = settings } }

    override func seerrRows() async throws -> SeerrRows {
        try await answer()
        let rows = [("trending", "Trending"), ("popular", "Popular"), ("soon", "Coming Soon")].enumerated().map { at, row in
            var cards = (0 ..< 12).map { seerrCard($0 + at * 20, Self.stands[$0 % 6]) }
            cards.insert(SeerrCard(card: card(at + 3), stand: .inLibrary), at: 1)
            return SeerrRow(key: "seerr:\(row.0)", title: row.1, cards: cards)
        }
        return SeerrRows(rows: rows)
    }

    /// "hidden" finds only a title that the library has too, "cour 2" has also
    /// others, for the show.
    override func searchSeerr(text: String) async throws -> SeerrFound {
        try await answer()
        if text == "none" { return SeerrFound(cards: []) }
        let there = (try? await search(text: text))?.first { $0.kind != "episode" }
        var hidden = seerrCard(60, .inLibrary)
        hidden.libraryIds = there.map { [$0.id] } ?? []
        let others = text == "hidden" ? [] : (0 ..< 7).map { seerrCard($0 + 40, Self.stands[$0 % 6]) }
        return SeerrFound(cards: [hidden] + others, note: text.hasSuffix("cour 2") ? "Nothing on Seerr for “\(text)”. This is what it has for “\(text.dropLast(7))”." : "")
    }

    override func entryStandings(entries: [String], film: Bool, shown _: [Standing]) async throws -> EntryStandings {
        try await answer()
        return EntryStandings(standings: [Standing(service: "AniList", state: "completed", label: film ? "Completed" : "Season 1 · Completed", score: "85", url: "https://anilist.co", entry: entries[0], scope: film ? "" : "Season 1")], again: nil)
    }

    override func seerrPages(id: String) async throws -> [SeerrPage] {
        try await answer()
        return [SeerrPage(service: "AniList", url: "https://anilist.co", entry: "al:1"), SeerrPage(service: "Simkl", url: "https://simkl.com", entry: nil)]
    }

    override func seerrWebPage(id: String) async throws -> String? {
        try await answer()
        return "https://seerr.dev"
    }

    override func seerrTitle(id: String, region: String, entry: String?) async throws -> SeerrTitle {
        try await answer()
        let number = Int(id.drop { !$0.isNumber }) ?? 0
        let film = id.hasPrefix("movie")
        let story = "A lighthouse keeper's log turns up in a second-hand shop, with entries for days that haven't happened yet."
        let qualities = ["Seerr's default", "HD-1080p", kind == .worst ? names[0] : "Ultra-HD"].enumerated().map { SeerrQuality(label: $1, server: 1, profile: UInt64($0)) }
        // The one search hides.
        let stand = number == 60 ? .inLibrary : Self.stands[number % 20 % 6]
        let partial = stand == .partial
        let seasons = film ? [] : (1 ... (kind == .worst ? 40 : 4)).map { n -> SeerrSeason in
            let here = stand == .inLibrary || partial && n < 3
            // The request for it below.
            let asked = partial && n == 3 && !deleted.contains(2)
            return SeerrSeason(
                number: UInt32(n), name: "Season \(n)", detail: "\(n + 6) episodes · \(2018 + n)", status: here ? "In library" : asked ? approved.contains(2) ? "On its way" : "Failed" : "",
                stand: here ? .inLibrary : asked ? approved.contains(2) ? .onItsWay : .requested : .missing, canRequest: !here && !asked, ticked: n == (partial ? 4 : entry != nil ? 3 : 1)
            )
        }
        var rows = seasons.map { SeerrWindowRow(season: $0.canRequest ? $0.number : nil, name: $0.name, detail: $0.detail, status: $0.status, failed: $0.status == "Failed", request: nil) }
        // Requests with each kind of button, unless they were deleted.
        let asked = [(film && stand == .requested ? "Requested" : "In library", "by you", false, false), ("Waiting", "by \(kind == .worst ? names[3] : "Sam")", !approved.contains(1), false), ("Failed", "by Mia", false, true)]
        for (n, (status, by, waits, failed)) in asked.enumerated() where !deleted.contains(UInt64(n)) && (film ? stand == .inLibrary || stand == .requested && n == 0 : partial) {
            let request = SeerrWindowRequest(id: UInt64(n), canAnswer: waits, canRetry: failed && !approved.contains(UInt64(n)), canDelete: true, deleteNote: "Delete this request? Its files stay on the server.")
            let row = SeerrWindowRow(season: nil, name: film ? "Requested \(by)" : "Season \(n + 1)", detail: film ? "" : by, status: approved.contains(UInt64(n)) ? "On its way" : status, failed: failed && !approved.contains(UInt64(n)), request: request)
            if film { rows.append(row) } else { rows[n] = row }
        }
        return SeerrTitle(
            id: id, title: names[number % names.count], meta: film ? "2025 · 1 h 52 min · ★ 7.9 · Drama" : "2024 · 4 seasons · ★ 8.4 · Drama, Mystery", year: film ? "2025" : "2024",
            genres: film ? "Drama" : "Drama, Mystery", basedOn: number % 3 == 0 ? BasedOn(icon: "game", kind: "Video game", score: "", said: "Based on a video game", line: "Video game") : nil,
            overview: kind == .worst ? String(repeating: story + " ", count: 8) : story, posterUrl: "demo:\(number)", backdropUrl: "demo:\(number)", cast: (1 ... 9).map { n in
                let name = names[n % names.count]
                return Face(id: "", name: name, role: n % 4 == 3 ? "" : "Captain Reyes", initials: String(name.prefix(1)), photoUrl: n % 3 == 1 ? nil : "demo:\(n)")
            },
            trailerUrl: number % 4 == 3 ? nil : "https://www.youtube.com", streams: number % 3 == 2 ? "" : kind == .worst ? "On Paramount Plus Apple TV Channel, Amazon Prime Video with Ads and 14 more" : "On Netflix and Disney Plus",
            stand: stand, ownStand: film || entry?.hasPrefix("al:") != true ? nil : stand == .requested ? .requested : .missing,
            libraryId: partial || stand == .inLibrary ? "s\(number)" : nil, canRequest: film ? stand == .missing : stand != .inLibrary, note: entry == nil || film ? "" : "Cour 2 belongs to Season 3 on Seerr, which can only be requested as a whole.", seasons: seasons, rows: rows,
            qualities: qualities, qualityNote: "Usually HD-1080p."
        )
    }

    override func libraryOnSeerr(itemId: String) async throws -> LibraryOnSeerr? {
        try await answer()
        if itemId.hasPrefix("m") { return LibraryOnSeerr(id: "movie:60", missing: "", waiting: "") }
        return LibraryOnSeerr(id: "tv:4", missing: seerr().settings.inLibrary ? "Request 2 missing seasons" : "", waiting: "1 waiting")
    }

    override func requestTitle(id: String, title: String, seasons: [UInt32], quality: SeerrQuality?, undoSeconds: UInt32, entry: String?) throws {
        let offer = (undoing?.offer ?? 0) + 1
        undoing = (offer, id)
        change { $0.requested.append(id) }
        seerrListener?.said(message: "Requested \(title)", error: false, offer: SeerrOffer(id: offer, label: "Undo"), group: nil)
    }

    override func takeOffer(id: UInt64) {
        guard let undoing, undoing.offer == id else { return }
        change { state in state.requested.removeAll { $0 == undoing.id } }
        seerrListener?.said(message: "It won't be requested", error: false, offer: nil, group: nil)
    }

    override func loadSeerrRequests(more: Bool) async throws {
        try await answer()
        seerrListener?.requestsChanged()
    }

    override func seerrRequests() -> SeerrRequests {
        let states = [
            ("waiting", "Waiting for approval"), ("downloading", "Downloading · 62%"), ("failed", "Failed: Seerr couldn't send it to Radarr"),
            ("partial", "Partly in library · 1 of 3 seasons"), ("approved", "Approved"), ("available", "In library"), ("declined", "Declined"),
        ]
        let rows = (0 ..< (kind == .worst ? 60 : 9)).filter { !onlyMine || $0 % 3 == 0 }.map { n in
            let (status, text) = states[n % states.count]
            return SeerrRequest(
                id: UInt64(n), titleId: n % 2 == 0 ? "tv:\(n)" : "movie:\(n)", title: names[n % names.count], kind: n % 2 == 0 ? "series" : "movie",
                meta: n % 2 == 0 ? "2024 · Seasons 1 to 4 · Requested 3 days ago · by \(kind == .worst ? names[3] : "Mia")" : "2025 · Requested today",
                posterUrl: "demo:\(n)", status: status, statusText: text, progress: status == "downloading" ? 0.62 : nil,
                canAnswer: status == "waiting", canRetry: status == "failed", canDelete: true,
                deleteNote: "Delete this request? Sonarr keeps the title, so it can still download.", busy: false
            )
        }
        return SeerrRequests(rows: rows.filter { !deleted.contains($0.id) }, loaded: true, hasMore: false, total: UInt32(rows.count), onlyMine: onlyMine, hasOthers: true)
    }

    override func showMyRequests(onlyMine: Bool) {
        self.onlyMine = onlyMine
        seerrListener?.requestsChanged()
    }

    override func changeRequest(id: UInt64, change: RequestChange) async {
        if change == .delete { deleted.insert(id) }
        seerrListener?.requestsChanged()
        seerrListener?.said(message: change == .delete ? "Deleted the request" : "Done", error: false, offer: nil, group: .requests)
    }

    override func changeTitleRequest(titleId: String, name: String, id: UInt64, change: RequestChange) async {
        try? await Task.sleep(for: .milliseconds(400))
        if change == .approve || change == .retry { approved.insert(id) } else { deleted.insert(id) }
        seerrListener?.said(message: change == .approve ? "Approved \(name)" : "Done", error: false, offer: nil, group: .requests)
    }

    override func requestedItem(id: UInt64) async -> String? {
        try? await Task.sleep(for: .milliseconds(400))
        return id % 7 == 5 ? "m\(id)" : nil
    }
}
#endif
