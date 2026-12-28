import SwiftUI
import UIKit

extension View {
    /// iOS's pull to refresh, in three calm steps: the page settles under its
    /// spinner, then loads, then goes back up. An answer that comes in while
    /// the finger is down or the page swings back jerks it, and so does a
    /// spinner that leaves then.
    func pullsToRefresh(_ load: @escaping @MainActor () async -> Void) -> some View { modifier(PullsToRefresh(load: load)) }
}

private struct PullsToRefresh: ViewModifier {
    let load: @MainActor () async -> Void

    @State private var page = Page()

    /// Not watched by the view, which looks the same either way.
    final class Page {
        var phase = ScrollPhase.idle

        /// Nobody holds the page and it doesn't move.
        func rests() async {
            // Should iOS ever not say that a glide stopped, it did by then.
            var left = 100
            while phase != .idle, left > 0 {
                try? await Task.sleep(for: .milliseconds(50))
                if phase != .interacting, phase != .tracking { left -= 1 }
            }
        }
    }

    func body(content: Content) -> some View {
        content
            .refreshable { [load, page] in await Self.refresh(load, page) }
            .onScrollPhaseChange { _, phase in page.phase = phase }
            // Gone with the finger still on it, it isn't told of the end.
            .onDisappear { page.phase = .idle }
    }

    private static func refresh(_ load: @escaping @MainActor () async -> Void, _ page: Page) async {
        // In a task of its own: what comes in can make the page anew, which
        // cancels this one. The pauses would then be over at once, and the
        // spinner would leave while the page still changes.
        await Task {
            await page.rests()
            let began = ContinuousClock.now
            await load()
            // What came in moves into place first (`Theme.move`).
            try? await Task.sleep(until: max(began + .milliseconds(600), .now + .milliseconds(450)), clock: .continuous)
            await page.rests()
        }.value
    }
}

/// Puts the spinner of the scroll view it is in over a picture that starts at
/// the top of the screen, and below the clock. By itself, iOS has it behind the
/// picture, which grows over it as it is pulled. Goes behind the top of what scrolls.
struct SpinnerOverPicture: View {
    /// How high the clock's part of the screen is.
    let top: CGFloat

    /// Here and not in the page, which would be drawn again as the pull starts
    /// and as it ends.
    @State private var isPulled = false

    var body: some View {
        SpinnerLift(top: top, isPulled: isPulled)
            .frame(width: 0, height: 0)
            .onGeometryChange(for: Bool.self) { $0.frame(in: .scrollView(axis: .vertical)).minY > 1 } action: { isPulled = $0 }
            .accessibilityHidden(true)
    }
}

private struct SpinnerLift: UIViewRepresentable {
    let top: CGFloat
    /// Only by then there is a spinner.
    let isPulled: Bool

    func makeUIView(context _: Context) -> UIView {
        let view = UIView()
        view.isUserInteractionEnabled = false
        return view
    }

    func updateUIView(_ view: UIView, context _: Context) {
        guard isPulled else { return }
        var above = view.superview
        while let one = above, (one as? UIScrollView)?.refreshControl == nil { above = one.superview }
        guard let spinner = (above as? UIScrollView)?.refreshControl else { return }
        spinner.layer.zPosition = 1
        spinner.bounds.origin.y = -top
        spinner.tintColor = .white
    }
}
