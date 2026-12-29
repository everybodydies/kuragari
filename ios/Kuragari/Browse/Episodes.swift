import KuragariKit
import Observation
import SwiftUI

/// The episodes of a show's seasons, as far as they were read.
@Observable
final class SeasonsModel {
    /// By season, so going back to one shows it at once.
    private var episodes: [String: [Episode]] = [:]
    /// The downloads that were watched when a season was last read.
    private var watched: [String: Set<String>] = [:]
    /// The last season that was in.
    private var shown: String?
    /// The last season that was asked for, which `problem` is about.
    @ObservationIgnored private var asked: String?
    private let loading = Loading()
    var problem: String? { loading.problem }
    var missed: Again? { loading.missed }

    /// Those of a season. Until they are in, the last one's.
    func list(of season: String?) -> (season: String, episodes: [Episode])? {
        guard let season else { return nil }
        let at = episodes[season] == nil && problem == nil ? shown ?? season : season
        return episodes[at].map { (at, $0) }
    }

    /// What the server says of a downloaded episode of a season that was read,
    /// or will once it has the marks that wait for it.
    func known(_ episode: DownloadedEpisode, in season: String?, of seasons: [Season], _ app: AppModel) -> KnownEpisode? {
        guard let season, let one = episodes[season]?.first(where: { $0.id == episode.id }) else { return nil }
        // Else it was watched here since, and the season isn't read again yet.
        let unwatches = watched[season]?.contains(episode.id) == true || app.waiting[episode.id] != nil
        return KnownEpisode(played: app.marked(one).played, unwatches: unwatches, left: one.isBehind(in: season, of: seasons))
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
        // Asked again for what shows, the message stays until the answer is in:
        // the rows would jump up under it, and back down if that fails too.
        if !quietly { if asked == season, episodes[season] != nil { loading.startOver() } else { loading.clear() } }
        asked = season
        open(season, app)
        if episodes[season] != nil { shown = season }
        let key = app.ahead.key(season)
        await loading.load(app) { rust in
            let list = try await rust.episodes(seriesId: show, seasonId: season)
            app.ahead.keep(list, for: key)
            return list
        } show: { list in
            episodes[season] = list
            let here = app.rust?.downloadedShow(key: show)?.seasons.flatMap(\.episodes).filter(\.played).map(\.id)
            watched[season] = Set(here ?? [])
            shown = season
        }
    }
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
        .onAppear {
            // Not again on the way back from another page.
            guard !isPlaced, let at else { return }
            isPlaced = true
            place.scrollTo(id: at, anchor: .center)
        }
        // The one before it was watched.
        .onChange(of: at) { old, _ in
            // Not away from one that was tapped and is still to be played.
            guard framed == at || framed == old || isPlayed else { return }
            picked = nil
            if let at { withAnimation(Theme.move) { place.scrollTo(id: at, anchor: .center) } }
        }
        .sensoryFeedback(.selection, trigger: picked) { _, new in new != nil }
    }
}

/// What a show's page has in the menu of its season, under the seasons.
struct SeasonExtras {
    /// All episodes or only what is downloaded, if there is a choice.
    var showsAll: Binding<Bool>?
    /// "Request 2 missing seasons"
    var request: (label: String, ask: () -> Void)?
}

/// The season that shows, as a heading that opens a menu of all.
struct SeasonHeading<Value: Hashable>: View {
    let seasons: [(value: Value, name: String)]
    @Binding var picked: Value
    var extras = SeasonExtras()

    private var opens: Bool { seasons.count > 1 || extras.showsAll != nil || extras.request != nil }

    var body: some View {
        if opens {
            Menu {
                Picker("Season", selection: $picked) {
                    ForEach(seasons, id: \.value) { Text($0.name).tag($0.value) }
                }
                if let showsAll = extras.showsAll { Section { WhichEpisodes(showsAll: showsAll) } }
                if let request = extras.request {
                    // No icon: iOS puts it after the ticks, and the words out of line.
                    Section { Button(request.label.titleCased, action: request.ask) }
                }
            } label: {
                face
            }
            // As they run, also when it opens upwards.
            .menuOrder(.fixed)
            .padding(.vertical, -8)
            .padding(.horizontal, Theme.margin)
            .accessibilityAddTraits(.isHeader)
            .accessibilityLabel("Season")
            .accessibilityValue(extras.showsAll.map { "\(name), \($0.wrappedValue ? "all episodes" : "downloaded")" } ?? name)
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

/// What is downloaded of a show, or all of it.
private struct WhichEpisodes: View {
    @Binding var showsAll: Bool

    var body: some View {
        Picker("Which episodes", selection: $showsAll) {
            Text("Downloaded").tag(false)
            Text("All Episodes").tag(true)
        }
    }
}

/// The episodes of a show on its page: a season of the server's, or what is
/// downloaded. Both have the same heading, which stays as the one takes the
/// other's place: its menu, where that is picked, closes over it.
struct ShowEpisodes: View {
    /// None without the server.
    let show: Details?
    /// Only this shows, if there is one.
    let downloaded: DownloadedShow?
    @Binding var season: String?
    /// The number of the season that shows of the downloads.
    @Binding var number: Int32
    let extras: SeasonExtras

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize
    @State private var model = SeasonsModel()

    private var picked: DownloadedSeason? { downloaded.flatMap { show in show.seasons.first { $0.number == number } ?? show.seasons.first } }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            let line = textSize.isAccessibilitySize
                ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
                : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 0))
            line {
                heading
                if !textSize.isAccessibilitySize { Spacer(minLength: 0) }
                if let all {
                    NavigationLink(value: all.route) {
                        Text("See All").frame(minHeight: 44).contentShape(.rect)
                    }
                    .padding(.vertical, -10)
                    .padding(textSize.isAccessibilitySize ? .leading : .trailing, Theme.margin)
                    .accessibilityLabel(all.label)
                }
            }
            if let downloaded, let picked {
                let seasons = show?.seasons ?? []
                let same = seasons.first { $0.number == picked.number }?.id
                DownloadedEpisodes(show: downloaded, picked: picked) { model.known($0, in: same, of: seasons, app) }
                    // For what is before the downloaded ones.
                    .task(id: SeasonWanted(season: same, changes: app.changes)) {
                        if let same { await model.load(same, of: downloaded.card.key, app, quietly: true) }
                    }
                    .transition(.opacity)
            } else if let show {
                EpisodeList(show: show, season: season, model: model).transition(.opacity)
            }
        }
    }

    @ViewBuilder private var heading: some View {
        // One kind of value for both, or it would be another heading.
        let seasons = downloaded.map { $0.seasons.map { (value: "\($0.number)", name: $0.name) } } ?? show?.seasons.map { (value: $0.id, name: $0.name) } ?? []
        SeasonHeading(seasons: seasons, picked: Binding { picked.map { "\($0.number)" } ?? season ?? "" } set: { new in
            withAnimation(Theme.appear) {
                if downloaded == nil { season = new } else if let new = Int32(new) { number = new }
            }
        }, extras: extras)
    }

    /// Where the season is as a list.
    private var all: (route: SeasonRoute, label: String)? {
        if let downloaded, let picked {
            let seasons = show?.seasons ?? []
            let same = seasons.first { $0.number == picked.number } ?? seasons.first
            let route = SeasonRoute(show: downloaded.card.key, title: downloaded.card.title, seasons: seasons, season: same?.id ?? "", downloaded: picked.number, next: show?.nextEpisode)
            return (route, "See all downloaded episodes")
        }
        guard let show, let (at, list) = model.list(of: season), !list.isEmpty else { return nil }
        let route = SeasonRoute(show: show.id, title: show.title, seasons: show.seasons, season: at, opened: show.opened?.id, next: show.nextEpisode)
        return (route, "See all \(list.count) episodes")
    }
}

/// A season on a show's page: its episodes side by side, at the one to watch
/// next. As a list they are on a page of their own.
private struct EpisodeList: View {
    let show: Details
    let season: String?
    let model: SeasonsModel

    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let (at, list) = model.list(of: season) {
                if let problem = model.problem { StaleStrip(message: problem) { await load() } }
                let next = show.place(in: list).map { list[$0].id }
                EpisodeStrip(episodes: list, id: \.id, at: next) { episode, frame in
                    EpisodeLine(episode: app.marked(episode), show: show.id, marked: frame.isOn, left: episode.isBehind(in: at, of: show.seasons), frame: frame)
                }
                .id(at)
                .dims(at != season)
                .allowsHitTesting(at == season)
                .transition(.opacity)
                if list.isEmpty, at == season { NoEpisodes() }
            } else if let problem = model.problem {
                StaleStrip(title: "Couldn't load the episodes", message: problem) { await load() }
            } else {
                EpisodeStripSkeleton()
            }
        }
        // Before the page is drawn, so what is there doesn't come in late.
        .onAppear { model.open(season, app) }
        .task(id: SeasonWanted(season: season, changes: app.changes)) { await load() }
        .keepsTrying(model.missed, for: season) { await model.load(season, of: show.id, app, quietly: true) }
    }

    private func load() async { await model.load(season, of: show.id, app) }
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

extension Episode {
    /// One before it, also in an earlier season, still is to be watched.
    func isBehind(in season: String, of seasons: [Season]) -> Bool {
        behind || !apart && seasons.contains { $0.id == season && $0.behind }
    }
}

/// Where all episodes of a season are.
struct SeasonRoute: Hashable {
    let show: String
    let title: String
    /// None without the server: then only what is downloaded shows.
    let seasons: [Season]
    let season: String
    /// Opens at what is downloaded, at the season with this number.
    var downloaded: Int32?
    /// The episode the show's page was opened at, and the one Play starts.
    var opened: String?
    var next: String?
}

/// The episodes of a season as a list: all of them, or those that are
/// downloaded. Several can be picked in both.
struct SeasonView: View {
    let route: SeasonRoute

    @Environment(AppModel.self) private var app
    @State private var model = SeasonsModel()
    @State private var showsAll: Bool
    /// Which season shows of all episodes, and which of the downloads.
    @State private var season: String
    @State private var number: Int32?
    @State private var isSetting = false

    /// Once something changed, as they are since.
    @State private var changed: (seasons: [Season], next: String?)?
    /// Asks for that. Of two in a row, only the later one counts.
    @State private var refresh: Task<Void, Never>?

    init(route: SeasonRoute) {
        self.route = route
        _showsAll = State(initialValue: route.downloaded == nil)
        _season = State(initialValue: route.season)
        _number = State(initialValue: route.downloaded)
    }

    private var seasons: [Season] { changed?.seasons ?? route.seasons }

    var body: some View {
        let hasAll = !route.seasons.isEmpty
        let hasDownloads = app.downloads.show(route.show) != nil
        ZStack {
            if hasAll, showsAll || !hasDownloads {
                AllEpisodesList(route: route, seasons: seasons, next: changed.map { $0.next } ?? route.next, model: model, settings: { isSetting = true }, season: $season)
                    .transition(.opacity)
            } else {
                let same = seasons.first { $0.number == number }?.id
                DownloadedList(
                    key: route.show, name: route.title, known: { model.known($0, in: same, of: seasons, app) }, settings: { isSetting = true },
                    leaves: !hasAll, season: $number
                )
                // For what is before the downloaded ones.
                .task(id: SeasonWanted(season: same, changes: app.changes)) {
                    if let same { await model.load(same, of: route.show, app, quietly: true) }
                }
                .transition(.opacity)
            }
        }
        .background(Theme.background)
        .sheet(isPresented: $isSetting) { ShowDownloadsSheet(key: route.show, title: route.title) }
        // Not only at the top: the list opens further down.
        .barAtTop {
            if hasAll, hasDownloads {
                EpisodesSwitch(showsAll: Binding { showsAll } set: { pick($0) })
                    // Not gone while several are selected: the list would jump
                    // as it goes and comes.
                    .disabled(app.downloads.isSelecting)
                    .padding(.bottom, 8)
            }
        }
        .animation(Theme.appear, value: hasDownloads)
        // The last one was deleted: all episodes show in their place, and stay
        // when the next one is downloaded from there.
        .onChange(of: hasDownloads) {
            guard hasAll, !hasDownloads, !showsAll else { return }
            matchSeason()
            showsAll = true
        }
        .onChange(of: app.changes) {
            guard hasAll else { return }
            // Whether something is left to watch before a season.
            refresh?.cancel()
            refresh = Task {
                if let new = try? await app.rust?.details(id: route.show), !Task.isCancelled, !new.seasons.isEmpty { changed = (new.seasons, new.nextEpisode) }
            }
        }
    }

    /// The other side opens at the same season, if it has it.
    private func pick(_ all: Bool) {
        guard all != showsAll else { return }
        if all {
            matchSeason()
        } else {
            let now = seasons.first { $0.id == season }?.number
            if let now, app.downloads.show(route.show)?.seasons.contains(where: { $0.number == now }) == true { number = now }
        }
        withAnimation(Theme.appear) { showsAll = all }
    }

    private func matchSeason() {
        if let same = seasons.first(where: { $0.number == number }) { season = same.id }
    }
}

/// Which of them the season list has, under its title.
private struct EpisodesSwitch: View {
    @Binding var showsAll: Bool

    var body: some View {
        WhichEpisodes(showsAll: $showsAll)
            .pickerStyle(.segmented)
            .frame(maxWidth: 480)
            .padding(.horizontal, Theme.margin)
    }
}

/// All episodes of a season, at the one to watch next.
private struct AllEpisodesList: View {
    let route: SeasonRoute
    let seasons: [Season]
    let next: String?
    let model: SeasonsModel
    let settings: () -> Void
    @Binding var season: String

    @Environment(AppModel.self) private var app
    /// The season whose place was gone to.
    @State private var settled: String?
    @State private var mode = EditMode.inactive
    @State private var picked: Set<String> = []

    private var name: String { seasons.first { $0.id == season }?.name ?? route.title }

    /// Those of the season that is picked, once they are in, that the server
    /// has the file of.
    private var episodes: [Episode] {
        guard let (at, list) = model.list(of: season), at == season else { return [] }
        return list.filter { !$0.missing }.map(app.marked)
    }

    private func isDownloaded(_ episode: Episode) -> Bool { app.downloads.page?.marks[episode.id] != nil }

    private var actions: SelectDownloads.Actions {
        let chosen = episodes.filter { picked.contains($0.id) }
        let (here, new) = (chosen.filter(isDownloaded).map(\.id), chosen.filter { !isDownloaded($0) }.map(\.id))
        return .init(
            first: [.download(new.isEmpty ? nil : { app.downloads.download(new, season: season, of: route.show) })],
            mark: .init(canWatch: chosen.contains { !$0.played }, canUnwatch: chosen.contains(where: \.played)) { played in
                let ids = chosen.map(\.id)
                Task { await app.markPicked(ids, of: route.show, played) }
            },
            delete: here.isEmpty ? nil : { app.downloads.delete(here) }
        )
    }

    var body: some View {
        ScrollViewReader { page in
            List(selection: $picked) {
                if let (at, list) = model.list(of: season) {
                    if let problem = model.problem {
                        StaleStrip(message: problem) { await model.load(season, of: route.show, app) }.padding(.horizontal, -Theme.margin).plainRow().selectionDisabled()
                    }
                    ForEach(list, id: \.id) { episode in
                        EpisodeLine(episode: app.marked(episode), show: route.show, marked: episode.id == route.opened, left: episode.isBehind(in: at, of: seasons))
                            .selectionDisabled(episode.missing)
                    }
                    // Not before its place is gone to.
                    .opacity(settled == nil ? 0 : 1)
                    .dims(at != season)
                    .allowsHitTesting(at == season)
                    if list.isEmpty, at == season { NoEpisodes().padding(.horizontal, -Theme.margin).plainRow().selectionDisabled() }
                } else if model.problem == nil {
                    EpisodesSkeleton().padding(.horizontal, -Theme.margin).plainRow().selectionDisabled()
                }
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .pullsToRefresh { await model.load(season, of: route.show, app) }
            .clearsFinishedCard()
            .task(id: model.list(of: season)?.season) {
                guard let (at, list) = model.list(of: season), settled != at else { return }
                let next = list.first { $0.id == self.next } ?? list.first { !$0.played && !$0.missing }
                await page.open(at: next?.id, of: list.map(\.id), isFirst: settled == nil)
                guard !Task.isCancelled else { return }
                withAnimation(Theme.appear) { settled = at }
            }
        }
        .overlay {
            if model.list(of: season) == nil, let problem = model.problem {
                LoadFailure(title: "Couldn't Load the Episodes", message: problem) { await model.load(season, of: route.show, app) }
            }
        }
        .titled(mode == .active ? SelectDownloads.title(picked.count) : name, mode == .active || name == route.title ? "" : route.title, opensMenu: true)
        .titleMenu(mode != .active && route.seasons.count > 1) {
            Picker("Season", selection: $season.animation(Theme.appear)) {
                ForEach(seasons, id: \.id) { Text($0.name).tag($0.id) }
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if mode != .active {
                ToolbarItem(placement: .topBarTrailing) {
                    SeasonListMenu(key: route.show, title: route.title, select: episodes.isEmpty ? nil : { withAnimation(Theme.move) { mode = .active } }, settings: settings) {
                        if episodes.contains(where: { !isDownloaded($0) }) {
                            Button("Download Season", systemImage: "arrow.down.circle") { app.downloads.download(season) }
                        }
                    } last: {}
                }
            }
        }
        .modifier(SelectDownloads(mode: $mode, picked: $picked, all: episodes.map(\.id), actions: actions))
        // Never act on what another season hides.
        .onChange(of: season) { picked = [] }
        .task(id: SeasonWanted(season: season, changes: app.changes)) { await model.load(season, of: route.show, app) }
        .keepsTrying(model.missed, for: season) { await model.load(season, of: route.show, app, quietly: true) }
    }
}

extension ScrollViewProxy {
    /// The list shows `next` without being moved.
    func isAtStart(_ next: String?, of ids: [String]) -> Bool { (ids.firstIndex { $0 == next } ?? 0) < 2 }

    /// Goes to the episode to watch next, with the one before it in sight.
    /// `isFirst`: the page opens, and doesn't stand where another season was left.
    /// `top`: the row before all of them, if there is one.
    func open(at next: String?, of ids: [String], isFirst: Bool, top: String? = nil) async {
        if isFirst, isAtStart(next, of: ids) { return }
        // A list only goes to a row it has laid out, which takes longer while
        // the page opens.
        try? await Task.sleep(for: .milliseconds(isFirst ? 200 : 50))
        guard !Task.isCancelled else { return }
        if let at = ids.firstIndex(where: { $0 == next }), at > 1 {
            scrollTo(ids[at - 1], anchor: .top)
        } else if let first = top ?? ids.first {
            scrollTo(first, anchor: .top)
        }
    }
}

/// How far an episode's download is.
private struct EpisodeMark: View {
    let id: String

    @Environment(AppModel.self) private var app

    var body: some View {
        if let mark = app.downloads.mark(id) { DownloadGlyph(state: mark.state, progress: mark.progress, size: 14, relativeTo: .caption) }
    }
}

/// What VoiceOver says of an episode, with how far its download is by then.
private struct SpokenEpisode: ViewModifier {
    let id: String
    let words: String

    @Environment(AppModel.self) private var app

    func body(content: Content) -> some View {
        let mark = app.downloads.mark(id)
        content.accessibilityLabel([words, mark?.word ?? "", mark?.newer ?? ""].filter { !$0.isEmpty }.joined(separator: ", "))
    }
}

/// An episode: a row of a list, which plays, or a card beside others, which
/// plays once it has the frame.
struct EpisodeLine: View {
    let episode: Episode
    let show: String
    /// The page was opened at this one, or it has the frame.
    let marked: Bool
    /// One before it, also in an earlier season, still is to be watched.
    let left: Bool
    /// Only a card has one.
    var frame: EpisodeFrame?

    @Environment(AppModel.self) private var app
    @Environment(\.editMode) private var mode
    @Environment(\.dynamicTypeSize) private var textSize
    @EpisodeWidth private var width

    private var isCard: Bool { frame != nil }

    /// Its whole text is read.
    @State private var isRead = false

    /// Not how far it is, or each step would make the open menu anew.
    private var mark: DownloadMark? { app.downloads.page?.marks[episode.id] }

    private var heading: String { app.heading(of: episode) }

    var body: some View {
        if isCard {
            button.liftsWhole().contextMenu { menu }.sheet(isPresented: $isRead) { sheet }
        } else {
            // One view for the list, whichever of the two is in it: it would take
            // the other for a new row, and forget how high all of them are.
            HStack(spacing: 0) { button }
                .staysWhileSwiped()
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets(top: 10, leading: Theme.margin, bottom: 10, trailing: Theme.margin))
                .swipeActions(edge: .leading) { PlayedButton(episode: episode).tint(Theme.brand) }
                .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                    if mark != nil {
                        // Without the role, which would take the row out of the list.
                        Button("Delete Download", systemImage: "trash") { app.downloads.delete([episode.id]) }.tint(.red)
                    } else if !episode.missing {
                        Button("Download", systemImage: "arrow.down.circle") { app.downloads.download(episode.id) }.tint(.blue)
                    }
                }
                .contextMenu { menu }
                .sheet(isPresented: $isRead) { sheet }
        }
    }

    private func tap() {
        if app.look.episodeOpens {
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
        EpisodeSheet(episode: episode) {
            // The frame goes on to what is next, as after a tap that plays.
            frame?.plays()
            play()
        }
    }

    @ViewBuilder private var button: some View {
        if mode?.wrappedValue == .active, !isCard {
            // A tap picks it.
            line
                .opacity(episode.missing ? 0.5 : 1)
                .accessibilityElement(children: .ignore)
                .modifier(SpokenEpisode(id: episode.id, words: spoken))
        } else {
            tappable
        }
    }

    private var tappable: some View {
        Button(action: tap) { if isCard { card } else { line } }
            .buttonStyle(CardButtonStyle())
            .disabled(episode.missing)
            .opacity(episode.missing ? 0.5 : 1)
            .accessibilityElement(children: .ignore)
            .accessibilityHint(app.look.episodeOpens ? "Opens its details" : "")
            .modifier(SpokenEpisode(id: episode.id, words: spoken))
            .accessibilityAddTraits(.isButton)
            .accessibilityAddTraits(marked ? .isSelected : [])
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 8) {
            still.frame(width: width, height: width * 9 / 16).framed(marked)
            VStack(alignment: .leading, spacing: 2) {
                Text(heading).font(.subheadline).foregroundStyle(Theme.text).lineLimit(textSize.isAccessibilitySize ? 3 : 2)
                facts.font(.footnote)
                NewerLine(text: mark?.newer ?? "")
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
                facts.font(.subheadline)
                NewerLine(text: mark?.newer ?? "")
                if !episode.overview.isEmpty, !app.hides(episode) {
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

    @ViewBuilder private var facts: some View {
        if episode.missing || !episode.runtime.isEmpty || mark != nil {
            HStack(spacing: 6) {
                Text(episode.missing ? "Not on the server" : episode.runtime)
                // After the time: before it, the clock of one that waits would
                // seem to belong to that.
                EpisodeMark(id: episode.id)
            }
            .foregroundStyle(Theme.secondary)
        }
    }

    private var menu: some View { EpisodeMenu(episode: episode, show: show, left: left, mark: mark, isRead: $isRead) }

    private var still: some View {
        Artwork(address: episode.imageUrl, side: isCard ? width : textSize.isAccessibilitySize ? 420 : 128, symbol: "tv", blurs: app.hides(episode))
            .overlay(alignment: .bottom) {
                if episode.progress > 0 { ProgressLine(value: episode.progress) }
            }
            .overlay(alignment: .topTrailing) { Badge(played: episode.played, unplayed: 0, isPicking: mode?.wrappedValue == .active && !isCard) }
            .clipShape(.rect(cornerRadius: Theme.artRadius))
            .overlay { RoundedRectangle(cornerRadius: Theme.artRadius).strokeBorder(Theme.edge) }
    }

    private var spoken: String {
        var parts = [heading, episode.missing ? "Not on the server" : episode.runtime].filter { !$0.isEmpty }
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
    var heading: String { [number, title].filter { !$0.isEmpty }.joined(separator: " · ") }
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

/// What holding an episode offers, one of the server's or a download.
struct EpisodeMenu: View {
    let episode: Episode
    let show: String
    /// One before it still is to be watched.
    let left: Bool
    /// `nil`: it isn't downloaded.
    let mark: DownloadMark?
    @Binding var isRead: Bool

    @Environment(AppModel.self) private var app
    @Environment(\.deletedEpisode) private var deleted

    var body: some View {
        if !episode.missing {
            Button(episode.progress > 0 ? "Resume" : "Play", systemImage: "play") { app.play(episode.id) }
            if episode.progress > 0 {
                FromStartButton(id: episode.id)
            }
        }
        PlayedButton(episode: episode)
        if left, mark != nil || !episode.missing {
            Button("Mark Watched up to Here", systemImage: "text.badge.checkmark") {
                Task { await app.markEpisodes(of: show, upTo: episode.id, true) }
            }
        }
        if mark != nil || !episode.missing { DownloadActions(id: episode.id, mark: mark) }
        if !episode.overview.isEmpty {
            Button("Episode Details", systemImage: "info.circle") { isRead = true }
        }
        if let deleted, !episode.missing {
            Section {
                Button("Delete from Server…", systemImage: "trash", role: .destructive) { deleted.wrappedValue = ServerDeletePick(id: episode.id) }
            }
        }
    }
}

/// All that is known of an episode, of which its line shows the start. Hide
/// spoilers hides nothing here: it was opened to be read.
struct EpisodeSheet: View {
    let episode: Episode
    let play: () -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var plays = false

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    Artwork(address: episode.imageUrl, side: 420, symbol: "tv")
                        .aspectRatio(16 / 9, contentMode: .fit)
                        .frame(maxWidth: 420)
                        .clipShape(.rect(cornerRadius: Theme.radius))
                        .overlay { RoundedRectangle(cornerRadius: Theme.radius).strokeBorder(Theme.edge) }
                    if !episode.runtime.isEmpty { Text(episode.runtime).font(.subheadline).foregroundStyle(Theme.secondary) }
                    if !episode.missing {
                        Button {
                            plays = true
                            dismiss()
                        } label: { Label(episode.progress > 0 ? "Resume" : "Play", systemImage: "play.fill") }
                            .buttonStyle(PlayButtonStyle())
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
        .onDisappear { if plays { play() } }
    }
}
