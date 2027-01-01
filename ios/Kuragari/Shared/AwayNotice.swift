import KuragariKit
import SwiftUI

/// The app's one notice that something can't be reached, over the tab bar.
/// After a few seconds only its sign stays, over the search button, until all
/// are back. A tap tries again. It lies over the page, which never moves for it.
struct AwayNotice: View {
    /// How much of what is over the tab bar it takes, 0 while it doesn't show.
    @Binding var height: CGFloat
    /// What the card above the tab bar covers.
    let covered: CGFloat

    @Environment(AppModel.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// What the iPhone itself takes at the bottom, or its keyboard.
    @State private var edge: CGFloat = 34
    /// Of the page, between what the iPhone takes at its sides.
    @State private var width: CGFloat = 0
    /// With all of its words.
    @State private var tall: CGFloat = 56
    /// It is out, so it grows with its words. Before, it comes as high as it is.
    @State private var stands = false

    private static let side: CGFloat = 44
    private static let gap: CGFloat = 8

    /// Over a page that says what is wrong itself, only its sign shows: the
    /// words would be there twice, and cover that page's Try Again.
    private var sign: SignLook {
        var sign = app.reach.sign
        if app.reach.failedPages > 0, !sign.tries { sign.open = false }
        return sign
    }
    /// While downloads are picked, their bar is there.
    private var shows: Bool { sign.shows && !app.downloads.isSelecting }

    /// From the edge, or from the keyboard and the search field on it.
    private var bottom: CGFloat { edge > 100 ? 80 : TabBar.height(over: edge) + covered + app.toasts.lift }

    /// The sign is in the middle over the search button, which iOS 26 has apart.
    private var end: CGFloat {
        guard !sign.open else { return Theme.margin }
        if #available(iOS 26, *) { return 30 } else { return Theme.margin }
    }

    var body: some View {
        ZStack(alignment: .bottomTrailing) {
            if shows {
                AwayPanel(
                    sign: sign, size: sign.open ? CGSize(width: max(min(width - 2 * Theme.margin, 480), Self.side), height: tall) : CGSize(width: Self.side, height: Self.side),
                    full: max(min(width - 2 * Theme.margin, 480), Self.side), measured: { new in withAnimation(stands && !reduceMotion ? Theme.move : nil) { tall = new } }
                ) { app.reach.tryAgain() }
                    .padding(.trailing, end)
                    // With Reduce Motion one fades into the other.
                    .id(reduceMotion && sign.open)
                    .transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(y: 12)))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
        .padding(.bottom, bottom)
        .animation(Theme.move, value: shows)
        .animation(Theme.move, value: sign.open)
        .animation(Theme.move, value: covered)
        .animation(Theme.move, value: app.toasts.lift)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.bottom } action: { edge = $0 }
        .onChange(of: shows ? (sign.open ? tall : Self.side) + Self.gap : 0, initial: true) { height = $1 }
        .task(id: shows) {
            stands = false
            guard shows, (try? await Task.sleep(for: .milliseconds(100))) != nil else { return }
            stands = true
        }
        .onChange(of: shows && sign.open) { _, isOut in if isOut { UIAccessibility.say("\(sign.title). \(sign.text)") } }
    }
}

/// The panel, and the round sign it shrinks to. Its words keep their lines
/// meanwhile: they are only covered.
private struct AwayPanel: View {
    let sign: SignLook
    let size: CGSize
    /// How wide it is with its words.
    let full: CGFloat
    /// How high those make it.
    let measured: (CGFloat) -> Void
    let tryAgain: () -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static let icon: CGFloat = 20
    private static let inset: CGFloat = 18
    private static let gap: CGFloat = 14

    private var shape: RoundedRectangle { RoundedRectangle(cornerRadius: 22) }

    var body: some View {
        Button(action: tryAgain) {
            // The words hang from its top, so a longer line doesn't jolt them.
            ZStack(alignment: .topLeading) {
                words
                symbol.padding(.leading, sign.open ? Self.inset : (size.width - Self.icon) / 2).frame(height: size.height)
            }
            .frame(width: size.width, height: size.height, alignment: .topLeading)
            .clipShape(shape)
            .contentShape(shape)
            .background { shape.fill(.black.opacity(0.35)).glass(in: shape, interactive: false) }
        }
        .buttonStyle(.plain)
        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
        .accessibilityLabel(sign.title)
        .accessibilityValue(sign.text)
        .accessibilityHint("Tries again")
    }

    private var words: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(sign.title).font(.subheadline.weight(.semibold)).foregroundStyle(Theme.text)
            Text(sign.text).font(.footnote).foregroundStyle(Theme.secondary)
        }
        // Other words take the place of the old ones at once, and come and go
        // with the panel: a new line would stand where it ends up, under the sign.
        .contentTransition(.identity)
        .multilineTextAlignment(.leading)
        .frame(width: max(full - Self.inset - Self.icon - Self.gap - 16, 0), alignment: .leading)
        .padding(.vertical, 12)
        .frame(minHeight: 56)
        .fixedSize(horizontal: false, vertical: true)
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { measured($0) }
        .padding(.leading, Self.inset + Self.icon + Self.gap)
        .geometryGroup()
        .opacity(sign.open ? 1 : 0)
    }

    /// The crossed-out waves, or an arrow that turns while it tries.
    private var symbol: some View {
        ZStack {
            Image(systemName: "wifi.slash").opacity(sign.tries ? 0 : 1)
            Image(systemName: "arrow.clockwise")
                .symbolEffect(.rotate, options: .repeat(.continuous), isActive: sign.tries && !reduceMotion)
                .opacity(sign.tries ? 1 : 0)
        }
        .font(.system(size: 17, weight: .semibold))
        .foregroundStyle(Theme.warning)
        .frame(width: Self.icon, height: Self.icon)
        .animation(Theme.appear, value: sign.tries)
        // Only the change from one to the other is its own, not the way with the panel.
        .geometryGroup()
    }
}
