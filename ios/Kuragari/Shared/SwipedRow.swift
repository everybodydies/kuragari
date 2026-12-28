import SwiftUI
import UIKit

extension View {
    /// For a row with `swipeActions` in a list that can open further down.
    ///
    /// iOS takes each row that was never on screen to be 44 points high and
    /// moves the others once it knows better. One whose swipe is just closing
    /// it forgets: scrolled up, its words were drawn over the row above.
    /// `isRow`: not a card, which has no swipe.
    func staysWhileSwiped(_ isRow: Bool = true) -> some View { background { if isRow { SwipedRow().accessibilityHidden(true) } } }
}

private struct SwipedRow: UIViewRepresentable {
    func makeUIView(context: Context) -> SwipedRowView { SwipedRowView() }
    func updateUIView(_ view: SwipedRowView, context: Context) {}
}

private final class SwipedRowView: UIView {
    private weak var cell: UICollectionViewCell?
    private var moves: NSKeyValueObservation?
    private var closing: Task<Void, Never>?
    /// The height it is kept at instead of its own.
    private var kept: CGFloat?
    private var isPlacing = false

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError("Not from a file") }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        // The cell may be another row's next.
        settle()
        moves = nil
        cell = window == nil ? nil : sequence(first: self as UIView, next: \.superview).lazy.compactMap { $0 as? UICollectionViewCell }.first
        moves = cell?.layer.observe(\.position) { [weak self] _, _ in
            // Only UIKit moves it, on the main thread.
            MainActor.assumeIsolated { self?.moved() }
        }
    }

    /// iOS put the cell somewhere else. While its swipe closes, it is still
    /// drawn at the old height until that is over: so it stays there, and what
    /// is in it moves instead.
    private func moved() {
        guard !isPlacing, let cell, let drawn = cell.layer.presentation()?.position else { return }
        let off = height(of: cell) - drawn.y
        // With an animation, as after a deletion, iOS does move it.
        guard isAside, abs(off) > 0.5, UIView.inheritedAnimationDuration == 0 else { return settle() }
        place(cell, at: drawn.y, shift: off)
        guard closing == nil else { return }
        closing = Task { [weak self] in
            repeat { try? await Task.sleep(for: .milliseconds(100)) } while !Task.isCancelled && self?.isAside == true
            guard !Task.isCancelled else { return }
            self?.settle()
        }
    }

    /// A swipe still has it drawn beside its place.
    private var isAside: Bool {
        guard let cell, let drawn = cell.layer.presentation()?.position else { return false }
        return abs(drawn.x - cell.center.x) > 0.01
    }

    /// Where iOS wants the middle of the cell, which may have moved it only
    /// sideways since.
    private func height(of cell: UICollectionViewCell) -> CGFloat {
        cell.center.y == kept ? cell.center.y + cell.layer.sublayerTransform.m42 : cell.center.y
    }

    /// Puts the cell itself where iOS wants it.
    private func settle() {
        closing?.cancel()
        closing = nil
        guard kept != nil else { return }
        if let cell { place(cell, at: height(of: cell), shift: 0) }
        kept = nil
    }

    private func place(_ cell: UICollectionViewCell, at y: CGFloat, shift: CGFloat) {
        isPlacing = true
        defer { isPlacing = false }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        UIView.performWithoutAnimation {
            cell.center.y = y
            // Its own transform iOS sets back.
            cell.layer.sublayerTransform = CATransform3DMakeTranslation(0, shift, 0)
        }
        CATransaction.commit()
        kept = cell.center.y
    }
}
