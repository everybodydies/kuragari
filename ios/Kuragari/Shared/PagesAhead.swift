import KuragariKit
import Network
import Observation
import SwiftUI

/// Title pages that are there before they are opened, so one opens whole
/// instead of filling up afterwards: those Home is likely to lead to, asked for
/// on Wi-Fi, and those that were open before. The page still asks the server
/// as it opens, and changes to what that says.
///
/// The same goes for the first look at the other tabs: Library's posters are
/// kept here, and the list it opens with; the calendar and the other lists on the
/// Rust side.
@Observable
final class PagesAhead {
    /// Counts how often Home was loaded: what is kept is never older than it.
    /// 0 while it still shows what it had before the app was started.
    private(set) var round = 0
    /// On Wi-Fi, and not in Low Data Mode. Another phone's hotspot is cellular too.
    private(set) var isOnWifi = false {
        // By itself, as the video may play in the small window, where no page hears of it.
        didSet { if isOnWifi != oldValue { app?.playing?.reads(ahead: isOnWifi) } }
    }

    /// Not for a Home from before the app was started, nor beside a video,
    /// which needs the line itself.
    var mayLoad: Bool { round > 0 && isOnWifi && app?.playing == nil }

    @ObservationIgnored weak var app: AppModel?
    @ObservationIgnored private var pages: [Key: Details] = [:]
    /// By season.
    @ObservationIgnored private var episodes: [Key: [Episode]] = [:]
    /// The logos of all the pages there were in this session, also of those whose
    /// rest is too old by now.
    @ObservationIgnored private var logos: (session: Int, known: [String: String]) = (0, [:])
    @ObservationIgnored private var asking: [Key: Task<Details, any Error>] = [:]
    @ObservationIgnored private var keptWall: (key: Key, wall: Wall)?
    /// The session in which Library was opened. From then on it loads itself.
    @ObservationIgnored private var libraryOpened: Int?
    /// The one the calendar and the lists were asked for in.
    @ObservationIgnored private var listsAsked: Int?
    @ObservationIgnored private var keptList: (session: Int, standings: Int, list: MyList)?

    /// The list Library opens with, for its first frame: reading it takes a moment.
    var list: MyList? {
        guard let app, let keptList, (keptList.session, keptList.standings) == (app.session, app.tracking.standings) else { return nil }
        return keptList.list
    }

    /// The first posters of the library that was open last, sorted and
    /// filtered as it was.
    struct Wall {
        let libraries: [Library]
        let library: Library
        let filters: LibraryFilters
        let page: LibraryPage
        fileprivate let asked = ContinuousClock.now

        /// Shown all the same, but asked for again.
        var isOld: Bool { asked.duration(to: .now) > .seconds(300) }
    }

    /// What an answer is about. Another account, a change on the server or a
    /// newer Home makes those from before useless.
    struct Key: Hashable {
        let id: String
        fileprivate let session: Int
        fileprivate let changes: Int
        fileprivate let round: Int

        fileprivate func isAsOld(as other: Key) -> Bool {
            (session, changes, round) == (other.session, other.changes, other.round)
        }
    }

    /// Home was loaded: its pages are asked for anew.
    func renew() { round += 1 }

    init() {
        Task { [weak self] in
            for await path in NWPathMonitor() {
                self?.isOnWifi = path.status == .satisfied && !path.isExpensive && !path.isConstrained
            }
        }
    }

    /// To be made before asking: an answer may be older than a change.
    func key(_ id: String) -> Key { Key(id: id, session: app?.session ?? 0, changes: app?.changes ?? 0, round: round) }

    func page(_ id: String) -> Details? { pages[key(id)] }

    func episodes(of season: String) -> [Episode]? { episodes[key(season)] }

    func logo(_ id: String) -> String? { logos.session == app?.session ? logos.known[id] : nil }

    func keep(_ page: Details, for key: Key) {
        Self.keep(page, for: key, in: &pages, now: self.key(key.id))
        guard key.session == app?.session else { return }
        if logos.session != key.session { logos = (key.session, [:]) }
        logos.known[key.id] = page.logoUrl
    }

    func keep(_ list: [Episode], for key: Key) { Self.keep(list, for: key, in: &episodes, now: self.key(key.id)) }

    private static func keep<T>(_ new: T, for key: Key, in all: inout [Key: T], now: Key) {
        guard key == now else { return }
        // Far more than anyone opens between two changes.
        if all.count >= 100 { all = [:] }
        all = all.filter { $0.key.isAsOld(as: now) }
        all[key] = new
    }

    /// The page, if it is being asked for: sooner there than asked for again.
    /// Without the server the page needn't wait for a second failure.
    func coming(_ id: String) async throws -> Details? {
        do { return try await asking[key(id)]?.value } catch {
            if error.isOffline { throw error }
            return nil
        }
    }

    /// Asks for the pages of `titles`, the first ones first, and has `draws`
    /// load the pictures of each. One that was begun is finished when this is
    /// cancelled, but no other is begun.
    func load(_ titles: [String], draws: (Details, [Episode]) async -> Void) async {
        for id in titles {
            guard !Task.isCancelled, mayLoad, let rust = app?.rust else { return }
            guard let page = await ask(id, rust) else { continue }
            var list: [Episode] = []
            if let season = page.firstSeason {
                let key = key(season)
                if let kept = episodes[key] {
                    list = kept
                } else if !Task.isCancelled, let new = try? await rust.episodes(seriesId: page.id, seasonId: season) {
                    keep(new, for: key)
                    list = new
                }
            }
            guard !Task.isCancelled else { return }
            await draws(page, list)
        }
    }

    var wall: Wall? { keptWall.flatMap { $0.key == key("library") ? $0.wall : nil } }

    func libraryShows() { libraryOpened = app?.session }

    /// Asks for what Library opens with, unless it was open already, and
    /// gives the addresses of its first posters.
    func loadWall() async -> [String] {
        guard !Task.isCancelled, mayLoad, let app, let rust = app.rust, libraryOpened != app.session else { return [] }
        let key = key("library")
        guard keptWall?.key != key, let libraries = try? await rust.libraries() else { return [] }
        let last = UserDefaults.standard.string(forKey: "library.chosen")
        guard let library = libraries.first(where: { $0.id == last }) ?? libraries.first else { return [] }
        let filters = rust.libraryFilters(library: library.id)
        // For HDR the server is asked for title after title. And opened
        // meanwhile, Library asks itself.
        guard !Task.isCancelled, !filters.hdr, libraryOpened != app.session,
              let page = try? await rust.libraryPage(library: library, filters: filters, start: 0, most: 60),
              key == self.key("library")
        else { return [] }
        keptWall = (key, Wall(libraries: libraries, library: library, filters: filters, page: page))
        return page.cards.prefix(12).compactMap(\.imageUrl)
    }

    /// Has the Rust side load the calendar and the user's lists, once. Later
    /// they show what they had, and ask again themselves. Gives the addresses
    /// of the first posters.
    func loadLists() async -> [String] {
        guard !Task.isCancelled, mayLoad, let app, let rust = app.rust, listsAsked != app.session else { return [] }
        let session = app.session
        // What fails says so once it is opened.
        if rust.calendar() == nil { try? await rust.openCalendar(day: nil, again: false) }
        if !Task.isCancelled, app.tracking.connected {
            let standings = app.tracking.standings
            try? await rust.openMyList(again: false)
            if let list = await Task.detached(operation: { rust.myList(open: nil) }).value { keptList = (session, standings, list) }
        }
        // Cut short, it is for the next time.
        if !Task.isCancelled { listsAsked = session }
        guard let list else { return [] }
        return (list.inLibrary + list.missing).prefix(12).compactMap(\.card.imageUrl)
    }

    private func ask(_ id: String, _ rust: Kuragari) async -> Details? {
        let key = key(id)
        if let kept = pages[key] { return kept }
        if let one = asking[key] { return try? await one.value }
        // A page that can't be had says so once it is opened.
        let task = Task { try await rust.details(id: id) }
        asking[key] = task
        let page = try? await task.value
        asking[key] = nil
        if let page { keep(page, for: key) }
        return page
    }
}

extension Details {
    /// The season its page opens at.
    var firstSeason: String? {
        let first = Int(initialSeason)
        return seasons.indices.contains(first) ? seasons[first].id : seasons.first?.id
    }

    /// Where its episodes start: at the one that was opened, or else at what
    /// to watch next.
    func place(in list: [Episode]) -> Int? {
        list.firstIndex { $0.id == opened?.id }
            ?? list.firstIndex { $0.id == nextEpisode }
            ?? list.firstIndex { !$0.played && !$0.missing }
    }
}

extension View {
    /// Has the pages of `titles` there before they are opened, on Wi-Fi.
    func loadsPagesAhead(_ titles: [String]) -> some View { modifier(LoadsPagesAhead(titles: titles)) }

    /// Has the other tabs loaded before they are opened, on Wi-Fi. For a view
    /// as wide as the screen.
    func loadsTabsAhead() -> some View { modifier(LoadsTabsAhead()) }
}

private struct LoadsTabsAhead: ViewModifier {
    @Environment(AppModel.self) private var app
    @Environment(\.displayScale) private var scale
    /// As `PosterGrid` has them.
    @ScaledMetric(relativeTo: .subheadline) private var grow = 1.0
    @State private var width = 0.0

    private struct Wanted: Equatable {
        var round: Int
        var loads: Bool
    }

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: Double.self) { $0.size.width } action: {
                width = $0
                if GridSize.lastWidth == 0 { GridSize.lastWidth = $0 }
            }
            .task(id: Wanted(round: app.ahead.round, loads: app.ahead.mayLoad)) {
                // Home and the pages it leads to go first.
                try? await Task.sleep(for: .seconds(2))
                await draw(app.ahead.loadWall())
                await draw(app.ahead.loadLists())
            }
    }

    private func draw(_ posters: [String]) async {
        let size = GridSize(width: width, least: app.look.cardSize.least(grow: grow)).poster
        for poster in posters where !Task.isCancelled {
            _ = await ArtworkLoader.shared.image(poster, pixels: Int(size.height * scale))
        }
    }
}

private struct LoadsPagesAhead: ViewModifier {
    let titles: [String]

    @Environment(AppModel.self) private var app
    @Environment(\.displayScale) private var scale
    @EpisodeWidth private var width

    private struct Wanted: Equatable {
        var titles: [String]
        var round: Int
        var loads: Bool
    }

    func body(content: Content) -> some View {
        content.task(id: Wanted(titles: titles, round: app.ahead.round, loads: app.ahead.mayLoad)) {
            // What is on the screen goes first, and a swipe past many titles
            // doesn't ask for each.
            try? await Task.sleep(for: .milliseconds(500))
            await app.ahead.load(titles) { page, episodes in
                let next = page.place(in: episodes) ?? 0
                // Those in sight: the one to watch next is in the middle.
                let stills = episodes.isEmpty ? [] : episodes[max(next - 1, 0) ... min(next + 1, episodes.count - 1)].compactMap(\.imageUrl)
                if let logo = page.logoUrl { _ = await ArtworkLoader.shared.image(logo, pixels: TitleLogo.pixels(scale)) }
                for still in stills { _ = await ArtworkLoader.shared.image(still, pixels: Int(width * scale)) }
            }
        }
    }
}
