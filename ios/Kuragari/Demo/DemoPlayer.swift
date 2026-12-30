#if DEBUG
import Foundation
import KuragariKit

/// Playing, skipping, and Watch Together.
nonisolated class DemoPlayer: DemoSeerr, @unchecked Sendable {
    override func play(id: String, fromStart: Bool) async throws -> Playback {
        throw KuragariError.Failed(message: "The demo has no videos.", offline: false, again: nil)
    }

    override func playAt(id: String, seconds: Double, inGroup: Bool) async throws -> Playback { try await play(id: id, fromStart: false) }

    override func playConverted(id: String, seconds: Double?) async throws -> Playback { try await play(id: id, fromStart: false) }

    private var player = defaultPlayerSettings()
    private var skipping = ShowSkipping(intro: nil, recap: nil, credits: nil, preview: nil)
    override func playerSettings() -> PlayerSettings { player }
    override func setPlayerSettings(settings: PlayerSettings) throws { player = settings }
    override func playerOptions() -> [String: String] { [:] }
    override func showSkipping(seriesId: String) -> ShowSkipping { skipping }
    override func setShowSkipping(seriesId: String, skipping: ShowSkipping) throws { self.skipping = skipping }

    private var marked = [
        SetPart(season: 1, kind: .recap, title: "Recap, Season 1", detail: "0:00 to 1:28"),
        SetPart(season: 2, kind: .intro, title: "Intro, Season 2", detail: "Chapter “Opening”"),
        SetPart(season: 2, kind: .own(id: 0), title: "Sponsor, Season 2", detail: "Always the last chapter"),
    ]
    override func setParts(seriesId: String) -> [SetPart] { marked }
    override func removePart(seriesId: String, season: Int32, kind: PartKind) throws -> RemovedPart? {
        guard let index = marked.firstIndex(where: { $0.season == season && $0.kind == kind }) else { return nil }
        let part = marked.remove(at: index)
        return DemoRemoved(part) { [weak self] in self?.marked.insert(part, at: index) }
    }

    private var togetherListener: TogetherListener?
    private var group: Together? { didSet { togetherListener?.changed(group: group) } }

    override func startTogether(listener: TogetherListener) { togetherListener = listener }
    override func resumeTogether() {}
    override func groupActed() {}

    override func watchGroups() async throws -> [WatchGroup] {
        try await answer()
        guard kind != .empty else { return [] }
        let states: [(WatchState, String)] = [(.playing, "Playing"), (.paused, "Paused"), (.idle, "Nothing playing"), (.waiting, "Waiting")]
        return (0 ..< (kind == .worst ? 24 : 2)).map { n in
            WatchGroup(
                id: "g\(n)", name: kind == .worst ? names[n % names.count] : ["Friday movie night", "Anime club"][n],
                members: kind == .worst ? names.joined(separator: ", ") : ["kim, ola", "sam"][n],
                status: states[n % 4].1, state: states[n % 4].0
            )
        }
    }

    private func enter(_ name: String) {
        let others = kind == .worst ? names + (1 ... 30).map { "guest \($0)" } : ["kim", "ola"]
        group = Together(
            id: "g0", name: name, status: "Playing", state: .playing,
            members: (["Demo (you)"] + others).map { GroupMember(name: $0, initials: String($0.prefix(1)).uppercased()) },
            nowPlaying: "\(names[0]) · S2 · E5 · Low Water", safeNowPlaying: "\(names[0]) · S2 · E5", playsHere: false, canWatch: true, isOut: false
        )
        togetherListener?.said(message: "Joined \(name)", error: false, info: false)
    }

    override func createGroup(name: String, playing: String?, seconds: Double) async throws {
        try await answer()
        enter(name.isEmpty ? "Demo's group" : name)
    }

    override func joinGroup(id: String) async throws {
        try await answer()
        if id == "g1" { throw KuragariError.Failed(message: "That group no longer exists.", offline: false, again: nil) }
        enter(names[0])
    }

    override func leaveGroup() async throws {
        try await answer()
        group = nil
    }

    override func watchGroup() { togetherListener?.said(message: "The demo has no videos.", error: true, info: false) }
    override func playForGroup(id: String, fromStart: Bool) async throws {
        try await answer()
        throw KuragariError.Failed(message: "The demo has no videos.", offline: false, again: nil)
    }

    // There are no videos, so the player never gets as far as these.
    override func toggleGroup(paused: Bool) {}
    override func pauseGroup(pause: Bool) {}
    override func seekGroup(seconds: Double) {}
    override func groupPausedByHand() -> Bool { false }
    override func groupPlays(id: String) -> Bool { false }
    override func groupFileLoaded() {}
    override func groupTick(position: Double, paused: Bool, buffering: Bool, seeking: Bool) -> [GroupAct] { [] }
    override func groupFileEnded() -> Bool { false }
    override func groupPlayerClosed(failed: Bool) {}
    override func stepOut() {}
    override func stepIn() {}
}

private nonisolated final class DemoRemoved: RemovedPart, @unchecked Sendable {
    private let part: SetPart
    private let putBack: () -> Void

    init(_ part: SetPart, putBack: @escaping () -> Void) {
        self.part = part
        self.putBack = putBack
        super.init(noHandle: NoHandle())
    }

    required init(unsafeFromHandle handle: UInt64) { fatalError("a demo has no handle") }

    override func message() -> String { part.title.replacing(", Season", with: " removed for Season") }
    override func undo() throws { putBack() }
}
#endif
