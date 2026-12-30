import KuragariKit
import Observation
import SwiftUI

/// One thing a page asks for, and why it isn't there. Every page loads through
/// this, so that all of them treat an answer that comes too late, a sign-in
/// that has expired and pictures that are missing the same way.
///
/// What was loaded stays with the page, which hands it over in `show`. For
/// what it still misses it has `.keepsTrying(loading.missed)`.
@Observable
final class Loading {
    /// Why the last try failed, for the page to say.
    private(set) var problem: String?
    /// It failed because the server can't be reached.
    private(set) var isOffline = false
    /// How to ask again for what didn't come, if it can pass.
    private(set) var missed: Again?
    /// Counts the tries.
    @ObservationIgnored private var tries = 0
    /// The last try whose answer counts, or that nobody waits for: those before
    /// it know less.
    @ObservationIgnored private var settled = 0

    /// Asks the Rust side, and takes the answer with `show`, or with `failed`
    /// that there is none. Neither is called when nobody waits for it any more:
    /// it was cancelled, a later try has answered, the account is another one, or
    /// the page `wants` something else by now. A failure doesn't count either
    /// while a later try is on its way. `ask` says that it is pointless to go on
    /// with a `CancellationError`.
    ///
    /// `pictures`: some come with it, so those that failed before are tried again.
    func load<Answer>(
        _ app: AppModel, animation: Animation? = Theme.appear, pictures: Bool = true, wants: () -> Bool = { true },
        ask: (Kuragari) async throws -> Answer, show: (Answer) -> Void, failed: (any Error) -> Void = { _ in }
    ) async {
        guard !Task.isCancelled, let rust = app.rust else { return }
        let session = app.session
        tries += 1
        let mine = tries
        func isWaitedFor() -> Bool { !Task.isCancelled && mine > settled && session == app.session && wants() }
        do {
            let answer = try await ask(rust)
            guard isWaitedFor() else { return }
            settled = mine
            if pictures { app.reloaded() }
            withAnimation(animation) {
                (problem, isOffline, missed) = (nil, false, nil)
                show(answer)
            }
        } catch is CancellationError {
            return
        } catch {
            guard mine == tries, isWaitedFor() else { return }
            let why = app.pageFailure(error, asked: session)
            withAnimation(animation == nil ? nil : Theme.appear) {
                (problem, isOffline, missed) = (why, error.isOffline, error.again)
                failed(error)
            }
        }
    }

    /// The answer came, but for a part that may come later.
    func misses(_ again: Again?) { missed = again }

    /// What is on its way isn't waited for any more, as the page is about to ask
    /// for the same again. What is wrong shows until that is answered.
    func startOver() {
        settled = tries
        if missed != nil { missed = nil }
    }

    /// Nothing is wrong, and what is on its way isn't waited for any more: the
    /// page doesn't want it now, or is about to ask anew.
    func clear() {
        settled = tries
        // What went wrong fades, as it came.
        if problem != nil { withAnimation(Theme.appear) { problem = nil } }
        if isOffline { isOffline = false }
        if missed != nil { missed = nil }
    }
}
