import SwiftUI
import UIKit

/// What is Kuragari's own on the iPhone: the black ground and the accent. All
/// other colours are iOS's, by the names the app uses for them.
enum Theme {
    /// A colour that can be picked for what can be tapped.
    struct Accent {
        let name: String
        let color: Color
        /// Under white text.
        let brand: Color

        init(_ name: String, _ color: UInt32, brand: UInt32) {
            self.name = name
            self.color = Color(hex: color)
            self.brand = Color(hex: brand)
        }
    }

    /// In the order that settings count them. Stronger than on the desktop, as
    /// iOS's own colours are.
    static let accents = [
        Accent("Lavender", 0x9F92FF, brand: 0x6152DF),
        Accent("Blue", 0x60A5FA, brand: 0x2563EB),
        Accent("Teal", 0x2DD4BF, brand: 0x0F766E),
        Accent("Green", 0x4ADE80, brand: 0x15803D),
        Accent("Amber", 0xFBBF24, brand: 0xB45309),
        Accent("Rose", 0xFB7185, brand: 0xE11D48),
    ]

    /// Read from the settings each time, so a view that shows it follows a
    /// new pick.
    private static var picked: Accent {
        let at = Int(AppModel.shared.look.accent)
        return accents[accents.indices.contains(at) ? at : 0]
    }

    static let background = Color("Background")
    static var accent: Color { picked.color }
    static var brand: Color { picked.brand }

    static let text = Color.primary
    static let secondary = Color.secondary
    /// Stands in for a picture that is missing.
    static let tertiary = Color(uiColor: .tertiaryLabel)
    static let field = Color(uiColor: .tertiarySystemFill)
    static let hairline = Color(uiColor: .separator)
    /// Around pictures, many of which end in black.
    static let edge = grey(1, 0.08, clearer: 1, 0.35)
    /// Under pictures while they load.
    static let raised = Color(uiColor: .secondarySystemBackground)
    /// What is in the library.
    static let success = Color.green
    /// What waits for someone.
    static let warning = Color.yellow
    static let danger = Color.red
    /// Behind a swipe that is off for now, such as while its server is away.
    static let swipeOff = Color.gray

    static let radius: CGFloat = 12
    /// Of posters and stills.
    static let artRadius: CGFloat = 10
    /// From the screen's edge to what's on it.
    static let margin: CGFloat = 16
    /// Under the last thing on a page.
    static let pageEnd: CGFloat = 32
    /// Behind marks on a picture, and cards over the video.
    static let overPicture = Color.black.opacity(0.75)

    /// `clearer`: with Increase Contrast on.
    private nonisolated static func grey(_ white: CGFloat, _ alpha: CGFloat = 1, clearer: CGFloat, _ clearerAlpha: CGFloat = 1) -> Color {
        Color(uiColor: UIColor { @Sendable traits in
            traits.accessibilityContrast == .high
                ? UIColor(white: clearer, alpha: clearerAlpha)
                : UIColor(white: white, alpha: alpha)
        })
    }

    // iOS's own springs, which go on from where they are when they are
    // interrupted. None of them bounces.

    /// Something shows up in place.
    static let appear = Animation.smooth(duration: 0.25)
    /// Something slides, grows or opens. With Reduce Motion it is over sooner
    /// and doesn't glide.
    static var move: Animation { UIAccessibility.isReduceMotionEnabled ? appear : .smooth(duration: 0.4) }
    /// A symbol that becomes another one: they shrink and grow, or only fade with Reduce Motion.
    static var symbolChange: ContentTransition { UIAccessibility.isReduceMotionEnabled ? .opacity : .symbolEffect(.replace) }
    /// Digits that change: they roll, or only fade with Reduce Motion.
    static func numberChange(to value: Double? = nil) -> ContentTransition {
        if UIAccessibility.isReduceMotionEnabled { return .opacity }
        return value.map { .numericText(value: $0) } ?? .numericText()
    }
    /// A page as wide as the screen that turns by itself, calmer than a swipe.
    static let turn = Animation.smooth(duration: 0.8)
    /// A clock's hands go on by an hour, the long one once around.
    static let hour = Animation.easeInOut(duration: 1.6)
    /// Something is picked.
    static let press = Animation.snappy(duration: 0.2)
    /// A tick that draws itself.
    static let draw = Animation.easeOut(duration: 0.4)
    /// The arrow of a download: evenly, and it lands softly.
    static let fall = Animation.timingCurve(0.45, 0, 0.25, 1, duration: 0.45)
}

private extension Color {
    init(hex: UInt32) {
        self.init(red: Double(hex >> 16 & 0xFF) / 255, green: Double(hex >> 8 & 0xFF) / 255, blue: Double(hex & 0xFF) / 255)
    }
}

extension View {
    /// Dims what is about to be replaced, but only if that takes a while: a
    /// quick answer would make it flicker. `then`: how what is in it changes as
    /// the new one comes in.
    func dims(_ isOld: Bool, then: Animation = Theme.appear) -> some View {
        opacity(isOld ? 0.5 : 1).animation(isOld ? Theme.appear.delay(0.4) : then, value: isOld)
    }
}

/// A card dims under the finger at once and comes back softly, as in iOS's own
/// apps.
struct CardButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.6 : 1)
            .animation(configuration.isPressed ? nil : Theme.appear, value: configuration.isPressed)
    }
}

/// Clips to what it is on, but not at its top or bottom: what goes on under a
/// bar there stays.
nonisolated struct OpenShape: Shape {
    let open: VerticalEdge

    func path(in rect: CGRect) -> Path {
        let more: CGFloat = 2000
        return Path(CGRect(x: rect.minX, y: open == .top ? rect.minY - more : rect.minY, width: rect.width, height: rect.height + more))
    }
}
