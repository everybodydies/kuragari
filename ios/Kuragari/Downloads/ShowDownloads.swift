import KuragariKit
import SwiftUI

/// The numbers and words for what a show, or every show, is set to.
enum DownloadChoice {
    static let next: [UInt32] = [1, 3, 6, 12]
    static let qualities: [(UInt32, String)] = [
        (0, "Original file"), (20, "20 Mbit/s (1080p)"), (10, "10 Mbit/s (1080p)"), (6, "6 Mbit/s (720p)"), (4, "4 Mbit/s (720p)"), (2, "2 Mbit/s (480p)"),
    ]
    /// The original first, then from the best down.
    static func qualities(with picked: UInt32) -> [UInt32] {
        let all = qualities.map(\.0)
        return all.contains(picked) ? all : [0] + (all.dropFirst() + [picked]).sorted(by: >)
    }
    static let hours: [UInt32] = [6, 12]
    static let days: [UInt32] = [1, 3, 7, 14, 30]
    static let counts: [UInt32] = [1, 2, 3, 5, 10]

    static func next(_ n: UInt32) -> String { n == 0 ? "Off" : n == 1 ? "Next episode" : "Next \(n) episodes" }

    /// Of every show on the Watching lists, and of all of them together.
    static let perShow: [UInt32] = [1, 3, 6, 12]
    static let total: [UInt32] = [5, 10, 20, 30, 50, 100]

    static func episodes(_ n: UInt32) -> String { n == 1 ? "1 episode" : "\(n) episodes" }

    static func quality(_ mbit: UInt32) -> String { qualities.first { $0.0 == mbit }?.1 ?? "\(mbit) Mbit/s" }

    static func after(_ choice: AfterWatching) -> String {
        switch choice {
        case .keep: "Keep"
        case .rightAway: "Delete right away"
        case let .afterDays(days): "Delete after \(span(days))"
        case let .afterHours(hours): "Delete after \(hours) \(hours == 1 ? "hour" : "hours")"
        case let .keepLast(count): count == 1 ? "Keep only the last one" : "Keep the last \(count)"
        }
    }

    /// In days if they are whole, as the menu has those.
    static func afterHours(_ hours: UInt32) -> AfterWatching {
        hours.isMultiple(of: 24) ? .afterDays(days: hours / 24) : .afterHours(hours: hours)
    }

    private static func span(_ days: UInt32) -> String {
        switch days {
        case 1: "1 day"
        case 7: "1 week"
        case 14: "2 weeks"
        case 30: "1 month"
        default: "\(days) days"
        }
    }
}

extension DownloadSettings {
    /// A Watching list auto-downloads.
    nonisolated var watchesList: Bool { autoWatching || autoWatchingMal || autoWatchingSimkl }
}

/// What happens to downloads once they are watched. A choice that deletes
/// some at once asks first, and until the answer nothing changes.
struct AfterWatchingPicker: View {
    /// `nil`: for all, in Settings.
    let show: String?
    let choice: AfterWatching?
    let pick: (AfterWatching?) -> Void

    @Environment(AppModel.self) private var app
    @State private var asked: Asked?

    private var inSettings: String { "As in Settings (\(DownloadChoice.after(app.downloads.settings.afterWatching)))" }

    private var hours: [UInt32] {
        if case let .afterHours(hours)? = choice { DownloadChoice.hours.with(hours) } else { DownloadChoice.hours }
    }
    private var days: [UInt32] {
        if case let .afterDays(days)? = choice { DownloadChoice.days.with(days) } else { DownloadChoice.days }
    }
    private var counts: [UInt32] {
        if case let .keepLast(count)? = choice { DownloadChoice.counts.with(count) } else { DownloadChoice.counts }
    }

    private struct Asked {
        let choice: AfterWatching?
        let question: String
    }

    var body: some View {
        ChoiceRow(name: "After Watching", value: choice.map(DownloadChoice.after) ?? inSettings, picked: Binding(get: { choice }, set: choose), custom: [
            CustomNumber(title: "Custom number of hours…", range: 1 ... 365 * 24, unit: "hours") { .some(DownloadChoice.afterHours($0)) },
            CustomNumber(title: "Custom number of days…", range: 1 ... 365, unit: "days") { .some(.afterDays(days: $0)) },
            CustomNumber(title: "Custom number to keep…", range: 1 ... 99, unit: show == nil ? "downloads" : "episodes") { .some(.keepLast(count: $0)) },
        ]) {
            if show != nil {
                Section { Text(inSettings).tag(AfterWatching?.none) }
            }
            Section {
                option(.keep)
                option(.rightAway)
            }
            Section {
                ForEach(hours, id: \.self) { option(.afterHours(hours: $0)) }
                ForEach(days, id: \.self) { option(.afterDays(days: $0)) }
            }
            Section { ForEach(counts, id: \.self) { option(.keepLast(count: $0)) } }
        }
        .confirmationDialog("Delete watched downloads?", isPresented: Binding(get: { asked != nil }, set: { if !$0 { asked = nil } }), titleVisibility: .visible, presenting: asked) { asked in
            Button("Delete", role: .destructive) { pick(asked.choice) }
            Button("Cancel", role: .cancel) {}
        } message: { Text($0.question) }
    }

    private func option(_ choice: AfterWatching) -> some View { Text(DownloadChoice.after(choice)).tag(AfterWatching?.some(choice)) }

    private func choose(_ new: AfterWatching?) {
        guard new != choice else { return }
        if let question = app.downloads.question(show: show, after: new) {
            asked = Asked(choice: new, question: question)
        } else {
            pick(new)
        }
    }
}

/// How a show differs from Settings: what it keeps downloaded, what goes
/// once watched, and its quality.
struct ShowDownloadsForm: View {
    let key: String
    let title: String
    /// Like Skip Settings, not a page of Settings.
    var inSheet = false

    @Environment(AppModel.self) private var app

    private var set: ShowDownloads? { app.downloads.rules(of: key) }
    private var qualityInSettings: String { "As in Settings (\(DownloadChoice.quality(app.downloads.settings.quality)))" }

    var body: some View {
        List {
            if let set {
                Section {
                    AutoDownloadPicker(key: key, title: title, inMenu: false)
                    if !set.problem.isEmpty {
                        Label("The last check failed: \(set.problem)", systemImage: "exclamationmark.triangle")
                            .font(.subheadline)
                            .foregroundStyle(Theme.danger)
                    }
                } header: {
                    if inSheet { Text(title) }
                } footer: {
                    Text("Keeps the next episodes you haven't watched on this iPhone. As you watch, the ones after them download. Specials aren't included.")
                }
                Section {
                    AfterWatchingPicker(show: key, choice: set.afterWatching) { app.downloads.setAfterWatching($0, of: key, title: title) }
                } footer: {
                    Text("An episode you had already watched when you downloaded it stays until you watch it again.")
                }
                Section {
                    ChoiceRow(
                        name: "Quality", value: set.quality.map(DownloadChoice.quality) ?? qualityInSettings,
                        picked: Binding(get: { set.quality }, set: { app.downloads.setQuality($0, of: key, title: title) }),
                        custom: [CustomNumber(range: 1 ... 200, unit: "Mbit/s") { .some($0) }]
                    ) {
                        Section { Text(qualityInSettings).tag(UInt32?.none) }
                        Section { ForEach(DownloadChoice.qualities(with: set.quality ?? 0), id: \.self) { Text(DownloadChoice.quality($0)).tag(UInt32?.some($0)) } }
                    }
                } footer: {
                    Text("For new downloads. Those you have stay as they are.")
                }
            }
        }
        .modifier(Ground(inSheet: inSheet))
        .navigationTitle(inSheet ? "Download Settings" : title)
        .navigationBarTitleDisplayMode(.inline)
    }

    /// Black in Settings, and the sheet's own in one.
    private struct Ground: ViewModifier {
        let inSheet: Bool

        func body(content: Content) -> some View {
            if inSheet { content.listStyle(.insetGrouped) } else { content.settingsList() }
        }
    }
}

/// The same as a sheet, from a show's page.
struct ShowDownloadsSheet: View {
    let key: String
    let title: String

    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ShowDownloadsForm(key: key, title: title, inSheet: true)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { CloseButton { dismiss() } }
                }
        }
        .tint(Theme.accent)
        .presentationDetents([.medium, .large])
        .showsToasts()
    }
}

/// The "…" of a season's list.
struct SeasonListMenu<Download: View>: View {
    /// The show's.
    let key: String
    let title: String
    /// `nil`: there is nothing to pick.
    let select: (() -> Void)?
    let settings: () -> Void
    @ViewBuilder let download: Download

    var body: some View {
        Menu("More", systemImage: "ellipsis") {
            // A checkmark says "selected" by itself.
            if let select { Button("Select", systemImage: "checkmark.circle", action: select).accessibilityRemoveTraits(.isSelected) }
            download
            AutoDownloadPicker(key: key, title: title, inMenu: true)
            Button("Download Settings", systemImage: "slider.horizontal.3", action: settings)
        }
        .tint(.primary)
    }
}

/// How many of a show's next episodes stay downloaded.
struct AutoDownloadPicker: View {
    let key: String
    let title: String
    /// Part of a menu, not a row of a list. A menu closes on a pick, so what
    /// it means is said in a message.
    let inMenu: Bool

    @Environment(AppModel.self) private var app

    var body: some View {
        let rules = app.downloads.rules(of: key)
        let next = Binding(get: { rules == nil ? 0 : rules?.next }, set: { app.downloads.setAuto($0, of: key, title: title, says: inMenu) })
        if inMenu {
            Picker("Auto-download", systemImage: "arrow.triangle.2.circlepath", selection: next) { options(rules) }
                .pickerStyle(.menu)
        } else {
            ChoiceRow(name: "Auto-download", value: next.wrappedValue.map(DownloadChoice.next) ?? inSettings, picked: next, custom: [CustomNumber(range: 1 ... 99, unit: "episodes") { .some($0) }]) { options(rules) }
        }
    }

    private var inSettings: String { "As in Settings (next \(app.downloads.settings.watchingPerShow))" }

    /// With one of the user's own.
    private func nexts(_ rules: ShowDownloads?) -> [UInt32] {
        guard let next = rules?.next, next > 0 else { return DownloadChoice.next }
        return DownloadChoice.next.with(next)
    }

    @ViewBuilder private func options(_ rules: ShowDownloads?) -> some View {
        if rules?.onList == true {
            Section("On Your Watching List") { Text(inSettings).tag(UInt32?.none) }
        } else {
            Section { Text(inSettings).tag(UInt32?.none) }
        }
        Section { Text(DownloadChoice.next(0)).tag(UInt32?.some(0)) }
        Section { ForEach(nexts(rules), id: \.self) { Text(DownloadChoice.next($0)).tag(UInt32?.some($0)) } }
    }
}

/// The shows that keep their next episodes downloaded, and what iOS lets the
/// app do about them while it is closed.
struct AutoDownloadsView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.openURL) private var openURL
    @Environment(\.scenePhase) private var phase
    @State private var isAllowed = true

    var body: some View {
        let shows = app.downloads.auto
        let settings = app.downloads.settings
        let anilist = app.tracking.state?.anilist.connected == true
        let mal = app.tracking.state?.mal.connected == true
        let simkl = app.tracking.state?.simkl.connected == true
        List {
            Section {
                Toggle("Your AniList Watching List", isOn: Binding { settings.autoWatching } set: { on in app.downloads.set { $0.autoWatching = on } }).id("Your AniList Watching List")
                    .tint(Theme.brand)
                    .disabled(!anilist && !settings.autoWatching)
                if !anilist {
                    NavigationLink("Connect AniList") { ServiceView(service: .aniList) }
                }
                Toggle("Your MyAnimeList Watching List", isOn: Binding { settings.autoWatchingMal } set: { on in app.downloads.set { $0.autoWatchingMal = on } }).id("Your MyAnimeList Watching List")
                    .tint(Theme.brand)
                    .disabled(!mal && !settings.autoWatchingMal)
                if !mal {
                    NavigationLink("Connect MyAnimeList") { ServiceView(service: .myAnimeList) }
                }
                Toggle("Your Simkl Watching List", isOn: Binding { settings.autoWatchingSimkl } set: { on in app.downloads.set { $0.autoWatchingSimkl = on } }).id("Your Simkl Watching List")
                    .tint(Theme.brand)
                    .disabled(!simkl && !settings.autoWatchingSimkl)
                if !simkl {
                    NavigationLink("Connect Simkl") { ServiceView(service: .simkl) }
                }
                ChoiceRow(
                    name: "Episodes of Each Series", value: DownloadChoice.episodes(settings.watchingPerShow),
                    picked: Binding { settings.watchingPerShow } set: { new in app.downloads.set { $0.watchingPerShow = new } },
                    custom: [CustomNumber(range: 1 ... 99, unit: "episodes") { $0 }]
                ) {
                    ForEach(DownloadChoice.perShow.with(settings.watchingPerShow), id: \.self) { Text(DownloadChoice.episodes($0)).tag($0) }
                }
                .id("Episodes of Each Series")
                if settings.watchesList {
                    ChoiceRow(
                        name: "Episodes in Total", value: DownloadChoice.episodes(settings.watchingTotal),
                        picked: Binding { settings.watchingTotal } set: { new in app.downloads.set { $0.watchingTotal = new } },
                        custom: [CustomNumber(range: 1 ... 999, unit: "episodes") { $0 }]
                    ) {
                        ForEach(DownloadChoice.total.with(settings.watchingTotal), id: \.self) { Text(DownloadChoice.episodes($0)).tag($0) }
                    }
                    Toggle("Continue with Next Season", isOn: Binding { settings.watchingNextSeason } set: { on in app.downloads.set { $0.watchingNextSeason = on } })
                        .tint(Theme.brand)
                }
            } footer: {
                VStack(alignment: .leading, spacing: 8) {
                    if settings.watchesList {
                        if settings.autoWatching && anilist { Text(app.downloads.watchingStatus(.aniList)) }
                        if settings.autoWatchingMal && mal { Text(app.downloads.watchingStatus(.myAnimeList)) }
                        if settings.autoWatchingSimkl && simkl { Text(app.downloads.watchingStatus(.simkl)) }
                        Text("\(app.downloads.watchingTotalStatus) Watching one makes room for the next. A series on several lists counts once, and series with their own number don't count.")
                        Text(settings.watchingNextSeason ? "When a season runs out, the first episodes of the next one download too, up to the same numbers." : "Only the seasons you're watching download, not the ones after them.")
                    } else {
                        Text("Every series you're watching on AniList, MyAnimeList or Simkl can keep its next episodes downloaded, as far as it's in your library. You choose how many.")
                        if !anilist && !mal && !simkl { Text("That needs the service to be connected.") }
                        Text("Series set to \"As in Settings\" keep the same number of episodes, also without a list.")
                    }
                }
            }
            Section {
                if shows.isEmpty {
                    Text(settings.watchesList ? "No series has its own number. To set one, open a series, tap the arrow under Play and choose Auto-download." : "No series does yet. Open a series, tap the arrow under Play and choose Auto-download.")
                        .foregroundStyle(Theme.secondary)
                }
                ForEach(shows, id: \.key) { show in
                    NavigationLink { ShowDownloadsForm(key: show.key, title: show.title) } label: { row(show) }
                }
            } header: {
                Text(settings.watchesList ? "Series with Their Own Number" : "Series That Keep Episodes Downloaded")
            }
            Section {
                Toggle("Stop Auto-download When Deleting a Series", isOn: Binding { settings.stopAutoOnDelete } set: { on in app.downloads.set { $0.stopAutoOnDelete = on } }).id("Stop Auto-download When Deleting a Series")
                    .tint(Theme.brand)
            } footer: {
                Text("Deleting a whole series from Downloads turns off its auto-download too. If this is off, its next episodes download again.")
            }
            Section {
                Toggle("Auto-download Newer Files", isOn: Binding { settings.autoNewer } set: { on in app.downloads.set { $0.autoNewer = on } }).id("Auto-download Newer Files")
                    .tint(Theme.brand)
            } footer: {
                Text("When a file is replaced on your server, downloads the new one once it hasn't changed for 5 minutes, unless you've finished watching it. Your place is kept. The old copy is deleted first, so you can't watch it offline until the new one is there.")
            }
            Section {
                if !isAllowed {
                    Button("Allow Background App Refresh") {
                        if let settings = URL(string: UIApplication.openSettingsURLString) { openURL(settings) }
                    }
                }
            } header: {
                Text("While Kuragari Is Closed")
            } footer: {
                VStack(alignment: .leading, spacing: 8) {
                    if !isAllowed { Text("Background App Refresh is off, so new episodes are found only while Kuragari is open.") }
                    Text("Kuragari looks for new episodes each time you open it. While it's closed, iOS decides when it may look. That can take many hours, and it may not happen at all once you swipe Kuragari away. After a restart, unlock this iPhone once.")
                    Text("An episode found then can wait until this iPhone is charging and on Wi-Fi. To have it sooner, open Kuragari.")
                }
            }
        }
        .settingsList()
        .animation(Theme.appear, value: settings.watchesList)
        .navigationTitle("Auto-download")
        .navigationBarTitleDisplayMode(.inline)
        // Changed in iOS's settings meanwhile.
        .onChange(of: phase, initial: true) { isAllowed = UIApplication.shared.backgroundRefreshStatus == .available }
    }

    private func row(_ show: ShowDownloads) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(show.title).foregroundStyle(Theme.text)
            Text(show.problem.isEmpty ? DownloadChoice.next(show.next ?? app.downloads.settings.watchingPerShow) : "The last check failed: \(show.problem)")
                .font(.subheadline)
                .foregroundStyle(show.problem.isEmpty ? Theme.secondary : Theme.danger)
        }
    }
}
