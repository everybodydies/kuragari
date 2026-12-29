import KuragariKit
import SwiftUI

/// What is on the iPhone, and what is still to come.
struct DownloadsView: View {
    @Environment(AppModel.self) private var app
    @Namespace private var zoom
    @State private var path = NavigationPath()
    @State private var mode = EditMode.inactive
    @State private var picked: Set<String> = []
    @AppStorage("downloads.posters") private var showsPosters = true

    /// What the favourites are read again for.
    private struct Known: Equatable {
        var changes: Int
        var isEmpty: Bool
    }

    private var page: DownloadsPage? { app.downloads.page }
    private var cards: [DownloadCard] { (page?.shows ?? []) + (page?.films ?? []) }

    var body: some View {
        NavigationStack(path: $path) {
            Group {
                if let page, showsPosters {
                    DownloadPosters(page: page, zoom: zoom, isPicking: mode == .active, picked: $picked) { path.append($0) } top: {
                        if hasStatus(page) { status(page).padding(.horizontal, Theme.margin) }
                        if page.hiding, cards.isEmpty { nothing }
                    }
                    .transition(.opacity)
                } else {
                    list.transition(.opacity)
                }
            }
            .background(Theme.background)
            .overlay {
                if app.downloads.isBroken {
                    ContentUnavailableView {
                        Label("Downloads Couldn't Start", systemImage: "exclamationmark.triangle")
                    } description: {
                        Text("Check that this iPhone has free space.")
                    } actions: {
                        Button("Try Again") { app.downloads.startAgain() }
                            .buttonStyle(PrimaryButtonStyle(fills: false))
                    }
                } else if let page, !page.hiding, cards.isEmpty {
                    ContentUnavailableView(
                        "No Downloads", systemImage: "arrow.down.circle",
                        description: Text("Open a movie or show and tap the arrow under Play. It then plays here without a connection.")
                    )
                }
            }
            .navigationTitle(mode == .active ? SelectDownloads.title(picked.count) : "Downloads")
            .toolbarTitleDisplayMode(mode == .active ? .inline : .inlineLarge)
            .clearsFinishedCard()
            .toolbar {
                // A swipe on a row makes the mode `.transient`, which counts as editing.
                // Both stay while the filters hide everything: the open menu
                // would go back to its top when its place changes.
                if let page, mode != .active, page.hiding || !cards.isEmpty {
                    ToolbarItem(placement: .topBarTrailing) {
                        DownloadFilterMenu(filters: page.filters, posters: showsPosters) { app.downloads.filter($0) } show: { posters in
                            withAnimation(Theme.appear) { showsPosters = posters }
                        }
                        .equatable()
                    }
                    BarGap()
                    ToolbarItem(placement: .topBarTrailing) {
                        Button("Select") { withAnimation(Theme.move) { mode = .active } }.tint(.primary).disabled(cards.isEmpty)
                    }
                }
            }
            .modifier(SelectDownloads(mode: $mode, picked: $picked, all: cards.map(\.key), actions: actions))
            .opensTitles(zoom: zoom)
        }
        .task(id: Known(changes: app.changes, isEmpty: page?.marks.isEmpty != false)) {
            if page?.marks.isEmpty == false { await app.downloads.knowFavourites() }
        }
        .environment(\.openPages, $path)
    }

    private var list: some View {
        List(selection: $picked) {
            if let page {
                if hasStatus(page) { status(page).plainRow().selectionDisabled() }
                section("Shows", page.shows)
                section("Movies", page.films)
                // A row, to scroll under the space line where large text needs the room.
                if page.hiding, cards.isEmpty { nothing.plainRow().selectionDisabled() }
            }
        }
        .listStyle(.plain)
        // The line about the space is lower than a row to tap.
        .environment(\.defaultMinListRowHeight, 20)
        .scrollContentBackground(.hidden)
    }

    private var actions: SelectDownloads.Actions {
        let chosen = cards.filter { picked.contains($0.key) }
        let ids = chosen.flatMap(\.ids)
        return .init(
            first: [
                .pause(chosen.contains(where: \.canPause) ? { app.downloads.pause(ids) } : nil),
                .resume(chosen.contains(where: \.canResume) ? { app.downloads.resume(ids) } : nil),
            ],
            delete: ids.isEmpty ? nil : { app.downloads.delete(ids, shows: true) }
        )
    }

    private var nothing: some View { NothingMatches(hides: "everything you've downloaded") { app.downloads.clearFilters() } }

    private func hasStatus(_ page: DownloadsPage) -> Bool { !page.waiting.isEmpty || !page.summary.isEmpty || page.unreadable }

    private func status(_ page: DownloadsPage) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if !page.waiting.isEmpty {
                Label(page.waiting, systemImage: page.waiting.contains("Wi-Fi") ? "wifi" : "clock")
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(Theme.text)
            }
            if page.unreadable {
                Label("Your list of downloads couldn't be read. New downloads won't be kept after Kuragari closes.", systemImage: "exclamationmark.triangle")
                    .font(.footnote)
                    .foregroundStyle(Theme.danger)
            }
            SpaceUsed()
            if let whole = page.wholeQueue { QueueButton(pauses: whole.pauses, ids: whole.ids) }
        }
    }

    @ViewBuilder private func section(_ title: String, _ cards: [DownloadCard]) -> some View {
        if !cards.isEmpty {
            Section {
                ForEach(cards, id: \.key) { card in
                    DownloadRow(card: card, zoom: zoom) { path.append($0) }
                }
            } header: {
                Text(title)
                    .font(.title2.bold())
                    .foregroundStyle(Theme.text)
                    .textCase(nil)
            }
        }
    }
}

private extension DownloadsPage {
    /// What one tap can do with all that is still to come, also with what the
    /// filters hide: pause it, or go on once nothing runs any more.
    /// Not what another account downloads: that waits for it to sign in.
    var wholeQueue: (pauses: Bool, ids: [String])? {
        let marks = marks.filter { !$0.value.foreign }
        let coming = marks.filter { $0.value.isComing || $0.value.state == "no-space" }.map(\.key)
        if !coming.isEmpty { return (true, coming) }
        let stopped = marks.filter(\.value.canResume).map(\.key)
        return stopped.isEmpty ? nil : (false, stopped)
    }
}

/// Pauses all downloads, or goes on with them.
private struct QueueButton: View {
    let pauses: Bool
    let ids: [String]

    @Environment(AppModel.self) private var app

    var body: some View {
        Button { if pauses { app.downloads.pause(ids) } else { app.downloads.resume(ids) } } label: {
            Label(pauses ? "Pause All" : "Resume All", systemImage: pauses ? "pause" : "arrow.down")
                .labelStyle(CloseLabelStyle())
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Theme.accent)
                .frame(minHeight: 44)
                .contentShape(.rect)
        }
        // In a list the whole row would be the button.
        .buttonStyle(CardButtonStyle())
    }
}

/// What the downloads take up, which grows while one runs.
private struct SpaceUsed: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        if !app.downloads.summary.isEmpty {
            Text(app.downloads.summary)
                .font(.footnote)
                .foregroundStyle(Theme.secondary)
        }
    }
}

/// "6 episodes from 2 seasons downloaded · 8.1 GB", which grows too.
struct ShowSize: View {
    let key: String
    /// Until the next step.
    let meta: String

    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            // By itself: each step in here would make the open menu anew.
            ShowMeta(key: key, meta: meta)
            if let card = app.downloads.show(key)?.card, !card.newer.isEmpty { NewerMenu(text: "\(card.newer) on the server", ids: card.ids, isShow: true) }
        }
    }
}

private struct ShowMeta: View {
    let key: String
    let meta: String

    @Environment(AppModel.self) private var app

    var body: some View {
        let _ = app.downloads.steps
        Text(app.downloads.show(key)?.meta ?? meta)
            .font(.footnote)
            .foregroundStyle(Theme.secondary)
    }
}

extension DownloadCard {
    var isComing: Bool { !["", "failed"].contains(state) }

    /// Its page, with what is downloaded of it first.
    var route: Route { Route(id: key, source: "download \(key)", title: title, downloaded: series, showsKept: true) }

    var spoken: String {
        var parts = [title, subtitle, unsynced ? Unsynced.words : "", newer]
        if next > 0 { parts.append("Auto-download, \(DownloadChoice.next(next))") }
        if isComing { parts.append("\(Int(progress * 100))% here") }
        if played { parts.append("Watched") } else if watched > 0 { parts.append("\(Int(watched * 100))% watched") }
        return parts.filter { !$0.isEmpty }.joined(separator: ", ")
    }

    /// A menu isn't drawn again while it grows, so then it says how many.
    var sizeInMenu: String {
        if state == "failed", !series { return subtitle }
        guard canPause else { return size }
        return series || state != "downloading" ? subtitle : "Downloading"
    }
}

extension View {
    /// A row of a list that looks like a part of a page.
    func plainRow() -> some View {
        listRowBackground(Color.clear)
            .listRowSeparator(.hidden)
            .listRowInsets(EdgeInsets(top: 8, leading: Theme.margin, bottom: 8, trailing: Theme.margin))
    }
}

/// A show, which opens, or a film, which plays.
private struct DownloadRow: View {
    let card: DownloadCard
    let zoom: Namespace.ID
    let open: (Route) -> Void

    @Environment(AppModel.self) private var app

    var body: some View {
        // How far it is moves in there: out here, each step would make the open
        // menu anew and close the list in it.
        DownloadRowFace(shown: card, zoom: zoom, open: open)
            .plainRow()
            // Like an episode's: all of a show isn't deleted by a long swipe.
            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                Button("Delete", systemImage: "trash", role: .destructive) { app.downloads.delete(card.ids, shows: true) }
                    // The app's own tint would win over the role.
                    .tint(.red)
            }
            .contextMenu { DownloadCardMenu(card: card, open: open) }
    }
}

/// What holding a download offers.
struct DownloadCardMenu: View {
    let card: DownloadCard
    let open: (Route) -> Void

    @Environment(AppModel.self) private var app

    var body: some View {
        if let id = card.playId {
            Button(card.playLabel, systemImage: "play") { app.play(id) }
            if card.started { FromStartButton(id: id) }
        }
        Button("Open Details", systemImage: "info.circle") { open(card.route) }
        if !card.markable.isEmpty {
            Button(markLabel, systemImage: card.unmarks ? "circle" : "checkmark.circle", action: mark)
                // A checkmark says "selected" by itself.
                .accessibilityRemoveTraits(.isSelected)
        }
        if let favourite = card.favourite {
            Button(favourite ? "Remove from Favourites" : "Add to Favourites", systemImage: favourite ? "heart.slash" : "heart") {
                Task { await app.setFavourite(card.key, !favourite) }
            }
        }
        if card.canPause { Button("Pause", systemImage: "pause") { app.downloads.pause(card.ids) } }
        if card.canResume { Button("Resume", systemImage: "arrow.down") { app.downloads.resume(card.ids) } }
        if card.series { AutoDownloadPicker(key: card.key, title: card.title, inMenu: true) }
        Section(card.sizeInMenu) {
            if !card.newer.isEmpty { AgainButton(ids: card.ids, isShow: card.series) }
            Button(card.series ? "Delete Show" : "Delete Download", systemImage: "trash", role: .destructive) { app.downloads.delete(card.ids, shows: true) }
        }
    }
}

private extension DownloadCardMenu {
    /// Of a show, only what is downloaded, as its card counts it.
    var markLabel: String { "Mark \(card.series ? "Episodes " : "")\(card.unmarks ? "Unwatched" : "Watched")" }

    func mark() {
        let (key, ids, played) = (card.key, card.markable, !card.unmarks)
        if card.series {
            Task { await app.markPicked(ids, of: key, played) }
        } else {
            app.askPlayed(key, kind: "movie", played, started: card.started)
        }
    }
}

/// What a row shows, which moves while it downloads.
private struct DownloadRowFace: View {
    let shown: DownloadCard
    let zoom: Namespace.ID
    let open: (Route) -> Void

    @Environment(AppModel.self) private var app
    @Environment(\.editMode) private var mode
    @Environment(\.dynamicTypeSize) private var textSize

    private var card: DownloadCard { app.downloads.now(shown) }
    private var canStop: Bool { card.canPause || card.canResume }

    var body: some View {
        HStack(spacing: 12) {
            if mode?.wrappedValue == .active {
                // A button would take the tap that picks the row.
                content
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(card.spoken)
            } else {
                buttons
            }
        }
    }

    @ViewBuilder private var buttons: some View {
        Button {
            if card.series {
                open(card.route)
            } else if let id = card.playId {
                app.play(id)
            }
        } label: {
            HStack(spacing: 12) {
                content
                // Tapped, a show opens and a movie plays.
                if !canStop, card.series || card.playId != nil {
                    Image(systemName: card.series ? "chevron.right" : "play.fill")
                        .font(card.series ? .footnote.weight(.semibold) : .body)
                        .foregroundStyle(card.series ? Theme.tertiary : Theme.text)
                }
            }
            .contentShape(.rect)
        }
        .buttonStyle(CardButtonStyle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(card.spoken)
        .accessibilityHint(card.series ? "Opens the episodes" : card.playId == nil ? "" : "Plays it")
        .accessibilityAddTraits(.isButton)
        if canStop {
            DownloadSwitch(state: card.state, progress: card.progress, title: card.title, ids: card.ids, pauses: card.canPause)
        }
    }

    private var content: some View {
        HStack(alignment: .center, spacing: 14) {
            Artwork(address: card.imageUrl, side: 90, symbol: card.series ? "tv" : "film")
                .frame(width: 60, height: 90)
                .overlay(alignment: .bottom) { if card.watched > 0, !card.played { ProgressLine(value: card.watched) } }
                // Not beside the ticks of what is picked.
                .overlay(alignment: .topTrailing) { if card.played, mode?.wrappedValue != .active { Badge(played: true, unplayed: 0) } }
                .clipShape(.rect(cornerRadius: Theme.artRadius))
                .overlay { RoundedRectangle(cornerRadius: Theme.artRadius).strokeBorder(Theme.edge) }
                .matchedTransitionSource(id: card.route.source, in: zoom) { $0.clipShape(.rect(cornerRadius: Theme.artRadius)) }
            VStack(alignment: .leading, spacing: 4) {
                Text(card.title)
                    .font(.headline)
                    .foregroundStyle(Theme.text)
                    .lineLimit(textSize.isAccessibilitySize ? 4 : 2)
                Text(card.subtitle.brokenBetweenParts(at: textSize))
                    .markedUnsynced(card.unsynced)
                    .font(.subheadline)
                    .foregroundStyle(card.state == "failed" ? Theme.danger : Theme.secondary)
                    .monospacedDigit()
                    .lineLimit(textSize.isAccessibilitySize ? 4 : 2)
                NewerLine(text: card.newer)
                if card.next > 0 {
                    Label(DownloadChoice.next(card.next), systemImage: "arrow.triangle.2.circlepath")
                        .labelStyle(CloseLabelStyle())
                        .font(.caption)
                        .foregroundStyle(Theme.secondary)
                }
                if card.isComing {
                    ProgressLine(value: card.progress)
                        .clipShape(.capsule)
                        .padding(.top, 4)
                        .animation(.linear(duration: 0.5), value: card.progress)
                }
            }
            .multilineTextAlignment(.leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .contentShape(.rect)
    }
}

/// The icon right before the words, as part of the line.
struct CloseLabelStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 5) {
            configuration.icon
            configuration.title
        }
    }
}

/// Pauses what comes, and goes on with what doesn't.
struct DownloadSwitch: View {
    let state: String
    let progress: Float
    let title: String
    let ids: [String]
    let pauses: Bool

    @Environment(AppModel.self) private var app

    var body: some View {
        Button { pauses ? app.downloads.pause(ids) : app.downloads.resume(ids) } label: {
            DownloadGlyph(state: pauses ? (state == "downloading" ? state : "pauses") : state == "failed" ? "retries" : "", progress: progress, size: 28)
                // Any larger, it would take the text's room.
                .dynamicTypeSize(...DynamicTypeSize.accessibility1)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .sensoryFeedback(.selection, trigger: pauses)
        .accessibilityLabel(pauses ? "Pause \(title)" : state == "failed" ? "Try \(title) again" : "Resume \(title)")
    }
}

/// The downloaded episodes of a season, to pick, pause, mark or delete.
struct DownloadedList: View {
    /// The show's.
    let key: String
    let name: String
    /// What the server says of an episode, once it has.
    let known: (DownloadedEpisode) -> KnownEpisode?
    let settings: () -> Void
    /// Nothing else can show here once the last one is deleted.
    let leaves: Bool
    /// The number of the season that shows.
    @Binding var season: Int32?

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var show: DownloadedShow?
    @State private var isShown = false
    /// The season whose place was gone to.
    @State private var settled: Int32?
    @State private var mode = EditMode.inactive
    @State private var picked: Set<String> = []

    private var actions: SelectDownloads.Actions {
        let chosen = episodes.filter { picked.contains($0.id) }
        let ids = chosen.map(\.id)
        return .init(
            first: [
                .pause(chosen.contains { $0.mark.isComing || $0.mark.state == "no-space" } ? { app.downloads.pause(ids) } : nil),
                .resume(chosen.contains(where: \.mark.canResume) ? { app.downloads.resume(ids) } : nil),
            ],
            mark: show?.marksTogether == false ? nil : .init(canWatch: chosen.contains { !$0.played }, canUnwatch: chosen.contains(where: \.played)) { played in
                Task { await app.markPicked(ids, of: key, played) }
            },
            delete: ids.isEmpty ? nil : { app.downloads.delete(ids) }
        )
    }

    private var title: String { show?.card.title ?? name }
    /// Tapped, it opens the others.
    private var seasonName: String {
        guard let show, show.seasons.count > 1 else { return title }
        return (show.seasons.first { $0.number == season } ?? show.seasons.first)?.name ?? title
    }

    private var shown: DownloadedSeason? { show.flatMap { show in show.seasons.first { $0.number == season } ?? show.seasons.first } }
    private var episodes: [DownloadedEpisode] { shown?.episodes.map { $0.knowing(known($0)) } ?? [] }

    var body: some View {
        let episodes = episodes
        ScrollViewReader { page in
            List(selection: $picked) {
                if let show {
                    ShowSize(key: key, meta: show.meta)
                        .plainRow()
                        .selectionDisabled()
                        .id("size")
                    ForEach(episodes, id: \.id) { DownloadedLine(episode: $0, show: key, left: show.hasLeft(before: $0, known($0))) }
                        // Not before its place is gone to.
                        .opacity(settled == nil && !page.isAtStart(place(in: episodes), of: episodes.map(\.id)) ? 0 : 1)
                }
            }
            .task(id: shown?.number) {
                guard let number = shown?.number, settled != number else { return }
                await page.open(at: place(in: episodes), of: episodes.map(\.id), isFirst: settled == nil, top: "size")
                guard !Task.isCancelled else { return }
                withAnimation(Theme.appear) { settled = number }
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .background(Theme.background)
        .titled(mode == .active ? SelectDownloads.title(picked.count) : seasonName, mode == .active || seasonName == title ? "" : title, opensMenu: true)
        .navigationBarTitleDisplayMode(.inline)
        .clearsFinishedCard()
        .titleMenu(mode != .active && (show?.seasons.count ?? 0) > 1) {
            if let show {
                Picker("Season", selection: Binding { season ?? show.seasons[0].number } set: { new in withAnimation(Theme.appear) { season = new } }) {
                    ForEach(show.seasons, id: \.number) { Text($0.name).tag($0.number) }
                }
            }
        }
        .toolbar {
            if let card = show?.card, mode != .active {
                ToolbarItem(placement: .topBarTrailing) {
                    SeasonListMenu(key: key, title: title) { withAnimation(Theme.move) { mode = .active } } settings: { settings() } first: {} last: {
                        if card.canPause { Button("Pause Downloads", systemImage: "pause") { app.downloads.pause(card.ids) } }
                        if card.canResume { Button("Resume Downloads", systemImage: "arrow.down") { app.downloads.resume(card.ids) } }
                        Section(card.sizeInMenu) {
                            Button("Delete Show", systemImage: "trash", role: .destructive) { app.downloads.delete(card.ids, shows: true) }
                        }
                    }
                }
            }
        }
        .modifier(SelectDownloads(mode: $mode, picked: $picked, all: episodes.map(\.id), actions: actions))
        // Never act on what another season hides.
        .onChange(of: season) { picked = [] }
        .onAppear {
            isShown = true
            load()
        }
        .onDisappear { isShown = false }
        .onChange(of: app.downloads.changes, load)
    }

    private func place(in episodes: [DownloadedEpisode]) -> String? { show?.next(of: episodes)?.id }

    private func load() {
        guard let new = app.downloads.show(key) else {
            // The last one is deleted. Undo is over the page behind this.
            // Under another page, leaving would close that one too.
            if show != nil, isShown, leaves { dismiss() }
            return
        }
        let first = show == nil
        withAnimation(first ? nil : Theme.appear) {
            show = new
            season = (new.seasons.first { $0.number == season } ?? new.seasons.first)?.number
        }
    }
}

/// A downloaded episode, which plays: a row of a list, or a card beside others.
struct DownloadedLine: View {
    let episode: DownloadedEpisode
    /// The show's.
    let show: String
    /// One before it still is to be watched.
    let left: Bool
    /// Only a card has one.
    var frame: EpisodeFrame?

    @Environment(AppModel.self) private var app
    /// Its whole text is read.
    @State private var isRead = false

    var body: some View {
        // As in `DownloadRow`.
        DownloadedLineFace(shown: episode, frame: frame)
            .staysWhileSwiped(frame == nil)
            .plainRow()
            .swipeActions(edge: .leading) { PlayedButton(episode: episode.asEpisode).tint(Theme.brand) }
            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                Button("Delete Download", systemImage: "trash", role: .destructive) { app.downloads.delete([episode.id]) }
                    // The app's own tint would win over the role.
                    .tint(.red)
            }
            .liftsWhole(frame != nil)
            .contextMenu { EpisodeMenu(episode: episode.asEpisode, show: show, left: left, mark: episode.mark, isRead: $isRead) }
            .sheet(isPresented: $isRead) {
                EpisodeSheet(episode: episode.asEpisode, heading: app.heading(of: episode.asEpisode)) {
                    frame?.plays()
                    app.play(episode.id)
                }
            }
    }
}

private struct DownloadedLineFace: View {
    let shown: DownloadedEpisode
    let frame: EpisodeFrame?

    @Environment(AppModel.self) private var app
    @Environment(\.editMode) private var mode
    @Environment(\.dynamicTypeSize) private var textSize
    @EpisodeWidth private var width

    private var isCard: Bool { frame != nil }
    /// Not while it can't play.
    private var isFramed: Bool { frame?.isOn == true && episode.mark.isDone }

    private var episode: DownloadedEpisode {
        var now = shown
        if let mark = app.downloads.mark(shown.id) { now.mark = mark }
        return now
    }

    private var heading: String {
        app.hides(episode) ? episode.safeTitle : [episode.number, episode.title].filter { !$0.isEmpty }.joined(separator: " · ")
    }
    private var detail: String {
        episode.mark.isDone ? [episode.runtime, episode.mark.status].filter { !$0.isEmpty }.joined(separator: " · ") : episode.mark.status
    }

    var body: some View {
        HStack(alignment: isCard ? .top : .center, spacing: 8) {
            if mode?.wrappedValue == .active, !isCard {
                content
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(spoken)
            } else {
                Button { if let frame { frame.tap { app.play(episode.id) } } else { app.play(episode.id) } } label: { content }
                    .buttonStyle(CardButtonStyle())
                    .disabled(!episode.mark.isDone)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(spoken)
                    .accessibilityAddTraits(.isButton)
                    .accessibilityAddTraits(isFramed ? .isSelected : [])
                // A card has no room beside it: its menu can do the same.
                if !episode.mark.isDone, !isCard {
                    DownloadSwitch(
                        state: episode.mark.state, progress: episode.mark.progress, title: heading, ids: [episode.id],
                        pauses: !episode.mark.canResume
                    )
                }
            }
        }
    }

    private var content: some View {
        let layout = textSize.isAccessibilitySize || isCard
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: isCard ? 8 : 10))
            : AnyLayout(HStackLayout(alignment: .center, spacing: 14))
        let side = isCard ? width : textSize.isAccessibilitySize ? 420 : 128
        // A height of its own, or more lines under it than its neighbours have
        // would make the picture smaller.
        let isFixed = isCard || !textSize.isAccessibilitySize
        return layout {
            Artwork(address: episode.imageUrl, side: side, symbol: "tv", blurs: app.hides(episode))
                .aspectRatio(16 / 9, contentMode: .fit)
                .frame(width: isFixed ? side : nil, height: isFixed ? side * 9 / 16 : nil)
                .frame(maxWidth: side)
                .overlay(alignment: .bottom) { if episode.watched > 0 { ProgressLine(value: episode.watched) } }
                .overlay(alignment: .topTrailing) { Badge(played: episode.played, unplayed: 0, isPicking: mode?.wrappedValue == .active && !isCard) }
                .clipShape(.rect(cornerRadius: Theme.artRadius))
                .overlay { RoundedRectangle(cornerRadius: Theme.artRadius).strokeBorder(Theme.edge) }
                .opacity(episode.mark.isDone ? 1 : 0.6)
                .framed(isFramed)
            VStack(alignment: .leading, spacing: 3) {
                Text(heading)
                    .font(isCard ? .subheadline : .headline)
                    .foregroundStyle(Theme.text)
                    .lineLimit(textSize.isAccessibilitySize ? 4 : 2)
                Text(detail.brokenBetweenParts(at: textSize))
                    .markedUnsynced(episode.mark.unsynced)
                    .font(isCard ? .footnote : .subheadline)
                    .foregroundStyle(episode.mark.state == "failed" ? Theme.danger : Theme.secondary)
                    .monospacedDigit()
                    .lineLimit(textSize.isAccessibilitySize ? 5 : 2)
                NewerLine(text: episode.mark.newer)
            }
            .multilineTextAlignment(.leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(width: isCard ? width : nil)
        .contentShape(.rect)
    }

    private var spoken: String {
        var parts = [heading, detail, episode.mark.unsynced ? Unsynced.words : "", episode.mark.newer].filter { !$0.isEmpty }
        if episode.played { parts.append("Watched") } else if episode.watched > 0 { parts.append("\(Int(episode.watched * 100))% watched") }
        return parts.joined(separator: ", ")
    }
}
