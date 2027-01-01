import SwiftUI

/// A to Z along the edge of a long list, to go to a letter: a finger slides
/// over them, and letting go goes there.
struct LetterStrip: View {
    /// Z is at the top.
    let descending: Bool
    let pick: (String) -> Void

    /// Not while the server is away, which knows where a letter starts.
    @Environment(\.isEnabled) private var isEnabled
    /// Under the finger.
    @GestureState private var held: String?
    /// The last one picked, which VoiceOver goes on from.
    @State private var last: String?

    private static let letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ".map(String.init)
    private var letters: [String] { descending ? Self.letters.reversed() : Self.letters }

    var body: some View {
        GeometryReader { room in
            // On its side, an iPhone has room for every second or third one.
            let step = max(1, Int((Double(letters.count) * 12 / max(room.size.height, 1)).rounded(.up)))
            let height = min(room.size.height, 26 * 16)
            VStack(spacing: 0) {
                ForEach(Array(stride(from: 0, to: letters.count, by: step)), id: \.self) { at in
                    Text(letters[at])
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(held.map { near($0, at, step) } == true ? Theme.text : Theme.accent)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .opacity(isEnabled ? 1 : 0.4)
            .animation(Theme.appear, value: isEnabled)
            .frame(width: Self.width, height: height)
            .contentShape(.rect)
            .gesture(
                DragGesture(minimumDistance: 0)
                    .updating($held) { drag, held, _ in held = letter(at: drag.location.y, of: height) }
                    .onEnded { choose(letter(at: $0.location.y, of: height)) }
            )
            .overlay(alignment: .topTrailing) {
                if let held, let at = letters.firstIndex(of: held) {
                    Text(held)
                        .font(.title.bold())
                        .foregroundStyle(Theme.text)
                        .frame(width: 56, height: 56)
                        .background(Theme.raised, in: .rect(cornerRadius: Theme.radius))
                        .overlay { RoundedRectangle(cornerRadius: Theme.radius).strokeBorder(Theme.hairline) }
                        // Beside the finger, which would cover it.
                        .offset(x: -Self.width - 24, y: (Double(at) + 0.5) * height / Double(letters.count) - 28)
                        .allowsHitTesting(false)
                        .transition(.opacity)
                }
            }
            .animation(Theme.press, value: held == nil)
            .frame(maxHeight: .infinity)
        }
        .frame(width: Self.width)
        .sensoryFeedback(.selection, trigger: held) { _, new in new != nil }
        // Larger, there would be room for fewer.
        .dynamicTypeSize(.large)
        .accessibilityElement()
        .accessibilityLabel("Go to letter")
        .accessibilityValue(last ?? "")
        .accessibilityAdjustableAction { direction in
            let at = last.flatMap { letters.firstIndex(of: $0) }
            switch direction {
            case .increment: choose(letters[min(at.map { $0 + 1 } ?? 0, letters.count - 1)])
            case .decrement: choose(letters[max((at ?? 0) - 1, 0)])
            @unknown default: break
            }
        }
    }

    /// As wide as a finger needs at the edge; what shows is in the margin.
    static let width: CGFloat = 20

    private func choose(_ letter: String) {
        // VoiceOver can still change it.
        guard isEnabled else { return }
        last = letter
        pick(letter)
    }

    private func letter(at y: CGFloat, of height: CGFloat) -> String {
        // Without any room there is no height to divide by.
        letters[min(max(Int(y / max(height, 1) * CGFloat(letters.count)), 0), letters.count - 1)]
    }

    /// The one shown at `at` stands for `letter`.
    private func near(_ letter: String, _ at: Int, _ step: Int) -> Bool {
        letters.firstIndex(of: letter).map { $0 / step * step == at } ?? false
    }
}
