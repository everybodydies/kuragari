import SwiftUI

// Icons that move once, when something is switched on (docs/design/motion.md,
// "Icons that move"). With Reduce Motion they only fade.

/// Shows only the left part of what it is on: a tick is drawn that way, as its
/// line goes from left to right.
struct Reveal: ViewModifier {
    /// 1 is all of it.
    var part: CGFloat

    func body(content: Content) -> some View {
        content.mask(alignment: .leading) {
            // Not quite 0, which can't be drawn.
            Rectangle().scaleEffect(x: max(part, 0.001), anchor: .leading)
        }
    }
}

extension AnyTransition {
    /// A tick that draws itself.
    static var drawn: AnyTransition {
        guard !UIAccessibility.isReduceMotionEnabled else { return .opacity }
        return .asymmetric(insertion: .modifier(active: Reveal(part: 0), identity: Reveal(part: 1)).animation(Theme.draw), removal: .opacity)
    }

    /// The full circle of a download that is there: its arrow falls in from the top.
    static var landed: AnyTransition {
        guard !UIAccessibility.isReduceMotionEnabled else { return .opacity }
        return .asymmetric(
            insertion: .modifier(active: Landing(way: 0), identity: Landing(way: 1)).animation(Theme.fall).combined(with: .opacity),
            removal: .opacity
        )
    }
}

/// "arrow.down.circle.fill" with its arrow on the way in.
private struct Landing: ViewModifier, Animatable {
    /// 1 is there.
    var way: CGFloat

    nonisolated var animatableData: CGFloat {
        get { way }
        set { way = newValue }
    }

    func body(content: Content) -> some View {
        content
            .opacity(way < 1 ? 0 : 1)
            .overlay {
                if way < 1 {
                    ZStack {
                        Image(systemName: "circle.fill").resizable().scaledToFit().foregroundStyle(Theme.accent)
                        // Cut out, as in the symbol itself.
                        CircleArrow(height: way - 1).blendMode(.destinationOut)
                    }
                    .compositingGroup()
                    .transition(.identity)
                }
            }
            // The symbol takes over at once: a fade between two of the same would dim it.
            .transaction { $0.animation = nil }
    }
}

/// The arrow of "arrow.down.circle" without its ring, and only inside it.
private struct CircleArrow: View {
    /// 0 is its place, -1 out of sight above and 1 below.
    let height: CGFloat

    var body: some View {
        GeometryReader { room in
            Image(systemName: "arrow.down.circle")
                .resizable()
                .scaledToFit()
                // Smaller than the ring's inside, or a line of it would come along.
                .mask { Circle().scale(0.7) }
                .offset(y: height * room.size.height)
                .mask { Circle().scale(0.82) }
        }
    }
}

/// "arrow.down.circle" as a download starts: the arrow falls out at the bottom
/// while the next falls in from the top. Begins and ends as the symbol looks.
struct FallingArrow: View {
    @State private var hasFallen = false

    var body: some View {
        ZStack {
            Image(systemName: "circle").resizable().scaledToFit()
            CircleArrow(height: hasFallen ? 1 : 0)
            CircleArrow(height: hasFallen ? 0 : -1)
        }
        .onAppear { withAnimation(Theme.fall) { hasFallen = true } }
    }
}

/// Copy's icon, which becomes a tick for a moment.
struct CopyMark: View {
    let isCopied: Bool

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            mark("doc.on.doc", up: !isCopied)
            mark("checkmark", up: isCopied)
        }
        .animation(Theme.appear, value: isCopied)
        .accessibilityHidden(true)
    }

    private func mark(_ name: String, up: Bool) -> some View {
        Image(systemName: name).scaleEffect(up || reduceMotion ? 1 : 0.6).opacity(up ? 1 : 0)
    }
}
