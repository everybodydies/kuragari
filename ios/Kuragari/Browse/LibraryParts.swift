import SwiftUI

/// What the switch between Library's parts shows, and what was picked on it:
/// it is in the tab bar, outside of Library.
struct LibraryParts {
    /// One of several to show in a part: a library, or a list.
    struct Choice: Equatable {
        struct One: Equatable, Identifiable {
            let id: String
            let name: String
            var symbol: String?
        }

        let title: String
        let picked: String
        let all: [One]
    }

    /// Library shows its parts, not a page opened from them.
    var show = false
    /// The switch is in one row with the shrunk tabs.
    var isInRow = false
    /// What a second tap on the part that shows offers.
    var choice: Choice?
    /// Picked on the switch, until Library shows it.
    var wished: LibraryView.Part?
    var wishedChoice: String?
}

/// Goes between the three parts of Library. The one that shows has an arrow if
/// it has a menu, of all libraries or lists.
private struct PageSwitch: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage("library.shows") private var shown = LibraryView.Part.library
    /// Its width, which goes with the size of the text.
    @State private var arrow: CGFloat = 10

    private static let gap: CGFloat = 5
    private var aside: CGFloat { (Self.gap + arrow) / 2 }

    private var picked: LibraryView.Part { app.parts.wished ?? shown }

    private var choice: LibraryParts.Choice? { app.parts.wished == nil ? app.parts.choice : nil }

    private var selection: Binding<LibraryView.Part> { Binding { picked } set: { app.parts.wished = $0 } }

    var body: some View {
        // Only its size is used: SwiftUI's can't move a word aside for the arrow.
        Picker("Show", selection: selection) {
            ForEach(LibraryView.Part.allCases, id: \.self) { Text($0.name).tag($0) }
        }
        .pickerStyle(.segmented)
        .controlSize(.large)
        .hidden()
        .overlay {
            // Word and arrow are in the middle together.
            Segments(picked: selection, aside: choice == nil ? 0 : aside)
                .animation(reduceMotion ? nil : Theme.appear, value: choice == nil)
                // From one with a menu to another, `choice` is never nil.
                .animation(reduceMotion ? nil : Theme.appear, value: picked)
        }
        .overlay {
            // The system's control has no menus: one lies over its part.
            HStack(spacing: 0) {
                ForEach(LibraryView.Part.allCases, id: \.self) { part in
                    if part == picked, let choice {
                        ChoiceMenu(choice: choice) {
                            HStack(spacing: Self.gap) {
                                // The control shows it, in this size.
                                Text(part.name).font(.footnote.weight(.medium)).fixedSize().hidden()
                                Arrow().onGeometryChange(for: CGFloat.self) { $0.size.width } action: { arrow = $0 }
                            }
                        }
                        // It goes with the word, or that would run into it. With
                        // Reduce Motion the word jumps, so it is gone at once.
                        .transition(
                            reduceMotion ? .asymmetric(insertion: .opacity, removal: .identity)
                                : .opacity.combined(with: .offset(x: aside)).combined(with: AnyTransition(GoesUntouched()))
                        )
                    } else {
                        Color.clear.allowsHitTesting(false)
                    }
                }
            }
            .animation(Theme.appear, value: picked)
        }
    }
}

/// On its way out it takes no taps: the menu of the part before would open
/// instead of that part.
private struct GoesUntouched: Transition {
    func body(content: Content, phase: TransitionPhase) -> some View { content.allowsHitTesting(phase != .didDisappear) }
}

/// The system's control without the grey behind its parts. The switch lies on
/// glass, which showed around that as a second capsule. UIKit has no setting
/// for it: its own background image would take the light capsule away too.
private final class OnGlass: UISegmentedControl {
    override func layoutSubviews() {
        super.layoutSubviews()
        // Its first plain pictures, one for each part. The words can be in a
        // kind of picture too. Should iOS build it another way, the grey is
        // only back.
        for grey in subviews.filter({ $0.isMember(of: UIImageView.self) }).prefix(numberOfSegments) { grey.isHidden = true }
    }
}

/// The system's control, with the word of the part that shows moved to the left.
private struct Segments: UIViewRepresentable {
    @Binding var picked: LibraryView.Part
    let aside: CGFloat

    private static let parts = LibraryView.Part.allCases

    final class Coordinator {
        var pick: (Int) -> Void = { _ in }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> UISegmentedControl {
        let control = OnGlass(items: Self.parts.map(\.name))
        control.addAction(UIAction { [weak control, coordinator = context.coordinator] _ in
            if let control { coordinator.pick(control.selectedSegmentIndex) }
        }, for: .valueChanged)
        return control
    }

    /// All the room of the large picker: by itself it is only 32 pt high.
    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UISegmentedControl, context: Context) -> CGSize? {
        proposal.replacingUnspecifiedDimensions()
    }

    func updateUIView(_ control: UISegmentedControl, context: Context) {
        context.coordinator.pick = { [picked = $picked] in
            if Self.parts.indices.contains($0) { picked.wrappedValue = Self.parts[$0] }
        }
        let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(context.environment.dynamicTypeSize))
        let size = UIFont.preferredFont(forTextStyle: .footnote, compatibleWith: traits).pointSize
        if (control.titleTextAttributes(for: .normal)?[.font] as? UIFont)?.pointSize != size {
            control.setTitleTextAttributes([.font: UIFont.systemFont(ofSize: size, weight: .regular)], for: .normal)
            control.setTitleTextAttributes([.font: UIFont.systemFont(ofSize: size, weight: .medium)], for: .selected)
        }
        let at = Self.parts.firstIndex(of: picked) ?? 0
        if control.selectedSegmentIndex != at { control.selectedSegmentIndex = at }

        let offsets = Self.parts.indices.map { CGSize(width: $0 == at ? -aside : 0, height: 0) }
        guard Self.parts.indices.contains(where: { control.contentOffsetForSegment(at: $0) != offsets[$0] }) else { return }
        // The word glides aside as the arrow appears.
        context.animate {
            for (index, offset) in offsets.enumerated() { control.setContentOffset(offset, forSegmentAt: index) }
            control.layoutIfNeeded()
        }
    }
}

private struct Arrow: View {
    var body: some View {
        Image(systemName: "chevron.up")
            .font(.caption2.weight(.bold))
            .foregroundStyle(Theme.text)
            .fixedSize()
    }
}

/// The switch in one row with the shrunk tabs, where three names don't fit:
/// the part that shows has its name, the others are symbols.
private struct SmallSwitch: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage("library.shows") private var shown = LibraryView.Part.library
    @Namespace private var places
    /// What was tapped is another view once it shows, which VoiceOver stays on.
    @AccessibilityFocusState private var read: LibraryView.Part?
    /// Under the finger.
    @State private var pressed: LibraryView.Part?
    /// Wide until it is known, as nearly every iPhone is.
    @State private var width: CGFloat = .infinity

    /// Of a symbol. With Display Zoom the longest name needs some of it.
    private var narrow: CGFloat { min(max((width - 76) / 2, 44), 48) }

    private var picked: LibraryView.Part { app.parts.wished ?? shown }

    private var choice: LibraryParts.Choice? { app.parts.wished == nil ? app.parts.choice : nil }

    var body: some View {
        HStack(spacing: 0) {
            ForEach(LibraryView.Part.allCases, id: \.self) { part in
                // What is seen stays one view, and only what is tapped is
                // another once its menu is known: a name would jump in.
                face(part)
                    .accessibilityHidden(true)
                    .overlay { target(part).accessibilityFocused($read, equals: part) }
                    .matchedGeometryEffect(id: part, in: places)
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        // One capsule for all, which slides to the part that was tapped.
        .background { Capsule().fill(.white.opacity(0.3)).matchedGeometryEffect(id: picked, in: places, isSource: false) }
        // As far from the glass at the ends as above and below.
        .padding(4)
        .animation(reduceMotion ? nil : Theme.move, value: picked)
        .onChange(of: shown) { read = shown }
        .accessibilityElement(children: .contain)
    }

    private func face(_ part: LibraryView.Part) -> some View {
        ZStack {
            if part == picked {
                HStack(spacing: 6) {
                    Text(part.name)
                        .font(.subheadline.weight(.semibold))
                        .lineLimit(1)
                        // Smaller only where it can't fit, not while it slides.
                        .minimumScaleFactor(0.7)
                        .fixedSize(horizontal: narrow == 48, vertical: false)
                    if choice != nil { Arrow().transition(.opacity) }
                }
                .animation(reduceMotion ? nil : Theme.appear, value: choice == nil)
                .transition(reduceMotion ? .identity : Self.swap)
            } else {
                Image(systemName: part.symbol).font(.body.weight(.medium)).transition(reduceMotion ? .identity : Self.swap)
            }
        }
        .foregroundStyle(Theme.text)
        // The light capsule over a bright cover is nearly as light as the words.
        .shadow(color: .black.opacity(0.5), radius: 2)
        .opacity(pressed == part ? 0.6 : 1)
        .animation(Theme.press, value: pressed == part)
        .frame(minWidth: narrow, maxWidth: part == picked ? .infinity : narrow, maxHeight: .infinity)
        // A name has its room only at the end.
        .clipped()
    }

    /// The old one is gone before the new one comes, or both could be read
    /// through each other.
    private static let swap = AnyTransition.asymmetric(
        insertion: .opacity.animation(.easeOut(duration: 0.16).delay(0.06)),
        removal: .opacity.animation(.easeOut(duration: 0.1))
    )

    @ViewBuilder private func target(_ part: LibraryView.Part) -> some View {
        if part != picked {
            Button { app.parts.wished = part } label: { Color.clear.contentShape(.rect) }
                .buttonStyle(Pressing { if $0 { pressed = part } else if pressed == part { pressed = nil } })
                .accessibilityLabel(part.name)
                .transition(.identity)
        } else if let choice {
            ChoiceMenu(choice: choice, part: part.name) { Color.clear }
                .buttonStyle(.plain)
                .accessibilityAddTraits(.isSelected)
                // Gone at once, or it would open instead of its part.
                .transition(.identity)
        } else {
            Color.clear
                .accessibilityElement()
                .accessibilityLabel(part.name)
                .accessibilityAddTraits(.isSelected)
        }
    }
}

/// Shows nothing itself, and says when a finger is on it.
private struct Pressing: ButtonStyle {
    let tell: (Bool) -> Void

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .onChange(of: configuration.isPressed) { tell(configuration.isPressed) }
            // Tapped, it is gone before the finger is.
            .onDisappear { tell(false) }
    }
}

private extension LibraryView.Part {
    var name: String {
        switch self {
        case .library: "Library"
        case .lists: "Lists"
        case .discover: "Discover"
        }
    }

    /// The books are those of "In library"; the tab beside has the squares.
    var symbol: String {
        switch self {
        case .library: "books.vertical"
        case .lists: "list.bullet"
        case .discover: "safari"
        }
    }
}

/// All libraries or lists, on a tap on the part that shows.
private struct ChoiceMenu<Label: View>: View {
    let choice: LibraryParts.Choice
    /// Said first, where nothing else says which part shows.
    var part: String?
    @ViewBuilder let label: Label

    @Environment(AppModel.self) private var app

    var body: some View {
        Menu {
            Picker(choice.title, selection: Binding { choice.picked } set: { app.parts.wishedChoice = $0 }) {
                ForEach(choice.all) { one in
                    if let symbol = one.symbol { SwiftUI.Label(one.name, systemImage: symbol).tag(one.id) } else { Text(one.name).tag(one.id) }
                }
            }
        } label: {
            label
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .contentShape(.rect)
        }
        .menuOrder(.fixed)
        .accessibilityLabel("\(part.map { "\($0), " } ?? "")Choose a \(choice.title)")
        .accessibilityValue(choice.all.first { $0.id == choice.picked }?.name ?? "")
    }
}

/// The switch in the tab bar, in the thumb's reach: over the tabs, and in one
/// row with them once they shrink, as the small player in Apple Music.
@available(iOS 26, *)
struct SwitchInTabBar: View {
    @Environment(AppModel.self) private var app
    @Environment(\.tabViewBottomAccessoryPlacement) private var placement

    private var isInRow: Bool { placement == .inline }

    var body: some View {
        ZStack {
            if isInRow { SmallSwitch().transition(.opacity) } else { PageSwitch().transition(.opacity) }
        }
        // No padding for both: the large one's capsule has its gap already.
        // Its words would no longer fit.
        .dynamicTypeSize(...(isInRow ? DynamicTypeSize.xLarge : .xxxLarge))
        .animation(Theme.appear, value: isInRow)
        .onChange(of: isInRow, initial: true) { app.parts.isInRow = isInRow }
    }
}

/// Before iOS 26.1 it floats over the tab bar, as in Photos between years and
/// months.
struct FloatingSwitch: View {
    var body: some View {
        PageSwitch()
            .padding(3)
            // Over bright posters the words would be hard to read.
            .background(.black.opacity(0.35), in: .capsule)
            .glass(in: .capsule, interactive: false)
            .frame(maxWidth: 340)
            // Its words would no longer fit.
            .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
            .padding(.horizontal, Theme.margin)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity)
    }
}
