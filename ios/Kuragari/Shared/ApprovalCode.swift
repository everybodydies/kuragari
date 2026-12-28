import SwiftUI
import UIKit

/// A sign-in code to enter somewhere else, and how long it still works.
struct ApprovalCode: View {
    let code: String
    /// When it stops working, if that is known.
    var until: Date?
    var expired = false

    /// How often it was copied.
    @State private var copies = 0
    /// A moment ago.
    @State private var isCopied = false

    var body: some View {
        VStack(spacing: 6) {
            Text(code)
                .font(.system(.largeTitle, design: .monospaced).weight(.bold))
                .kerning(4)
                .minimumScaleFactor(0.5)
                .lineLimit(1)
                .foregroundStyle(expired ? Theme.tertiary : Theme.text)
                .textSelection(.enabled)
                .accessibilityLabel(code.map(String.init).joined(separator: " "))
            if !expired {
                Button { copies += 1 } label: {
                    // Not a Label, which a list spreads out.
                    HStack(spacing: 6) {
                        Image(systemName: isCopied ? "checkmark" : "doc.on.doc")
                        Text(isCopied ? "Copied" : "Copy")
                    }
                        .contentTransition(.opacity)
                        .font(.subheadline.weight(.medium))
                        .frame(minWidth: 88, minHeight: 44)
                        .contentShape(.rect)
                }
                // In a row of a list, the row would take the tap.
                .buttonStyle(.borderless)
                .tint(Theme.accent)
                .accessibilityLabel(isCopied ? "Copied" : "Copy the code")
            }
            if expired {
                line(Text("Code expired")).foregroundStyle(Theme.danger)
            } else if let until {
                line(Text("Code expires in \(Text(timerInterval: min(Date.now, until) ... until, countsDown: true).monospacedDigit())"))
                    .foregroundStyle(Theme.secondary)
            }
        }
        .frame(maxWidth: .infinity)
        .task(id: copies) {
            guard copies > 0 else { return }
            UIPasteboard.general.string = code
            withAnimation(Theme.appear) { isCopied = true }
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled { withAnimation(Theme.appear) { isCopied = false } }
        }
        .sensoryFeedback(.success, trigger: copies)
    }

    private func line(_ text: Text) -> some View {
        text.font(.footnote.weight(.medium)).multilineTextAlignment(.center)
    }
}
