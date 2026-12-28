import KuragariKit
import SwiftUI

/// Which services have anime, and how to start with the same lists.
struct MyListSettingsSection: View {
    @Environment(AppModel.self) private var app
    @State private var page: WebPage?

    private var connected: [TrackingService] { app.tracking.connectedServices }
    private var on: [TrackingService] { app.tracking.animeServices }
    private var together: Bool { app.tracking.state?.anime.together != false }
    var body: some View {
        if connected.count > 1 {
            Section {
                ForEach(connected, id: \.self) { service in
                    Toggle(service.name, isOn: Binding { on.contains(service) } set: { app.tracking.setAnime(on: service, $0) })
                        .tint(Theme.brand)
                        // One of them keeps it.
                        .disabled(on == [service])
                }
                if on.count > 1 {
                    Toggle("Change Them Together", isOn: Binding { together } set: { app.tracking.setAnimeTogether($0) }).id("Change Them Together")
                        .tint(Theme.brand)
                }
            } header: {
                Text("Anime").id("Anime")
            } footer: {
                Text(about)
            }
        }
        // Only while both get anime: their lists needn't match otherwise.
        if on.contains(.simkl), on.contains(.aniList) {
            Section {
                Button("Copy Your AniList List to Simkl", systemImage: "arrow.up.right") {
                    page = WebPage("https://simkl.com/apps/import/anilist/")
                }
                .showsPage($page)
            } header: {
                Text("Start with the Same Lists")
            } footer: {
                Text("Kuragari sends what you change from now on, not what was already on your lists. Simkl can copy them on its website.")
            }
        }
    }

    private var about: String {
        let names = on.map(\.name).listed
        let left = connected.filter { !on.contains($0) }
        let split = on.count < 2 ? "" : together
            ? "What you watch, rate and change goes to \(names) in one go."
            : "What you watch and rate goes to \(names). In the list editor you change each on its own."
        let out = left.map { $0 == .simkl ? "Simkl gets your shows and movies, but no anime." : "\($0.name) gets nothing, and its lists don't show." }
        return ([split] + out).filter { !$0.isEmpty }.joined(separator: " ")
    }
}
