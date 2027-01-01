import KuragariKit
import Observation
import SwiftUI

/// Which of Jellyfin, Seerr, Simkl and AniList can't be reached, as the Rust
/// side last said.
@Observable
final class ReachModel {
    private(set) var away: Set<Party> = []
    /// The iPhone has a connection.
    private(set) var online = true
    /// Counts what came back, so pages ask at once for what they miss.
    private(set) var returns = 0

    private var listening: Task<Void, Never>?

    /// Only the first call does anything.
    func start(_ rust: Kuragari) {
        guard listening == nil else { return }
        let (heard, listener) = AsyncStream.makeStream(of: Heard.self)
        listening = Task { [weak self] in
            for await one in heard { self?.hear(one) }
        }
        rust.watchReach(listener: Listener(heard: listener))
    }

    private func hear(_ heard: Heard) {
        let back = !away.isSubset(of: heard.away) || heard.online && !online
        withAnimation(Theme.appear) { (away, online) = (heard.away, heard.online) }
        if back { returns += 1 }
    }
}

extension AppModel {
    /// Does `standIn` once, as soon as the server doesn't answer: at once if it
    /// didn't lately, otherwise after two seconds of silence. For a page that is
    /// empty until its request ends, which can take ten. To be cancelled then.
    func whenSilent(_ standIn: @escaping () async -> Void) -> Task<Void, Never> {
        Task {
            while let rust, !rust.playsWithoutServer() {
                guard (try? await Task.sleep(for: .milliseconds(250))) != nil else { return }
            }
            if !Task.isCancelled { await standIn() }
        }
    }
}

extension ReachModel {
    /// What a strip says when only a part of a page is there: the heading names
    /// `who` didn't answer. `what` of theirs is missing. `isAway`: they can't be
    /// reached, as the load itself said, for `away` can be later. Otherwise
    /// `why` says what is wrong. `are`: how it stands with them. `verb`: what was tried, up to the names.
    func missing(_ who: [Party], isAway: Bool, _ what: String = "titles", are: String = "are missing for now", verb: String? = nil, why: String) -> (title: String, message: String) {
        // The page is there, but it couldn't all be compared with the library.
        guard !who.isEmpty else { return ("Not everything could be checked", why) }
        let names = who.map(\.name).formatted(.list(type: .and))
        guard online else { return ("This \(UIDevice.current.model) is offline", "\(what.prefix(1).uppercased() + what.dropFirst()) from \(names) \(are).") }
        guard isAway else { return ("Couldn't \(verb ?? "load \(what) from") \(names)", why) }
        return ("\(names) can't be reached", "\(who.count == 1 ? "Its" : "Their") \(what) \(are).")
    }
}

extension Party {
    var name: String {
        switch self {
        case .jellyfin: "Jellyfin"
        case .seerr: "Seerr"
        case .simkl: "Simkl"
        case .aniList: "AniList"
        case .myAnimeList: "MyAnimeList"
        }
    }
}

private nonisolated struct Heard: Sendable {
    var away: Set<Party>
    var online: Bool
}

private nonisolated final class Listener: ReachListener {
    let heard: AsyncStream<Heard>.Continuation

    init(heard: AsyncStream<Heard>.Continuation) { self.heard = heard }

    func changed(away: [Party], online: Bool) { heard.yield(Heard(away: Set(away), online: online)) }
}

/// How the connection to a service stands, at the top of its settings.
struct ConnectionLabel: View {
    let party: Party
    let text: String
    let busy: Bool

    @Environment(AppModel.self) private var app

    var body: some View {
        let isAway = app.reach.away.contains(party)
        HStack(spacing: 10) {
            if busy {
                ProgressView()
            } else {
                Image(systemName: isAway ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                    .foregroundStyle(isAway ? Theme.warning : Theme.accent)
                    .accessibilityHidden(true)
            }
            Text(text)
        }
    }
}
