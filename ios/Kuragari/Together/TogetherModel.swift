import KuragariKit
import Observation
import SwiftUI

/// Watching in step with others: the group, as the Rust side last said, and
/// what it wants from the player.
@Observable
final class TogetherModel {
    /// What runs, so its button can say so.
    enum Work: Equatable {
        case creating
        case joining(String)
        case leaving
    }

    /// `nil`: in no group.
    private(set) var group: Together?
    /// Those that can be joined, `nil` until they were asked for.
    private(set) var groups: [WatchGroup]?
    /// Why they couldn't be listed.
    private(set) var listProblem: String?
    private(set) var work: Work?
    /// The sheet is open: from Home, or over the player.
    var shows = false { didSet { if shows { entered = false } } }
    /// The sheet closed because a group was started or joined. `group` may only
    /// follow a moment later.
    private(set) var entered = false

    @ObservationIgnored weak var app: AppModel?
    private var rust: Kuragari?
    private var listening: Task<Void, Never>?
    /// Waits until nothing covers the place where the player opens.
    private var opening: Task<Void, Never>?
    private let toasts: Toasts

    init(toasts: Toasts) { self.toasts = toasts }

    /// Only the first call does anything.
    func start(_ rust: Kuragari) {
        guard listening == nil else { return }
        self.rust = rust
        let (heard, listener) = AsyncStream.makeStream(of: Heard.self)
        listening = Task { [weak self] in
            for await one in heard { self?.hear(one) }
        }
        rust.startTogether(listener: Listener(heard: listener))
    }

    private func hear(_ heard: Heard) {
        switch heard {
        case let .changed(new):
            let left = group != nil && new == nil
            withAnimation(Theme.appear) { group = new }
            if left {
                opening?.cancel()
                app?.playing?.leftGroup()
            }
            if let new { app?.playing?.groupChanged(new) }
        case let .said(message, error, info): toasts.say(message, error: error, info: info)
        case let .play(id, seconds): open(id, at: seconds)
        case .changedElsewhere: app?.serverMoved()
        case .stop:
            opening?.cancel()
            if app?.playing?.inGroup == true { app?.playing = nil }
        case let .act(acts):
            app?.playing?.follow(acts)
            rust?.groupActed()
        }
    }

    /// Opens what the group is on. A page that is open over the others isn't
    /// closed for it, as something may be half typed there: the group goes on
    /// until then.
    private func open(_ id: String, at seconds: Double) {
        shows = false
        opening?.cancel()
        opening = Task { [weak self] in
            for tried in 0... {
                guard let self, let app else { return }
                if !isCovered {
                    if tried > 10 { rust?.stepIn() }
                    // It may be on to another by now, which then comes instead.
                    if rust?.groupPlays(id: id) == true { app.playForGroup(id, at: seconds) }
                    return
                }
                if tried == 10 {
                    rust?.stepOut()
                    toasts.say("Your group is watching. Close this page to join in.", error: false, info: true)
                }
                try? await Task.sleep(for: .milliseconds(200))
                if Task.isCancelled { return }
            }
        }
    }

    private var isCovered: Bool {
        let scenes = UIApplication.shared.connectedScenes.lazy.compactMap { $0 as? UIWindowScene }
        guard let root = scenes.first?.keyWindow?.rootViewController else { return false }
        // The player is one of them.
        let top = app?.playing == nil ? root.presentedViewController : root.presentedViewController?.presentedViewController
        return top != nil
    }

    // MARK: What the user does

    func look() async {
        guard let rust, let app, group == nil else { return }
        let asked = app.session
        do {
            let found = try await rust.watchGroups()
            guard !Task.isCancelled, asked == app.session else { return }
            withAnimation(Theme.appear) {
                groups = found
                listProblem = nil
            }
        } catch {
            guard !Task.isCancelled else { return }
            let message = app.failure(error, asked: asked)
            withAnimation(Theme.appear) { listProblem = message }
        }
    }

    /// What plays now starts in the group.
    func create(_ name: String) {
        let playing = app?.playing.flatMap { $0.phase == .open ? $0 : nil }
        ask(.creating) { try await $0.createGroup(name: name, playing: playing?.itemID, seconds: playing?.position ?? 0) }
    }

    func join(_ id: String) { ask(.joining(id)) { try await $0.joinGroup(id: id) } }

    func leave() { ask(.leaving) { try await $0.leaveGroup() } }

    /// Opens what the group is on, after the player was closed.
    func watch() { rust?.watchGroup() }

    private func ask(_ work: Work, _ ask: @escaping (Kuragari) async throws -> Void) {
        guard let rust, let app, self.work == nil else { return }
        self.work = work
        let asked = app.session
        Task {
            defer { self.work = nil }
            do {
                try await ask(rust)
                if work == .leaving { groups = nil } else {
                    entered = true
                    shows = false
                }
            } catch KuragariError.Cancelled {
            } catch {
                // Not in the list, where it can be out of sight.
                if let message = app.failure(error, asked: asked) { toasts.say(message, error: true) }
                // The one asked for may be gone.
                if case .joining = work { await look() }
            }
        }
    }

    /// The app is in front again.
    func resume() { if listening != nil { rust?.resumeTogether() } }

    /// Signed out: the group ends with the session.
    func signedOut() {
        opening?.cancel()
        groups = nil
        shows = false
    }
}

private nonisolated enum Heard: Sendable {
    case changed(Together?)
    case said(String, error: Bool, info: Bool)
    case play(String, Double)
    case changedElsewhere
    case stop
    case act([GroupAct])
}

/// Hears the Rust side on its threads and passes it on in order.
private nonisolated final class Listener: TogetherListener {
    let heard: AsyncStream<Heard>.Continuation

    init(heard: AsyncStream<Heard>.Continuation) { self.heard = heard }

    func changed(group: Together?) { heard.yield(.changed(group)) }
    func said(message: String, error: Bool, info: Bool) { heard.yield(.said(message, error: error, info: info)) }
    func play(id: String, seconds: Double) { heard.yield(.play(id, seconds)) }
    func changedElsewhere() { heard.yield(.changedElsewhere) }
    func stop() { heard.yield(.stop) }
    func act(acts: [GroupAct]) { heard.yield(.act(acts)) }
}
