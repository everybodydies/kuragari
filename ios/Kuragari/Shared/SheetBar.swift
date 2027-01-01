import SwiftUI

/// Closes a sheet that has nothing to save. From iOS 26 the system draws it as
/// a cross.
struct CloseButton: View {
    let action: () -> Void

    var body: some View {
        if #available(iOS 26, *) {
            Button(role: .close, action: action).tint(.primary)
        } else {
            Button("Close", action: action)
        }
    }
}

/// Leaves a form without saving. `asksToDrop`: true asks here whether to drop
/// what was changed.
struct CancelButton: View {
    var asksToDrop: Binding<Bool> = .constant(false)
    let action: () -> Void

    @Environment(\.dismiss) private var dismiss

    var body: some View {
        Group {
            if #available(iOS 26, *) {
                Button(role: .cancel, action: action).tint(.primary)
            } else {
                Button("Cancel", role: .cancel, action: action)
            }
        }
        .asks("Discard your changes?", "Discard Changes", isPresented: asksToDrop) { dismiss() }
    }
}

extension View {
    /// Asks out of this button before `action`, which closes the sheet it is in.
    /// Looks like a `confirmationDialog`, but iOS tells of a tap in that only once
    /// it is gone, more than a second later, and the sheet would stay open until
    /// then. If the sheet stays after all, set `isPresented` to false.
    func asks(_ question: String, _ answer: String, isPresented: Binding<Bool>, action: @escaping () -> Void) -> some View {
        popover(isPresented: isPresented) {
            QuestionCard(question: question, answer: answer, action: action)
                .presentationCompactAdaptation(.popover)
        }
    }
}

private struct QuestionCard: View {
    let question: String
    let answer: String
    let action: () -> Void

    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        let isLarge = textSize.isAccessibilitySize
        let width: CGFloat = isLarge ? 356 : 240
        // Long and large, it can be more than there is room for.
        ScrollView {
            VStack(alignment: isLarge ? .leading : .center, spacing: 18) {
                Text(question)
                    // Not that of the bar it comes out of.
                    .font(.body)
                    .foregroundStyle(Theme.text)
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 14)
                    .accessibilityAddTraits(.isHeader)
                Button(answer, role: .destructive, action: action).buttonStyle(AnswerStyle())
            }
            .padding(.top, 22)
            .padding([.horizontal, .bottom], 16)
            // Not the one line of the bar it comes out of.
            .lineLimit(nil)
        }
        .scrollBounceBehavior(.basedOnSize)
        .frame(idealWidth: width, maxWidth: width)
    }
}

private struct AnswerStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .fontWeight(.medium)
            .foregroundStyle(Theme.danger)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity, minHeight: 48)
            .background(.fill.tertiary, in: .rect(cornerRadius: 24))
            .contentShape(.rect(cornerRadius: 24))
            .opacity(configuration.isPressed ? 0.6 : 1)
    }
}

/// Saves a form: a tick from iOS 26, its word before. `isWorking`: it is being
/// saved.
struct SaveButton: View {
    let title: String
    var isWorking = false
    let action: () -> Void

    var body: some View {
        if isWorking {
            ProgressView().accessibilityLabel("Saving")
        } else if #available(iOS 26, *) {
            Button(title, systemImage: "checkmark", role: .confirm, action: action).tint(Theme.brand)
        } else {
            Button(title, action: action).fontWeight(.semibold)
        }
    }
}
