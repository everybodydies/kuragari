import SwiftUI
import UniformTypeIdentifiers

extension View {
    /// Files, to pick one from. `fileImporter` opens the file where it lies,
    /// which iOS can refuse without a word when the app was signed by another
    /// tool than Xcode: a tap on the file then does nothing. This has iOS copy
    /// the file into the app instead. `done` gets the copy once Files is gone,
    /// so it can ask something, and the copy is deleted after it.
    ///
    /// Any file can be picked: the type iOS gives one depends on where it came
    /// from, so the caller has to say what is wrong with it.
    func picksFile(_ isPresented: Binding<Bool>, done: @escaping (URL) -> Void) -> some View {
        modifier(PicksFile(isPresented: isPresented, done: done))
    }
}

private struct PicksFile: ViewModifier {
    @Binding var isPresented: Bool
    let done: (URL) -> Void

    @State private var picked: URL?
    @State private var isGone = true

    func body(content: Content) -> some View {
        content.sheet(isPresented: $isPresented) {
            isGone = true
            finish()
        } content: {
            FilePicker { url in // `nil` when it was cancelled.
                picked = url
                isPresented = false
                finish()
            }
            .ignoresSafeArea()
            .onAppear { isGone = false }
        }
    }

    /// Files closes by itself, before or after it hands over the copy.
    private func finish() {
        guard isGone, let url = picked else { return }
        picked = nil
        done(url)
        try? FileManager.default.removeItem(at: url)
    }
}

private struct FilePicker: UIViewControllerRepresentable {
    let picked: (URL?) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(picked: picked) }

    func makeUIViewController(context: Context) -> UIDocumentPickerViewController {
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.data], asCopy: true)
        picker.delegate = context.coordinator
        return picker
    }

    func updateUIViewController(_: UIDocumentPickerViewController, context _: Context) {}

    final class Coordinator: NSObject, UIDocumentPickerDelegate {
        private let picked: (URL?) -> Void

        init(picked: @escaping (URL?) -> Void) { self.picked = picked }

        func documentPicker(_: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
            picked(urls.first)
        }

        func documentPickerWasCancelled(_: UIDocumentPickerViewController) { picked(nil) }
    }
}
