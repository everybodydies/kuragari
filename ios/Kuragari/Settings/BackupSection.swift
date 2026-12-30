import KuragariKit
import SwiftUI
import UniformTypeIdentifiers

/// A settings file that was picked, as it was read.
struct ImportedSettings {
    let name: String
    let bytes: Data
}

/// Every setting as a file, for another iPhone or the desktop app, and back.
struct BackupSection: View {
    @Environment(AppModel.self) private var app
    @State private var picks = false
    @State private var file: ImportedSettings?
    @State private var question = ""
    @State private var asks = false

    var body: some View {
        Section {
            if let rust = app.rust {
                ShareLink(item: SettingsExport(rust: rust), preview: SharePreview("Kuragari settings")) { Text("Export Settings") }.id("Export Settings")
            }
            Button("Import Settings") { picks = true }
                .picksFile($picks) { read($0) }
                .confirmationDialog("Replace your settings?", isPresented: $asks, titleVisibility: .visible, presenting: file) { file in
                    Button("Replace", role: .destructive) { app.importSettings(file) }
                    Button("Cancel", role: .cancel) {}
                } message: { _ in Text(question) }
                .id("Import Settings")
        } header: {
            Text("Backup")
        } footer: {
            Text("The file has every setting, but no sign-ins. The desktop app reads it too, and its own can be imported here: each takes the settings it has.")
        }
    }

    private func read(_ url: URL) {
        guard let rust = app.rust else { return }
        do {
            let handle = try FileHandle(forReadingFrom: url)
            defer { try? handle.close() }
            // Beyond a megabyte it is no settings file, and is refused.
            let found = ImportedSettings(name: url.lastPathComponent, bytes: try handle.read(upToCount: 1024 * 1024 + 1) ?? Data())
            if let ask = try rust.askImport(name: found.name, bytes: found.bytes) {
                (file, question, asks) = (found, ask, true)
            } else {
                app.toasts.say("Your settings already match \(found.name)", error: false, info: true)
            }
        } catch {
            app.toasts.say(AppModel.message(of: error), error: true)
        }
    }
}

/// Every setting back to its default.
struct ResetSection: View {
    @Environment(AppModel.self) private var app
    @State private var asks = false

    var body: some View {
        Section {
            Button("Reset All Settings", role: .destructive) { asks = true }
                .foregroundStyle(Theme.danger)
                .confirmationDialog("Reset all settings?", isPresented: $asks, titleVisibility: .visible) {
                    Button("Reset", role: .destructive) { app.resetSettings() }
                    Button("Cancel", role: .cancel) {}
                } message: {
                    Text("Every setting goes back to its default, also the rows on Home and the languages of each library. Your sign-ins and downloads stay, and so does what you set for single series.")
                }
                .id("Reset All Settings")
        }
    }
}

/// Written when it is shared, with the settings of that moment.
private nonisolated struct SettingsExport: Transferable {
    let rust: Kuragari

    static var transferRepresentation: some TransferRepresentation {
        DataRepresentation(exportedContentType: .json) { Data($0.rust.exportSettings().text.utf8) }
            .suggestedFileName { $0.rust.exportSettings().name }
    }
}
