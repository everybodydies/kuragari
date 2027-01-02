#if DEBUG
import Foundation
import KuragariKit

/// Downloads, and what works without a server.
nonisolated class DemoDownloads: DemoPlayer, @unchecked Sendable {
    /// How often the running ones have moved on.
    private var downloadSteps = 0

    override func startDownloads(folder: String, transfers: Transfers, listener: DownloadsListener) throws {
        guard ProcessInfo.processInfo.arguments.contains("-demo-downloads") else { return }
        Task { @MainActor in
            while true {
                try? await Task.sleep(for: .milliseconds(500))
                downloadSteps += 1
                listener.progressed()
            }
        }
    }
    override func transfersFound(ids: [String]) {}
    override func connectionChanged(link: Link) {}
    override func wakeDownloads() {}
    override func leaveDownloads() async {}
    override func pauseDownloads(ids: [String]) {}
    override func resumeDownloads(ids: [String]) {}
    override func removeDownloads(ids: [String]) {}
    override func undoDelete(batch: UInt64) { deletedDownloads[batch] = nil }
    override func finishDelete(batch: UInt64) {}
    override func downloadSettings() -> DownloadSettings { downloadSettingsNow }
    override func setDownloadSettings(settings: DownloadSettings) throws { downloadSettingsNow = settings }
    override func checkDownloads() async {}
    override func progressWaits() -> Bool { false }
    override func showDownloads(key: String) -> ShowDownloads {
        rules[key] ?? ShowDownloads(key: key, title: "", next: isListed(key) ? nil : 0, onList: isListed(key), afterWatching: nil, quality: nil, problem: "")
    }
    override func autoDownloads() -> [ShowDownloads] { rules.values.filter { rule in rule.next.map { $0 > 0 || isListed(rule.key) } ?? !isListed(rule.key) }.sorted { $0.key < $1.key } }
    override func setAutoDownload(key: String, title: String, next: UInt32?) throws -> String {
        change(key, title) { $0.next = next }
        let watched = switch showDownloads(key: key).afterWatching ?? downloadSettingsNow.afterWatching {
        case .keep: "are kept"
        case .rightAway: "are deleted right away"
        case .afterDays, .afterHours, .keepLast: "are deleted later"
        }
        if next == nil, isListed(key) { return "\(title) auto-downloads with your Watching list, as in Settings" }
        let next = next ?? downloadSettingsNow.watchingPerShow
        return next == 0 ? "" : "Keeping the next \(next) unwatched episodes of \(title) downloaded. Watched episodes \(watched)."
    }
    override func setShowQuality(key: String, title: String, quality: UInt32?) throws { change(key, title) { $0.quality = quality } }
    override func setShowAfterWatching(key: String, title: String, after: AfterWatching?) throws { change(key, title) { $0.afterWatching = after } }
    override func cleanupQuestion(show: String?, after: AfterWatching?) -> String? {
        after == .rightAway ? "This deletes 3 watched downloads (4.2 GB) now." : nil
    }

    // Nothing is transferred, so no file arrives.
    override func transferProgress(id: String, bytes: UInt64, total: UInt64?) {}
    override func transferEnded(id: String, end: TransferEnd) -> Bool { false }

    private var downloadSettingsNow = DownloadSettings(
        notOnCellular: true, quality: 0, limitGb: 0, atOnce: 2, afterWatching: .keep, deleteWhenRated: true, stopAutoOnDelete: true,
        autoWatching: false, watchingPerShow: 3, watchingTotal: 20, watchingNextSeason: true, autoWatchingSimkl: false, autoWatchingMal: false
    )
    private var downloadFilters = DownloadFilters(sort: .added, descending: true, seen: nil, auto: nil)
    private var isAnswered = false
    private func isListed(_ key: String) -> Bool { downloadSettingsNow.watchesList && ["s0", "s2", "s4"].contains(key) }
    override func watchingStatus(service: TrackingService) -> String { "3 series on your \(service.name) list are in your library." }
    override func watchingTotalStatus() -> String { "7 of \(downloadSettingsNow.watchingTotal) unwatched episodes downloaded or waiting." }
    override func ratedQuestion() -> String? {
        "Series and seasons you've already completed and rated lose their downloads now. This can't be undone."
    }
    override func finishedQuestion() -> FinishedQuestion? {
        guard kind != .empty, downloadSettingsNow.deleteWhenRated, !isAnswered else { return nil }
        return FinishedQuestion(
            key: "s6", title: "Finished with season 2 of \(names[6 % names.count])?",
            text: "The 6 watched episodes take up 8.1 GB.\nAuto-download stays on.", count: 6
        )
    }
    override func answerFinished(question: FinishedQuestion, delete: Bool) -> Deleted? {
        isAnswered = true
        return delete ? deleteDownloads(ids: ["c6"], shows: true) : nil
    }
    override func setDownloadFilters(filters: DownloadFilters) { downloadFilters = filters }

    private var changedRules: [String: ShowDownloads] = [:]
    private var rules: [String: ShowDownloads] {
        (kind == .empty ? [:] : firstRules).merging(changedRules) { $1 }
    }
    private var firstRules: [String: ShowDownloads] { [
        "s0": ShowDownloads(key: "s0", title: names[0], next: 3, onList: isListed("s0"), afterWatching: .rightAway, quality: nil, problem: ""),
        "s4": ShowDownloads(key: "s4", title: names[4], next: 1, onList: isListed("s4"), afterWatching: nil, quality: 4, problem: "the server no longer has this series"),
    ] }

    private func change(_ key: String, _ title: String, _ change: (inout ShowDownloads) -> Void) {
        var rule = showDownloads(key: key)
        rule.title = title
        change(&rule)
        changedRules[key] = rule
    }
    override func deleteDownloads(ids: [String], shows: Bool) -> Deleted? {
        // A list that keeps a row after its swipe to delete can crash.
        let batch = (deletedDownloads.keys.max() ?? 0) + 1
        deletedDownloads[batch] = ids
        return Deleted(message: ids.count == 1 ? "Deleted \(names[0])" : "Deleted \(ids.count) downloads", batch: batch)
    }
    override func download(id: String) async throws -> Added { Added(message: "Downloading \(names[0])", ids: [id]) }
    override func downloadEpisodes(seriesId: String, seasonId: String, ids: [String]) async throws -> Added {
        Added(message: "Downloading \(ids.count) episodes of Season 2", ids: ids)
    }
    override func downloadOption(option: DownloadOption) throws -> Added { Added(message: "Downloading 8 episodes of \(option.name)", ids: ["e1"]) }
    override func downloadOptionsNow(seriesId: String) -> [DownloadOption]? { nil }

    override func downloadOptions(seriesId: String) async throws -> [DownloadOption] {
        try await answer()
        let seasons = (1 ... (kind == .worst ? 40 : 4)).map {
            DownloadOption(name: "Season \($0)", note: $0 == 1 ? "Downloaded" : "8 episodes", left: $0 == 1 ? 0 : 8, ids: ["e\($0)"])
        }
        return [DownloadOption(name: "All seasons", note: "24 more episodes", left: 24, ids: ["e1"])] + seasons
    }

    /// What was deleted, by batch. Only the screens ask, on the main thread.
    private var deletedDownloads: [UInt64: [String]] = [:]
    private func isHere(_ id: String) -> Bool { !deletedDownloads.values.contains { $0.contains(id) } }

    private static let states: [(String, Float, String)] = [
        ("done", 1, "1.4 GB"), ("downloading", 0.4, "512 MB of 1.3 GB · 10 MB/s · 2 min left"), ("queued", 0, "Waiting"),
        ("paused", 0.7, "Paused · 900 MB of 1.3 GB"), ("failed", 0, "The server doesn't have this file any more"), ("no-space", 0, "Waiting for space · 1.4 GB"),
    ]

    private func state(_ n: Int) -> (String, Float, String) {
        // One film is there too, or none of them could have a newer file.
        var state = Self.states[n == 7 ? 0 : n % Self.states.count]
        if state.0 == "downloading", downloadSteps > 0 {
            let done = (40 + downloadSteps) % 100
            (state.1, state.2) = (Float(done) / 100, "\(done * 13) MB of 1.3 GB · 10 MB/s · 2 min left")
        }
        return state
    }

    /// Which of `states` those of a show are in. The server lists the eighth
    /// without a file, and no longer has the ninth.
    private static let episodeStates = [1: 0, 2: 3, 3: 4, 4: 0, 5: 0, 6: 1, 7: 2, 9: 0]
    private var downloadedEpisodes: [Int] { Self.episodeStates.keys.sorted().filter { isHere("e\($0)") } }

    private func mark(_ n: Int) -> DownloadMark {
        let state = state(n)
        return DownloadMark(state: state.0, progress: state.1, status: state.2, newer: state.0 == "done" && hasNewer ? "Newer file on the server · 3.1 GB" : "", unsynced: state.0 == "done")
    }

    /// Until one of them is downloaded again.
    private var hasNewer: Bool { kind != .offline && !isAgain }
    private var isAgain = false
    override func downloadAgain(ids: [String]) async throws -> Said? {
        isAgain = true
        return Said(message: "Downloading \(names[0]) again", group: .downloads)
    }

    private func downloadCard(_ n: Int) -> DownloadCard {
        let series = n % 2 == 0
        let (state, progress, status) = state(n)
        let done = state == "done"
        return DownloadCard(
            key: "\(series ? "s" : "m")\(n)", series: series, title: names[n % names.count],
            subtitle: series ? (done ? "6 episodes · 8.1 GB" : "3 of 6 episodes") : done ? "2023 · 1.4 GB" : status,
            imageUrl: kind == .worst && n % 3 == 2 ? nil : "demo:\(n)", logoUrl: logo(n), state: done ? "" : state, progress: progress,
            watched: series ? 0 : 0.3, played: n == 6, unwatched: 3, next: series ? showDownloads(key: "s\(n)").next ?? downloadSettingsNow.watchingPerShow : 0, ids: ["c\(n)"],
            canPause: ["downloading", "queued", "no-space"].contains(state), canResume: ["paused", "failed"].contains(state),
            playId: series || done ? "e5" : nil, playLabel: series ? "Resume S1 · E5" : "Play", size: series ? "6 episodes (8.1 GB)" : "1.4 GB",
            newer: !hasNewer ? "" : series ? (n == 0 ? "2 newer files" : "") : done ? "Newer file · 3.1 GB" : "",
            unsynced: !series && done, started: series || done, markable: ["c\(n)"], unmarks: n == 6,
            watchedIds: series && done && n != 6 && isHere("w\(n)") ? ["w\(n)"] : [], favourite: kind == .offline ? nil : n % 3 == 0
        )
    }

    override func downloads(free: UInt64?) -> DownloadsPage {
        guard kind != .empty else {
            return DownloadsPage(shows: [], films: [], filters: downloadFilters, hiding: false, summary: "", waiting: "", unreadable: false, auto: false, marks: [:])
        }
        let all = (0 ..< (kind == .worst ? 60 : 8)).map(downloadCard).filter { isHere($0.ids[0]) && isHere($0.key) }
        var cards = all.filter { card in
            let seen: DownloadSeen = card.played ? .watched : card.watched > 0 ? .progress : .unwatched
            return downloadFilters.seen ?? seen == seen && downloadFilters.auto ?? (card.next > 0) == (card.next > 0)
        }
        if downloadFilters.sort == .title { cards.sort { $0.title < $1.title } }
        if downloadFilters.sort == .title ? downloadFilters.descending : !downloadFilters.descending { cards.reverse() }
        return DownloadsPage(
            shows: cards.filter(\.series), films: cards.filter { !$0.series }, filters: downloadFilters, hiding: cards.count < all.count, summary: "38.2 GB of 50 GB used · 12.4 GB free",
            waiting: kind == .offline || kind == .worst ? "Waiting for Wi-Fi" : "", unreadable: kind == .worst, auto: true,
            marks: Dictionary(uniqueKeysWithValues: (0 ..< 8).filter { isHere("m\($0)") }.map { ("m\($0)", mark($0)) } + downloadedEpisodes.map { ("e\($0)", mark(Self.episodeStates[$0] ?? 0)) })
        )
    }

    override func knowFavourites() async throws {}

    override func playsHere(id: String) -> Bool {
        id.hasPrefix("s") || downloads(free: nil).marks[id]?.isHere == true
    }

    override func serverIsAway() -> Bool { kind == .offline }

    override func watchReach(listener: ReachListener) {
        listener.changed(away: isAway ? [.jellyfin, .seerr, .simkl, .aniList, .myAnimeList] : [], online: kind != .offline)
    }

    override func lookAgain() {}

    /// Slow, with what was seen before: silent from the start.
    override func playsWithoutServer() -> Bool { kind == .slow && ProcessInfo.processInfo.arguments.contains("-demo-seen") }

    override func downloadedHome() -> [HomeRow] {
        let cards = kind == .empty ? [] : (0 ..< (kind == .worst ? 30 : 6)).filter { isHere("c\($0)") }.map { card($0) }
        let rows = [("downloads:shows", "Downloaded Series", cards.filter { $0.kind == "series" }), ("downloads:movies", "Downloaded Movies", cards.filter { $0.kind == "movie" })]
        let begun = cards.isEmpty ? [] : [card(0, wide: true), card(3, wide: true)]
        return ([HomeRow(key: "continue", title: "Continue Watching", wide: true, cards: begun)] + rows.map { HomeRow(key: $0.0, title: $0.1, wide: false, cards: $0.2) }).filter { !$0.cards.isEmpty }
    }

    override func searchDownloads(text: String) -> [Card] {
        downloadedHome().filter { !$0.wide }.flatMap(\.cards).filter { $0.title.localizedCaseInsensitiveContains(text) }
    }

    override func downloadedTitle(id: String) -> DownloadedTitle? {
        let number = Int(id.drop { !$0.isNumber }) ?? 0
        guard kind != .empty, isHere("c\(number)") else { return nil }
        let film = id.hasPrefix("m")
        let story = "A coastal town that the maps forgot, a ferry crew that never quite gets paid, and a radio station that broadcasts to no one."
        return DownloadedTitle(
            key: "\(film ? "m" : "s")\(number)", series: !film, season: id.hasPrefix("x") ? 2 : nil,
            opened: id.hasPrefix("x") ? id : nil, openedPlayed: false, title: names[number % names.count],
            meta: film ? "2023 · 1 h 52 min · ★ 7.9 · Drama" : "2019–2024 · 4 seasons · TV-14 · ★ 8.4 · Drama, Mystery",
            genres: film ? "Drama" : "Drama, Mystery", overview: kind == .worst ? String(repeating: story + " ", count: 6) : story, posterUrl: nil, backdropUrl: "demo:\(number)",
            directors: "Ada Marsh", writers: "Ada Marsh, Tom Vale",
            cast: ["Elena Marsh", "Jun Ito", "Mia Holt"].map { Face(id: "", name: $0, role: "Captain Reyes", initials: String($0.prefix(1)), photoUrl: nil) },
            facts: facts(film: film), badges: film ? badges : [], playLabel: film ? "Resume" : "Resume S1 · E5", progress: film ? 0.62 : 0,
            progressLabel: film ? "42 min left" : "S1 · E5 · \(names[5])", safeProgressLabel: film ? "42 min left" : "S1 · E5", secondsLeft: film ? 2520 : nil
        )
    }

    override func downloadedShow(key: String) -> DownloadedShow? {
        let number = Int(key.drop { !$0.isNumber }) ?? 0
        let numbers = downloadedEpisodes
        guard isHere("c\(number)"), !numbers.isEmpty else { return nil }
        return DownloadedShow(
            card: downloadCard(number), meta: "6 episodes from 2 seasons downloaded · 8.1 GB", backdropUrl: "demo:\(number)",
            seasons: (1 ... (kind == .worst ? 40 : 2)).map { season in
                DownloadedSeason(name: "Season \(season)", number: Int32(season), episodes: numbers.map { n in
                    DownloadedEpisode(
                        id: "e\(n)", number: "E\(n)", title: names[n % names.count], safeTitle: "Episode \(n)",
                        overview: "The ferry runs late, and nobody on the pier will say why. Someone has been in the lighthouse.",
                        runtime: "48 min", filler: Self.filler(n), imageUrl: "demo:\(n)",
                        played: n < 5, watched: n == 5 ? 0.62 : 0, started: n == 5, behind: n > 5, mark: mark(Self.episodeStates[n] ?? 0)
                    )
                })
            },
            season: 0, marksTogether: true
        )
    }
}
#endif
