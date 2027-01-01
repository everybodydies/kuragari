import SwiftUI

extension View {
    /// For every page in a tab. When a finger closes the page over this one while
    /// that still opens, UIKit keeps the transition for a second after the cover is
    /// back in its place. Until then taps here do nothing, and the blur under the
    /// bar is too short. This ends it as soon as the cover stands still.
    func endsCaughtOpening() -> some View {
        background { Catch().accessibilityHidden(true).allowsHitTesting(false) }
    }
}

private struct Catch: UIViewControllerRepresentable {
    func makeUIViewController(context _: Context) -> Catcher { Catcher() }

    func updateUIViewController(_: Catcher, context _: Context) {}
}

private final class Catcher: UIViewController {
    private var ending: Task<Void, Never>?

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        // Only as another page opens over this one, not as this one closes or the
        // tab changes.
        guard let pages = navigationController?.viewControllers, let here = pages.firstIndex(where: holds), here + 2 == pages.count else { return }
        let over = pages[here + 1]
        transitionCoordinator?.notifyWhenInteractionChanges { [weak self] now in
            guard let self else { return }
            // Also when a finger catches it again.
            ending?.cancel()
            let closes = !now.isInteractive && now.isCancelled
            // Its buttons would still take the taps meant for this page.
            over.viewIfLoaded?.isUserInteractionEnabled = !closes
            guard closes else { return }
            ending = Task { [weak self] in await self?.endOnceStill(closing: over, to: pages[here]) }
        }
    }

    /// Follows the cover to its place, which takes the longer the farther the page
    /// was dragged. Leaves it to UIKit if nothing moves, or still does after a second.
    private func endOnceStill(closing over: UIViewController, to page: UIViewController) async {
        guard let window = navigationController?.view.window else { return }
        let step = Duration.milliseconds(20)
        let latest = ContinuousClock.now + .seconds(1)
        // By now the cover is on its way.
        try? await Task.sleep(for: .milliseconds(130))
        let before = Dictionary(Self.places(in: window.layer).map { (ObjectIdentifier($0), $1) }) { first, _ in first }
        try? await Task.sleep(for: step)
        guard !Task.isCancelled,
              let (cover, start) = Self.places(in: window.layer).first(where: { layer, now in before[ObjectIdentifier(layer)].map { Self.distance($0, now) > 1 } ?? false })
        else { return }
        var last = start
        var still = 0
        while still < 2 {
            try? await Task.sleep(for: step)
            guard !Task.isCancelled, ContinuousClock.now < latest, let now = cover.presentation()?.frame else { return }
            still = Self.distance(last, now) < 0.4 ? still + 1 : 0
            last = now
        }
        end(closing: over, to: page)
    }

    /// Where the outer layers are on screen right now, the outermost first. The
    /// cover is one of them, the pages' own contents are not.
    private static func places(in window: CALayer) -> [(CALayer, CGRect)] {
        var found: [(CALayer, CGRect)] = []
        var level = [window]
        for _ in 0 ..< 8 {
            found += level.compactMap { layer in layer.presentation().map { (layer, $0.frame) } }
            level = level.flatMap { $0.sublayers ?? [] }
        }
        return found
    }

    private static func distance(_ a: CGRect, _ b: CGRect) -> CGFloat {
        max(abs(a.minX - b.minX), abs(a.minY - b.minY), abs(a.width - b.width), abs(a.height - b.height))
    }

    private func end(closing over: UIViewController, to page: UIViewController) {
        // Nothing has happened meanwhile. SwiftUI takes it off the tab's pages then.
        guard let navigationController, navigationController.topViewController === over,
              let now = navigationController.transitionCoordinator, now.isCancelled, !now.isInteractive else { return }
        navigationController.popToViewController(page, animated: false)
    }

    private func holds(_ page: UIViewController) -> Bool {
        var parent: UIViewController? = self
        while let now = parent, now !== page { parent = now.parent }
        return parent != nil
    }
}
