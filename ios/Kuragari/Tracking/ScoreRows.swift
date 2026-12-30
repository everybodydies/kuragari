import SwiftUI

/// A score in a form: said in words, slid to, and with `fine` counted up or
/// down by single points.
struct ScoreRows: View {
    /// 1 to 100, 0 while there is none.
    @Binding var score: Int
    /// Out of 100, as AniList has it, and not only whole tens.
    var fine = false

    @Environment(\.dynamicTypeSize) private var textSize

    private static let words = [
        "Appalling", "Horrible", "Very bad", "Bad", "Average", "Fine", "Good", "Very good", "Great", "Masterpiece",
    ]
    private var ten: Int { score > 0 ? min(max(Int((Double(score) / 10).rounded()), 1), 10) : 0 }
    private var word: String { score > 0 ? Self.words[ten - 1] : "Not rated" }
    private var most: Int { fine ? 100 : 10 }
    private var shown: Int { fine ? score : ten }

    var body: some View {
        Group {
            if fine {
                Stepper(value: $score, in: 0 ... 100) { said }
                    .accessibilityValue(spoken)
            } else {
                said.accessibilityElement(children: .combine)
            }
            slider
                .accessibilityLabel("Score")
                .accessibilityValue(spoken)
        }
        .sensoryFeedback(.selection, trigger: ten)
    }

    private var spoken: String { score > 0 ? "\(shown) out of \(most), \(word)" : word }

    private var said: some View {
        let layout = textSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 8))
        return layout {
            Text(score > 0 ? "\(shown)" : "–")
                .font(.title2.bold().monospacedDigit())
                .contentTransition(Theme.numberChange(to: Double(score)))
            Text(word).foregroundStyle(.secondary)
        }
        .animation(Theme.press, value: score)
    }

    @ViewBuilder private var slider: some View {
        let value = Binding { Double(shown) } set: { new in
            let new = Int(new.rounded()) * (fine ? 1 : 10)
            if new != score { score = new }
        }
        // A step draws a mark for each, of which a hundred would be a smear.
        if fine { Slider(value: value, in: 0 ... 100) } else { Slider(value: value, in: 0 ... 10, step: 1) }
    }
}
