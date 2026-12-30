import KuragariKit
import SwiftUI

/// Settings' page about downloads.
struct DownloadSettingsView: View {
    @Environment(AppModel.self) private var app
    /// What to ask before "Delete when completed" goes on.
    @State private var question: String?
    /// What the saved pictures take, in bytes.
    @State private var pictures = ArtworkLoader.shared.size
    /// Why waiting downloads were held back, as the page opened: a list can't
    /// slide to a footer of another height, it would jump.
    @State private var heldBack: String?

    private static let limits: [UInt32] = [0, 5, 10, 20, 50, 100, 200]

    private static func limit(_ gb: UInt32) -> String { gb == 0 ? "No limit" : "\(gb) GB" }

    private var settings: DownloadSettings { app.downloads.settings }

    private var auto: String {
        if settings.watchesList { return settings.autoWatching && settings.autoWatchingSimkl ? "Watching lists" : "Watching list" }
        let count = app.downloads.auto.count
        return count == 0 ? "Off" : count == 1 ? "1 series" : "\(count) series"
    }

    /// What waiting downloads do once the app is left.
    private var whileAway: String {
        let held = "iOS may hold the next downloads until your iPhone charges on Wi-Fi or you open Kuragari again."
        guard #available(iOS 26, *) else { return "While Kuragari is closed, \(held)" }
        if let why = heldBack {
            return "iOS didn't let Kuragari go on in the background last time (\(why)). Check that Background App Refresh is on for Kuragari, then restart your iPhone and download more than \(settings.atOnce) at once to try again. Until that works, \(held)"
        }
        return "Downloads you started go on in the background, and your iPhone shows how far they are. If they are stopped there, or make no progress for a while, \(held)"
    }

    var body: some View {
        List {
            Section {
                Toggle("Don't Download Over Cellular", isOn: Binding(get: { settings.notOnCellular }, set: { on in app.downloads.set { $0.notOnCellular = on } })).id("Don't Download Over Cellular")
                    .tint(Theme.brand)
            } footer: {
                Text("Downloads wait for Wi-Fi and then start by themselves.")
            }
            Section {
                ChoiceRow(
                    name: "Quality", value: DownloadChoice.quality(settings.quality),
                    picked: Binding(get: { settings.quality }, set: { new in app.downloads.set { $0.quality = new } }),
                    custom: [CustomNumber(range: 1 ... 200, unit: "Mbit/s") { $0 }]
                ) {
                    ForEach(DownloadChoice.qualities(with: settings.quality), id: \.self) { Text(DownloadChoice.quality($0)).tag($0) }
                }
                ChoiceRow(
                    name: "Downloads at the Same Time", value: "\(settings.atOnce)",
                    picked: Binding(get: { settings.atOnce }, set: { new in app.downloads.set { $0.atOnce = new } })
                ) {
                    ForEach([UInt32](1 ... 4), id: \.self) { Text("\($0)").tag($0) }
                }
                ChoiceRow(
                    name: "Space Limit", value: Self.limit(settings.limitGb),
                    picked: Binding(get: { settings.limitGb }, set: { new in app.downloads.set { $0.limitGb = new } }),
                    custom: [CustomNumber(range: 1 ... 100_000, unit: "GB") { $0 }]
                ) {
                    ForEach(Self.limits.with(settings.limitGb), id: \.self) { Text(Self.limit($0)).tag($0) }
                }
            } footer: {
                Text("Anything but the original file is converted by your server, which takes longer and keeps only your preferred audio languages. \(whileAway)")
            }
            Section {
                Toggle("Download Subtitle Files", isOn: Binding(get: { settings.subtitleFiles }, set: { on in app.downloads.set { $0.subtitleFiles = on } })).id("Download Subtitle Files")
                    .tint(Theme.brand)
            } footer: {
                Text("Subtitles stored next to the video on your server. Subtitles inside the video always come along.")
            }
            Section {
                Toggle("Play the Downloaded Copy", isOn: Binding(get: { settings.playsDownloads }, set: { on in app.downloads.set { $0.playsDownloads = on } })).id("Play the Downloaded Copy")
                    .tint(Theme.brand)
            } footer: {
                Text(settings.playsDownloads
                    ? "It starts at once and uses no data, also while your server can be reached."
                    : "Videos stream while your server can be reached. A download plays only without it.")
            }
            Section {
                NavigationLink { AutoDownloadsView() } label: {
                    LabeledContent("Auto-download", value: auto)
                }
                .id("Auto-download")
            }
            Section {
                AfterWatchingPicker(show: nil, choice: settings.afterWatching) { new in app.downloads.set { $0.afterWatching = new ?? .keep } }
            } footer: {
                Text("A series can have its own choice here, and its own quality: tap the arrow under Play on its page.")
            }
            Section {
                Toggle("Delete When Completed", isOn: Binding(get: { settings.deleteWhenRated }, set: deleteWhenRated)).id("Delete When Completed")
                    .tint(Theme.brand)
                    .confirmationDialog("Delete completed series?", isPresented: Binding(get: { question != nil }, set: { if !$0 { question = nil } }), titleVisibility: .visible, presenting: question) { _ in
                        Button("Delete", role: .destructive) { app.downloads.set { $0.deleteWhenRated = true } }
                        Button("Cancel", role: .cancel) {}
                    } message: { Text($0) }
            } footer: {
                Text(app.tracking.connected
                    ? "Once you've rated a series and it's Completed on Simkl, its downloads are deleted and auto-download stops. AniList and MyAnimeList work per season."
                    : "Kuragari asks when you finish a series or season. Nothing is deleted unless you say so. With a tracking service connected, rating it is enough.")
            }
            Section {
                Button {
                    ArtworkLoader.shared.clear()
                    pictures = 0
                    app.toasts.say("Image cache cleared", error: false)
                } label: {
                    LabeledContent { Text(Int64(pictures), format: .byteCount(style: .file)) } label: { Text("Clear Image Cache").foregroundStyle(Theme.accent) }
                }
                .id("Clear Image Cache")
            } footer: {
                Text("Posters and backdrops download again as you browse. Your downloads keep theirs.")
            }
        }
        .settingsList()
        .navigationTitle("Downloads")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear { heldBack = app.downloads.heldBack }
    }

    private func deleteWhenRated(_ on: Bool) {
        if on, let asked = app.downloads.ratedQuestion {
            question = asked
        } else {
            app.downloads.set { $0.deleteWhenRated = on }
        }
    }
}
