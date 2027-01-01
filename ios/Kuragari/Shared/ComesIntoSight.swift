import SwiftUI

extension View {
    /// Says when the page starts to come into sight, also as the one over it
    /// closes, and when it is out of sight. SwiftUI's `onAppear` and
    /// `onDisappear` are left out when a page over it closes while it still opens.
    func onSight(_ tell: @escaping (Bool) -> Void) -> some View {
        background { Sight(tell: tell).accessibilityHidden(true).allowsHitTesting(false) }
    }
}

/// UIKit tells the page's controller each time, and that tells this one in it.
private struct Sight: UIViewControllerRepresentable {
    let tell: (Bool) -> Void

    func makeUIViewController(context _: Context) -> Teller { Teller() }

    func updateUIViewController(_ teller: Teller, context _: Context) { teller.tell = tell }

    final class Teller: UIViewController {
        var tell: (Bool) -> Void = { _ in }

        override func viewWillAppear(_ animated: Bool) {
            super.viewWillAppear(animated)
            tell(true)
        }

        /// A finger may catch the page over it while that still opens. UIKit then
        /// says only at the very end that this one is back, but the transition
        /// knows as the finger takes hold and as it lets go.
        override func viewWillDisappear(_ animated: Bool) {
            super.viewWillDisappear(animated)
            transitionCoordinator?.notifyWhenInteractionChanges { [weak self] now in
                self?.tell(now.isInteractive || now.isCancelled)
            }
        }

        override func viewDidDisappear(_ animated: Bool) {
            super.viewDidDisappear(animated)
            tell(false)
        }
    }
}
