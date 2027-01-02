#if DEBUG
import Foundation
import KuragariKit

/// Simkl, AniList and MyAnimeList.
nonisolated class DemoTracking: DemoCalendar, @unchecked Sendable {
    private var signingIn: Bool { ProcessInfo.processInfo.arguments.contains("-demo-code") }

    var anime = AnimePlaces(simkl: true, aniList: true, myAnimeList: true, together: true)
    var rewatches = false

    override func startTracking(listener: TrackingListener) throws {
        trackingListener = listener
        if ProcessInfo.processInfo.arguments.contains("-demo-sending") {
            listener.sendsWatched(
                message: "Sending 5 episodes of \(names[kind == .worst ? 3 : 0]) and 1 movie to AniList, watched while you were signed out",
                offer: DemoWatchedOffer(noHandle: .init())
            )
        }
        guard ProcessInfo.processInfo.arguments.contains("-demo-offer") else { return }
        listener.ratingOffered(offer: RatingOffer(
            itemId: "s1", title: names[kind == .worst ? 3 : 0], what: "You finished season 2", posterUrl: nil,
            rating: DemoRating(film: false, name: names[0])
        ))
    }
    override func resumeTracking() {}
    override func openedPage(url: String) {}
    override func finishTracking(seconds: UInt32) async {}
    override func syncTracking() {}
    override func connectTracking(service: TrackingService, clientId: String) {
        disconnected.remove(service)
        trackingListener?.changed(tracking: tracking())
    }
    override func cancelTracking(service: TrackingService) {}
    override func disconnectTracking(service: TrackingService) {
        disconnected.insert(service)
        trackingListener?.changed(tracking: tracking())
    }
    override func setTrackingUpdates(service: TrackingService, on: Bool) throws {}

    override func tracking() -> Tracking {
        let on = !signingIn && !ownApps && kind != .empty
        let simkl = on && !disconnected.contains(.simkl), anilist = on && !disconnected.contains(.aniList), mal = on && !disconnected.contains(.myAnimeList)
        let name = kind == .worst ? names[3] + names[3] : "mika"
        // All show as on when none would be, as in Rust.
        var anime = self.anime
        if !(simkl && anime.simkl || anilist && anime.aniList || mal && anime.myAnimeList) {
            anime.simkl = anime.simkl || simkl
            anime.aniList = anime.aniList || anilist
            anime.myAnimeList = anime.myAnimeList || mal
        }
        return Tracking(
            simkl: ServiceState(connected: simkl, busy: false, expired: false, label: simkl ? isAway("Simkl") ?? "Signed in as \(name)" : "Not connected", updates: true, hasApp: !ownApps, clientId: "", untracked: untracked[.simkl] ?? []),
            anilist: ServiceState(connected: anilist, busy: false, expired: false, label: anilist ? isAway("AniList") ?? "Signed in as \(name)" : "Not connected", updates: true, hasApp: !ownApps, clientId: "", untracked: untracked[.aniList] ?? []),
            mal: ServiceState(connected: mal, busy: false, expired: false, label: mal ? isAway("MyAnimeList") ?? "Signed in as \(name)" : "Not connected", updates: true, hasApp: false, clientId: "", untracked: untracked[.myAnimeList] ?? []),
            code: signingIn ? SignInCode(code: "A1B2C", url: "https://simkl.com/pin", link: "https://simkl.com/pin/A1B2C") : nil,
            waiting: kind == .worst ? "1234 updates waiting to sync · Couldn't reach AniList. Check your connection." : "",
            anime: anime, elsewhere: elsewhere, askRating: asksRating, ratesOutOfHundred: inHundred,
            simklRewatches: rewatches
        )
    }

    private var untracked: [TrackingService: [String]] = [:]
    private var disconnected: Set<TrackingService> = []
    private var elsewhere = true
    private var asksRating = true
    /// Scores given to titles that aren't in the library, by their entry.
    private var given: [String: UInt8] = [:]
    private var inHundred = false

    override func setLibraryTracked(service: TrackingService, library: String, on: Bool) throws {
        untracked[service, default: []].removeAll { $0 == library }
        if !on { untracked[service, default: []].append(library) }
        trackingListener?.changed(tracking: tracking())
    }
    override func setSendsElsewhere(on: Bool) throws {
        elsewhere = on
        trackingListener?.changed(tracking: tracking())
    }
    override func setRatesOutOfHundred(on: Bool) throws {
        inHundred = on
        trackingListener?.changed(tracking: tracking())
    }
    override func setAsksRating(on: Bool) throws {
        asksRating = on
        trackingListener?.changed(tracking: tracking())
    }

    override func fixMatch(id: String, season: String?, service: TrackingService) async throws -> FixMatch {
        try await answer()
        return DemoMatch(hard: kind == .worst, name: names[0], film: season == nil, aniList: service != .simkl)
    }

    /// A manga, or a light novel with a long name.
    var madeFrom: BasedOn {
        let (what, score) = kind == .worst ? ("Light novel", "100") : ("Manga", "87")
        let name = kind == .worst ? names[0] : "The Long Winter's Road"
        let onMal = ProcessInfo.processInfo.arguments.contains("-demo-mal")
        return BasedOn(icon: kind == .worst ? "light-novel" : "comic", kind: what, score: score, said: "Based on the \(what.lowercased()) \(name)", line: "\(what) · ★ \(score)/100 on AniList · \(name)", url: onMal ? "https://myanimelist.net/manga/118586" : "https://anilist.co/manga/118586", site: onMal ? "MyAnimeList" : "AniList")
    }

    override func entryRating(title _: String, film _: Bool, standings: [Standing]) -> Rating? {
        standings.isEmpty ? nil : DemoRating(standings.map { one in
            let score = given[one.entry] ?? Double(one.score).map { UInt8(one.service == "AniList" ? $0 : $0 * 10) }
            return RatingPlace(service: one.service, scope: one.scope, score: score, waiting: false, unrated: score == nil)
        }) { [weak self] at, score in self?.given[standings[at].entry] = score }
    }

    override func titleTracking(id: String, season: String?, shown _: [Standing]) async throws -> TitleTracking {
        try await answer()
        let film = id.hasPrefix("m")
        let simkl = Standing(service: "Simkl", state: film ? "completed" : "watching", label: film ? "Completed" : "Whole series · Watching · 14 of 36", score: "8", url: "https://simkl.com", entry: "sk:tv:1", scope: "")
        let anilist = Standing(service: "AniList", state: "watching", label: kind == .worst ? "Season 40 · Rewatching · 1071 of 1234" : "Season \(season ?? "1") · Watching · 5 of 12", score: "", url: "https://anilist.co", entry: "al:1", scope: kind == .worst ? "Season 40" : "Season \(season ?? "1")", average: "84")
        let mal = Standing(service: "MyAnimeList", state: "watching", label: anilist.label, score: "8", url: "https://myanimelist.net", entry: "mal:1", scope: anilist.scope, average: "8.4")
        var made = anilist
        made.basedOn = madeFrom
        return TitleTracking(standings: film ? [simkl] : [made, mal, simkl], rating: DemoRating(film: film, name: names[0]), filmAgain: film)
    }
}

/// `hard`: long names, a season that doesn't fit, and a choice that isn't saved.
private nonisolated final class DemoMatch: FixMatch, @unchecked Sendable {
    private let hard: Bool
    private let name: String
    private let film: Bool
    private let aniList: Bool

    init(hard: Bool, name: String, film: Bool, aniList: Bool) {
        (self.hard, self.name, self.film, self.aniList) = (hard, name, film, aniList)
        super.init(noHandle: NoHandle())
    }

    required init(unsafeFromHandle handle: UInt64) { fatalError("a demo has no handle") }

    override func scope() -> String {
        film ? "" : aniList ? "Season 2 only. AniList has an entry for each season." : "An anime entry covers Season 2 only. A TV series entry covers every season."
    }
    override func skipTip() -> String { "Send nothing for it" }
    override func now() async throws -> MatchNow {
        try? await Task.sleep(for: .milliseconds(600))
        return hard ? .unknown : aniList ? .automatic(title: "\(name) 2nd Season", note: "TV · 12 episodes") : .fixed(title: name, note: "TV series · 2023 · 36 episodes")
    }
    override func search(text: String) async throws -> [MatchResult] {
        try? await Task.sleep(for: .milliseconds(600))
        if text == "nothing" { return [] }
        return (1 ... (hard ? 30 : 6)).map { n in
            MatchResult(
                id: UInt64(n), title: hard ? String(repeating: "\(name): The Very Long Subtitle ", count: 3) + "Part \(n)" : "\(name) Season \(n)",
                note: "TV · \(2016 + n % 10) · \(hard ? 1234 : 12) episodes", posterUrl: nil
            )
        }
    }
    override func nothingFound(text: String) -> String { "Nothing on \(aniList ? "AniList" : "Simkl") for “\(text)”.\nTry its original title, or fewer words." }
    override func startIn(id: UInt64) -> MatchStart? {
        film ? nil : MatchStart(first: "Season 2, episode 13", episode: 1, short: hard ? "This entry ends at episode 12. Later episodes of the season aren't sent." : "")
    }
    override func useTitle(id: UInt64, start: UInt32?) throws -> String {
        if hard { throw KuragariError.Failed(message: "Couldn't save the match: the disk is full", offline: false, again: nil) }
        if !film, start == nil { throw KuragariError.Failed(message: "Enter an episode number, 1 or higher.", offline: false, again: nil) }
        return "Matched to \(name) Season \(id) on \(aniList ? "AniList" : "Simkl")"
    }
    override func skip() throws -> String { "Not tracked on \(aniList ? "AniList" : "Simkl") any more" }
    override func reset() throws -> String { "Back to the automatic \(aniList ? "AniList" : "Simkl") match" }
}

private nonisolated final class DemoWatchedOffer: WatchedOffer, @unchecked Sendable {
    override func undo() -> Undone { Undone(message: "Nothing was sent to AniList", error: false) }
}

private nonisolated final class DemoRating: Rating, @unchecked Sendable {
    private var given: [RatingPlace]
    private let rated: (Int, UInt8?) -> Void

    init(_ places: [RatingPlace], rated: @escaping (Int, UInt8?) -> Void) {
        (given, self.rated) = (places, rated)
        super.init(noHandle: NoHandle())
    }

    init(film: Bool, name: String) {
        rated = { _, _ in }
        given = [RatingPlace(service: "Simkl", scope: film ? "" : "Whole series", score: 80, waiting: false, unrated: false)]
        if !film { given.append(RatingPlace(service: "AniList", scope: "Season 2 · \(name) 2nd Season", score: nil, waiting: false, unrated: true)) }
        if !film { given.append(RatingPlace(service: "MyAnimeList", scope: "Season 2 · \(name) 2nd Season", score: 80, waiting: false, unrated: false)) }
        super.init(noHandle: NoHandle())
    }

    required init(unsafeFromHandle handle: UInt64) { fatalError("a demo has no handle") }

    override func places() -> [RatingPlace] { given }
    override func rate(picked: [UInt32], score: UInt8?) throws {
        for index in picked {
            given[Int(index)].score = score
            rated(Int(index), score)
            given[Int(index)].waiting = true
            given[Int(index)].unrated = score == nil
        }
    }
    override func stillUnrated() -> Bool { given.contains { $0.unrated } }
}
#endif
