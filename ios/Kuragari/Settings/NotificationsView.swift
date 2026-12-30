import KuragariKit
import SwiftUI

/// What the iPhone notifies of, and which messages show in the app.
struct NotificationsView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.openURL) private var openURL
    @Environment(\.scenePhase) private var phase
    @State private var refused = false

    var body: some View {
        List {
            if refused {
                Section {
                    Button("Open iPhone Settings") {
                        if let url = URL(string: UIApplication.openNotificationSettingsURLString) { openURL(url) }
                    }
                } footer: {
                    Text("Notifications are turned off for Kuragari in iPhone Settings, so none come until you allow them.")
                }
            }
            Section {
                Toggle("New Episodes", isOn: news(\.episodes)).id("New Episodes").tint(Theme.brand)
            } footer: {
                Text("When your server gets an episode of a series you've started watching.")
            }
            Section {
                Toggle("Arrived Requests", isOn: news(\.requests)).id("Arrived Requests")
                    .tint(Theme.brand)
                    .disabled(!app.seerr.connected && !app.news.requests)
            } footer: {
                Text(app.seerr.connected ? "When something you requested on Seerr is on your server." : "When something you requested is on your server. Connect Seerr first.")
            }
            Section {
                Toggle("Finished Downloads", isOn: news(\.downloads)).id("Finished Downloads").tint(Theme.brand)
            } footer: {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Once per movie, and once per series when no more of its episodes are waiting.")
                    Text("Notifications come while Kuragari is closed. For new episodes and requests, iOS decides when Kuragari may look. That can take many hours, and it may not happen at all once you swipe Kuragari away or turn off Background App Refresh. After a restart, unlock this iPhone once.")
                }
            }
            Section {
                Toggle(isOn: says(\.sync)) {
                    Text("Sync Messages")
                    Text("When what you watched reaches Jellyfin or a tracking service.")
                }
                .id("Sync Messages").tint(Theme.brand)
                Toggle(isOn: says(\.lists)) {
                    Text("List and Rating Messages")
                    Text("When you change your lists, a rating or a match.")
                }
                .id("List and Rating Messages").tint(Theme.brand)
                Toggle(isOn: says(\.requests)) {
                    Text("Request Messages")
                    Text("When you approve, decline or delete a Seerr request.")
                }
                .id("Request Messages").tint(Theme.brand)
                Toggle(isOn: says(\.downloads)) {
                    Text("Download Messages")
                    Text("When downloads are deleted after watching, or start by themselves.")
                }
                .id("Download Messages").tint(Theme.brand)
            } header: {
                Text("In the App")
            } footer: {
                Text("Short messages when something went as it should. Errors, and messages with a button such as Undo, always show.")
            }
        }
        .settingsList()
        .navigationTitle("Notifications")
        .navigationBarTitleDisplayMode(.inline)
        .animation(Theme.appear, value: refused)
        // Also back from iPhone Settings.
        .task(id: phase) { refused = await Notifications.areRefused() }
    }

    private func says(_ group: WritableKeyPath<MessageSettings, Bool>) -> Binding<Bool> {
        Binding { app.toasts.settings[keyPath: group] } set: { on in app.setMessages { $0[keyPath: group] = on } }
    }

    private func news(_ kind: WritableKeyPath<NewsSettings, Bool>) -> Binding<Bool> {
        Binding { app.news[keyPath: kind] } set: { on in
            app.setNews { $0[keyPath: kind] = on }
            guard on else { return }
            Task { refused = await !Notifications.ask() }
        }
    }
}
