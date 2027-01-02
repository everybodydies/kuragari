import SwiftUI

extension EnvironmentValues {
    /// The player's controls are up. Each piece of glass goes by itself, as
    /// fading what holds it would flatten it.
    @Entry var controlsShown = true
}

extension View {
    /// Glass that comes and goes with the player's controls and keeps its
    /// place meanwhile, so that nothing beside it moves.
    func controlGlass(in shape: some InsettableShape = .capsule, interactive: Bool = true) -> some View {
        modifier(ControlGlass(shape: shape, interactive: interactive))
    }

    /// A sign that says for a moment what a finger does to the video. The glass of the
    /// buttons, slightly darkened: a bright picture would drown its white symbol.
    func signGlass(in shape: some InsettableShape) -> some View {
        glass(tint: .black.opacity(0.35), in: shape, interactive: false)
            .background { if #unavailable(iOS 26) { shape.fill(.ultraThinMaterial) } }
    }

    /// A card over the video, for reading as much as for tapping: darker than
    /// a control's glass, or a bright picture would drown its words.
    func cardGlass(radius: CGFloat = PlayerLook.cardRadius) -> some View {
        // Glass lets touches through: one beside a button would close the panel.
        background { Color.clear.contentShape(.rect).onTapGesture {}.accessibilityHidden(true) }
            .clipShape(.rect(cornerRadius: radius))
            .background { if #unavailable(iOS 26) { RoundedRectangle(cornerRadius: radius).fill(.ultraThinMaterial) } }
            .glass(tint: .black.opacity(0.65), in: .rect(cornerRadius: radius), interactive: false)
    }

    /// A panel that floats at the right of the video, over its whole height.
    func sidePanel() -> some View {
        frame(width: PartsPanel.width)
            .frame(maxHeight: .infinity)
            .cardGlass(radius: PlayerLook.panelRadius)
            .padding(.vertical, 12)
            .ignoresSafeArea(.container, edges: .bottom)
    }
}

enum PlayerLook {
    static let cardRadius: CGFloat = 24
    static let panelRadius: CGFloat = 28
    /// Quiet words on a panel. iOS's own grey goes with the glass behind it,
    /// and can't be read over a bright picture.
    static let quiet = Color.white.opacity(0.7)
    /// What the title leaves free at the right for a button or a card.
    static let offerRoom: CGFloat = 300
    static let cardRoom: CGFloat = 356
    /// Two buttons in larger text, one with a time over an hour.
    static let largeRoom: CGFloat = 490
    /// The song's note beside those two or the card, with its gap.
    static func noteRoom(for model: PlayerModel) -> CGFloat { model.songNow == nil ? 0 : 52 }
    static func pairRoom(in size: DynamicTypeSize) -> CGFloat { size > .xLarge ? largeRoom : cardRoom }
    /// Nothing while there is no button. The way back from a long pull stands
    /// beside the button that skips.
    static func room(for model: PlayerModel, in size: DynamicTypeSize) -> CGFloat {
        if model.pulledFrom != nil, model.skippable != nil { return pairRoom(in: size) + noteRoom(for: model) }
        return model.pulledFrom != nil || model.skippable != nil || model.wayBack != nil || model.ahead != nil || model.songNow != nil ? offerRoom : 0
    }
    /// The controls come and go.
    static let controls = Animation.smooth(duration: 0.22)
    /// A panel slides in or out.
    static let panel = Animation.smooth(duration: 0.32)
    /// The arrow of a skip goes round. A second tap takes it on from where it is.
    static let turn = Animation.smooth(duration: 0.5)
}

private struct ControlGlass<Ground: InsettableShape>: ViewModifier {
    let shape: Ground
    let interactive: Bool

    @Environment(\.controlsShown) private var shown

    func body(content: Content) -> some View {
        if #available(iOS 26, *) {
            // Not `.identity` while hidden: turned back halfway, as by the
            // second of two taps, that shows the bare glass for a moment.
            content
                .glassEffect(.regular.interactive(interactive), in: shape)
                .opacity(shown ? 1 : 0)
        } else {
            content.glass(in: shape, interactive: interactive).opacity(shown ? 1 : 0)
        }
    }
}

/// A symbol in the player's glass: only the symbol answers, as the glass does
/// that by itself.
struct PlayerSymbolStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(.white)
            .opacity(isEnabled ? configuration.isPressed ? 0.6 : 1 : 0.4)
            .animation(Theme.press, value: configuration.isPressed)
            .animation(Theme.appear, value: isEnabled)
    }
}
