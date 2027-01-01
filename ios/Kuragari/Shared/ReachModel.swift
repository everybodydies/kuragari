import KuragariKit
import Observation
import SwiftUI

/// Which of Jellyfin, Seerr, Simkl and AniList can't be reached, as the Rust
/// side last said, and how the one notice about it looks (`AwayNotice`).
@Observable
final class ReachModel {
    private(set) var away: Set<Party> = []
    /// The iPhone has a connection.
    private(set) var online = true
    /// Counts what came back, so pages ask at once for what they miss.
    private(set) var returns = 0

    private(set) var sign = SignLook(shows: false, open: false, tries: false, offline: false, title: "", text: "", next: nil)
    /// Pages on the screen that have nothing to show and say why themselves.
    private(set) var failedPages = 0
    /// There are downloads to play.
    @ObservationIgnored var hasDownloads: () -> Bool = { false }

    @ObservationIgnored private let awaySign = AwaySign()
    @ObservationIgnored private var rust: Kuragari?
    /// Until the notice looks different by itself.
    @ObservationIgnored private var waiting: Task<Void, Never>?
    private var listening: Task<Void, Never>?

    /// Only the first call does anything.
    func start(_ rust: Kuragari) {
        guard listening == nil else { return }
        self.rust = rust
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
        awaySign.heard(away: Array(heard.away), online: heard.online)
        look()
    }

    /// The player is open, or was left.
    func plays(_ playing: Bool) {
        awaySign.plays(playing: playing)
        look()
    }

    /// One came or went.
    func pageFailed(_ shows: Bool) { failedPages = max(failedPages + (shows ? 1 : -1), 0) }

    /// A page that the user refreshed got no answer.
    func asked() {
        awaySign.asked()
        look()
    }

    /// The notice was tapped. The pages load again once somebody is back.
    func tryAgain() {
        awaySign.tries()
        look()
        rust?.lookAgain()
    }

    private func look() {
        let new = awaySign.look(device: "this \(UIDevice.current.model)", downloads: hasDownloads())
        // Its words stay while it goes.
        if new != sign { sign = new }
        waiting?.cancel()
        waiting = new.next.map { next in
            Task { [weak self] in
                // A little late rather than early: early, nothing would have changed.
                guard (try? await Task.sleep(for: .seconds(next + 0.005))) != nil else { return }
                self?.look()
            }
        }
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

extension AppModel {
    /// A page the user refreshed, which still shows what it had: says why there
    /// is nothing newer. That somebody is away, the notice says. `nil` or "" if
    /// all else is there.
    func answerRefresh(_ problem: String?, isAway: Bool = false) {
        if isAway { reach.asked() }
        guard let problem, !problem.isEmpty else { return }
        if !reach.online || saysGone(why: problem) { reach.asked() } else { toasts.say(problem, error: true, about: .latest("refresh")) }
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
