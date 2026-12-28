import SwiftUI
import UIKit

/// Hears a tap at once, those that follow it quickly on the same half, a finger
/// that stays, and two fingers that tap, or are pulled apart or brought together. iOS's own double tap would hold
/// back every single one until it is sure that no second comes. SwiftUI's
/// tap gestures don't hear taps along the top of the screen.
struct TouchArea: UIViewRepresentable {
    let once: () -> Void
    /// For the second tap and each after it: whether it was on the right half.
    let twice: (Bool) -> Void
    /// Two fingers tapped at the same time.
    let both: () -> Void
    /// Whether the fingers went apart.
    let pinched: (Bool) -> Void
    /// A finger stays on the picture, and later whether it still does.
    let held: (Bool) -> Void

    func makeUIView(context: Context) -> UIView {
        let view = UIView()
        view.addGestureRecognizer(UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.tapped)))
        let both = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.tappedWithBoth))
        both.numberOfTouchesRequired = 2
        view.addGestureRecognizer(both)
        view.addGestureRecognizer(UIPinchGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.pinched)))
        view.addGestureRecognizer(UILongPressGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.held)))
        return view
    }

    func updateUIView(_: UIView, context: Context) { context.coordinator.area = self }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    final class Coordinator: NSObject {
        var area: TouchArea

        /// When the last tap was, on which half, and whether it followed another.
        private var last: (time: TimeInterval, right: Bool, follows: Bool)?

        init(_ area: TouchArea) { self.area = area }

        @objc func tapped(_ tap: UITapGestureRecognizer) {
            guard let view = tap.view else { return }
            let now = ProcessInfo.processInfo.systemUptime
            let right = tap.location(in: view).x > view.bounds.midX
            // Once skipping, the next tap may take its time.
            let follows = last.map { $0.right == right && now - $0.time < ($0.follows ? 0.5 : 0.3) } ?? false
            last = (now, right, follows)
            if follows { area.twice(right) } else { area.once() }
        }

        @objc func tappedWithBoth() {
            // A tap after it is a new one.
            last = nil
            area.both()
        }

        @objc func held(_ press: UILongPressGestureRecognizer) {
            switch press.state {
            case .began: area.held(true)
            // Also when something else takes the finger, as a call does.
            case .ended, .cancelled, .failed: area.held(false)
            default: break
            }
        }

        @objc func pinched(_ pinch: UIPinchGestureRecognizer) {
            guard pinch.state == .changed, abs(pinch.scale - 1) > 0.15 else { return }
            area.pinched(pinch.scale > 1)
            // Heard once; it can go the other way without letting go.
            pinch.scale = 1
        }
    }
}
