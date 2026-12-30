import KuragariKit
import SwiftUI

/// Settings' page for Home, Discover and what Search finds.
struct HomeAndDiscoverView: View {
    @Environment(AppModel.self) private var app
    @State private var connects = false

    var body: some View {
        List {
            BannerChoice()
            HomeRowChoices(title: "Rows on Home")
            if app.tracking.connected {
                // None while AniList alone is connected and anime is set to be on Simkl.
                if app.tracking.discoverSettings?.rows.isEmpty == false { DiscoverRowChoices(title: "Rows on Discover") }
            } else {
                Section {
                    Button("Connect a Tracking Service") { connects = true }
                } header: {
                    Text("Rows on Discover")
                } footer: {
                    Text("Discover has movies, series and anime from them.")
                }
            }
            SearchSectionChoices()
        }
        .settingsList()
        .animation(Theme.appear, value: app.homeSettings.custom)
        .animation(Theme.appear, value: app.tracking.discoverSettings?.custom)
        .animation(Theme.appear, value: app.searchSettings.custom)
        // Not a link in the row: that one goes once a service is connected,
        // and would take the open page with it.
        .navigationDestination(isPresented: $connects) { TrackingSettingsView() }
        .navigationTitle("Home and Discover")
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// What Home shows, and in what order, on its own.
struct HomeSettingsView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        List {
            BannerChoice()
            HomeRowChoices(title: "Rows")
        }
        .settingsList()
        .animation(Theme.appear, value: app.homeSettings.custom)
        .navigationTitle("Rows on Home")
        .navigationBarTitleDisplayMode(.inline)
    }
}

private struct BannerChoice: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        Section {
            Toggle("Banner", isOn: Binding { app.homeSettings.banner } set: { on in app.changeHome { try $0.setHomeBanner(shown: on) } }).id("Banner")
                .tint(Theme.brand)
        } footer: {
            Text("What you're in the middle of, across the top of Home.")
        }
    }
}

private struct HomeRowChoices: View {
    let title: String

    @Environment(AppModel.self) private var app

    /// A service's only while it's connected; they keep their place.
    private var rows: [HomeChoice] { app.homeSettings.rows.filter(app.canShow) }

    private var airsFrom: String {
        let state = app.tracking.state
        // The airing times are AniList's, also for MyAnimeList's list.
        let on = [(app.tracking.hasAnimeList, "AniList"), (state?.simkl.connected == true, "Simkl")]
        return on.filter(\.0).map(\.1).listed
    }

    var body: some View {
        RowChoices(
            title: title,
            rows: rows.map { RowChoice(id: $0.key, title: $0.title, note: $0.seerr ? "Seerr" : $0.lists ? airsFrom : "", shown: $0.shown) },
            custom: app.homeSettings.custom
        ) { key, on in
            app.changeHome { try $0.setHomeRow(key: key, shown: on) }
        } move: { key, target in
            app.changeHome(loads: false) { try $0.moveHomeRow(key: key, target: target) }
        } reset: {
            app.changeHome { try $0.resetHomeRows() }
        }
    }
}
