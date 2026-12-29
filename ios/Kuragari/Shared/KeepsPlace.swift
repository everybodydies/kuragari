import SwiftUI

extension View {
    /// Keeps a page scrolled to where it was while a video turns the screen:
    /// on its side the page may be too short for that. `list`: what it shows,
    /// if that changes; a place in one list means nothing in another.
    /// `kept`: for a page that is made anew each time it shows.
    func keepsPlace(in list: some Equatable = 0, kept: KeptPlace? = nil) -> some View { modifier(KeepsPlace(list: list, kept: kept)) }
}

/// Where a page is scrolled to. Not watched by the view, or each step of
/// scrolling would draw it again.
final class KeptPlace {
    fileprivate struct Place: Equatable {
        var y: CGFloat
        var width: CGFloat
        /// The page's, of which `y` is a part.
        var height: CGFloat
        /// How far it can scroll.
        var end: CGFloat
    }

    fileprivate var place: Place?
    /// Where to go back to once the page is as wide as it was.
    fileprivate var goal: Place?
    fileprivate var closed: ContinuousClock.Instant?
    /// Where the page was before it is made anew. Not `goal` yet: the old one
    /// may still glide while it fades out.
    fileprivate var left: Place?
    /// What the page showed.
    fileprivate var list = ""
    /// The page was made anew. How high its rows are is then only guessed until
    /// they show, so it needn't be as long as it was.
    fileprivate var isNew = false

    var isAtTop: Bool { (place?.y ?? 0) < 1 }

    /// The page goes, and comes back to here. If it hadn't come back to its
    /// last place yet, that still counts.
    func hold() { left = left ?? goal ?? place }
    /// It starts at its top.
    func forget() { (goal, left) = (nil, nil) }

    fileprivate func comesBack() {
        guard let left else { return }
        // `place` is still the old page's.
        (goal, isNew, self.left, place) = (left, true, nil, nil)
    }
}

private struct KeepsPlace<List: Equatable>: ViewModifier {
    let list: List
    let kept: KeptPlace?

    @Environment(AppModel.self) private var app
    @State private var position = ScrollPosition()
    @State private var own = KeptPlace()

    private var last: KeptPlace { kept ?? own }

    func body(content: Content) -> some View {
        content
            .scrollPosition($position)
            .onScrollGeometryChange(for: KeptPlace.Place.self) {
                KeptPlace.Place(y: $0.contentOffset.y + $0.contentInsets.top, width: $0.containerSize.width, height: $0.contentSize.height, end: $0.contentSize.height + $0.contentInsets.top + $0.contentInsets.bottom - $0.containerSize.height)
            } action: { _, place in
                last.place = place
                goBack()
            }
            .onAppear {
                last.comesBack()
                starts()
                goBack()
            }
            .onScrollPhaseChange { _, phase in
                // Turned since, and scrolled on: the old place is no use.
                if phase == .interacting || phase == .animating { last.goal = nil }
            }
            .onChange(of: list) { starts() }
            .onChange(of: app.playing != nil) { _, plays in
                if plays {
                    // While the page is still turning after a video, where it
                    // is now isn't where it was left.
                    let turns = last.closed.map { ContinuousClock.now - $0 < .seconds(1.5) } ?? false
                    if last.goal == nil || !turns { (last.goal, last.isNew) = (last.place, false) }
                } else {
                    last.closed = .now
                    goBack()
                }
            }
    }

    /// With another list than before, the old place is no use. The page may have
    /// been made anew for it.
    private func starts() {
        let list = String(describing: list)
        if last.list != list { last.goal = nil }
        last.list = list
    }

    /// The page can take a moment to be as long as it was: this comes by
    /// again with each change, until it's there.
    private func goBack() {
        guard app.playing == nil, let goal = last.goal, let place = last.place, place.width == goal.width else { return }
        if abs(place.y - goal.y) < 1 {
            // Still at its place while the page is about to grow or shrink?
            if last.isNew || abs(place.height - goal.height) < 1 { last.goal = nil }
        } else if last.isNew ? place.end >= min(goal.y, goal.end * 0.9) : place.height >= goal.height - 1 {
            position.scrollTo(y: goal.y)
        }
    }
}
