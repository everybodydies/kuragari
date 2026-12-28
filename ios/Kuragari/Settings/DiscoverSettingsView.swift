import KuragariKit
import SwiftUI

/// What Discover shows, and in what order, on its own.
struct DiscoverSettingsView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        List { DiscoverRowChoices(title: "Rows") }
            .settingsList()
            .animation(Theme.appear, value: app.tracking.discoverSettings?.custom)
            .navigationTitle("Rows on Discover")
            .navigationBarTitleDisplayMode(.inline)
    }
}

struct DiscoverRowChoices: View {
    let title: String

    @Environment(AppModel.self) private var app

    var body: some View {
        let settings = app.tracking.discoverSettings
        RowChoices(
            title: title,
            rows: (settings?.rows ?? []).map { RowChoice(id: $0.key, title: $0.title.titleCased, note: $0.service, shown: $0.shown) },
            custom: settings?.custom == true
        ) { key, on in
            app.tracking.changeDiscover { try $0.setDiscoverRow(key: key, shown: on) }
        } move: { key, target in
            app.tracking.changeDiscover { try $0.moveDiscoverRow(key: key, target: target) }
        } reset: {
            app.tracking.changeDiscover { try $0.resetDiscoverRows() }
        }
    }
}
