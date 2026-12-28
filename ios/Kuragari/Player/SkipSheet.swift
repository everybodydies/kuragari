import KuragariKit
import SwiftUI

/// What is skipped in a show, where that differs from Settings, and the parts
/// whose place the user set in the player.
struct SkipSheet: View {
    let series: String
    let title: String

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var textSize
    @State private var own = Self.asInSettings
    @State private var marked: [SetPart] = []

    private static let asInSettings = ShowSkipping(intro: nil, recap: nil, credits: nil, preview: nil)
    private var changed: Bool { own.intro != nil || own.recap != nil || own.credits != nil || own.preview != nil }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    part("Intros", \.intro, app.playerSettings.skipIntro)
                    part("Recaps", \.recap, app.playerSettings.skipRecap)
                    part("Credits", \.credits, app.playerSettings.skipCredits)
                    part("Previews", \.preview, app.playerSettings.skipPreview)
                    if changed { Button("Use the Settings for All Shows") { set(Self.asInSettings) } }
                } header: {
                    Text(title)
                } footer: {
                    Text("Counts for this show only.")
                }
                if !marked.isEmpty {
                    Section {
                        ForEach(Array(marked.enumerated()), id: \.offset) { _, part in
                            VStack(alignment: .leading, spacing: 2) {
                                Text(part.title)
                                Text(part.detail).font(.subheadline).foregroundStyle(Theme.secondary)
                            }
                            .accessibilityElement(children: .combine)
                            .swipeActions { Button("Remove", systemImage: "trash", role: .destructive) { remove(part) }.tint(.red) }
                            .contextMenu { Button("Remove", systemImage: "trash", role: .destructive) { remove(part) } }
                        }
                    } header: {
                        Text("Set in the Player")
                    } footer: {
                        Text("Swipe one to remove it.")
                    }
                }
            }
            .navigationTitle("Skip Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { CloseButton { dismiss() } } }
        }
        .tint(Theme.accent)
        .presentationDetents([.medium, .large])
        .showsToasts()
        .onAppear(perform: read)
    }

    private func read() {
        guard let rust = app.rust else { return }
        own = rust.showSkipping(seriesId: series)
        withAnimation(Theme.move) { marked = rust.setParts(seriesId: series) }
    }

    private func remove(_ part: SetPart) {
        do {
            guard let removed = try app.rust?.removePart(seriesId: series, season: part.season, kind: part.kind) else { return }
            app.toasts.say(removed.message(), error: false, offer: .init(id: .random(in: .min ... .max), label: "Undo") {
                do { try removed.undo() } catch { app.toasts.say("Couldn't put it back.", error: true) }
                read()
            })
        } catch {
            app.toasts.say("Couldn't remove it.", error: true)
        }
        read()
    }

    @ViewBuilder private func part(_ title: String, _ part: WritableKeyPath<ShowSkipping, SkipMode?>, _ usual: SkipMode) -> some View {
        let choice = Picker(title, selection: Binding { own[keyPath: part] } set: { new in
            var changed = own
            changed[keyPath: part] = new
            set(changed)
        }) {
            Text("As in Settings: \(usual.name)").tag(SkipMode?.none)
            ForEach(SkipMode.all, id: \.self) { Text($0.name).tag(SkipMode?.some($0)) }
        }
        // A menu's row cuts what is picked in the middle of a word.
        if textSize.isAccessibilitySize { choice.pickerStyle(.navigationLink) } else { choice }
    }

    private func set(_ new: ShowSkipping) {
        do {
            try app.rust?.setShowSkipping(seriesId: series, skipping: new)
            withAnimation(Theme.move) { own = new }
        } catch {
            app.toasts.say("Couldn't save that choice.", error: true)
        }
    }
}
