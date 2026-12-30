import KuragariKit
import SwiftUI

/// The user's lists on Simkl and AniList in one: what the library has of the
/// one that is open, and what it lacks. Library names it and has its filters.
struct MyListView: View {
    let model: MyListModel
    let zoom: Namespace.ID
    /// Where it is scrolled to while another part of Library shows.
    let place: KeptPlace?
    /// Shows Discover instead.
    let discover: () -> Void

    @Environment(AppModel.self) private var app
    @State private var opener = ListOpener()
    @State private var connectsSeerr = false
    @State private var saysStale = false
    /// Of what the library has. Its grid goes when it has none.
    @State private var owned = PosterPlaces()
    /// Of what the library lacks, under what it has.
    @State private var places = PosterPlaces()

    /// Another of these, and the lists may have to be loaded again.
    private struct Wanted: Equatable {
        var changes: Int
        var standings: Int
        var anime: AnimePlaces?
    }

    private var wanted: Wanted { Wanted(changes: app.changes, standings: app.tracking.standings, anime: app.tracking.state?.anime) }

    private var isWrong: Bool { model.page?.note.isEmpty == false }

    var body: some View {
        ZStack {
            lists
                // Another list is a page of its own, at its top. It comes in over
                // the old one.
                .id(model.page?.open)
                .transition(.opacity)
        }
        .overlay { placeholder }
        .pullsToRefresh {
            await model.load(app, again: true)
            withAnimation(Theme.appear) { saysStale = isWrong }
        }
        .opensListed(opener)
        .sheet(isPresented: $connectsSeerr) {
            NavigationStack {
                SeerrView().toolbar {
                    ToolbarItem(placement: .cancellationAction) { CloseButton { connectsSeerr = false } }
                }
            }
            .tint(Theme.accent)
            .showsToasts()
        }
        .onAppear { model.showAhead(app) }
        .task(id: wanted) { await model.load(app) }
        .keepsTrying(model.missed) { await model.load(app, quietly: true) }
        .saysLate(isWrong, shows: model.page != nil, $saysStale)
        .onChange(of: app.tracking.lists) { Task { await model.read(app) } }
    }

    private var lists: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                if let page = model.page {
                    if saysStale, !page.note.isEmpty {
                        // The note also says from when the titles are that show.
                        StaleStrip(title: app.reach.missing(page.silent, isAway: page.away, why: page.note).title, message: page.note) { await model.load(app, again: true) }
                    }
                    list(page)
                } else if model.problem == nil, !model.isDone {
                    GridSkeleton()
                }
            }
            .padding(.top, 8)
            .padding(.bottom, Theme.pageEnd)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .keepsPlace(in: model.page?.open, kept: place)
    }

    @ViewBuilder private func list(_ page: MyList) -> some View {
        VStack(alignment: .leading, spacing: 28) {
            if page.total == 0 {
                nothing
            } else if page.inLibrary.isEmpty, page.missing.isEmpty {
                NothingMatches(hides: "everything on this list") { model.filter(page.filters.cleared, app) }
            }
            if page.inLibrary.isEmpty {
                let _ = owned.empty(filters: model.shown)
            } else {
                VStack(alignment: .leading, spacing: 12) {
                    SectionHeading(title: "In Your Library")
                    PosterGrid(items: page.inLibrary, id: \.entry, filters: model.shown, places: owned) { one, size in
                        ListTitleCard(one: one, size: size, source: "my list \(one.entry)", zoom: zoom, tall: true, tellsLibrary: false, opener: opener)
                    }
                }
            }
            if page.missing.isEmpty {
                let _ = places.below.empty(filters: model.shown)
            } else {
                let id = places.section("missing", after: page.inLibrary.count, filters: model.shown)
                VStack(alignment: .leading, spacing: 12) {
                    SectionHeading(title: "Not in Your Library")
                    if !app.seerr.connected {
                        Button("Connect Seerr to Request These") { connectsSeerr = true }
                            .buttonStyle(SecondaryButtonStyle(fills: false, size: .regular))
                            .padding(.horizontal, Theme.margin)
                    }
                    PosterGrid(items: page.missing, id: \.entry, filters: model.shown, places: places.below) { one, size in
                        ListTitleCard(one: one, size: size, source: "my list \(one.entry)", zoom: zoom, tall: true, opener: opener)
                    }
                }
                .id(id)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var nothing: some View {
        ContentUnavailableView {
            Label("Nothing on This List", systemImage: "list.star")
        } description: {
            Text("What you add on \(app.tracking.connectedServices.map(\.name).listed) shows up here.")
        } actions: {
            Button("Open Discover", action: discover)
                .buttonStyle(PrimaryButtonStyle(fills: false))
        }
    }

    @ViewBuilder private var placeholder: some View {
        if model.page == nil {
            if let problem = model.problem {
                LoadFailure(title: "Couldn't Load Your Lists", message: problem, offersDownloads: app.isCutOff) { await model.load(app, again: true) }
            } else if model.isDone {
                ContentUnavailableView("No Lists to Show", systemImage: "list.star", description: Text("Connect AniList, MyAnimeList or Simkl in Settings to see your lists here."))
            }
        }
    }
}

extension ListFilters {
    var isOn: Bool { show != "all" || kind != "all" || from != "both" }

    /// Everything shows, in the same order.
    var cleared: ListFilters {
        var new = self
        (new.show, new.kind, new.from) = ("all", "all", "both")
        return new
    }
}

/// The order of My list, and what shows.
struct ListFilterMenu: View, Equatable {
    let filters: ListFilters
    /// Titles come from both services.
    let both: Bool
    /// The one that anime is read from: AniList or MyAnimeList.
    let animeList: TrackingService
    let set: (ListFilters) -> Void

    /// The page draws itself again while the menu is open, which would send
    /// the menu back to its top.
    static func == (one: Self, other: Self) -> Bool { one.filters == other.filters && one.both == other.both && one.animeList == other.animeList }

    /// Without both services, the one that is chosen has no say.
    private var isOn: Bool { filters.show != "all" || filters.kind != "all" || both && filters.from != "both" }

    var body: some View {
        Menu {
            MenuGroup("Sort by", picked: Self.sorts.filter { $0.key == filters.sort }.map(\.name) + [order.name(filters.descending)]) {
                Section { choices(\.sort, Self.sorts) }
                OrderSection(words: order, descending: filters.descending) { new in change { $0.descending = new } }
            }
            group("Show", \.show, [("all", "Everything"), ("have", "In your library"), ("missing", "Not in your library")])
            group("Type", \.kind, [("all", "All"), ("movie", "Movies"), ("show", "Series"), ("anime", "Anime")])
            if both { group("From", \.from, [("both", "Both"), ("anilist", animeList.name), ("simkl", "Simkl")]) }
            // Always there and never off: when it came or turned off, the open menu would go back to its top.
            Button("Clear Filters") { set(filters.cleared) }
        } label: {
            FilterGlyph(isOn: isOn)
        }
        .filterMenu(isOn: isOn)
    }

    private static let sorts = [("updated", "Last updated"), ("title", "Title"), ("score", "Your score"), ("average", "Average score"), ("progress", "Progress")]
        .map { (key: $0.0, name: $0.1) }

    private var order: OrderWords {
        switch filters.sort {
        case "title": .title
        case "updated": .date
        case "progress": .progress
        default: .number
        }
    }

    private func change(_ edit: (inout ListFilters) -> Void) {
        var new = filters
        edit(&new)
        if new != filters { set(new) }
    }

    /// The first of `all` leaves nothing out.
    private func group(_ title: String, _ key: WritableKeyPath<ListFilters, String>, _ all: [(key: String, name: String)]) -> some View {
        MenuGroup(title, picked: all.dropFirst().filter { $0.key == filters[keyPath: key] }.map(\.name)) { choices(key, all) }
    }

    private func choices(_ key: WritableKeyPath<ListFilters, String>, _ all: [(key: String, name: String)]) -> some View {
        ForEach(all, id: \.key) { choice in
            Toggle(choice.name.titleCased, isOn: Binding {
                filters[keyPath: key] == choice.key
            } set: { _ in
                change { new in
                    guard new[keyPath: key] != choice.key else { return }
                    new[keyPath: key] = choice.key
                    // The order people mean first: A to Z, but newest and best.
                    if key == \.sort { new.descending = choice.key != "title" }
                }
            })
        }
    }
}
