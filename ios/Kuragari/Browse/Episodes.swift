import KuragariKit
import Observation
import SwiftUI

/// The episodes of a show's seasons, as far as they were read.
@Observable
final class SeasonsModel {
    /// By season, so going back to one shows it at once.
    private var episodes: [String: [Episode]] = [:]
    /// The last season that was in.
    private var shown: String?
    /// The last season that was asked for, which `problem` is about.
    @ObservationIgnored private var asked: String?
    private let loading = Loading()
    var problem: String? { loading.problem }
    var missed: Again? { loading.missed }
    /// Nothing is known of what was asked for, as the server is away.
    var waits: Bool { loading.isOffline }

    /// What shows of `season`, one of `seasons`. `opensHere`: what is downloaded
    /// shows until the server has answered.
    func shown(_ season: String?, of seasons: [Season], _ local: DownloadedShow?, opensHere: Bool, _ app: AppModel) -> SeasonList? {
        guard let one = seasons.first(where: { $0.id == season }) else { return nil }
        var episodes: [ShownEpisode]
        var (at, key, isWhole) = (one.id, one.id, true)
        if !one.isOnlyHere, let known = list(of: one.id) {
            (at, key) = (known.season, known.season)
            episodes = [ShownEpisode](known.episodes, in: at, of: seasons, with: local)
        } else {
            guard let here = local?.season(one.id, of: seasons), one.isOnlyHere || opensHere || problem != nil || app.reach.away.contains(.jellyfin) else { return nil }
            (key, isWhole) = (Season(here).id, false)
            episodes = [ShownEpisode](here, of: local)
        }
        for at in episodes.indices { episodes[at].episode = app.marked(episodes[at].episode) }
        return SeasonList(season: at, episodes: episodes, isWhole: isWhole, key: key)
    }

    /// Those of a season. Until they are in, the last one's.
    func list(of season: String?) -> (season: String, episodes: [Episode])? {
        guard let season else { return nil }
        let at = episodes[season] == nil && problem == nil ? shown ?? season : season
        return episodes[at].map { (at, $0) }
    }

    /// Shows a season that was read before, by another page or ahead.
    func open(_ season: String?, _ app: AppModel) {
        guard let season, episodes[season] == nil, let kept = app.ahead.episodes(of: season) else { return }
        episodes[season] = kept
        shown = season
    }

    /// `quietly`: nobody asked, so what shows stays until there is more.
    func load(_ season: String?, of show: String, _ app: AppModel, quietly: Bool = false) async {
        guard let season else { return }
        // Only downloads are left of it.
        guard !season.hasPrefix(Season.here) else { return loading.clear() }
        // Asked again for what shows, the message stays until the answer is in:
        // the rows would jump up under it, and back down if that fails too.
        if !quietly { if asked == season, episodes[season] != nil { loading.startOver() } else { loading.clear() } }
        asked = season
        open(season, app)
        if episodes[season] != nil { shown = season }
        let key = app.ahead.key(season)
        if let rust = app.rust, rust.serverIsAway() { await remember(season, of: show, rust) }
        let silent = episodes[season] == nil ? app.whenSilent { if let rust = app.rust { await self.remember(season, of: show, rust) } } : nil
        defer { silent?.cancel() }
        await loading.load(app) { rust in
            do {
                let list = try await rust.episodes(seriesId: show, seasonId: season)
                app.ahead.keep(list, for: key)
                return list
            } catch {
                if error.isOffline { await remember(season, of: show, rust) }
                throw error
            }
        } show: { list in
            episodes[season] = list
            shown = season
        }
        // By itself: the first time it takes seconds, and nothing waits for it.
        Task { await label(season, of: show, key, app) }
    }

    /// The match of the show may have been corrected: its episodes may be
    /// others now.
    func labelAgain(_ season: String?, of show: String, _ app: AppModel) async {
        guard let season else { return }
        await label(season, of: show, app.ahead.key(season), app)
    }

    /// Says which episodes are filler, where that wasn't known yet.
    private func label(_ season: String, of show: String, _ key: PagesAhead.Key, _ app: AppModel) async {
        guard let ids = episodes[season]?.map(\.id), !ids.isEmpty, let labels = await app.rust?.fillerLabels(seriesId: show, ids: ids),
              var list = episodes[season] else { return }
        for at in list.indices { list[at].filler = labels[list[at].id] ?? "" }
        guard list != episodes[season] else { return }
        withAnimation(Theme.appear) { episodes[season] = list }
        app.ahead.keep(list, for: key)
    }

    /// Shows them as the server had them last, if the app was told since it was opened.
    private func remember(_ season: String, of show: String, _ rust: Kuragari) async {
        guard episodes[season] == nil, let known = await rust.rememberedEpisodes(seriesId: show, seasonId: season) else { return }
        guard !Task.isCancelled, asked == season, episodes[season] == nil else { return }
        withAnimation(Theme.appear) { (episodes[season], shown) = (known, season) }
    }
}

/// The episodes of a season that show.
struct SeasonList {
    /// The last one's, until those of the one that is picked are in.
    let season: String
    let episodes: [ShownEpisode]
    /// The server's are among them, not only what is downloaded.
    let isWhole: Bool
    /// Another one is another list. What is downloaded keeps its own when the
    /// server says what it calls the season.
    let key: String
}

/// When a season is to be read.
private struct SeasonWanted: Equatable {
    var season: String?
    var changes: Int
}

/// How wide an episode is where they scroll sideways.
@propertyWrapper struct EpisodeWidth: DynamicProperty {
    @ScaledMetric(relativeTo: .subheadline) private var scaled = 200.0

    init() {}

    var wrappedValue: CGFloat { min(scaled, 300) }
}

/// The frame around one of the episodes side by side, as a card sees it.
struct EpisodeFrame {
    /// It is around this one.
    let isOn: Bool
    let move: () -> Void
    /// This one is about to play.
    let plays: () -> Void

    /// The first tap brings the frame, the next one plays. Not with VoiceOver
    /// or Switch Control, where what is meant was already gone to.
    func tap(play: () -> Void) {
        guard isOn || UIAccessibility.takesTime else { return move() }
        plays()
        play()
    }
}

extension View {
    /// Around the picture and clear of it, as in Infuse.
    func framed(_ isOn: Bool) -> some View {
        overlay {
            RoundedRectangle(cornerRadius: Theme.artRadius + 4)
                .strokeBorder(Theme.accent, lineWidth: 2)
                .padding(-4)
                .opacity(isOn ? 1 : 0)
                .animation(Theme.press, value: isOn)
        }
    }
}

/// The episode a row starts at, and where in it that is.
private struct StripStart: Equatable {
    let id: String?
    let index: Int?
}

/// Episodes side by side, at the one to watch next, which has the frame until
/// another is tapped.
struct EpisodeStrip<Item, Card: View>: View {
    let episodes: [Item]
    let id: KeyPath<Item, String>
    /// The one it starts at.
    let at: String?
    @ViewBuilder let card: (Item, EpisodeFrame) -> Card

    /// The one that was tapped.
    @State private var picked: String?
    /// It was played since: the frame goes on to what is next after it.
    @State private var isPlayed = false
    @State private var place = ScrollPosition(idType: String.self)
    @State private var isPlaced = false
    /// It was scrolled by hand. The place forgets that when others come in.
    @State private var isMoved = false
    /// Those in sight, from the first.
    @State private var inSight: [String] = []
    /// The first in sight when it came to rest. What is in sight has already
    /// changed when the row hears that others came in.
    @State private var rested: String?

    /// The one with the frame. What was tapped may be deleted since.
    private var framed: String? { episodes.contains { $0[keyPath: id] == picked } ? picked : at }

    var body: some View {
        let framed = framed
        ScrollView(.horizontal) {
            LazyHStack(alignment: .top, spacing: 14) {
                ForEach(episodes, id: id) { episode in
                    let key = episode[keyPath: id]
                    // It stays where it is, or the second tap would miss it.
                    card(episode, EpisodeFrame(isOn: key == framed) { (picked, isPlayed) = (key, false) } plays: { isPlayed = true })
                }
            }
            .scrollTargetLayout()
            // Room for the frame.
            .padding(.vertical, 5)
        }
        .contentMargins(.horizontal, Theme.margin, for: .scrollContent)
        .scrollTargetBehavior(.viewAligned)
        .scrollIndicators(.hidden)
        // It is as high as the first ones: a later one can have a line more.
        .scrollClipDisabled()
        .scrollPosition($place, anchor: .center)
        .onScrollPhaseChange { _, phase in
            if phase == .interacting { isMoved = true }
            rested = phase == .idle ? inSight.first : nil
        }
        .onScrollTargetVisibilityChange(idType: String.self) { inSight = $0 }
        .onAppear {
            // Not again on the way back from another page.
            guard !isPlaced, let at else { return }
            isPlaced = true
            place.scrollTo(id: at, anchor: .center)
        }
        // Others came in before it, or went: it stays in sight, unless somebody
        // scrolled elsewhere.
        .onChange(of: StripStart(id: at, index: episodes.firstIndex { $0[keyPath: id] == at })) { old, new in
            guard isPlaced, old.id == new.id, let at = new.id, picked == nil, !isMoved else { return }
            var still = Transaction()
            still.disablesAnimations = true
            withTransaction(still) { place.scrollTo(id: at, anchor: .center) }
        }
        // What somebody scrolled to stays in sight too.
        .onChange(of: episodes.map { $0[keyPath: id] }) { old, new in
            guard isMoved, let first = rested, new.contains(first),
                  old.firstIndex(of: first) != new.firstIndex(of: first) else { return }
            var still = Transaction()
            still.disablesAnimations = true
            withTransaction(still) { place.scrollTo(id: first, anchor: .leading) }
        }
        // The one before it was watched.
        .onChange(of: at) { old, _ in
            // Not away from one that was tapped and is still to be played.
            guard framed == at || framed == old || isPlayed else { return }
            (picked, isMoved) = (nil, false)
            if let at { withAnimation(Theme.move) { place.scrollTo(id: at, anchor: .center) } }
        }
        .sensoryFeedback(.selection, trigger: picked) { _, new in new != nil }
    }
}

/// What can be asked for of a show's seasons.
struct SeasonRequest {
    let label: String
    let ask: () -> Void
}

private extension UIImage {
    /// As large as a menu's tick, with nothing to see.
    static let clearTick: UIImage = {
        let size = UIImage(systemName: "checkmark")?.size ?? CGSize(width: 20, height: 20)
        return UIGraphicsImageRenderer(size: size).image { _ in }.withRenderingMode(.alwaysOriginal)
    }()
}

/// The season that shows, as a heading that opens a menu of all.
struct SeasonHeading<Value: Hashable>: View {
    let seasons: [(value: Value, name: String)]
    @Binding var picked: Value
    /// "Request 2 missing seasons", under the seasons.
    var request: SeasonRequest?

    @Environment(AppModel.self) private var app

    private var opens: Bool { seasons.count > 1 || request != nil }

    var body: some View {
        if opens {
            Menu {
                if let request {
                    // Not a picker: iOS puts icons after its ticks, and the words out
                    // of line. Here the tick is an icon too, and the others have a clear
                    // one. VoiceOver says "selected" because it is this symbol.
                    ForEach(seasons, id: \.value) { season in
                        Button { picked = season.value } label: {
                            Label {
                                Text(season.name)
                            } icon: {
                                if season.value == picked { Image(systemName: "checkmark") } else { Image(uiImage: .clearTick) }
                            }
                        }
                    }
                    Section { Button(request.label.titleCased, systemImage: "plus", action: request.ask).offInMenu(app.lacksSeerr) }
                } else {
                    Picker("Season", selection: $picked) {
                        ForEach(seasons, id: \.value) { Text($0.name).tag($0.value) }
                    }
                }
            } label: {
                face
            }
            // As they run, also when it opens upwards.
            .menuOrder(.fixed)
            .tint(.primary)
            .padding(.vertical, -8)
            .padding(.horizontal, Theme.margin)
            .accessibilityAddTraits(.isHeader)
            .accessibilityLabel("Season")
            .accessibilityValue(name)
            // The arrow may come late: the name stands still.
            .transition(.identity)
        } else {
            face
                .padding(.vertical, -8)
                .padding(.horizontal, Theme.margin)
                .accessibilityAddTraits(.isHeader)
                .transition(.identity)
        }
    }

    private var face: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(name.isEmpty ? "Episodes" : name)
                .font(.title2.bold())
                .foregroundStyle(Theme.text)
                .multilineTextAlignment(.leading)
                .lineLimit(2)
            if opens {
                Image(systemName: "chevron.down")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Theme.text)
            }
        }
        .frame(minHeight: 44)
        .contentShape(.rect)
    }

    private var name: String { seasons.first { $0.value == picked }?.name ?? seasons.first?.name ?? "" }
}

/// A season on a show's page: its episodes side by side, at the one to watch
/// next. As a list they are on a page of their own. What is downloaded says so
/// itself; without the server only that shows.
struct ShowEpisodes: View {
    /// None without the server.
    let show: Details?
    let local: DownloadedShow?
    let seasons: [Season]
    @Binding var season: String?
    /// It starts at the next one that is downloaded, not at the next of all.
    let opensHere: Bool
    /// The page was opened at this one, as far as is known without the server.
    let opened: String?
    /// What is downloaded stood in for the show, and does until its episodes are in.
    let stoodIn: Bool
    let request: SeasonRequest?
    /// The page above says that it couldn't be loaded.
    let pageFailed: Bool
    /// Counts the presses on Try Again up there, which is for these too.
    let retries: Int

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize
    @State private var model = SeasonsModel()

    private var key: String { show?.id ?? local?.card.key ?? "" }

    private func seeAll(_ count: Int, kind: String) -> String {
        count == 1 ? "See 1 \(kind)episode" : "See all \(count) \(kind)episodes"
    }

    var body: some View {
        let shown = model.shown(season, of: seasons, local, opensHere: opensHere || stoodIn || show == nil, app)
        VStack(alignment: .leading, spacing: 12) {
            let line = textSize.isAccessibilitySize
                ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
                : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 0))
            line {
                SeasonHeading(seasons: seasons.map { (value: $0.id, name: $0.name) }, picked: Binding { season ?? "" } set: { new in
                    withAnimation(Theme.appear) { season = new }
                }, request: request)
                if !textSize.isAccessibilitySize { Spacer(minLength: 0) }
                if let shown, !shown.episodes.isEmpty {
                    NavigationLink(value: route(shown.season)) {
                        Text("See All").frame(minHeight: 44).contentShape(.rect)
                    }
                    .padding(.vertical, -10)
                    .padding(textSize.isAccessibilitySize ? .leading : .trailing, Theme.margin)
                    .accessibilityLabel(seeAll(shown.episodes.count, kind: shown.isWhole ? "" : "downloaded "))
                }
            }
            if let shown {
                EpisodeStrip(episodes: shown.episodes, id: \.id, at: next(in: shown.episodes)) { episode, frame in
                    EpisodeLine(shown: episode, show: key, marked: frame.isOn, frame: frame)
                }
                // The same row when the server's come in among the downloads:
                // one fading over the other would darken it for a moment.
                .id(seasons.first { $0.id == shown.season }?.number.map { "\($0)" } ?? shown.key)
                .dims(shown.season != season)
                .allowsHitTesting(shown.season == season)
                .transition(.opacity)
                if shown.episodes.isEmpty, shown.season == season { NoEpisodes() }
                // Under them, as it can come later than they do and they stay
                // where they are. Not if the page says the same already.
                if model.problem != nil, !shown.isWhole, !(pageFailed && show == nil) { OnlyDownloadsLine { await load() } }
            } else if model.waits {
                WaitsLine(text: restWaits()).transition(.opacity)
            } else if let problem = model.problem {
                StaleStrip(title: "Couldn't load the episodes", message: problem) { await load() }
            } else {
                EpisodeStripSkeleton()
            }
        }
        // They move as one when the page's line above goes. Otherwise the pictures
        // slide over the season's name, as their own answer comes at the same time.
        .geometryGroup()
        // Before the page is drawn, so what is there doesn't come in late.
        .onAppear { model.open(season, app) }
        .task(id: SeasonWanted(season: season, changes: app.changes)) { await load() }
        .onChange(of: app.tracking.standings) { Task { await model.labelAgain(season, of: key, app) } }
        .keepsTrying(model.missed, for: season) { await model.load(season, of: key, app, quietly: true) }
        .onChange(of: retries) { if model.problem != nil { Task { await load() } } }
    }

    private func load() async { await model.load(season, of: key, app) }

    /// Where it starts.
    private func next(in list: [ShownEpisode]) -> String? {
        if let opened, list.contains(where: { $0.id == opened }) { return opened }
        let here = (opensHere || show == nil ? list.nextDownloaded(of: local, app.downloads.page?.marks ?? [:]) : nil)
        return here ?? show?.place(in: list.map(\.episode)).map { list[$0].id } ?? local?.card.playId
    }

    /// The season as a list.
    private func route(_ season: String) -> SeasonRoute {
        SeasonRoute(
            show: key, title: show?.title ?? local?.card.title ?? "", seasons: show?.seasons ?? [], season: season, opensHere: opensHere || show == nil,
            opened: show?.opened?.id, next: show?.nextEpisode, deletes: show?.canDelete == true
        )
    }
}

private struct NoEpisodes: View {
    var body: some View {
        Text("This season has no episodes yet.")
            .font(.subheadline)
            .foregroundStyle(Theme.secondary)
            .padding(.horizontal, Theme.margin)
    }
}

private struct EpisodesSkeleton: View {
    var body: some View {
        ForEach(0 ..< 4, id: \.self) { _ in
            Skeleton().frame(height: 84).padding(.horizontal, Theme.margin)
        }
    }
}

/// Those that scroll sideways, while they load.
private struct EpisodeStripSkeleton: View {
    @EpisodeWidth private var width

    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            ForEach(0 ..< 4, id: \.self) { _ in
                VStack(alignment: .leading, spacing: 8) {
                    Skeleton().frame(width: width, height: width * 9 / 16)
                    Text(" ").font(.subheadline).lineLimit(2, reservesSpace: true)
                }
            }
        }
        .padding(.vertical, 5)
        .padding(.leading, Theme.margin)
        .frame(maxWidth: 1, alignment: .leading)
        .frame(maxWidth: .infinity, alignment: .leading)
        .clipped()
    }
}

/// Where all episodes of a season are.
struct SeasonRoute: Hashable {
    let show: String
    let title: String
    /// None without the server: then only what is downloaded shows.
    let seasons: [Season]
    let season: String
    /// It starts at the next one that is downloaded.
    var opensHere = false
    /// The episode the show's page was opened at, and the one Play starts.
    var opened: String?
    var next: String?
    /// This account may delete them from the server.
    var deletes = false
}

/// The episodes of a season as a list, at the one to watch next. Several can be
/// picked.
struct SeasonView: View {
    let route: SeasonRoute

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var model = SeasonsModel()
    @State private var season: String
    /// What is downloaded of the show.
    @State private var local: DownloadedShow?
    /// Once something changed, as they are since.
    @State private var changed: (seasons: [Season], next: String?, deletes: Bool)?
    /// Asks for that.
    @State private var showLoading = Loading()
    /// Until the page is left.
    @State private var filters = EpisodeFilters()
    /// The list whose place was gone to.
    @State private var settled: String?
    /// The season's list was scrolled by hand.
    @State private var isMoved = false
    @State private var mode = EditMode.inactive
    @State private var picked: Set<String> = []
    @State private var isSetting = false
    @State private var deleted: ServerDeletePick?
    @State private var isInFront = false

    init(route: SeasonRoute) {
        self.route = route
        _season = State(initialValue: route.season)
    }

    private var known: [Season] { changed?.seasons ?? route.seasons }
    private var seasons: [Season] { known.with(local) }
    /// It stays when the server says what it calls a season of the downloads.
    private var number: Int32? { seasons.first { $0.id == season }?.number }
    private var name: String { seasons.first { $0.id == season }?.name ?? route.title }
    /// Not how far they are, or each step would draw the list again.
    private var marks: [String: DownloadMark] { app.downloads.page?.marks ?? [:] }
    private var shown: SeasonList? { model.shown(season, of: seasons, local, opensHere: route.opensHere, app) }

    /// Those of the season that is picked, but for what neither the server nor
    /// the iPhone has.
    private func pickable(_ list: [ShownEpisode], in shown: SeasonList?) -> [ShownEpisode] {
        shown?.season == season ? list.filter { !$0.isMissing || marks[$0.id] != nil } : []
    }

    var body: some View {
        let shown = shown
        let list = filters.of(shown?.episodes ?? [], marks)
        let usable = pickable(list, in: shown)
        ScrollViewReader { page in
            // One over the other as they change.
            ZStack {
                rows(list, of: shown)
                    // Another order starts at its top.
                    .id(filters.descending)
                    .transition(.opacity)
            }
            .task(id: shown?.key) {
                guard let shown, settled != shown.key else { return }
                // The server's came in among the downloads: not away from where
                // somebody is by now.
                if settled == nil || !isMoved {
                    await page.open(at: next(in: list), of: list.map(\.id), isFirst: settled == nil)
                    guard !Task.isCancelled else { return }
                }
                withAnimation(Theme.appear) { settled = shown.key }
            }
            .onScrollPhaseChange { _, phase in if phase == .interacting { isMoved = true } }
            // At once for the rows it has, or it is seen to hop.
            .onChange(of: shown?.key) { if settled != nil, !isMoved { page.go(to: next(in: list), of: list.map(\.id)) } }
            .onChange(of: filters) {
                if let first = list.first { page.scrollTo(first.id, anchor: .top) }
            }
        }
        .overlay {
            if shown == nil, known.isEmpty || !model.waits, let problem = model.problem ?? showLoading.problem {
                LoadFailure(title: "Couldn't Load the Episodes", message: problem, offersDownloads: app.isCutOff) { await load() }
            } else if list.isEmpty, shown?.episodes.isEmpty == false {
                NothingMatches(hides: "every episode of this season") { set(filters.cleared) }
            }
        }
        .background(Theme.background)
        .titled(mode == .active ? SelectDownloads.title(picked.count) : name, mode == .active || name == route.title ? "" : route.title, opensMenu: true)
        .titleMenu(mode != .active && seasons.count > 1) {
            Picker("Season", selection: $season.animation(Theme.appear)) {
                ForEach(seasons, id: \.id) { Text($0.name).tag($0.id) }
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if mode != .active {
                ToolbarItem(placement: .topBarTrailing) { EpisodeFilterMenu(filters: filters, hasFiller: shown?.episodes.contains(where: \.isFiller) == true, set: set).equatable() }
                ToolbarItem(placement: .topBarTrailing) {
                    SeasonListMenu(key: route.show, title: route.title, select: usable.isEmpty ? nil : { withAnimation(Theme.move) { mode = .active } }, settings: { isSetting = true }) {
                        if shown?.isWhole == true, pickable(shown?.episodes ?? [], in: shown).contains(where: { marks[$0.id] == nil }) {
                            Button("Download Season", systemImage: "arrow.down.circle") { app.downloads.download(season) }
                                .offInMenu(app.isCutOff)
                        }
                    }
                }
            }
        }
        .modifier(SelectDownloads(mode: $mode, picked: $picked, all: usable.map(\.id), actions: actions(usable.filter { picked.contains($0.id) })))
        .sheet(isPresented: $isSetting) { ShowDownloadsSheet(key: route.show, title: route.title) }
        .sheet(item: $deleted) { ServerDeleteSheet(pick: $0) }
        .environment(\.deletedEpisode, changed?.deletes ?? route.deletes ? $deleted : nil)
        // Never act on what another season hides.
        .onChange(of: number) { (picked, isMoved) = ([], false) }
        .onChange(of: app.downloads.changes) { readDownloads() }
        // Before the page is drawn, so what is there doesn't come in late.
        .onAppear {
            isInFront = true
            model.open(season, app)
            readDownloads()
        }
        .onDisappear { isInFront = false }
        .task(id: SeasonWanted(season: season, changes: app.changes)) { await model.load(season, of: route.show, app) }
        .onChange(of: app.tracking.standings) { Task { await model.labelAgain(season, of: route.show, app) } }
        .keepsTrying(model.missed, for: season) { await model.load(season, of: route.show, app, quietly: true) }
        // Whether something is left to watch before a season, and all of them
        // once the server is back.
        .onChange(of: app.changes) { Task { await loadShow() } }
        .task { if route.seasons.isEmpty { await loadShow() } }
        .keepsTrying(showLoading.missed) { await loadShow() }
    }

    private var problem: String? { model.problem ?? (known.isEmpty ? showLoading.problem : nil) }

    private func rows(_ list: [ShownEpisode], of shown: SeasonList?) -> some View {
        List(selection: $picked) {
            if let shown {
                if problem != nil, !shown.isWhole {
                    OnlyDownloadsLine { await load() }
                        .padding(.horizontal, -Theme.margin).plainRow().selectionDisabled()
                }
                ForEach(list, id: \.id) { episode in
                    EpisodeLine(shown: episode, show: route.show, marked: episode.id == route.opened)
                        .selectionDisabled(episode.isMissing && marks[episode.id] == nil)
                }
                // Not before its place is gone to.
                .opacity(settled == nil ? 0 : 1)
                .dims(shown.season != season)
                .allowsHitTesting(shown.season == season)
                if shown.episodes.isEmpty, shown.season == season { NoEpisodes().padding(.horizontal, -Theme.margin).plainRow().selectionDisabled() }
            } else if model.waits, !known.isEmpty {
                WaitsLine(text: restWaits()).padding(.horizontal, -Theme.margin).plainRow().selectionDisabled()
            } else if model.problem == nil {
                EpisodesSkeleton().padding(.horizontal, -Theme.margin).plainRow().selectionDisabled()
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .pullsToRefresh {
            await load()
            if shown != nil { app.answerRefresh(problem) }
        }
        .clearsFinishedCard()
    }

    private func set(_ new: EpisodeFilters) { withAnimation(Theme.appear) { filters = new } }

    private func next(in list: [ShownEpisode]) -> String? {
        let here = route.opensHere ? list.nextDownloaded(of: local, marks) : nil
        let next = changed.map { $0.next } ?? route.next
        return here ?? list.first { $0.id == next }?.id ?? list.first { !$0.episode.played && !$0.isMissing }?.id
    }

    private func actions(_ chosen: [ShownEpisode]) -> SelectDownloads.Actions {
        let ids = chosen.map(\.id)
        let (here, new) = (ids.filter { marks[$0] != nil }, ids.filter { marks[$0] == nil })
        return .init(
            first: [
                .download(new.isEmpty || app.isCutOff ? nil : { app.downloads.download(new, season: season, of: route.show) }),
                .pause(here.contains { marks[$0]?.canPause == true } ? { app.downloads.pause(here) } : nil),
                .resume(here.contains { marks[$0]?.canResume == true } && !app.isCutOff ? { app.downloads.resume(here) } : nil),
            ],
            mark: known.isEmpty && local?.marksTogether == false ? nil : .init(canWatch: chosen.contains { !$0.episode.played }, canUnwatch: chosen.contains(where: \.episode.played)) { played in
                Task { await app.markPicked(ids, of: route.show, played) }
            },
            delete: here.isEmpty ? nil : { app.downloads.delete(here) }
        )
    }

    /// The show again as well, if the server hasn't said what it has.
    private func load() async {
        if known.isEmpty { await loadShow() }
        await model.load(season, of: route.show, app)
    }

    private func loadShow() async {
        await showLoading.load(app, pictures: false) { try await $0.details(id: route.show) } show: { new in
            guard !new.seasons.isEmpty else { return }
            keepSeason(in: new.seasons.with(local))
            changed = (new.seasons, new.nextEpisode, new.canDelete)
        }
    }

    private func readDownloads() {
        let new = app.downloads.show(route.show)
        let all = known.with(new)
        withAnimation(local == nil ? nil : Theme.appear) {
            keepSeason(in: all)
            if new != local { local = new }
        }
        // The last download was deleted, and there is nothing else. Undo is over
        // the page behind this. Under another page, leaving would close that one too.
        if isInFront, all.isEmpty { dismiss() }
    }

    /// The season stays, unless its last download was deleted.
    private func keepSeason(in all: [Season]) {
        let now = all.now(season, in: seasons) ?? all.first?.id ?? season
        if now != season { season = now }
    }
}

extension ScrollViewProxy {
    /// The list shows `next` without being moved.
    func isAtStart(_ next: String?, of ids: [String]) -> Bool { (ids.firstIndex { $0 == next } ?? 0) < 2 }

    /// Goes to the episode to watch next, with the one before it in sight.
    /// `isFirst`: the page opens, and doesn't stand where another season was left.
    func open(at next: String?, of ids: [String], isFirst: Bool) async {
        if isFirst, isAtStart(next, of: ids) { return }
        // A list only goes to a row it has laid out, which takes longer while
        // the page opens.
        try? await Task.sleep(for: .milliseconds(isFirst ? 200 : 50))
        guard !Task.isCancelled else { return }
        go(to: next, of: ids)
    }

    /// The row before it at the top.
    func go(to next: String?, of ids: [String]) {
        if let at = ids.firstIndex(where: { $0 == next }), at > 1 {
            scrollTo(ids[at - 1], anchor: .top)
        } else if let first = ids.first {
            scrollTo(first, anchor: .top)
        }
    }
}

/// The line under an episode's name: its time and size, or how far its download
/// is. By itself, so only this is drawn again with each step.
private struct EpisodeFacts: View {
    let shown: ShownEpisode
    /// In a row there is room for how far it is under this line.
    let isCard: Bool

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        let mark = app.downloads.mark(shown.id)
        let words = words(mark)
        if !words.isEmpty || mark != nil {
            HStack(alignment: .lastTextBaseline, spacing: 6) {
                Text(words.brokenBetweenParts(at: textSize))
                    .markedUnsynced(mark?.unsynced == true)
                    .foregroundStyle(isCard && mark?.state == "failed" ? Theme.danger : Theme.secondary)
                    .monospacedDigit()
                    .lineLimit(textSize.isAccessibilitySize ? 5 : 2)
                // After the words: before them, the clock of one that waits would
                // seem to belong to the time.
                if let mark, isCard || mark.isDone {
                    DownloadGlyph(state: mark.state, progress: mark.progress, size: 14, relativeTo: .caption)
                        .alignmentGuide(.lastTextBaseline) { $0.height * 0.85 }
                }
            }
        }
    }

    private func words(_ mark: DownloadMark?) -> String {
        let episode = shown.episode
        guard let mark else { return shown.isMissing ? [episode.filler, "Not on the server"].dotted : episode.length }
        if mark.isDone { return [episode.length, mark.status].dotted }
        return isCard ? [episode.filler, mark.status].dotted : episode.length
    }
}

/// Lets what is under it glide when its own height changes, such as when words
/// that count by themselves need another line. Only the height moves: the words
/// are there at once. It shrinks a little later, as a download that goes on has
/// few words for a moment: what is under it would go up and down again.
private struct GrowsCalmly: ViewModifier {
    /// `nil` until it is laid out, so that it doesn't move at first.
    @State private var height: CGFloat?
    /// How high the words are by themselves.
    @State private var needed: CGFloat?

    func body(content: Content) -> some View {
        content
            // Or it would stay within the height it has.
            .fixedSize(horizontal: false, vertical: true)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { new in
                needed = new
                if height == nil {
                    height = new
                } else if new > height ?? 0 {
                    withAnimation(Theme.move) { height = new }
                }
            }
            .task(id: needed) {
                guard let needed, let height, needed < height else { return }
                try? await Task.sleep(for: .seconds(2))
                if !Task.isCancelled { withAnimation(Theme.move) { self.height = needed } }
            }
            .frame(height: height, alignment: .top)
            // The ring's line goes a little beyond it.
            .padding(2)
            .clipped()
            .padding(-2)
    }
}

/// How far the download in a row of the list is, in place of its description.
private struct EpisodeProgress: View {
    let id: String

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        if let mark = app.downloads.mark(id) {
            Text(mark.status.brokenBetweenParts(at: textSize))
                .foregroundStyle(mark.state == "failed" ? Theme.danger : Theme.secondary)
                .monospacedDigit()
                // Always as high as most words need: a list moves the rows under
                // it at once, not smoothly, when one grows.
                .lineLimit(textSize.isAccessibilitySize ? 3...5 : 2...2)
        }
    }
}

/// Pauses the download of a row, or goes on with it.
private struct EpisodeSwitch: View {
    let id: String
    let title: String

    @Environment(AppModel.self) private var app

    var body: some View {
        if let mark = app.downloads.mark(id), !mark.isDone {
            DownloadSwitch(state: mark.state, progress: mark.progress, title: title, ids: [id], pauses: !mark.canResume)
        }
    }
}

/// What VoiceOver says of an episode, with how far its download is by then.
private struct SpokenEpisode: ViewModifier {
    let id: String
    let words: String

    @Environment(AppModel.self) private var app

    func body(content: Content) -> some View {
        content.accessibilityLabel(([words] + parts).filter { !$0.isEmpty }.joined(separator: ", "))
    }

    private var parts: [String] {
        guard let mark = app.downloads.mark(id) else { return [] }
        // Why it failed or waits is in its status. The rest changes too often to be read.
        let status = mark.state == "downloading" || mark.status == mark.word ? "" : mark.status
        return [mark.word, status, mark.unsynced ? Unsynced.words : "", mark.newer]
    }
}

/// An episode: a row of a list, which plays, or a card beside others, which
/// plays once it has the frame.
struct EpisodeLine: View {
    let shown: ShownEpisode
    let show: String
    /// The page was opened at this one, or it has the frame.
    let marked: Bool
    /// Only a card has one.
    var frame: EpisodeFrame?

    @Environment(AppModel.self) private var app
    @Environment(\.editMode) private var mode
    @Environment(\.dynamicTypeSize) private var textSize
    @EpisodeWidth private var width

    private var episode: Episode { shown.episode }
    private var isCard: Bool { frame != nil }

    /// Its whole text is read.
    @State private var isRead = false

    /// Not how far it is, or each step would make the open menu anew.
    private var mark: DownloadMark? { app.downloads.page?.marks[episode.id] }

    /// There is nothing to do with it but mark it.
    private var isGone: Bool { shown.isMissing && mark == nil }
    /// Without the server also one that is only on its way here: it can't play
    /// for now, like the others, and a tap opens what there is to read.
    private var plays: Bool { shown.plays(mark) || isComing && waits }
    private var isComing: Bool { mark?.isDone == false }
    /// Without the server, only what is here plays.
    private var isFaded: Bool { !isGone && mark?.isHere != true && (!plays || waits) }
    private var waits: Bool { app.waits(episode.id) }
    /// A tap opens what there is to read of it: set so in Settings, or it can't
    /// play for now.
    private var opens: Bool { app.look.episodeOpens || plays && waits }
    private var isOff: Bool { isGone || !plays && !opens }

    private var heading: String { app.heading(of: episode) }

    var body: some View {
        if isCard {
            button.liftsWhole().holdMenu { menu }.sheet(isPresented: $isRead) { sheet }
        } else {
            // One view for the list, whichever of the two is in it: it would take
            // the other for a new row, and forget how high all of them are.
            HStack(spacing: 8) {
                button
                // While rows are picked, a tap on it would be one on the row.
                if isComing, !isPicking { EpisodeSwitch(id: episode.id, title: heading) }
            }
                .staysWhileSwiped()
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets(top: 10, leading: Theme.margin, bottom: 10, trailing: Theme.margin))
                .swipeActions(edge: .leading) { PlayedButton(episode: episode).tint(Theme.brand) }
                .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                    if mark != nil {
                        // Without the role, which would take the row out of the list.
                        Button("Delete Download", systemImage: "trash") { app.downloads.delete([episode.id]) }.tint(Theme.danger)
                    } else if !shown.isMissing {
                        Button("Download", systemImage: "arrow.down.circle") { app.downloads.download(episode.id) }
                            .tint(app.isCutOff ? Theme.swipeOff : .blue)
                            .disabled(app.isCutOff)
                    }
                }
                .holdMenu { menu }
                .sheet(isPresented: $isRead) { sheet }
        }
    }

    private var isPicking: Bool { mode?.wrappedValue == .active && !isCard }

    private func tap() {
        // Touches don't get here then, but a keyboard's Space does.
        if isPicking { return }
        if opens {
            frame?.move()
            isRead = true
        } else if let frame {
            frame.tap(play: play)
        } else {
            play()
        }
    }

    private func play() { app.play(episode.id) }

    private var sheet: some View {
        EpisodeSheet(episode: episode, plays: plays, waits: waits) {
            // The frame goes on to what is next, as after a tap that plays.
            frame?.plays()
            play()
        }
    }

    /// Also while rows are picked: another view instead would fade over this one,
    /// with its words broken elsewhere.
    private var button: some View {
        Button(action: tap) { if isCard { card } else { line } }
            .buttonStyle(CardButtonStyle())
            // While rows are picked, a tap on it is one on the row.
            .allowsHitTesting(!isPicking)
            .disabled(isOff && !isPicking)
            .opacity(isGone ? 0.5 : 1)
            .accessibilityElement(children: .ignore)
            .accessibilityHint(opens && !isPicking ? "Opens its details" : "")
            .modifier(SpokenEpisode(id: episode.id, words: spoken))
            .accessibilityAddTraits(isPicking ? [] : .isButton)
            .accessibilityAddTraits(marked && !isOff && !isPicking ? .isSelected : [])
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 8) {
            still.frame(width: width, height: width * 9 / 16).framed(marked && !isOff)
            VStack(alignment: .leading, spacing: 2) {
                Text(heading).font(.subheadline).foregroundStyle(Theme.text).lineLimit(textSize.isAccessibilitySize ? 3 : 2)
                    .contentTransition(.identity)
                facts.font(.footnote).modifier(GrowsCalmly())
                NewerLine(text: mark?.newer ?? "", comes: mark?.newerComes ?? false)
            }
            .multilineTextAlignment(.leading)
        }
        .frame(width: width, alignment: .leading)
        .contentShape(.rect)
    }

    private var line: some View {
        let layout = textSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 10))
            : AnyLayout(HStackLayout(alignment: .top, spacing: 14))
        return layout {
            still
                .aspectRatio(16 / 9, contentMode: .fit)
                .frame(maxWidth: textSize.isAccessibilitySize ? 420 : 128)
            VStack(alignment: .leading, spacing: 3) {
                Text(heading)
                    .font(.headline)
                    .foregroundStyle(marked ? Theme.accent : Theme.text)
                    .lineLimit(textSize.isAccessibilitySize ? 4 : 2)
                    .contentTransition(.identity)
                facts.font(.subheadline)
                NewerLine(text: mark?.newer ?? "", comes: mark?.newerComes ?? false)
                if isComing {
                    EpisodeProgress(id: episode.id).font(.subheadline)
                } else if !episode.overview.isEmpty, !app.hides(episode) {
                    Text(episode.overview)
                        .font(.subheadline)
                        .foregroundStyle(Theme.secondary)
                        .lineLimit(textSize.isAccessibilitySize ? 5 : 2)
                }
            }
            .multilineTextAlignment(.leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .contentShape(.rect)
    }

    private var facts: some View { EpisodeFacts(shown: shown, isCard: isCard) }

    private var menu: some View { EpisodeMenu(shown: shown, show: show, mark: mark, isRead: $isRead) }

    private var still: some View {
        Artwork(address: episode.imageUrl, side: isCard ? width : textSize.isAccessibilitySize ? 420 : 128, symbol: "tv", blurs: app.hides(episode))
            .overlay(alignment: .bottom) {
                if episode.progress > 0 { ProgressLine(value: episode.progress) }
            }
            .overlay(alignment: .topTrailing) { Badge(played: episode.played, unplayed: 0, isPicking: isPicking) }
            .clipShape(.rect(cornerRadius: Theme.artRadius))
            .overlay { RoundedRectangle(cornerRadius: Theme.artRadius).strokeBorder(Theme.edge) }
            .opacity(isFaded ? 0.6 : 1)
    }

    private var spoken: String {
        var parts = [heading, episode.filler, isGone ? "Not on the server" : episode.runtime].filter { !$0.isEmpty }
        if episode.progress > 0 { parts.append("\(Int(episode.progress * 100))% watched") }
        if episode.played { parts.append("Watched") }
        return parts.joined(separator: ", ")
    }
}

extension AppModel {
    /// "E3 · Low Water", or without what gives it away.
    func heading(of episode: Episode) -> String {
        hides(episode) ? episode.safeTitle : episode.heading
    }
}

private extension Episode {
    /// "E3 · Low Water", whatever that gives away.
    var heading: String { [number, title].dotted }
    /// "Filler · 24 min".
    var length: String { [filler, runtime].dotted }
}

private extension [String] {
    var dotted: String { filter { !$0.isEmpty }.joined(separator: " · ") }
}

/// Marks an episode watched, or unwatched again.
struct PlayedButton: View {
    let episode: Episode

    @Environment(AppModel.self) private var app

    var body: some View {
        Button(episode.played ? "Mark Unwatched" : "Mark Watched", systemImage: episode.played ? "circle" : "checkmark.circle") {
            app.askPlayed(episode.id, kind: "episode", !episode.played, started: episode.started)
        }
        // A checkmark says "selected" by itself.
        .accessibilityRemoveTraits(.isSelected)
    }
}

/// What holding an episode offers.
struct EpisodeMenu: View {
    let shown: ShownEpisode
    let show: String
    /// `nil`: it isn't downloaded.
    let mark: DownloadMark?
    @Binding var isRead: Bool

    @Environment(AppModel.self) private var app
    @Environment(\.deletedEpisode) private var deleted

    private var episode: Episode { shown.episode }

    var body: some View {
        if shown.plays(mark) {
            Button(episode.progress > 0 ? "Resume" : "Play", systemImage: "play") { app.play(episode.id) }.offInMenu(app.waits(episode.id))
            if episode.progress > 0 {
                FromStartButton(id: episode.id)
            }
        }
        PlayedButton(episode: episode)
        if shown.left, mark != nil || !shown.isMissing {
            Button("Mark Watched up to Here", systemImage: "text.badge.checkmark") {
                Task { await app.markEpisodes(of: show, upTo: episode.id, true) }
            }
        }
        if !episode.overview.isEmpty {
            Button("Episode Details", systemImage: "info.circle") { isRead = true }
        }
        if mark != nil || !shown.isMissing { DownloadActions(id: episode.id, mark: mark) }
        if let deleted, !shown.isMissing {
            Section {
                DeleteButton("Delete from Server…", symbol: ServerDeletePick.symbol) { deleted.wrappedValue = ServerDeletePick(id: episode.id) }
                    .disabled(app.isCutOff)
            }
        }
    }
}

/// All that is known of an episode, of which its line shows the start. Hide
/// spoilers hides nothing here: it was opened to be read.
struct EpisodeSheet: View {
    let episode: Episode
    let plays: Bool
    /// Not before the server is back.
    let waits: Bool
    let play: () -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var starts = false

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    Artwork(address: episode.imageUrl, side: 420, symbol: "tv")
                        .aspectRatio(16 / 9, contentMode: .fit)
                        .frame(maxWidth: 420)
                        .clipShape(.rect(cornerRadius: Theme.radius))
                        .overlay { RoundedRectangle(cornerRadius: Theme.radius).strokeBorder(Theme.edge) }
                    if !episode.length.isEmpty { Text(episode.length).font(.subheadline).foregroundStyle(Theme.secondary) }
                    if plays {
                        Button {
                            starts = true
                            dismiss()
                        } label: { Label(episode.progress > 0 ? "Resume" : "Play", systemImage: "play.fill") }
                            .buttonStyle(PlayButtonStyle())
                            .disabled(waits)
                    }
                    if !episode.overview.isEmpty { Text(episode.overview).foregroundStyle(Theme.text).textSelection(.enabled) }
                }
                .padding(.horizontal, Theme.margin)
                .padding(.bottom, 24)
                .frame(maxWidth: 640, alignment: .leading)
                .frame(maxWidth: .infinity)
            }
            .navigationTitle(episode.heading)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { CloseButton { dismiss() } } }
        }
        .tint(Theme.accent)
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        // The player can't come up while the sheet is there.
        .onDisappear { if starts { play() } }
    }
}
