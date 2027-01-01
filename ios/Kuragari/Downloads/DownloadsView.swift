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
    /// What the bar says. iOS cuts the page's name to the room of the words that
    /// were there ("Dow…"), so as picking ends, these fade and leave none first.
    private enum Bar { case page, words, nothing }
    @State private var bar = Bar.page
    /// The words of what was picked, for as long as they fade.
    @State private var words = ""

    /// What the favourites are read again for.
    private struct Known: Equatable {
        var changes: Int
        var isEmpty: Bool
    }

    private var page: DownloadsPage? { app.downloads.page }
    private var picks: Bool { mode == .active }
    /// The bar keeps its buttons until the words over them have faded: other ones
    /// would push the words aside.
    private var keepsWords: Bool { !picks && bar == .words }
    private var cards: [DownloadCard] { (page?.shows ?? []) + (page?.films ?? []) }

    var body: some View {
        NavigationStack(path: $path) {
            Group {
                if let page, showsPosters {
                    DownloadPosters(page: page, zoom: zoom, isPicking: mode == .active, picked: $picked) { path.append($0) } top: {
                        // It belongs to the title over it, so it is closer to that.
                        if hasStatus(page) { status(page).padding(.horizontal, Theme.margin).padding(.top, -6) }
                        if page.hiding, cards.isEmpty { nothing }
                    }
                    .transition(.opacity)
                } else {
                    list.transition(.opacity)
                }
            }
            .barGround(stays: bar == .nothing)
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
                        description: Text("Open a movie or series and tap the arrow under Play. It then plays here without a connection.")
                    )
                }
            }
            .navigationTitle(picks || bar != .page ? "" : "Downloads")
            .toolbarTitleDisplayMode(picks || bar != .page ? .inline : .inlineLarge)
            .onChange(of: picks ? SelectDownloads.title(picked.count) : nil) { _, new in if let new { words = new } }
            .task(id: picks) {
                if picks { bar = .words }
                guard !picks, bar != .page else { return }
                try? await Task.sleep(for: .milliseconds(150))
                if !Task.isCancelled { withAnimation(Theme.move) { bar = .nothing } }
                // Until the buttons have changed. Sooner, the name would stand under
                // Select All's glass, and a second, small one beside it.
                try? await Task.sleep(for: .milliseconds(350))
                if !Task.isCancelled { withAnimation(Theme.move) { bar = .page } }
            }
            .clearsFinishedCard()
            .toolbar {
                if picks || keepsWords {
                    ToolbarItem(placement: .principal) {
                        Text(picks ? SelectDownloads.title(picked.count) : words)
                            .font(.headline)
                            .lineLimit(1)
                            .minimumScaleFactor(0.7)
                            .opacity(picks ? 1 : 0)
                            .animation(.easeOut(duration: 0.12), value: picks)
                            .accessibilityAddTraits(.isHeader)
                    }
                }
                // A swipe on a row makes the mode `.transient`, which counts as editing.
                // Both stay while the filters hide everything: the open menu
                // would go back to its top when its place changes.
                if let page, !picks, !keepsWords, page.hiding || !cards.isEmpty {
                    // On its own, as it is about all downloads and not the list.
                    if let queue = page.wholeQueue {
                        ToolbarItem(placement: .topBarTrailing) { QueueButton(pauses: queue.pauses, ids: queue.ids) }
                        BarGap()
                    }
                    ToolbarItem(placement: .topBarTrailing) {
                        DownloadFilterMenu(filters: page.filters, posters: showsPosters) { app.downloads.filter($0) } show: { posters in
                            withAnimation(Theme.appear) { showsPosters = posters }
                        }
                        .equatable()
                    }
                    ToolbarItem(placement: .topBarTrailing) {
                        Button("Select", systemImage: "checkmark.circle") { withAnimation(Theme.move) { mode = .active } }
                            .tint(.primary)
                            .disabled(cards.isEmpty)
                            // A checkmark says "selected" by itself.
                            .accessibilityRemoveTraits(.isSelected)
                    }
                }
            }
            .modifier(SelectDownloads(mode: $mode, picked: $picked, all: cards.map(\.key), actions: actions, keepsTop: keepsWords))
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
                if hasStatus(page) { Section { status(page).plainRow(top: 2).selectionDisabled() }.listSectionSpacing(6) }
                section("Series", page.shows)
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
                .resume(chosen.contains(where: \.canResume) && !app.isCutOff ? { app.downloads.resume(ids) } : nil),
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

    private var name: String { pauses ? "Pause All Downloads" : "Resume All Downloads" }
    private var symbol: String { pauses ? "pause" : "arrow.down" }
    /// Nothing can go on without the server.
    private var waits: Bool { !pauses && app.isCutOff }

    var body: some View {
        Button { if pauses { app.downloads.pause(ids) } else { app.downloads.resume(ids) } } label: {
            // In a stack, or the bar draws the symbol itself, and a tap's light
            // goes out at once as it changes.
            ZStack { Image(systemName: symbol).contentTransition(Theme.symbolChange) }
        }
        // The bar shows only the symbol, so the name says what "all" is.
        .accessibilityLabel(name)
        .accessibilityShowsLargeContentViewer { Label(name, systemImage: symbol) }
        .tint(.primary)
        .animation(Theme.appear, value: pauses)
        .disabled(waits)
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

extension DownloadCard {
    var isComing: Bool { !["", "failed"].contains(state) }

    /// Its page, with what is downloaded of it first.
    var route: Route { Route(id: key, source: "download \(key)", title: title, logo: logoUrl, downloaded: series, showsKept: true) }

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
    func plainRow(top: CGFloat = 8) -> some View {
        listRowBackground(Color.clear)
            .listRowSeparator(.hidden)
            .listRowInsets(EdgeInsets(top: top, leading: Theme.margin, bottom: 8, trailing: Theme.margin))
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
                    .tint(Theme.danger)
            }
            .holdMenu { DownloadCardMenu(card: card, open: open) }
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
        if !card.markable.isEmpty {
            Button(markLabel, systemImage: card.unmarks ? "circle" : "checkmark.circle", action: mark)
                // A checkmark says "selected" by itself.
                .accessibilityRemoveTraits(.isSelected)
        }
        if let favourite = card.favourite {
            FavouriteButton(isFavourite: favourite) {
                Task { await app.setFavourite(card.key, !favourite) }
            }
        }
        Button("Open Details", systemImage: "info.circle") { open(card.route) }
        CardDownloadSwitch(card: card)
        if card.series { AutoDownloadPicker(key: card.key, title: card.title, inMenu: true) }
        Section(card.sizeInMenu) {
            if !card.newer.isEmpty { AgainButton(ids: card.ids, isShow: card.series, comes: card.newerComes) }
            if !card.watchedIds.isEmpty { DeleteButton("Delete Watched Episodes") { app.downloads.delete(card.watchedIds) } }
            DeleteButton(card.series ? "Delete Downloads" : "Delete Download") { app.downloads.delete(card.ids, shows: true) }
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

    private var isPicking: Bool { mode?.wrappedValue == .active }

    var body: some View {
        HStack(spacing: 12) {
            // Also while rows are picked: another view instead would fade over this
            // one, with its words broken elsewhere.
            Button {
                // Touches don't get here then, but a keyboard's Space does.
                if isPicking { return }
                if card.series {
                    open(card.route)
                } else if let id = card.playId {
                    app.play(id)
                }
            } label: {
                HStack(spacing: 12) {
                    content
                    // Tapped, a show opens and a movie plays.
                    if !isPicking, !canStop, card.series || card.playId != nil {
                        Image(systemName: card.series ? "chevron.right" : "play.fill")
                            .font(card.series ? .footnote.weight(.semibold) : .body)
                            .foregroundStyle(card.series ? Theme.tertiary : Theme.text)
                    }
                }
                .contentShape(.rect)
            }
            .buttonStyle(CardButtonStyle())
            // It would take the tap that picks the row.
            .allowsHitTesting(!isPicking)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(card.spoken)
            .accessibilityHint(isPicking ? "" : card.series ? "Opens the episodes" : card.playId == nil ? "" : "Plays it")
            .accessibilityAddTraits(isPicking ? [] : .isButton)
            if canStop, !isPicking {
                DownloadSwitch(state: card.state, progress: card.progress, title: card.title, ids: card.ids, pauses: card.canPause)
            }
        }
    }

    private var content: some View {
        HStack(alignment: .center, spacing: 14) {
            Artwork(address: card.imageUrl, side: 90, symbol: card.series ? "tv" : "film")
                .frame(width: 60, height: 90)
                .overlay(alignment: .bottom) { if card.watched > 0, !card.played { ProgressLine(value: card.watched) } }
                // Not beside the ticks of what is picked.
                .overlay(alignment: .topTrailing) { if card.played, !isPicking { Badge(played: true, unplayed: 0) } }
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
                NewerLine(text: card.newer, comes: card.newerComes)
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
        // Moves as one when rows start or end being picked, not the picture before the words.
        .geometryGroup()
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
            DownloadGlyph(state: pauses ? (state == "downloading" ? state : "pauses") : state == "failed" ? "retries" : "paused", progress: progress, size: 28)
                // Any larger, it would take the text's room.
                .dynamicTypeSize(...DynamicTypeSize.accessibility1)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .disabled(!pauses && app.isCutOff)
        .sensoryFeedback(.selection, trigger: pauses)
        .accessibilityLabel(pauses ? "Pause \(title)" : state == "failed" ? "Try \(title) again" : "Resume \(title)")
    }
}
