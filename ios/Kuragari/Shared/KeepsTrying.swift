import KuragariKit
import SwiftUI

extension View {
    /// Loads again by itself what the page couldn't, while the page is open:
    /// after the wait in `missed`, which comes with a page or an error
    /// (`Error.again`), or at once when a service that was away is back. `nil`
    /// when nothing is missing, or waiting won't help.
    ///
    /// `load` shouldn't empty the page or announce anything, as the user
    /// didn't ask for it. It is cancelled when the page closes, and when
    /// `subject` changes: what the page is about.
    func keepsTrying(_ missed: Again?, for subject: some Hashable = 0, load: @escaping () async -> Void) -> some View {
        modifier(KeepsTrying(missed: missed, subject: AnyHashable(subject), load: load))
    }
}

extension View {
    /// Sets `says` once a page that still shows what it had `isWrong` for 10 seconds:
    /// after a short dropout the next try is quicker, and no strip comes and
    /// goes. Whoever asked by hand hears at once: set `says` to `isWrong` after
    /// that load. What is missing as the page first `shows` something was never
    /// there, and is said at once too.
    func saysLate(_ isWrong: Bool, shows: Bool = true, _ says: Binding<Bool>) -> some View {
        task(id: isWrong) {
            guard isWrong else {
                says.wrappedValue = false
                return
            }
            guard !says.wrappedValue, (try? await Task.sleep(for: .seconds(10))) != nil else { return }
            withAnimation(Theme.appear) { says.wrappedValue = true }
        }
        .onChange(of: shows) { if shows, isWrong { says.wrappedValue = true } }
    }
}

extension Error {
    /// How to ask again for what ended in this, if it can pass.
    var again: Again? {
        guard case let KuragariError.Failed(_, _, again)? = self as? KuragariError else { return nil }
        return again
    }

    /// The server can't be reached. What is downloaded still shows and plays.
    var isOffline: Bool {
        guard case let KuragariError.Failed(_, offline, _)? = self as? KuragariError else { return false }
        return offline
    }
}

extension AppModel {
    /// `failure`, for a page that asks again by itself when it can.
    func pageFailure(_ error: any Error, asked: Int) -> String? {
        failure(error, asked: asked).map { keepsTrying(message: $0, again: error.again) }
    }
}

private struct KeepsTrying: ViewModifier {
    let missed: Again?
    let subject: AnyHashable
    let load: () async -> Void

    @Environment(AppModel.self) private var app
    @Environment(\.scenePhase) private var phase
    /// How often it was asked again.
    @State private var tries = 0
    /// Goes up when `load` has ended, which may have missed the same again.
    @State private var ended = 0
    @State private var asking: Task<Void, Never>?
    /// The `returns` it has asked for. `nil` until the page shows.
    @State private var returns: Int?

    private struct Wait: Equatable {
        var missed: Again?
        var ended: Int
        var visible: Bool
        var returns: Int
    }

    func body(content: Content) -> some View {
        // The player covers the page without closing it.
        content.task(id: Wait(missed: missed, ended: ended, visible: phase == .active && app.playing == nil, returns: app.reach.returns)) {
            guard let missed, let last = missed.pauses.last else {
                returns = app.reach.returns
                // All there, and not only while it loads.
                try? await Task.sleep(for: .seconds(60))
                if !Task.isCancelled { tries = 0 }
                return
            }
            guard phase == .active, app.playing == nil else { return }
            let isBack = returns.map { $0 != app.reach.returns } ?? false
            returns = app.reach.returns
            if isBack { tries = 0 }
            let pause = isBack && !missed.limit ? 0 : tries < missed.pauses.count ? missed.pauses[tries] : last
            try? await Task.sleep(for: .seconds(Int(pause)))
            // One that began before the service was back may still find it all.
            _ = await self.asking?.value
            guard !Task.isCancelled else { return }
            tries += 1
            // In a task of its own: what it finds changes `missed`, which
            // would end this one.
            let asking = Task { await load() }
            self.asking = asking
            await asking.value
            ended += 1
        }
        .onChange(of: subject) { asking?.cancel() }
        .onDisappear { asking?.cancel() }
    }
}
