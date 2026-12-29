import KuragariKit
import SwiftUI

/// The page of a title the library lacks, laid out like one it has: Request is
/// where Play would be.
struct SeerrTitleView: View {
    let pick: SeerrPick
    let zoom: Namespace.ID

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize
    /// Of the round buttons' symbols, which are not equally wide.
    @ScaledMetric private var symbolSide: CGFloat = 22
    @State private var title: SeerrTitle?
    @State private var loading = Loading()
    /// The title on AniList and Simkl.
    @State private var pages: [SeerrPage] = []
    /// That was answered, or isn't asked.
    @State private var hasPages = false
    /// Where it stands there, with the user's own score. `nil`: not known yet.
    @State private var standings: [Standing]?
    @State private var loadingStandings = Loading()
    @State private var quality: SeerrQuality?
    @State private var asked: SeasonsPick?
    @State private var web: WebPage?
    @State private var edited: EntryPick?
    @State private var titleGone = false
    /// Films requested here, to feel that it worked.
    @State private var requests = 0

    private struct Changes: Equatable {
        var changes, sent: UInt32?
    }
    private var changes: Changes { Changes(changes: app.seerr.state?.changes, sent: app.seerr.state?.sent) }
    /// Up to where what shows is.
    @State private var known: Changes?

    private struct Stands: Hashable {
        let entries: [String]
        let hasPages: Bool
        let standings: Int
    }
    private var stands: Stands { Stands(entries: entries.compactMap(\.entry), hasPages: hasPages, standings: app.tracking.standings) }
    /// Those the list editor can open.
    private var entries: [SeerrPage] { pages.filter { $0.entry != nil } }

    private var stand: Stand { title.map { app.seerr.stand($0.stand, of: $0.id) } ?? .missing }
    /// A film that was just requested can't be again. A show may have more seasons.
    private var canRequest: Bool { title?.canRequest == true && (!pick.isFilm || !stand.isAsked) }

    var body: some View {
        TitlePage(title: title?.title ?? pick.title, titleGone: $titleGone) { room in
            head(room)
            if let title, !title.seasons.isEmpty { seasons(title).transition(.opacity) }
            if let title, !title.cast.isEmpty { CastRow(cast: title.cast, zoom: zoom).transition(.opacity) }
        }
        .overlay {
            if title == nil, let problem = loading.problem {
                LoadFailure(title: "Couldn't Load This Title", message: problem) {
                    loading.clear()
                    await load()
                }
                .background(Theme.background)
            }
        }
        // Seerr has taken a request, or has answered one. It runs again each time
        // the page comes back, and loading would send a request that can still
        // be undone.
        .task(id: changes) { if title == nil || known != changes { await load() } }
        .task(id: app.tracking.connected) { await loadPages() }
        .task(id: stands) { await loadStandings() }
        .keepsTrying(loading.missed) { await load() }
        .keepsTrying(loadingStandings.missed, for: stands) { await loadStandings() }
        .sheet(item: $asked) { RequestSheet(pick: pick, title: title, only: $0.season) }
        .showsPage($web)
        .editsEntry($edited)
        .sensoryFeedback(.success, trigger: requests)
    }

    // MARK: What it is

    private func head(_ room: GeometryProxy) -> some View {
        VStack(alignment: .leading, spacing: 18) {
            TitleBackdrop(address: title.flatMap { $0.backdropUrl ?? $0.posterUrl }, early: pick.picture, room: room)
            VStack(spacing: 18) {
                VStack(spacing: 6) {
                    TitleLogo(title: title?.title ?? pick.title, address: nil)
                        .frame(minHeight: TitleLogo.room.height, alignment: .bottom)
                    if let title {
                        VStack(spacing: 2) {
                            let facts = title.genres.isEmpty || !title.meta.hasSuffix(title.genres) ? title.meta : String(title.meta.dropLast(title.genres.count))
                            FactsLine(facts: facts.trimmingCharacters(in: CharacterSet(charactersIn: " ·")), averages: [], isStale: false, basedOn: title.basedOn)
                            if facts != title.meta { Text(title.genres) }
                            if !title.streams.isEmpty { Text(title.streams) }
                        }
                        .transition(.opacity)
                    } else {
                        // Its place, so the page doesn't move when it comes. Without the
                        // card's year, which would flicker as the facts take its place.
                        Text(" \n ").accessibilityHidden(true)
                    }
                }
                .font(.subheadline)
                .foregroundStyle(Theme.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
                actions
                if let title {
                    if !title.overview.isEmpty { Overview(text: title.overview).transition(.opacity) }
                    standing
                } else {
                    Text(" ").font(.subheadline).lineSpacing(2).lineLimit(3, reservesSpace: true).accessibilityHidden(true)
                }
            }
            .padding(.horizontal, Theme.margin)
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity)
        }
    }

    /// Where it stands on Simkl and AniList, as on the page of a title the library has.
    @ViewBuilder private var standing: some View {
        if let standings, !standings.isEmpty {
            StandingLine(standings: standings, edit: edit) { shown in
                app.tracking.opened(shown)
                web = shown
            }
            .transition(.opacity)
        } else if standings == nil, app.tracking.connected {
            // Its place, so the seasons don't move when it comes.
            Color.clear.frame(height: 44 - 2 * StandingLine.reach).accessibilityHidden(true)
        }
    }

    // MARK: What to do

    private var actions: some View {
        VStack(spacing: 14) {
            // In very large text, and beside three others, the button's words need the whole width.
            let row = textSize.isAccessibilitySize || trailer != nil && !unanswered.isEmpty ? AnyLayout(VStackLayout(spacing: 14)) : AnyLayout(HStackLayout(spacing: 10))
            row {
                main.lineLimit(textSize.isAccessibilitySize ? 2 : 1).minimumScaleFactor(0.7)
                if title != nil { HStack(spacing: 10) { tools }.transition(.opacity) }
            }
            if let title, canRequest, pick.isFilm, title.qualities.count > 1 {
                Menu {
                    Section(title.qualityNote) {
                        Picker("Video Quality", selection: $quality) {
                            ForEach(title.qualities, id: \.profile) { Text($0.label).tag(Optional($0)) }
                        }
                    }
                } label: {
                    MenuLine(text: quality?.label ?? "")
                }
                .buttonStyle(CardButtonStyle())
                .menuOrder(.fixed)
                .accessibilityLabel("Video quality")
                .accessibilityValue(quality?.label ?? "")
            }
            // Its place, so the buttons don't move when it comes.
            if title == nil, pick.isFilm, !pick.isAsked { MenuLine(text: " ").hidden() }
            // Otherwise Request opens it.
            if !canRequest, let title, title.rows.contains(where: { $0.request != nil }) {
                Button { asked = SeasonsPick() } label: { Label("Manage on Seerr", systemImage: "tray.full") }
                    .buttonStyle(SecondaryButtonStyle())
                    .transition(.opacity)
            }
            if canRequest, let item = title?.libraryId {
                NavigationLink(value: library(item)) { Label("Open in Library", systemImage: "square.stack") }
                    .buttonStyle(SecondaryButtonStyle())
                    .transition(.opacity)
            }
            // Under all the buttons, so these stay together.
            if let note = title?.note, !note.isEmpty, !canRequest {
                Text(note).font(.footnote).foregroundStyle(Theme.secondary).multilineTextAlignment(.center)
            }
        }
        .animation(Theme.appear, value: stand)
        // Narrower than the page, as Play is.
        .frame(maxWidth: 320)
        .frame(maxWidth: .infinity)
    }

    /// With where it stands under the words, and the plus beside both lines.
    private var requestLabel: some View {
        HStack(spacing: 10) {
            Image(systemName: "plus").accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 0) {
                Text(stand == .missing ? "Request" : "Request More")
                    .lineLimit(1)
                    .minimumScaleFactor(0.6)
                    .contentTransition(.opacity)
                if !stand.label.isEmpty { StandLine(stand: stand, isOnButton: true).transition(.opacity) }
            }
            .multilineTextAlignment(.leading)
            // Two lines fit in the button's own height, until the text is very large.
            .padding(.vertical, stand.label.isEmpty || textSize.isAccessibilitySize ? 0 : -7)
        }
    }

    /// In Play's place.
    @ViewBuilder private var main: some View {
        if canRequest, let title {
            Button { request(title) } label: { requestLabel }
                .buttonStyle(PlayButtonStyle())
                // Otherwise the new words stand where the button is going, half out of it.
                .geometryGroup()
                .transition(.opacity)
        } else if let item = title?.libraryId {
            NavigationLink(value: library(item)) { Label("Open in Library", systemImage: "square.stack") }
                .buttonStyle(PlayButtonStyle())
                .transition(.opacity)
        } else if title != nil {
            // Where it stands, as large as the button that was there. Not a
            // disabled one, whose text the system makes too faint to read.
            let name = Label(stand == .missing ? "Can't Be Requested" : stand.label.titleCased, systemImage: stand.symbol)
            Button {} label: { name }
                .buttonStyle(PlayButtonStyle())
                .hidden()
                .overlay {
                    name
                        .foregroundStyle(Theme.secondary)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .background(Theme.field, in: .capsule)
                }
                .transition(.opacity)
        } else {
            Button {} label: { Label("Request", systemImage: "plus") }.buttonStyle(PlayButtonStyle()).hidden()
        }
    }

    private var trailer: WebPage? { title?.trailerUrl.flatMap { WebPage($0) } }

    /// The entries that the line under the description can't open.
    private var unanswered: [SeerrPage] {
        standings.map { known in entries.filter { page in !known.contains { $0.service == page.service } } } ?? []
    }

    /// Round ones beside the main button.
    @ViewBuilder private var tools: some View {
        Group {
            if let trailer {
                Button { web = trailer } label: { tool("Trailer", "movieclapper") }
            }
            if unanswered.count > 1 {
                Menu {
                    ForEach(unanswered, id: \.service) { page in Button { edit(page.entry ?? "") } label: { Label(page.service, image: page.service) } }
                } label: { tool("Edit List Entry", "pencil") }
                    .menuOrder(.fixed)
            } else if let page = unanswered.first {
                Button { edit(page.entry ?? "") } label: { tool("Edit List Entry", "pencil") }
            }
            if !pages.isEmpty {
                Menu {
                    ForEach(pages, id: \.service) { page in Button { visit(page) } label: { Label(page.service, image: page.service) } }
                    Button(action: openOnSeerr) { Label("Seerr", systemImage: "tray.full") }
                } label: { tool("Open Its Page", "safari") }
                    .menuOrder(.fixed)
                    // The same symbol in both: fading over each other they'd dim it.
                    .transition(.identity)
            } else {
                // The others may still come.
                Button(action: openOnSeerr) { tool("Open on Seerr", "safari") }
                    .transition(.identity)
            }
        }
        .roundButton()
        .tint(.primary)
    }

    /// In the same room each, or the circles around them differ in size.
    private func tool(_ name: String, _ symbol: String) -> some View {
        Label { Text(name) } icon: { Image(systemName: symbol).frame(width: symbolSide, height: symbolSide) }
    }

    /// Its entry may be changed there.
    private func visit(_ page: SeerrPage) {
        web = WebPage(page.url)
        web.map(app.tracking.opened)
    }

    /// Seerr isn't asked anything for this one.
    private func openOnSeerr() { Task { web = await app.seerr.page(of: pick.id) } }

    private func edit(_ entry: String) { edited = EntryPick(id: entry, title: title?.title ?? pick.title) }

    private func library(_ item: String) -> Route { Route(id: item, source: "seerr \(item)", title: title?.title ?? pick.title, picture: pick.picture) }

    /// A film at once. For a show there is something to pick first.
    private func request(_ title: SeerrTitle) {
        if !pick.isFilm {
            asked = SeasonsPick()
        } else if app.seerr.request(title, seasons: [], quality: quality) {
            requests += 1
        }
    }

    // MARK: Seasons

    private struct SeasonsPick: Identifiable {
        let id = UUID()
        /// The one that was tapped, `nil` for those Settings says.
        var season: UInt32?
    }

    private func seasons(_ title: SeerrTitle) -> some View {
        SideScroller(title: "Seasons") {
            ForEach(title.seasons, id: \.number) { season in
                let open = canRequest && season.canRequest
                Button { asked = SeasonsPick(season: season.number) } label: { SeasonCard(season: season, poster: title.posterUrl) }
                    .buttonStyle(CardButtonStyle())
                    .allowsHitTesting(open)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel([season.name, season.detail, season.stand.label].filter { !$0.isEmpty }.joined(separator: ", "))
                    .accessibilityAddTraits(open ? .isButton : .isStaticText)
                    .accessibilityHint(open ? "Shows the seasons to request" : "")
            }
        }
    }

    // MARK: Loading

    /// Without an answer there is no link, and nothing else is missing.
    private func loadPages() async {
        guard app.tracking.connected else {
            (pages, hasPages, standings) = ([], true, [])
            return
        }
        // Its place is kept while it isn't known whether there is something.
        if entries.isEmpty { standings = nil }
        let new = try? await app.rust?.seerrPages(id: pick.id)
        guard !Task.isCancelled else { return }
        withAnimation(Theme.appear) {
            let old = stands.entries
            (pages, hasPages) = (new ?? pages, true)
            if entries.isEmpty { standings = [] } else if old != stands.entries { standings = nil }
        }
    }

    private func loadStandings() async {
        let ids = stands.entries
        guard !ids.isEmpty else {
            loadingStandings.clear()
            return
        }
        // Those that are still about this title.
        let shown = (standings ?? []).filter { ids.contains($0.entry) }
        await loadingStandings.load(app, animation: Theme.move, pictures: false) { try await $0.entryStandings(entries: ids, film: pick.isFilm, shown: shown) } show: { new in
            standings = new.standings
            loadingStandings.misses(new.again)
        } failed: { _ in
            standings = shown
        }
    }

    private func load() async {
        let asked = changes
        await loading.load(app) { try await $0.seerrTitle(id: pick.id, region: Locale.current.region?.identifier ?? "") } show: { new in
            known = asked
            // What was picked stays, if it's still offered.
            if quality.map(new.qualities.contains) != true { quality = new.qualities.first }
            title = new
        }
    }
}

private struct SeasonCard: View {
    let season: SeerrSeason
    /// The show's, for a season without its own.
    let poster: String?

    @Environment(AppModel.self) private var app
    @ScaledMetric(relativeTo: .subheadline) private var scaled = 1.0

    var body: some View {
        let size = app.look.cardSize.poster(grow: scaled)
        VStack(alignment: .leading, spacing: 8) {
            Artwork(address: season.posterUrl ?? poster, side: max(size.width, size.height), symbol: "tv")
                .frame(width: size.width, height: size.height)
                .overlay { PictureMarks(inLibrary: season.stand == .inLibrary) }
                .clipShape(.rect(cornerRadius: Theme.artRadius))
                .overlay { RoundedRectangle(cornerRadius: Theme.artRadius).strokeBorder(Theme.edge) }
            CardText(title: season.name, subtitle: season.detail, notes: CardNotes(stand: season.stand))
        }
        .frame(width: size.width, alignment: .leading)
        .contentShape(.rect)
    }
}
