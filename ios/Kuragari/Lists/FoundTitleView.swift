import KuragariKit
import SwiftUI

/// A title of AniList's or Simkl's whose page opens in the app.
struct FoundPick: Hashable {
    /// Its entry there: "al:21"
    let entry: String
    let title: String
    /// The card's, already loaded, to show until the page has its own.
    var picture: Route.Picture?
    /// Which card was tapped, for the page to grow out of.
    var source = ""
}

extension FoundPick {
    /// `size`: the card's picture's.
    init(_ card: Card, entry: String, size: CGSize, source: String) {
        self.init(
            entry: entry, title: card.title,
            picture: card.imageUrl.map { Route.Picture(address: $0, side: max(size.width, size.height)) },
            source: source
        )
    }
}

/// The page of a title on the lists that the library lacks, as AniList or
/// Simkl knows it. Laid out like a title's in the library: requesting it, or
/// without Seerr putting it on a list, is where Play would be.
struct FoundTitleView: View {
    let pick: FoundPick
    let zoom: Namespace.ID

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize
    @ScaledMetric(relativeTo: .subheadline) private var scaled = 1.0
    /// Its own: the same title can be open twice, one page over the other.
    @State private var number = UUID()
    @State private var title: FoundTitle?
    @State private var loading = Loading()
    /// Where it stands on the services, `nil` until they were asked.
    @State private var standings: [Standing]?
    @State private var loadingStandings = Loading()
    @State private var friends: Friends?
    @State private var loadingFriends = Loading()
    /// It is being put on a list.
    @State private var isAdding = false
    @State private var adds = 0
    /// It was asked for on Seerr before the app was started.
    @State private var before: Stand?
    @State private var titleGone = false
    @State private var web: WebPage?
    @State private var browsed: CatalogueLink?
    /// Seerr is asked which title it is there, to open its page.
    @State private var isFindingPage = false
    @State private var edited: EntryPick?
    @State private var opener = ListOpener()

    /// Another of these, and there may be another page to load.
    private struct Wanted: Equatable {
        var services: [TrackingService]
        var anime: AnimePlaces?
    }

    private var wanted: Wanted {
        Wanted(services: app.tracking.connectedServices, anime: app.tracking.state?.anime)
    }

    /// Another of these, and Seerr may say something else.
    private struct Asked: Equatable {
        var entry: String?
        /// `nil` without Seerr.
        var changes: UInt32?
    }

    private var asked: Asked {
        Asked(entry: title.map(\.main).flatMap { $0.card.isMissing ? $0.entry : nil }, changes: app.seerr.connected ? app.seerr.state?.changes : nil)
    }

    /// Another of these, and it may stand elsewhere.
    private struct Stands: Equatable {
        var entry: String?
        var standings: Int
    }

    private var name: String { title?.main.card.title ?? pick.title }
    /// AniList's page, whose friends can be asked for.
    private var anime: String? { title.map(\.main.entry).flatMap { $0.hasPrefix("al:") ? $0 : nil } }
    private var stand: Stand {
        guard let one = title?.main else { return .missing }
        let here = app.seerr.stand(of: one)
        return here == .missing && one.card.isMissing && app.seerr.connected ? before ?? here : here
    }

    var body: some View {
        TitlePage(title: name, titleGone: $titleGone) { room in
            head(room)
            if let title {
                Group {
                    if let next = title.next, countdown(next: next) != nil {
                        AiringLine(next: next).padding(.horizontal, Theme.margin)
                    }
                    if !title.cast.isEmpty { CastRow(cast: title.cast, title: "Characters", zoom: zoom) }
                    // It comes late: here it doesn't push the characters down.
                    if let friends, !friends.people.isEmpty { FriendsRow(friends: friends) { web = $0 } }
                    row("Related", title.related)
                    row("More Like This", title.more)
                    if !title.facts.isEmpty { FactList(facts: title.facts) }
                }
                .transition(.opacity)
            }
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
        .task(id: wanted) { await load() }
        .task(id: Stands(entry: title?.main.entry, standings: app.tracking.standings)) { await loadStandings() }
        .task(id: asked) { await loadBefore() }
        .task(id: anime) { await loadFriends() }
        .keepsTrying(loading.missed) { await load() }
        .keepsTrying(loadingStandings.missed) { await loadStandings() }
        .keepsTrying(loadingFriends.missed) { await loadFriends() }
        .task(id: isFindingPage) { await openOnSeerr() }
        // Nothing opens by itself once the page is back.
        .onDisappear { isFindingPage = false }
        .onChange(of: app.tracking.lists) { read() }
        .onChange(of: app.seerr.connected) { read() }
        // Which one it is on Seerr may be known now.
        .onChange(of: opener.asked?.entry) { read() }
        .showsPage($web)
        .opens($browsed)
        .editsEntry($edited)
        .opensListed(opener)
        .sensoryFeedback(.success, trigger: adds)
    }

    // MARK: What it is

    private func head(_ room: GeometryProxy) -> some View {
        VStack(alignment: .leading, spacing: 18) {
            TitleBackdrop(address: title.flatMap { $0.backdropUrl ?? $0.main.card.imageUrl }, early: pick.picture, room: room)
            VStack(spacing: 18) {
                VStack(spacing: 6) {
                    TitleLogo(title: name, address: nil)
                        .frame(minHeight: TitleLogo.room.height, alignment: .bottom)
                    if stand.isAsked, title?.main.card.isMissing == true {
                        StandLine(stand: stand)
                            // Once the lines under it have made room, or it
                            // would lie over them.
                            .transition(.asymmetric(insertion: .opacity.animation(Theme.appear.delay(0.15)), removal: .opacity.animation(.easeOut(duration: 0.1))))
                    }
                    if let title {
                        VStack(spacing: 2) {
                            FactsLine(facts: title.meta, averages: [], isStale: false, basedOn: title.basedOn)
                                // Its icon over the room for a finger of the genres.
                                .zIndex(1)
                            if !title.genreLinks.isEmpty { genres(title) } else if !title.genres.isEmpty { Text(title.genres) }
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
                    if !title.note.isEmpty {
                        Text(title.note).font(.footnote).foregroundStyle(Theme.secondary).multilineTextAlignment(.center).transition(.opacity)
                    }
                    if !title.overview.isEmpty { Overview(text: title.overview).transition(.opacity) }
                } else {
                    Text(" ").font(.subheadline).lineSpacing(2).lineLimit(3, reservesSpace: true).accessibilityHidden(true)
                }
            }
            .padding(.horizontal, Theme.margin)
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity)
        }
    }

    /// The genres, which open what else there is of them.
    private func genres(_ title: FoundTitle) -> some View {
        Menu {
            Section("Browse") {
                ForEach(title.genreLinks, id: \.self) { link in Button(link.title) { browsed = link } }
            }
        } label: { MenuLine(text: title.genres, reach: 12) }
            .menuOrder(.fixed)
            .buttonStyle(CardButtonStyle())
            .accessibilityLabel("Genres: \(title.genres)")
            // The finger gets more room than the line has.
            .padding(.vertical, -12)
    }

    @ViewBuilder private func row(_ heading: String, _ cards: [ListCard]) -> some View {
        if !cards.isEmpty {
            SideScroller(title: heading) {
                ForEach(cards, id: \.entry) { one in
                    ListTitleCard(one: one, size: app.look.cardSize.poster(grow: scaled), source: "\(heading) \(number) \(one.entry)", zoom: zoom, opener: opener)
                }
            }
        }
    }

    // MARK: What to do

    private var actions: some View {
        VStack(spacing: 14) {
            // In very large text the button's words need the whole width.
            let row = textSize.isAccessibilitySize ? AnyLayout(VStackLayout(spacing: 14)) : AnyLayout(HStackLayout(spacing: 10))
            row {
                main.lineLimit(textSize.isAccessibilitySize ? 2 : 1).minimumScaleFactor(0.7)
                if let trailer = title?.trailerUrl.flatMap({ WebPage($0) }) {
                    Button { web = trailer } label: { Label("Trailer", systemImage: "movieclapper") }.roundButton().tint(.primary)
                }
            }
            if let title {
                HStack(spacing: 10) { tools(title) }.symbolButtons()
            } else {
                HStack(spacing: 10) { Button {} label: { ToolSymbol(name: "", symbol: "pencil") } }.symbolButtons().hidden()
            }
            if let standings, !standings.isEmpty {
                StandingLine(standings: standings) { edit($0) } open: { visit($0) }
                    .transition(.opacity)
            } else if standings == nil {
                // Its place, so the page doesn't move when it comes.
                Text(" ").font(.subheadline).frame(minHeight: 44).padding(.vertical, -StandingLine.reach).accessibilityHidden(true)
            }
        }
        .animation(Theme.appear, value: stand)
        // Narrower than the page, as Play is.
        .frame(maxWidth: 320)
        .frame(maxWidth: .infinity)
    }

    /// In Play's place.
    @ViewBuilder private var main: some View {
        if let one = title?.main {
            Group {
                if !one.card.isMissing {
                    NavigationLink(value: Route(id: one.card.id, source: "found \(one.entry)", title: name, picture: pick.picture)) {
                        Label("Open in Library", systemImage: "square.stack")
                    }
                } else if canRequest(one) {
                    let isAsking = opener.asked?.entry == one.entry
                    Button { opener.request(one) } label: {
                        Label("Request", systemImage: "plus")
                            .opacity(isAsking ? 0 : 1)
                            .overlay { if isAsking { ProgressView() } }
                    }
                    .disabled(isAsking)
                    // Its words are gone while it asks.
                    .accessibilityLabel("Request")
                } else if one.canPlan {
                    Button { add(one) } label: { Label(planName(one), systemImage: "plus") }.disabled(isAdding)
                } else {
                    Button { edit(one.entry) } label: { Label("Edit List Entry", systemImage: "pencil") }
                }
            }
            .buttonStyle(PlayButtonStyle())
            .transition(.opacity)
        } else {
            Button {} label: { Label("Add to Planning", systemImage: "plus") }.buttonStyle(PlayButtonStyle()).hidden()
        }
    }

    @ViewBuilder private func tools(_ title: FoundTitle) -> some View {
        let one = title.main
        // Unless one of them is the main button.
        if one.canPlan, !one.card.isMissing || canRequest(one) {
            Button { add(one) } label: { ToolSymbol(name: planName(one), symbol: "plus") }.disabled(isAdding)
        }
        // Otherwise the line under them opens it.
        if standings?.isEmpty == true, one.canPlan || !one.card.isMissing || canRequest(one) {
            Button { edit(one.entry) } label: { ToolSymbol(name: one.canPlan ? "Add to Another List" : "Edit List Entry", symbol: one.canPlan ? "list.star" : "pencil") }
        }
        // Another season of a show may still be to request.
        if one.card.isMissing, app.seerr.connected, stand.isAsked, !SeerrPick(one.card).isFilm {
            Button { opener.request(one) } label: { ToolSymbol(name: "Request More", symbol: "plus.app") }
        }
        if title.streams.count > 1 {
            Menu {
                ForEach(title.streams, id: \.url) { place in Button(place.name) { web = WebPage(place.url) } }
            } label: { ToolSymbol(name: "Where to Watch", symbol: "play.tv") }
                .menuOrder(.fixed)
        } else if let place = title.streams.first {
            Button { web = WebPage(place.url) } label: { ToolSymbol(name: "Watch on \(place.name)", symbol: "play.tv") }
        }
        if app.seerr.connected {
            Menu {
                Button { WebPage(one.url).map(visit) } label: { Label(one.service, image: one.service) }
                Button { isFindingPage = true } label: { Label("Seerr", systemImage: "tray.full") }
            } label: {
                ToolSymbol(name: "Open Its Page", symbol: "safari")
                    .opacity(isFindingPage ? 0 : 1)
                    // Hidden, or its value "1" is read with the button's name.
                    .overlay { if isFindingPage { ProgressView().accessibilityHidden(true) } }
            }
            .menuOrder(.fixed)
            .disabled(isFindingPage)
            // Its symbol is gone while it asks.
            .accessibilityLabel("Open Its Page")
        } else {
            Button { WebPage(one.url).map(visit) } label: { ToolSymbol(name: "Open on \(one.service)", symbol: "safari") }
        }
    }

    /// Whether Seerr has it shows once that is asked for.
    private func canRequest(_ one: ListCard) -> Bool { one.card.isMissing && app.seerr.connected && !stand.isAsked }

    private func planName(_ one: ListCard) -> String { "Add to \(one.service == "Simkl" ? "Plan to Watch" : "Planning")" }

    private func edit(_ entry: String) { edited = EntryPick(id: entry, title: name) }

    private func visit(_ page: WebPage) {
        app.tracking.opened(page)
        web = page
    }

    private func openOnSeerr() async {
        guard isFindingPage else { return }
        guard let entry = title?.main.entry else { return isFindingPage = false }
        let page = await app.seerr.page(of: entry)
        guard !Task.isCancelled else { return }
        (isFindingPage, web) = (false, page)
    }

    private func add(_ one: ListCard) {
        guard !isAdding, let rust = app.rust else { return }
        isAdding = true
        Task {
            try? await rust.addToPlanning(entry: one.entry)
            read()
            // It says itself why it isn't on the list.
            if title?.main.canPlan == false { adds += 1 }
            isAdding = false
        }
    }

    // MARK: Loading

    private func load() async {
        await loading.load(app) { try await $0.foundPage(entry: pick.entry) } show: { new in
            title = new
            loading.misses(new.again)
        }
    }

    /// What was learned since, without asking anyone.
    private func read() {
        guard title != nil, let new = app.rust?.foundPageNow(entry: pick.entry) else { return }
        withAnimation(Theme.appear) { title = new }
    }

    private func loadStandings() async {
        guard let entry = title?.main.entry else { return }
        let shown = standings ?? []
        await loadingStandings.load(app, pictures: false) { try await $0.foundStandings(entry: entry, shown: shown) } show: { new in
            standings = new.standings
            loadingStandings.misses(new.again)
        } failed: { _ in
            // The rest of the page doesn't wait for them.
            standings = shown
        }
    }

    /// Only what was asked for here is known without asking Seerr.
    private func loadBefore() async {
        guard let entry = asked.entry, asked.changes != nil, let rust = app.rust else { return before = nil }
        // Without an answer, Request says it once it is tapped.
        guard let place = try? await rust.listPlace(entry: entry), let id = place.seerr?.id,
              let there = try? await rust.seerrTitle(id: id, entry: entry), !Task.isCancelled else { return }
        // Another season of its show may be all that was asked for.
        let isOpen = there.canRequest && there.seasons.contains(where: \.ticked)
        withAnimation(Theme.appear) { before = there.stand.isAsked && !isOpen ? there.stand : nil }
    }

    private func loadFriends() async {
        guard let anime else {
            loadingFriends.clear()
            return friends = nil
        }
        let shown = friends?.people.map(\.name) ?? []
        await loadingFriends.load(app, animation: Theme.move, pictures: false) { try await $0.friends(entry: anime, scope: "", shown: shown) } show: { new in
            friends = new ?? friends
        }
    }
}
