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
        // Here, as from iOS 26 it comes out of what it belongs to.
        .confirmationDialog("Discard your changes?", isPresented: asksToDrop, titleVisibility: .visible) {
            Button("Discard Changes", role: .destructive) { dismiss() }
            Button("Keep Editing", role: .cancel) {}
        }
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
