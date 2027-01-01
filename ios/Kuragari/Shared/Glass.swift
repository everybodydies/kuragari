import SwiftUI

extension View {
    /// Liquid Glass behind a control, which gives under the finger. Before
    /// iOS 26, a blurred ground with an edge.
    ///
    /// For what is tapped or floats over a page: never behind cards or rows,
    /// nor on top of other glass. It comes last, after padding and frames.
    /// Fading a parent flattens it, so what comes and goes has its transition
    /// on the glass itself. `interactive`: false for a panel, which mustn't
    /// bend under the finger.
    @ViewBuilder func glass(tint: Color? = nil, in shape: some InsettableShape = .capsule, interactive: Bool = true) -> some View {
        if #available(iOS 26, *) {
            glassEffect(.regular.tint(tint).interactive(interactive), in: shape)
        } else if let tint {
            background(tint, in: shape)
        } else {
            background(.ultraThinMaterial, in: shape)
                .overlay { shape.strokeBorder(Theme.hairline) }
        }
    }
}

extension View {
    /// A row of capsules with a symbol each, as wide as the button over them,
    /// as in Infuse.
    func symbolButtons() -> some View {
        labelStyle(.iconOnly).menuStyle(.button).buttonStyle(.bordered).buttonBorderShape(.capsule).tint(.primary)
            // Larger, the row would be wider than the screen.
            .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
    }
}

/// The one main action of a screen, in the system's own prominent button.
struct PrimaryButtonStyle: PrimitiveButtonStyle {
    /// As wide as there is room, or only as its words: under a message.
    var fills = true
    var size = ControlSize.large
    /// Red for one that deletes.
    var tint = Theme.brand

    @Environment(\.isEnabled) private var isEnabled

    @ViewBuilder func makeBody(configuration: Configuration) -> some View {
        let button = Button(role: configuration.role, action: configuration.trigger) {
            configuration.label
                .fontWeight(.semibold)
                // Not as what it's in has its words, which stay bright when it's off.
                .foregroundStyle(isEnabled ? AnyShapeStyle(.white) : AnyShapeStyle(.tertiary))
                .multilineTextAlignment(.center)
                .frame(maxWidth: fills ? .infinity : nil)
        }
        .buttonBorderShape(.capsule)
        .controlSize(size)
        // On the dark glass of a panel, a prominent one that is off is a black
        // pill with bright words.
        if isEnabled {
            button.buttonStyle(.borderedProminent).tint(tint)
        } else {
            button.buttonStyle(.bordered).tint(.primary)
        }
    }
}

/// Play is white, as in Apple's TV app: nothing else on a page is.
struct PlayButtonStyle: PrimitiveButtonStyle {
    var fills = true
    var size = ControlSize.large

    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        let button = Button(role: configuration.role, action: configuration.trigger) {
            configuration.label
                .fontWeight(.semibold)
                .foregroundStyle(isEnabled ? AnyShapeStyle(.black) : AnyShapeStyle(.tertiary))
                .padding(.horizontal, fills ? 0 : 12)
                .frame(maxWidth: fills ? .infinity : nil)
        }
        .buttonBorderShape(.capsule)
        .controlSize(size)
        // Off as the other main buttons are: it waits for the server. In one
        // place, so that the one that leaves moves along with the one that comes.
        ZStack {
            if isEnabled {
                button.buttonStyle(.borderedProminent).tint(.white)
            } else {
                // On the glass of a sheet it would be black.
                button.buttonStyle(.bordered).tint(.primary).environment(\.backgroundMaterial, nil)
            }
        }
        .geometryGroup()
    }
}

/// What Play says, with how far the title is, as in Apple's TV app.
struct PlayLabel: View {
    let title: String
    let progress: Float

    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "play.fill")
            // The words need its room in very large text.
            if progress > 0, !textSize.isAccessibilitySize {
                Capsule()
                    .fill(.black.opacity(0.25))
                    .frame(width: 44, height: 4)
                    .overlay(alignment: .leading) { Capsule().fill(.black).frame(width: 44 * CGFloat(min(progress, 1)), height: 4) }
                    .accessibilityHidden(true)
            }
            Text(title).lineLimit(1).minimumScaleFactor(0.6)
        }
        .accessibilityElement(children: .combine)
        .accessibilityValue(progress > 0 ? "\(Int(progress * 100))% watched" : "")
    }
}

/// The quieter button beside or under a main one.
struct SecondaryButtonStyle: PrimitiveButtonStyle {
    var fills = true
    var size = ControlSize.large

    func makeBody(configuration: Configuration) -> some View {
        Button(role: configuration.role, action: configuration.trigger) {
            configuration.label
                .fontWeight(.semibold)
                .multilineTextAlignment(.center)
                .frame(maxWidth: fills ? .infinity : nil)
        }
        .buttonStyle(.bordered)
        .buttonBorderShape(.capsule)
        .controlSize(size)
        .tint(configuration.role == .destructive ? Theme.danger : .primary)
    }
}

/// A button's words, with a spinner before them while it works.
struct WaitingLabel: View {
    let title: String
    /// Instead of the title, while it works.
    var meanwhile: String?
    let waits: Bool

    var body: some View {
        HStack(spacing: 10) {
            if waits {
                // A large button makes its spinner large too, and even the small
                // one is taller than small text: neither may make the button grow.
                ProgressView().controlSize(.regular).tint(.white).frame(height: 0)
            }
            Text(waits ? meanwhile ?? title : title)
        }
    }
}

extension View {
    /// The system's round button around a symbol, for buttons and menus.
    /// `floats`: over a picture, where iOS 26 has glass.
    @ViewBuilder func roundButton(floats: Bool = false) -> some View {
        let round = labelStyle(.iconOnly).menuStyle(.button).buttonBorderShape(.circle).controlSize(.large)
        if floats, #available(iOS 26, *) {
            round.buttonStyle(.glass)
        } else {
            round.buttonStyle(.bordered)
        }
    }
}

extension View {
    /// Buttons that stay at the bottom while the page goes on under them. It
    /// fades there, or its words would show through one that is off.
    @ViewBuilder func barAtBottom(@ViewBuilder _ bar: () -> some View) -> some View {
        if #available(iOS 26, *) {
            safeAreaBar(edge: .bottom, content: bar)
        } else {
            safeAreaInset(edge: .bottom) { bar().frame(maxWidth: .infinity).background(.bar) }
        }
    }
}

/// Between buttons in the bar that don't belong together, which iOS 26 would
/// otherwise put on one piece of glass.
struct BarGap: ToolbarContent {
    var body: some ToolbarContent {
        if #available(iOS 26, *) { ToolbarSpacer(.fixed, placement: .topBarTrailing) }
    }
}

extension View {
    /// The blur under the bar stays while it has no title. Without one iOS takes it
    /// away, and what was scrolled under the bar shows through.
    @ViewBuilder func barGround(stays: Bool) -> some View {
        if #available(iOS 26, *) { scrollEdgeEffectStyle(stays ? .hard : .automatic, for: .top) } else { self }
    }
}
