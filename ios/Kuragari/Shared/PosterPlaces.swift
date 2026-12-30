import SwiftUI

/// Which posters of a grid glide when other filters are on: those whose
/// new place is right beside, over or under the old one, also at an angle. All
/// others would cross the screen, so they are other views from then on: the old
/// ones fade, and the new ones arrive (`Arrival`) as those do that weren't there
/// before. In a large library that is nearly all of them. Not watched by the
/// grid, which asks as it is drawn.
final class PosterPlaces {
    private var ids: [String] = []
    /// `nil` before the first ones.
    private var filters: String?
    /// How often each was made anew.
    private var turns: [String: Int] = [:]
    /// Those that are yet to arrive, and how many steps after the first.
    private var arriving: [String: Int] = [:]
    /// The first ones arrive too: they take the place of another wall.
    let isNext: Bool
    /// Of the grid under this one, see `section`.
    private(set) lazy var below = PosterPlaces()

    init(isNext: Bool = false) { self.isNext = isNext }

    /// What the grid knows a poster by, for a jump to it.
    func id(of poster: String) -> String { turns[poster].map { "\(poster) \($0)" } ?? poster }

    /// Takes over what the grid shows now. Asked again for the same, nothing
    /// changes. `stays`: none may glide, as with Reduce Motion.
    func settle(_ new: [String], filters: String, columns: Int, stays: Bool) {
        defer { (ids, self.filters) = (new, filters) }
        guard filters != self.filters else { return }
        let isFirst = self.filters == nil
        arriving = [:]
        let before = Dictionary(ids.enumerated().map { ($1, $0) }) { first, _ in first }
        for (now, id) in new.enumerated() {
            if let was = before[id] {
                let isNear = abs(was / columns - now / columns) <= 1 && abs(was % columns - now % columns) <= 1
                if was == now || isNear && !stays { continue }
            }
            // Also one that wasn't there: it may still be fading from the change
            // before, and would be back at once, without moving.
            if !isFirst { turns[id, default: 0] += 1 }
            if !stays, !isFirst || isNext, now < Self.rows * columns { arriving[self.id(of: id)] = min(now / columns + now % columns, Self.steps) }
        }
    }

    /// These filters leave none, and no grid that would say so: the next ones arrive.
    func empty(filters: String) { settle([], filters: filters, columns: 1, stays: false) }

    /// How many rows of a grid are there from the start, and so can arrive.
    static let rows = 8
    /// From the top left corner on. All that comes later arrives with the last.
    private static let steps = 6

    /// When one arrives, by what the grid knows it by. `nil`: it is just there.
    func step(of id: String) -> Int? { arriving[id] }
    /// A grid that is made anew later has it there at once.
    func arrived(_ id: String) { arriving[id] = nil }

    /// What a grid under another one is known by, with its heading. When other
    /// filters leave another number of posters above it, it fades as a whole:
    /// those that leave it would ride along. A deleted one only moves it up.
    /// Each such grid asks one of its own, then takes `below` for its posters.
    func section(_ name: String, after above: Int, filters: String) -> String {
        let old = id(of: name)
        settle((0 ..< above).map(String.init) + [name], filters: filters, columns: 1, stays: true)
        let new = id(of: name)
        if new != old { below = PosterPlaces(isNext: !UIAccessibility.isReduceMotionEnabled) }
        return new
    }
}

/// How a poster comes and goes with other filters or another order: the new ones
/// rise into their places one after the other, from the top left corner on, and
/// the old ones sink back.
struct Arrival: ViewModifier {
    private let id: String
    private let places: PosterPlaces
    // Both as they were when the poster was made: `places` forgets them.
    @State private var delay: Double
    @State private var isIn: Bool
    @State private var isSeen: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(id: String, places: PosterPlaces) {
        (self.id, self.places) = (id, places)
        let step = places.step(of: id)
        _delay = State(initialValue: Double(step ?? 0) * 0.04)
        _isIn = State(initialValue: step == nil)
        _isSeen = State(initialValue: step == nil)
    }

    func body(content: Content) -> some View {
        content
            .opacity(isSeen ? 1 : 0)
            .offset(y: isIn ? 0 : 56)
            .onAppear {
                guard !isIn else { return }
                // Not `.animation(_:value:)`: a poster that is only just made goes by
                // the animation it was made with, however long that one is.
                withAnimation(.easeOut(duration: 0.18).delay(delay)) { isSeen = true }
                withAnimation(.smooth(duration: 0.55).delay(delay)) { isIn = true }
                places.arrived(id)
            }
            .transition(AnyTransition.asymmetric(
                insertion: isIn ? .opacity.animation(Theme.appear) : .identity,
                removal: (reduceMotion ? AnyTransition.opacity : .opacity.combined(with: .scale(scale: 0.94))).animation(Theme.appear)
            ))
    }
}

extension AnyTransition {
    /// Of a wall that takes the place of another one. `arrives`: its posters do
    /// so by themselves, and what else it shows is just there.
    static func wall(arrives: Bool) -> AnyTransition { .asymmetric(insertion: arrives ? .identity : .opacity, removal: .opacity) }
}
