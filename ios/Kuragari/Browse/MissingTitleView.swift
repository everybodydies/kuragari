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

/// The page of a title the library lacks, laid out like one it has. The top is
/// what the service it was opened from says: Seerr, or AniList or Simkl. The
/// others, where they know it too, add to what is under that.
struct MissingTitleView: View {
    enum Pick: Hashable {
        case seerr(SeerrPick)
        case found(FoundPick)
    }

    let pick: Pick
    let zoom: Namespace.ID

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize
    @ScaledMetric(relativeTo: .subheadline) private var scaled = 1.0
    /// Its own: the same title can be open twice, one page over the other.
    @State private var number = UUID()
    @State private var seerr: SeerrTitle?
    @State private var loadingSeerr = Loading()
    /// Seerr has answered, or doesn't have it.
    @State private var isSeerrSettled = false
    @State private var found: FoundTitle?
    @State private var loadingFound = Loading()
    /// Seerr's title on AniList and Simkl.
    @State private var pages: [SeerrPage] = []
    /// That was answered, or isn't asked.
    @State private var hasPages = false
    /// Where it stands on the services, `nil` until they were asked.
    @State private var standings: [Standing]?
    @State private var loadingStandings = Loading()
    @State private var friends: Friends?
    @State private var loadingFriends = Loading()
    /// It is being put on a list.
    @State private var isAdding = false
    @State private var adds = 0
    @State private var titleGone = false
    @State private var web: WebPage?
    @State private var browsed: CatalogueLink?
    @State private var route: Route?
    @State private var edited: EntryPick?
    /// Where it can be rated, with the scores it has.
    @State private var place: Rating?
    /// The same while its sheet is open.
    @State private var rating: Rating?
    @State private var asked: Asking?
    @State private var opener = ListOpener()
    /// No other page is over it.
    @State private var isInFront = false

    // MARK: What it is about

    /// What the top of the page says.
    private struct Top {
        let title, facts, genres, streams, overview: String
        let basedOn: BasedOn?
        let backdrop, trailer: String?
        let cast: [Face]
        var castTitle = "Cast and Crew"
        var note = ""

        init(_ title: SeerrTitle) {
            (self.title, streams, overview, basedOn) = (title.title, title.streams, title.overview, title.basedOn)
            let hasGenres = !title.genres.isEmpty && title.meta.hasSuffix(title.genres)
            facts = (hasGenres ? String(title.meta.dropLast(title.genres.count)) : title.meta).trimmingCharacters(in: CharacterSet(charactersIn: " ·"))
            genres = hasGenres ? title.genres : ""
            (backdrop, trailer, cast) = (title.backdropUrl ?? title.posterUrl, title.trailerUrl, title.cast)
        }

        init(_ title: FoundTitle) {
            (self.title, facts, genres, streams, overview, basedOn) = (title.main.card.title, title.meta, title.genres, title.streamsLine, title.overview, title.basedOn)
            (backdrop, trailer, cast) = (title.backdropUrl ?? title.main.card.imageUrl, title.trailerUrl, title.cast)
            (castTitle, note) = ("Characters", title.note)
        }
    }

    /// `nil` until it is loaded.
    private var top: Top? {
        switch pick {
        case .seerr: seerr.map(Top.init)
        case .found: found.map(Top.init)
        }
    }

    private var isFromSeerr: Bool { if case .seerr = pick { true } else { false } }
    private var early: (title: String, picture: Route.Picture?) {
        switch pick {
        case let .seerr(pick): (pick.title, pick.picture)
        case let .found(pick): (pick.title, pick.picture)
        }
    }

    private var name: String { top?.title ?? early.title }
    private var isFilm: Bool { if case let .seerr(pick) = pick { pick.isFilm } else { found?.film == true } }
    /// It has an entry for each season, which are among what is related to it.
    private var isAnime: Bool { found.map { $0.main.entry.hasPrefix("al:") || $0.main.entry.hasPrefix("sk:anime:") } ?? false }
    /// The library has it after all.
    private var isHere: Bool { !isFromSeerr && found?.main.card.isMissing == false }
    private var loading: Loading { isFromSeerr ? loadingSeerr : loadingFound }

    /// Its entries that the list editor can open.
    private var entries: [(service: String, entry: String, url: String)] {
        if isFromSeerr { return pages.compactMap { page in page.entry.map { (page.service, $0, page.url) } } }
        return found.map { [($0.main.service, $0.main.entry, $0.main.url)] } ?? []
    }

    /// Where it stands, with those of `entries` that nothing is known of: they
    /// can be opened and rated all the same.
    private var marks: [Standing] {
        guard let standings else { return [] }
        // One can speak for both services, so nothing is missing beside it.
        let unknown = isFromSeerr ? entries.filter { one in !standings.contains { $0.service == one.service } } : standings.isEmpty ? entries : []
        return standings + unknown.map { Standing(service: $0.service, state: "none", label: "Edit list entry", score: "", url: $0.url, entry: $0.entry, scope: "") }
    }

    /// Where it stands on Seerr, with what was requested here since. Of an anime
    /// that is only the season whose page this is.
    private var stand: Stand {
        let there = seerr.map { $0.ownStand ?? $0.stand } ?? .missing
        if case let .seerr(pick) = pick { return app.seerr.stand(there, of: pick.id) }
        return found.map { app.seerr.stand(there, of: $0.main) } ?? there
    }

    private var action: MainAction? {
        guard top != nil else { return nil }
        if isHere, let id = found?.main.card.id { return .open(id) }
        if isFromSeerr || app.seerr.connected { return .onSeerr(seerr, stand: stand, isFilm: isFilm) }
        guard let one = found?.main else { return nil }
        return one.canPlan ? .plan : .edit
    }

    // MARK: What makes it load

    private struct Changes: Equatable {
        /// `nil` without Seerr.
        var changes, sent: UInt32?
        /// What to ask it for.
        var id: String?
    }

    /// Another of these, and Seerr may say something else.
    private var changes: Changes {
        let state = app.seerr.connected || isFromSeerr ? app.seerr.state : nil
        let id: String? = if case let .seerr(pick) = pick { pick.id } else { isHere ? nil : found?.main.entry }
        return Changes(changes: state?.changes, sent: state?.sent, id: id)
    }

    /// Up to where what shows of Seerr is.
    @State private var known: Changes?

    /// Another of these, and there may be another page to load.
    private struct Wanted: Equatable {
        var entry: String?
        var services: [TrackingService]
        var anime: AnimePlaces?
    }

    private var wanted: Wanted {
        let entry: String? = if case let .found(pick) = pick { pick.entry } else { entries.first?.entry }
        return Wanted(entry: entry, services: app.tracking.connectedServices, anime: app.tracking.state?.anime)
    }

    /// Another of these, and it may stand elsewhere.
    private struct Stands: Hashable {
        let entries: [String]
        let hasPages: Bool
        let standings: Int
    }

    private var stands: Stands { Stands(entries: entries.map(\.entry), hasPages: hasPages, standings: app.tracking.standings) }

    /// AniList's page, whose friends can be asked for.
    private var anime: String? { found.map(\.main.entry).flatMap { $0.hasPrefix("al:") ? $0 : nil } }

    /// Seerr's seasons come later than the page of a show on a list, and go over
    /// what else there is.
    private var awaitsSeasons: Bool {
        found != nil && !isFromSeerr && !isSeerrSettled && app.seerr.connected && !isHere && !isFilm && !isAnime
    }

    // MARK: The page

    var body: some View {
        page
            .toolbar {
                if top != nil {
                    ToolbarItem(placement: .topBarTrailing) { moreMenu }
                }
            }
            // It runs again each time the page comes back, and loading would send a
            // request that can still be undone.
            .task(id: changes) { if isFromSeerr && seerr == nil || known != changes { await loadSeerr() } }
            .task(id: awaitsSeasons) {
                guard awaitsSeasons else { return }
                try? await Task.sleep(for: .seconds(2))
                if !Task.isCancelled { withAnimation(Theme.appear) { isSeerrSettled = true } }
            }
            .task(id: app.tracking.connected) { await loadPages() }
            .task(id: wanted) { await loadFound() }
            .task(id: stands) { await loadStandings() }
            .task(id: anime) { await loadFriends() }
            .keepsTrying(loadingSeerr.missed) { await loadSeerr() }
            .keepsTrying(loadingFound.missed, for: wanted.entry) { await loadFound() }
            .keepsTrying(loadingStandings.missed, for: stands) { await loadStandings() }
            .keepsTrying(loadingFriends.missed) { await loadFriends() }
            .onChange(of: marks) { findPlace() }
            .onAppear { isInFront = true }
            // Nothing opens by itself once the page is back.
            .onDisappear { isInFront = false }
            .onChange(of: app.tracking.lists) { read() }
            .onChange(of: app.seerr.connected) { read() }
            // Which one it is on Seerr may be known now.
            .onChange(of: opener.asked?.entry) { read() }
            .sheet(item: $asked) { RequestSheet(pick: $0.pick, title: $0.title, only: $0.season, isOnPage: true) }
            .sheet(item: $rating) { rating in
                RateSheet(title: name, rating: rating, outOfHundred: ratesOutOfHundred) {
                    // The service may not answer now.
                    findPlace()
                    Task { await loadStandings() }
                }
            }
            .showsPage($web)
            .opens($browsed)
            .opens($route)
            .editsEntry($edited)
            .opensListed(opener)
            .sensoryFeedback(.success, trigger: adds)
    }

    private var page: some View {
        TitlePage(title: name, titleGone: $titleGone) { room in
            head(room)
            if let top, !awaitsSeasons {
                Group {
                    if let seerr, !seerr.seasons.isEmpty, isFromSeerr || !isAnime { seasons(seerr) }
                    if let next = found?.next, countdown(next: next) != nil {
                        AiringLine(next: next).padding(.horizontal, Theme.margin)
                    }
                    if !top.cast.isEmpty { CastRow(cast: top.cast, title: top.castTitle, zoom: zoom) }
                    // It comes late: here it doesn't push the cast down.
                    if let friends, !friends.people.isEmpty { FriendsRow(friends: friends) { web = $0 } }
                    if let found {
                        row("Related", found.related)
                        row("More Like This", found.more)
                        // Of an anime they are about one season, not all of Seerr's show.
                        if !found.facts.isEmpty, !isFromSeerr || isFilm || !isAnime { FactList(facts: found.facts) }
                    }
                }
                .transition(.opacity)
            }
        }
        .overlay {
            if top == nil, let problem = loading.problem {
                LoadFailure(title: "Couldn't Load This Title", message: problem, offersDownloads: app.isCutOff) {
                    loading.clear()
                    if isFromSeerr { await loadSeerr() } else { await loadFound() }
                }
                .background(Theme.background)
            }
        }
    }

    // MARK: What it is

    private func head(_ room: GeometryProxy) -> some View {
        VStack(alignment: .leading, spacing: 18) {
            TitleBackdrop(address: top?.backdrop, early: early.picture, room: room)
            VStack(spacing: 18) {
                VStack(spacing: 6) {
                    TitleLogo(title: name, address: nil)
                        .frame(minHeight: TitleLogo.room.height, alignment: .bottom)
                    if let top {
                        VStack(spacing: 2) {
                            FactsLine(facts: top.facts, averages: [], isStale: false, basedOn: top.basedOn)
                                // Its icon over what is under it, for the finger.
                                .zIndex(1)
                            if !top.genres.isEmpty { Text(top.genres) }
                            if !top.streams.isEmpty { Text(top.streams) }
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
                if let top {
                    if !top.note.isEmpty { note(top.note).transition(.opacity) }
                    if !top.overview.isEmpty { Overview(text: top.overview).transition(.opacity) }
                } else {
                    Text(" ").font(.subheadline).lineSpacing(2).lineLimit(3, reservesSpace: true).accessibilityHidden(true)
                }
            }
            .padding(.horizontal, Theme.margin)
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity)
        }
    }

    private func note(_ text: String) -> some View {
        Text(text).font(.footnote).foregroundStyle(Theme.secondary).multilineTextAlignment(.center)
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

    private func seasons(_ title: SeerrTitle) -> some View {
        SideScroller(title: "Seasons") {
            ForEach(title.seasons, id: \.number) { season in
                let open = title.canRequest && season.canRequest
                Button { ask(season.number) } label: { SeasonCard(season: season, poster: title.posterUrl) }
                    .buttonStyle(CardButtonStyle())
                    .allowsHitTesting(open)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel([season.name, season.detail, season.standing].filter { !$0.isEmpty }.joined(separator: ", "))
                    .accessibilityAddTraits(open ? .isButton : .isStaticText)
                    .accessibilityHint(open ? "Shows the seasons to request" : "")
            }
        }
    }

    // MARK: What to do

    private var actions: some View {
        VStack(spacing: 14) {
            MainActionButton(action: action, isBusy: isFindingPlace || isAdding && isPlan, act: act)
            // Once it is known which there are, or they would change their width.
            if top == nil || isFromSeerr && !hasPages {
                // Their place, so the page doesn't move when they come.
                HStack(spacing: 10) { Button {} label: { ToolSymbol(name: "", symbol: "star") } }.symbolButtons().hidden()
            } else if hasTools {
                HStack(spacing: 10) { tools }.symbolButtons().geometryGroup().transition(.opacity)
            }
            if action == .refused, let why = seerr?.note, !why.isEmpty { note(why).transition(.opacity) }
        }
        .animation(Theme.appear, value: action)
        // Narrower than the page, as Play is.
        .frame(maxWidth: 320)
        .frame(maxWidth: .infinity)
    }

    private var isFindingPlace: Bool { opener.asked != nil && opener.asked?.entry == found?.main.entry }
    private var isPlan: Bool { action == .plan }

    private func act(_ action: MainAction) {
        switch action {
        case .request, .requested:
            // Without Seerr's answer the window finds out why there is none.
            if window != nil { ask() } else if let one = found?.main { opener.request(one) }
        case let .open(id): open(id)
        case .plan: add()
        case .edit: edit(found?.main.entry ?? "")
        case .refused: break
        }
    }

    /// What the window is about, once Seerr has said which title it is.
    private var window: SeerrPick? {
        if case let .seerr(pick) = pick { return pick }
        return seerr.map { SeerrPick(id: $0.id, title: $0.title, entry: found?.main.entry) }
    }

    /// As it was when the window opened: what loads meanwhile doesn't take it away.
    private struct Asking: Identifiable {
        let id = UUID()
        let pick: SeerrPick
        let title: SeerrTitle?
        let season: UInt32?
    }

    /// `season`: the one that was tapped, `nil` for those Settings says.
    private func ask(_ season: UInt32? = nil) {
        if let window { asked = Asking(pick: window, title: seerr, season: season) }
    }

    private func open(_ item: String) { route = Route(id: item, source: "missing \(item)", title: name, picture: early.picture) }

    // MARK: The buttons under it

    /// A service that is connected has it, or may: the place of its buttons is
    /// kept until that is known.
    private var isListed: Bool { isFromSeerr ? !entries.isEmpty : standings != nil ? !marks.isEmpty : true }
    private var trailer: WebPage? { top?.trailer.flatMap { WebPage($0) } }
    private var hasTools: Bool { isListed || trailer != nil }
    private var ratesOutOfHundred: Bool { app.tracking.state?.ratesOutOfHundred == true }

    /// As on the page of a title the library has.
    @ViewBuilder private var tools: some View {
        if isListed {
            StandingButton(standings: marks, names: textSize.isAccessibilitySize, edit: edit) { visit($0) }
            let score = place?.shownScore(outOfHundred: ratesOutOfHundred)
            Button { rating = place } label: { ToolSymbol(name: score.map { "Rated \($0)" } ?? "Rate", symbol: score == nil ? "star" : "star.fill", on: score != nil) }
                .disabled(place == nil)
                .accessibilityAddTraits(score == nil ? [] : .isSelected)
        }
        if let trailer {
            Button { web = trailer } label: { ToolSymbol(name: "Trailer", symbol: "movieclapper") }
        }
    }

    private func findPlace() { place = marks.isEmpty ? nil : app.rust?.entryRating(title: name, film: isFilm, standings: marks) }

    // MARK: The "…"

    private var moreMenu: some View {
        Menu("More", systemImage: "ellipsis") {
            Section {
                if let id = seerr?.libraryId, action != .open(id), !isHere {
                    Button("Open in Library", systemImage: "books.vertical") { open(id) }
                }
            }
            Section {
                if let streams = found?.streams, !streams.isEmpty {
                    Menu("Where to Watch", systemImage: "play.tv") {
                        ForEach(streams, id: \.url) { place in Button(place.name) { web = WebPage(place.url) } }
                    }
                    .menuOrder(.fixed)
                }
                if let genres = found?.genreLinks, !genres.isEmpty {
                    Menu("Browse Genre", systemImage: "tag") {
                        ForEach(genres, id: \.self) { link in Button(link.title) { browsed = link } }
                    }
                    .menuOrder(.fixed)
                }
            }
            Section { openIn }
        }
        .menuOrder(.fixed)
        .tint(.primary)
    }

    /// Its pages on the services that have it. A single one is named at once.
    @ViewBuilder private var openIn: some View {
        let own = isFromSeerr ? pages.map { (service: $0.service, url: $0.url) } : entries.map { (service: $0.service, url: $0.url) }
        let others = (standings ?? []).filter { one in !one.url.isEmpty && !own.contains { $0.service == one.service } }.map { (service: $0.service, url: $0.url) }
        let all = (own + others).compactMap { one in WebPage(one.url).map { (service: one.service, page: $0) } }
        let onSeerr = isFromSeerr || app.seerr.connected
        if all.count + (onSeerr ? 1 : 0) > 1 {
            Menu("Open in", systemImage: "arrow.up.right") {
                ForEach(all, id: \.service) { one in
                    Button { visit(one.page) } label: { Label(one.service, image: one.service) }
                }
                if onSeerr { Button(action: openOnSeerr) { Label("Seerr", image: "Seerr") } }
            }
            .menuOrder(.fixed)
        } else if let one = all.first {
            Button("Open in \(one.service)", systemImage: "arrow.up.right") { visit(one.page) }
        } else if onSeerr {
            Button("Open in Seerr", systemImage: "arrow.up.right", action: openOnSeerr)
        }
    }

    private func edit(_ entry: String) { edited = EntryPick(id: entry, title: name) }

    /// Its entry may be changed there.
    private func visit(_ page: WebPage) {
        app.tracking.opened(page)
        web = page
    }

    private func openOnSeerr() {
        guard let id = window?.id ?? found?.main.entry else { return }
        Task { if let page = await app.seerr.page(of: id), isInFront { web = page } }
    }

    private func add() {
        guard !isAdding, let rust = app.rust, let one = found?.main else { return }
        isAdding = true
        Task {
            try? await rust.addToPlanning(entry: one.entry)
            read()
            // It says itself why it isn't on the list.
            if found?.main.canPlan == false { adds += 1 }
            isAdding = false
        }
    }

    // MARK: Loading

    private func loadSeerr() async {
        let asked = changes
        guard let id = asked.id, asked.changes != nil else {
            if !isFromSeerr { (seerr, known) = (nil, nil) }
            return
        }
        let region = Locale.current.region?.identifier ?? ""
        await loadingSeerr.load(app, pictures: isFromSeerr) { rust in
            if isFromSeerr { return try await rust.seerrTitle(id: id, region: region) }
            // It may be another title there by now, or in the library.
            guard let place = try await rust.listPlace(entry: id).seerr else { return nil }
            return try await rust.seerrTitle(id: place.id, region: region, entry: id)
        } show: { (new: SeerrTitle?) in
            (seerr, known, isSeerrSettled) = (new, asked, true)
        } failed: { _ in
            isSeerrSettled = true
        }
        if !isFromSeerr { read() }
    }

    /// Without an answer there is no link, and nothing else is missing.
    private func loadPages() async {
        guard case let .seerr(pick) = pick else { return }
        guard app.tracking.connected else {
            (pages, hasPages, standings) = ([], true, [])
            return
        }
        let new = try? await app.rust?.seerrPages(id: pick.id)
        guard !Task.isCancelled else { return }
        withAnimation(Theme.appear) { (pages, hasPages) = (new ?? pages, true) }
    }

    private func loadFound() async {
        guard let entry = wanted.entry else {
            loadingFound.clear()
            return found = nil
        }
        await loadingFound.load(app, pictures: !isFromSeerr) { try await $0.foundPage(entry: entry) } show: { new in
            found = new
            loadingFound.misses(new.again)
        }
    }

    /// What was learned since, without asking anyone.
    private func read() {
        guard found != nil, let entry = wanted.entry, let new = app.rust?.foundPageNow(entry: entry) else { return }
        withAnimation(Theme.appear) { found = new }
    }

    private func loadStandings() async {
        let ids = stands.entries
        guard let first = ids.first else {
            loadingStandings.clear()
            if isFromSeerr, hasPages { standings = [] }
            return
        }
        // Those that are still about this title.
        let shown = (standings ?? []).filter { !isFromSeerr || ids.contains($0.entry) }
        await loadingStandings.load(app, animation: Theme.move, pictures: false) {
            if isFromSeerr { return try await $0.entryStandings(entries: ids, film: isFilm, shown: shown) }
            return try await $0.foundStandings(entry: first, shown: shown)
        } show: { new in
            standings = new.standings
            loadingStandings.misses(new.again)
            // A score that was sent since reads the same.
            findPlace()
        } failed: { _ in
            // The rest of the page doesn't wait for them.
            standings = shown
        }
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

private extension SeerrSeason {
    /// A request that failed is in the way like any other, and is only named.
    var standing: String { status == "Failed" ? status : stand.label }
}

/// A season on Seerr, to request it.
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
            CardText(title: season.name, subtitle: season.detail, notes: CardNotes(stand: season.stand, words: season.standing))
        }
        .frame(width: size.width, alignment: .leading)
        .contentShape(.rect)
    }
}
