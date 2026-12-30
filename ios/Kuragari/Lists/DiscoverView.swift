import KuragariKit
import Observation
import SwiftUI

/// Discover as it was last read.
@Observable
final class DiscoverModel {
    /// `nil` until it has loaded.
    private(set) var page: Discover?
    private let loading = Loading()
    var problem: String? { loading.problem }
    var missed: Again? { loading.missed }
    /// The last load has ended, so without a `page` there is nothing to show.
    private(set) var isDone = false
    @ObservationIgnored private let latest = Latest<Discover?>()

    /// `again`: also what was loaded a short while ago. `quietly`: nobody asked, so
    /// what shows stays until there is more.
    func load(_ app: AppModel, again: Bool = false, quietly: Bool = false) async {
        if page == nil, !quietly {
            loading.clear()
            isDone = false
        }
        var new: Discover?
        await loading.load(app, animation: page == nil ? Theme.appear : nil) { rust in
            // One of the services may have answered all the same.
            var failure: (any Error)?
            do { try await rust.openDiscover(again: again) } catch { failure = error }
            new = await loaded(rust)
            if let failure { throw failure }
        } show: {
            (isDone, page) = (true, new)
            loading.misses(new?.again)
        } failed: { _ in
            (isDone, page) = (true, new)
        }
    }

    /// Shows what is loaded, without asking anyone.
    func read(_ app: AppModel) async {
        // The first load may be reading: it gets this change too.
        guard isDone || latest.isReading, let rust = app.rust else { return }
        let session = app.session
        let new = await loaded(rust)
        if isDone, session == app.session { page = new }
    }

    private func loaded(_ rust: Kuragari) async -> Discover? {
        await latest.read { return { rust.discover() } }
    }
}

/// Titles to find something new in, from AniList and Simkl: the season's
/// anime, what is trending, and what is like the titles the user liked.
struct DiscoverView: View {
    let model: DiscoverModel
    let zoom: Namespace.ID
    /// Where it is scrolled to while another part of Library shows.
    let place: KeptPlace?

    @Environment(AppModel.self) private var app
    @ScaledMetric(relativeTo: .subheadline) private var scaled = 1.0
    @State private var opener = ListOpener()
    @State private var chooses = false
    @State private var saysStale = false

    /// Another of these, and there may be other rows to load.
    private struct Wanted: Equatable {
        var changes: Int
        /// Which rows there are.
        var rows: Int
        var anime: AnimePlaces?
        var services: [TrackingService]
    }

    private var wanted: Wanted {
        let state = app.tracking.state
        return Wanted(changes: app.changes, rows: app.tracking.discoverRows, anime: state?.anime, services: app.tracking.connectedServices)
    }

    private var isWrong: Bool { model.page?.note.isEmpty == false }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 28) {
                if let page = model.page {
                    if saysStale, !page.note.isEmpty {
                        let says = app.reach.missing(page.silent, isAway: page.away, "rows", are: "may be missing or out of date", why: page.note)
                        StaleStrip(title: says.title, message: says.message) { await model.load(app, again: true) }
                    }
                    // Over the page it would cover the links.
                    if !page.none.isEmpty, !page.links.isEmpty { nothing(page) }
                    ForEach(page.rows, id: \.key) { row($0) }
                    if !page.links.isEmpty { links(page.links) }
                    if !page.forYou.isEmpty {
                        SectionHeading(title: "For You", note: page.forYou)
                    }
                } else if model.problem == nil, !model.isDone {
                    RowsSkeleton()
                }
            }
            .padding(.top, 8)
            .padding(.bottom, Theme.pageEnd)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .overlay { placeholder }
        .pullsToRefresh {
            await model.load(app, again: true)
            withAnimation(Theme.appear) { saysStale = isWrong }
        }
        .keepsPlace(kept: place)
        .opensListed(opener)
        .sheet(isPresented: $chooses) {
            NavigationStack {
                DiscoverSettingsView().toolbar {
                    ToolbarItem(placement: .cancellationAction) { CloseButton { chooses = false } }
                }
            }
            .tint(Theme.accent)
            .showsToasts()
        }
        .task(id: wanted) { await model.load(app) }
        .keepsTrying(model.missed) { await model.load(app, quietly: true) }
        .saysLate(isWrong, shows: model.page != nil, $saysStale)
        .onChange(of: app.tracking.lists) { Task { await model.read(app) } }
        .onChange(of: app.tracking.discoverRows) { Task { await model.read(app) } }
        .onChange(of: app.seerr.connected) { Task { await model.read(app) } }
    }

    /// The catalogues themselves, as TV has "Browse by Genre" at the end.
    private func links(_ links: [CatalogueLink]) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            SectionHeading(title: "Browse")
            ForEach(links, id: \.self) { link in
                NavigationLink(value: link) {
                    HStack {
                        Text(link.title.titleCased).font(.title3).foregroundStyle(Theme.accent)
                        Spacer(minLength: 8)
                        Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(Theme.tertiary)
                    }
                    .frame(minHeight: 48)
                    .contentShape(.rect)
                }
                .buttonStyle(CardButtonStyle())
                Divider()
            }
            .padding(.horizontal, Theme.margin)
        }
    }

    private func row(_ row: DiscoverRow) -> some View {
        SideScroller(title: row.title.titleCased, more: row.more) {
            ForEach(row.cards, id: \.entry) { one in
                ListTitleCard(one: one, size: app.look.cardSize.poster(grow: scaled), source: "discover \(row.key) \(one.entry)", zoom: zoom, opener: opener)
            }
        }
    }

    private func nothing(_ page: Discover) -> some View {
        ContentUnavailableView {
            Label("Nothing to Discover", systemImage: "sparkles")
        } description: {
            Text(page.none)
        } actions: {
            Button("Choose Rows") { chooses = true }
                .buttonStyle(PrimaryButtonStyle(fills: false))
        }
    }

    @ViewBuilder private var placeholder: some View {
        if let page = model.page {
            if !page.none.isEmpty, page.links.isEmpty { nothing(page) }
        } else if let problem = model.problem {
            LoadFailure(title: "Couldn't Load Discover", message: problem, offersDownloads: app.isCutOff) { await model.load(app, again: true) }
        } else if model.isDone {
            ContentUnavailableView("Nothing to Discover", systemImage: "sparkles", description: Text("Connect AniList, MyAnimeList or Simkl in Settings to find something new here."))
        }
    }
}

/// Rows of cards that load.
private struct RowsSkeleton: View {
    @Environment(AppModel.self) private var app
    @ScaledMetric(relativeTo: .subheadline) private var scaled = 1.0

    private var poster: CGSize { app.look.cardSize.poster(grow: scaled) }

    var body: some View {
        ForEach(0 ..< 3, id: \.self) { _ in
            VStack(alignment: .leading, spacing: 12) {
                Text(" ").font(.title2.bold()).frame(width: 160).overlay { Skeleton() }
                HStack(spacing: 12) {
                    ForEach(0 ..< 4, id: \.self) { _ in PosterSkeleton(size: poster) }
                }
            }
            .padding(.horizontal, Theme.margin)
            .frame(width: 0, alignment: .leading)
        }
    }
}
