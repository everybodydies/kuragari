import KuragariKit
import SwiftUI

/// The account, and the services that hear what was watched.
struct SettingsView: View {
    let account: Account

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var textSize
    @State private var asksToSignOut = false
    @State private var search = ""
    @State private var searches = false
    /// What was found on this page and isn't looked for any more.
    @State private var sought: String?
    /// What the first page keeps clear at the bottom: from iOS 26 on its search
    /// field is there.
    @State private var foot: CGFloat = 0
    /// How many of `pages` and `found` are in sight: none while another page is
    /// open, which has no search field. Both for a moment as one takes the
    /// other's place.
    @State private var starts = 0

    var body: some View {
        NavigationStack {
            Group {
                if isSearching { found } else { pages.environment(\.soughtSetting, sought) }
            }
            .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.bottom } action: { foot = $0 }
            .onAppear { starts += 1 }
            .onDisappear { starts -= 1 }
            .dynamicTypeSize(textSize)
            .searchable(text: $search, isPresented: $searches, prompt: "Find a setting")
            .dynamicTypeSize(textSize.inField)
            // The title would go while searching, and the list jump as it is closed.
            .searchPresentationToolbarBehavior(.avoidHidingContent)
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { CloseButton { dismiss() } }
            }
        }
        // The sheet's own grey would show below the results as the search closes.
        .presentationBackground(Theme.background)
        // Out here, as the page under the search is made anew.
        .onChange(of: search) { if isSearching { sought = nil } }
        .tint(Theme.accent)
        .showsToasts(overFoot: starts > 0 ? foot : 0)
    }

    private var isSearching: Bool { !search.trimmingCharacters(in: .whitespaces).isEmpty }

    private var pages: some View {
        List {
            Section {
                NavigationLink { JellyfinView(account: account) } label: {
                    HStack(spacing: 14) {
                        Image(systemName: "person.crop.circle.fill")
                            .font(.largeTitle)
                            .foregroundStyle(Theme.secondary)
                            .accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(account.userName).font(.headline).foregroundStyle(Theme.text)
                            Text("Jellyfin on \(account.serverName.isEmpty ? "your server" : account.serverName)")
                                .font(.subheadline)
                                .foregroundStyle(Theme.secondary)
                        }
                    }
                    .padding(.vertical, 4)
                    .accessibilityElement(children: .combine)
                }
            }
            Section {
                page("Appearance", "paintbrush") { AppearanceView() }
                page("Home and Discover", "house") { HomeAndDiscoverView() }
                page("Notifications", "bell.badge") { NotificationsView() }
            }
            Section {
                page("Playback", "play.rectangle") { PlayerSettingsView() }
                page("Languages and Subtitles", "captions.bubble") { LanguageSettingsView() }
                page("Downloads", "arrow.down.circle") { DownloadSettingsView() }
            }
            Section {
                page("Tracking", "checklist", status: app.tracking.summary(away: app.reach.away)) { TrackingSettingsView() }
                page("Seerr", "tray.full", status: app.seerr.state?.label ?? "Not connected") { SeerrView() }
            }
            BackupSection()
            ResetSection()
            Section {
                page("Help and About", "questionmark.circle") { AboutView() }
            }
            // Last, as it is the one you come for the least.
            Section {
                Button("Sign Out", role: .destructive) { asksToSignOut = true }
                    .foregroundStyle(Theme.danger)
                    .confirmationDialog("Sign out of \(account.serverName.isEmpty ? "this server" : account.serverName)?", isPresented: $asksToSignOut, titleVisibility: .visible) {
                        Button("Sign Out", role: .destructive) {
                            dismiss()
                            Task { await app.signOut() }
                        }
                    } message: {
                        Text("You'll need your password or Quick Connect to sign in again. Your downloads stay on this iPhone.")
                    }
                    .id("Sign Out")
            }
        }
        .settingsList()
    }

    private var found: some View {
        let hits = app.rust?.findSettings(query: search) ?? []
        return List {
            ForEach(hits, id: \.self) { hit in
                if hit.page == .start {
                    // It's on the page under the search.
                    Button { (sought, search, searches) = (hit.title, "", false) } label: { label(hit.title, hit.pageName) }
                } else {
                    NavigationLink { opened(hit.page).environment(\.soughtSetting, hit.title) } label: { label(hit.title, hit.pageName) }
                }
            }
        }
        .settingsList()
        .overlay { if hits.isEmpty { ContentUnavailableView.search(text: search) } }
    }

    @ViewBuilder private func opened(_ page: SettingsPage) -> some View {
        switch page {
        case .start: EmptyView()
        case .appearance: AppearanceView()
        case .home: HomeAndDiscoverView()
        // Straight to them, not under all of Home's.
        case .discover: DiscoverSettingsView()
        case .search: SearchSettingsView()
        case .notifications: NotificationsView()
        case .playback: PlayerSettingsView()
        case .languages: LanguageSettingsView()
        case .downloads: DownloadSettingsView()
        case .autoDownload: AutoDownloadsView()
        case .tracking: TrackingSettingsView()
        case .simkl: ServiceView(service: .simkl)
        case .aniList: ServiceView(service: .aniList)
        case .myAnimeList: ServiceView(service: .myAnimeList)
        case .jellyfin: JellyfinView(account: account)
        case .seerr: SeerrView()
        case .about: AboutView()
        }
    }

    private func page(_ name: String, _ symbol: String, status: String? = nil, @ViewBuilder _ page: @escaping () -> some View) -> some View {
        NavigationLink(destination: page) {
            Label {
                if let status { label(name, status) } else { Text(name).foregroundStyle(Theme.text) }
            } icon: {
                Image(systemName: symbol).foregroundStyle(Theme.accent)
            }
        }
    }

}

/// How a service stands is under its name, where a long one has room.
private func label(_ name: String, _ status: String?) -> some View {
    VStack(alignment: .leading, spacing: 2) {
        Text(name).foregroundStyle(Theme.text)
        Text(status ?? "Not connected")
            .font(.subheadline)
            .foregroundStyle(Theme.secondary)
            .lineLimit(2)
    }
}

/// Simkl, AniList and MyAnimeList, and what goes to them.
struct TrackingSettingsView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        List {
            Section {
                ForEach(TrackingService.all, id: \.self) { service in
                    NavigationLink { ServiceView(service: service) } label: { label(service.name, app.tracking.state(of: service)?.label) }
                }
            } footer: {
                Text("What you finish in Kuragari is marked as watched there. AniList and MyAnimeList are for anime only.")
            }
            if app.tracking.connected {
                MyListSettingsSection()
                TrackingSettingsSection()
            }
            if let waiting = app.tracking.state?.waiting, !waiting.isEmpty {
                Section {
                    Text(waiting)
                        .foregroundStyle(Theme.secondary)
                    Button("Send Now") { app.tracking.sendNow() }
                }
            }
        }
        .settingsList()
        .navigationTitle("Tracking")
        .navigationBarTitleDisplayMode(.inline)
    }
}

extension View {
    /// The app's black under the rows, not the system's grey.
    func settingsList() -> some View {
        listStyle(.insetGrouped)
            .scrollContentBackground(.hidden)
            .background(Theme.background)
            .modifier(GoesToSought())
    }
}

extension EnvironmentValues {
    /// The name of the setting that the search in Settings led to.
    @Entry var soughtSetting: String?
}

/// Brings the setting that was searched for into sight, once. Each has its name
/// as its `id`; one that leads to a whole page has none.
private struct GoesToSought: ViewModifier {
    @Environment(\.soughtSetting) private var sought
    @State private var isThere = false

    func body(content: Content) -> some View {
        ScrollViewReader { list in
            content.task {
                // It runs again each time the page comes back.
                guard let sought, !isThere, await laidOut() else { return }
                isThere = true
                list.scrollTo(sought, anchor: .center)
            }
        }
    }
}
