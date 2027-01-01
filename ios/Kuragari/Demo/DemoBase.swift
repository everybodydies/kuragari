#if DEBUG
import Foundation
import KuragariKit

/// What every area of the demo starts from: which demo it is, and its titles.
nonisolated class DemoBase: Kuragari, @unchecked Sendable {
    /// Here, as marking a title is told too.
    var trackingListener: TrackingListener?
    enum Kind: String { case usual, worst, empty, offline, slow }

    static let account = Account(serverUrl: "", serverName: "Living Room", userId: "", userName: "Demo", serverId: "")

    let kind: Kind

    init(_ kind: Kind) {
        self.kind = kind
        super.init(noHandle: NoHandle())
    }

    required init(unsafeFromHandle handle: UInt64) { fatalError("a demo has no handle") }

    var names: [String] {
        kind == .worst
            ? ["The Extraordinarily Long and Winding Chronicle of the Lighthouse Keeper's Second Daughter", "進撃の海月と終わらない夏の夜の物語", "X", "Donaudampfschifffahrtsgesellschaftskapitän", "مسلسل البحر الهادئ", "🌊"]
            : ["Meridian", "The Long Dusk", "Foxglove", "Copper Sky", "Low Water", "Glasshouse"]
    }

    /// As its page has it.
    func logo(_ n: Int) -> String? { n % 4 == 1 ? "demo:logo" : nil }

    func card(_ n: Int, wide: Bool = false) -> Card {
        let series = n % 2 == 0
        let started = wide && n < 4
        return Card(
            id: "\(wide && series ? "x" : series ? "s" : "m")\(n)", kind: wide && series ? "episode" : series ? "series" : "movie",
            title: names[n % names.count],
            subtitle: wide ? (series ? "S2 · E\(n + 1) · 24 min left" : "1 h 12 min left") : series ? "2019–2024" : "2023",
            safeTitle: names[n % names.count], safeSubtitle: wide && series ? "S2 · E\(n + 1)" : "2023",
            imageUrl: kind == .worst && n % 3 == 2 ? nil : "demo:\(n)", still: wide && series, backdropUrl: wide && series ? "demo:\(n)" : nil, logoUrl: logo(n),
            progress: started ? 0.62 : 0, started: started, played: !wide && n % 5 == 1,
            unplayed: !wide && series ? (kind == .worst ? 1234 : 7) : 0, favourite: n % 4 == 0
        )
    }

    static let stands: [Stand] = [.missing, .missing, .requested, .missing, .partial, .onItsWay]

    func seerrCard(_ n: Int, _ stand: Stand) -> SeerrCard {
        var card = card(n)
        card.id = n % 2 == 0 ? "tv:\(n)" : "movie:\(n)"
        card.kind = "request"
        card.subtitle = n % 2 == 0 ? "Series · 2024" : "Movie · 2025"
        card.played = false
        card.unplayed = 0
        return SeerrCard(card: card, stand: stand)
    }

    func answer() async throws {
        if kind == .slow { try? await Task.sleep(for: .seconds(60)) }
        try? await Task.sleep(for: .milliseconds(300))
        if kind == .offline {
            throw KuragariError.Failed(message: "Living Room can't be reached. Check that the server is running and this iPhone is online.", offline: true, again: nil)
        }
    }

    var ownApps: Bool { ProcessInfo.processInfo.arguments.contains("-demo-own") }
    let isAway = ProcessInfo.processInfo.arguments.contains("-demo-away")
    func isAway(_ name: String) -> String? { isAway ? "\(name) can't be reached right now" : nil }
}
#endif
