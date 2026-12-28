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
