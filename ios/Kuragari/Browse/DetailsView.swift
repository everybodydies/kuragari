import KuragariKit
import SwiftUI

/// A film, or a show with its seasons.
struct DetailsView: View {
    let route: Route
    let zoom: Namespace.ID

    @Environment(AppModel.self) private var app
    @State private var details: Details?
    /// The same as the server last had it.
    @State private var confirmed: Details?
    /// How often the page itself loaded.
    @State private var loads = 0
    /// Counts the presses on Try Again.
    @State private var retries = 0
    /// It opened with what was there already, and with this many changes made.
    /// `nil` once the server has answered.
    @State private var aheadAt: Int?
    /// The episode the page was opened for was watched since.
    @State private var isSeen = false
    @State private var loading = Dictionary(uniqueKeysWithValues: Part.allCases.map { ($0, Loading()) })
    /// What was answered once, or failed: no place is kept for it any more. An
    /// answer settles it as it shows, or the page would jump up and down again.
    @State private var settled: Set<Part> = []
    /// The one that shows. Only downloads can be left of it: see `asked`.
    @State private var season: String?
    @State private var titleGone = false
    /// Changes of mine still on their way: a reload doesn't undo them.
    @State private var saving = 0
    /// One of them is the title's own watched mark.
    @State private var marksHere = false
    /// When a show's tick was tapped, and when it changed for that: the lines
    /// over the buttons come and go with it, and move Play to where the tick was.
    @State private var tickedAt: ContinuousClock.Instant?
    @State private var movedAt: ContinuousClock.Instant?
    /// Where it stands on Simkl and AniList.
    @State private var tracked: TitleTracking?
    /// What everyone gives it on AniList and Simkl.
    @State private var averages: [FactsLine.Average] = []
    /// What it was made from, as the top says it.
    @State private var basedOn: BasedOn?
    /// The entry Simkl's is of: an anime has one for each season.
    @State private var simklRated: String?
    /// The facts wait for the scores that go with them, but not for long. Once
    /// they showed, they stay.
    @State private var showsFacts = false
    /// The season that is about.
    @State private var trackedSeason: String?
    @State private var rating: Rating?
    @State private var page: WebPage?
    @State private var edited: EntryPick?
    @State private var matched: MatchPick?
    /// Its match may be another one since what is shown was asked for.
    @State private var rematched = false
    /// `TrackingModel.standings` when `tracked` was asked for.
    @State private var trackedAt = 0
    /// The title on Seerr, with the seasons it lacks.
    @State private var onSeerr: LibraryOnSeerr?
    /// The other films of its collection.
    @State private var collection: FilmCollection?
    @State private var similar: [Card] = []
    /// Deleted scenes, interviews and the like.
    @State private var bonus: [Card] = []
    /// The rows above the extras came, or failed to: they no longer push them down.
    @State private var showsBonus = false
    /// The server is asked which video the trailer is.
    @State private var findsTrailer = false
    /// Of the episode Play starts, for a show.
    @State private var quality: [String] = []
    /// A show's, with what Seerr adds.
    @State private var facts: [Fact]?
    /// When the season of a running show ends: "S4 · E12 · Tue 12 Jan".
    @State private var seasonEnds: String?
    @State private var airing: AiringEpisode?
    @State private var friends: Friends?
    /// The AniList entry they have on a list.
    @State private var friendsEntry: String?
    @State private var friendsSeason: String?
    @State private var asksSeasons: SeerrPick?
    @State private var deleted: ServerDeletePick?
    @State private var songs: SongsPick?
    /// No other page is over it.
    @State private var isInFront = false
    @State private var setsDownloads = false
    @State private var setsSkips = false
    /// What was kept of it with its downloads, until the server has answered.
    @State private var kept: DownloadedTitle?
    /// The server has no word on it now: what is kept shows without places for
    /// the rest.
    @State private var isAlone = false
    /// There was a line under the title, which keeps its place from then on.
    @State private var hadLine = false
    /// What is downloaded of a show.
    @State private var local: DownloadedShow?
    /// There was something, until its last download was deleted.
    @State private var isDeleted = false
    @Environment(\.dynamicTypeSize) private var textSize
    @Environment(\.dismiss) private var dismiss

    init(route: Route, zoom: Namespace.ID) {
        self.route = route
        self.zoom = zoom
    }

    var body: some View {
        TitlePage(title: details?.title ?? kept?.title ?? route.title, titleGone: $titleGone, closesIntoBanner: route.source.hasPrefix("hero ")) { room in
            head(room)
            if hasSeasons {
                ShowEpisodes(
                    show: details, local: local, seasons: seasons, season: $season, opensHere: route.downloaded,
                    opened: details == nil ? kept?.opened : nil, stoodIn: isAlone, request: request,
                    pageFailed: problem != nil, retries: retries
                )
                .transition(.opacity)
            }
            // It comes late: over the episodes it would move them.
            if let airing, countdown(next: airing) != nil {
                AiringLine(next: airing).padding(.horizontal, Theme.margin).transition(.opacity)
            }
            // Without a season there is no menu for it.
            if let request, !hasSeasons {
                Button(action: request.ask) { Label(request.label.titleCased, systemImage: "plus") }
                    .buttonStyle(SecondaryButtonStyle())
                    .padding(.horizontal, Theme.margin)
                    .frame(maxWidth: 640, alignment: .leading)
                    .transition(.opacity)
            }
            if let details, !(details.cast.isEmpty && details.directors.isEmpty && details.writers.isEmpty) {
                CastRow(details: details, zoom: zoom).transition(.opacity)
            } else if details == nil, let kept, !(kept.cast.isEmpty && kept.directors.isEmpty && kept.writers.isEmpty) {
                CastRow(kept: kept, zoom: zoom).transition(.opacity)
            }
            // It comes late: here it doesn't push the cast down.
            if let friends, !friends.people.isEmpty {
                FriendsRow(friends: friends) { self.page = $0 }.transition(.opacity)
            }
            if let collection {
                CollectionRow(collection: collection, film: details?.id ?? "", zoom: zoom).transition(.opacity)
            }
            if !similar.isEmpty { SimilarRow(cards: similar, title: route.id, zoom: zoom).transition(.opacity) }
            // On a slow server it comes late: here it doesn't push similar titles
            // away from a finger.
            if showsBonus, !bonus.isEmpty { ExtrasRow(cards: bonus).transition(.opacity) }
            if let details, holdsTitles(details) {
                if details.items.isEmpty, !details.rest.isEmpty {
                    if saysRest, !isRefused { WaitsLine(text: details.rest) }
                } else if details.items.isEmpty {
                    Text("Nothing in here yet.")
                        .font(.subheadline)
                        .foregroundStyle(Theme.secondary)
                        .padding(.horizontal, Theme.margin)
                } else {
                    CollectionGrid(details: details, zoom: zoom, isDown: titleGone)
                }
            }
            if let known = facts ?? details?.facts ?? kept?.facts {
                let all = factsWith(facts: known, basedOn: madeFrom, seasonEnds: seasonEnds)
                if !all.isEmpty { FactList(facts: all).transition(.opacity) }
            }
        }
        .overlay {
            if details == nil, local == nil, kept == nil, let problem {
                LoadFailure(title: isDeleted ? "No Longer Downloaded" : "Couldn't Load This Title", message: problem, offersDownloads: app.isCutOff || loading[.title]?.isOffline == true) {
                    loading[.title]?.clear()
                    await load()
                }
                .background(Theme.background)
            }
        }
        .toolbar {
            if let details = shown {
                ToolbarItem(placement: .topBarTrailing) { moreMenu(details) }
            }
        }
        .onChange(of: Stored(key: downloadsKey, changes: downloadsKey == nil && kept == nil ? 0 : app.downloads.changes), initial: true) {
            let (key, number) = (downloadsKey, kept?.season)
            // A film's says how far it is, too.
            if details == nil, route.showsKept || kept != nil {
                var new = isSeen ? nil : app.rust?.downloadedTitle(id: route.id)
                // The episode it was opened for was watched here: on with the show.
                if kept?.openedPlayed == false, new?.openedPlayed == true { (isSeen, new) = (true, nil) }
                // Or it was deleted.
                if new == nil, let key = kept?.key { new = app.rust?.downloadedTitle(id: key) }
                withAnimation(kept == nil && !isDeleted ? nil : Theme.appear) { kept = new }
            }
            guard let key else { return }
            let (new, old) = (app.downloads.show(key), seasons)
            let all = (details?.seasons ?? []).with(new)
            // Undo brings it back as it went.
            let isBack = isDeleted
            isDeleted = new == nil && (isDeleted || local != nil)
            let isFirst = local == nil
            withAnimation(isFirst && !isBack ? nil : Theme.appear) {
                local = new
                if details == nil, isFirst, let new {
                    // At what the page was opened for, or what Play starts.
                    let number = number ?? new.seasons.dropFirst(Int(new.season)).first?.number
                    season = number.flatMap(all.numbered)?.id ?? all.first?.id
                } else {
                    // The last download of a season may be gone.
                    season = all.now(season, in: old) ?? details?.firstSeason ?? all.first?.id
                }
            }
        }
        // Before the page is drawn, so nothing comes in late.
        .onAppear(perform: openWhole)
        .onDisappear { findsTrailer = false }
        .task(id: app.changes) { await load() }
        .background {
            // Each by itself, so one that waits doesn't hold up the others.
            ForEach(Part.allCases, id: \.self) { part in
                Color.clear.keepsTrying(loading[part]?.missed, for: subject) { await load(part) }
            }
        }
        .task(id: Tracked(season: asked, loaded: details?.id, standings: app.tracking.standings, reloads: app.changes)) { await loadTracking() }
        .sheet(item: $rating) { rating in
            RateSheet(title: details?.title ?? route.title, rating: rating, outOfHundred: app.tracking.state?.ratesOutOfHundred == true) { Task { await loadTracking() } }
        }
        .task(id: Rated(loaded: details?.id, standings: tracked?.standings, isCurrent: isCurrent, basedOn: details?.basedOn, reloads: app.changes)) { await loadAverages() }
        .task(id: details == nil) {
            guard details != nil, !showsFacts else { return }
            try? await Task.sleep(for: .milliseconds(800))
            if !Task.isCancelled { showsFacts = true }
        }
        .task(id: File(episode: details?.nextEpisode, reloads: app.changes)) { await loadQuality() }
        .task(id: Dates(show: show, seerr: app.seerr.connected, reloads: loads)) { await loadFacts() }
        .task(id: Ends(show: show, simkl: app.tracking.state?.simkl.connected == true, seerr: app.seerr.connected, reloads: loads)) { await loadSeasonEnd() }
        .task(id: Airs(show: show, episode: details?.nextEpisode, tracks: app.tracking.state?.anilist.connected == true, reloads: loads)) { await loadAiring() }
        .task(id: About(entry: anime?.entry, scope: anime?.scope, answered: isCurrent, standings: app.tracking.standings, reloads: loads)) { await loadFriends() }
        .showsPage($page)
        .editsEntry($edited)
        .sheet(isPresented: $setsSkips) { SkipSheet(series: details?.id ?? route.id, title: details?.title ?? route.title) }
        .sheet(isPresented: $setsDownloads) { ShowDownloadsSheet(key: details?.id ?? route.id, title: details?.title ?? route.title) }
        .onChange(of: matched?.id) { if matched != nil { rematched = true } }
        .onChange(of: details?.isWatched) {
            if let tickedAt, tickedAt.duration(to: .now) < .seconds(5) { movedAt = .now }
            tickedAt = nil
        }
        .sheet(item: $matched) { FixMatchSheet(pick: $0, services: app.tracking.matchedServices) }
        .sheet(item: $asksSeasons) { RequestSheet(pick: $0, isOnPage: true) }
        .sheet(item: $deleted) { ServerDeleteSheet(pick: $0) }
        .sheet(item: $songs) { SongsSheet(pick: $0) }
        .environment(\.deletedEpisode, details?.canDelete == true ? $deleted : nil)
        .onAppear {
            isInFront = true
            leaveIfGone()
        }
        .onDisappear { isInFront = false }
        // Nothing is left to show.
        .onChange(of: app.deletes.gone) { leaveIfGone() }
        .task(id: OnSeerr(title: beside, seerr: app.seerr.state, reloads: loads)) { await loadOnSeerr() }
        .task(id: Beside(title: beside, seerr: app.seerr.connected, wanted: app.seerr.state?.settings.inLibrary, changes: app.seerr.state?.changes, reloads: app.changes)) { await loadBeside() }
    }

    /// The show whose downloads the page has, once it is known.
    private var downloadsKey: String? {
        if route.downloaded { return route.id }
        return show ?? (details == nil && kept?.series == true ? kept?.key : nil)
    }

    private struct Stored: Equatable {
        var key: String?
        var changes: Int
    }

    /// Why the page itself couldn't be loaded.
    private var problem: String? { loading[.title]?.problem }

    /// The server is there and doesn't have the page, so its rest doesn't come.
    private var isRefused: Bool { problem != nil && loading[.title]?.isOffline == false && loading[.title]?.missed == nil }

    /// Try Again on the page's own strip.
    private func retry() async {
        retries += 1
        await load()
    }

    /// What the page loads one by one.
    private enum Part: CaseIterable { case title, tracking, averages, quality, facts, seasonEnd, airing, friends, seasons, similar, collection, bonus }

    /// What those are about.
    private struct Subject: Hashable {
        var season, episode, entry: String?
        var anilist, seerr: Bool
    }

    private var subject: Subject {
        Subject(
            season: asked, episode: details?.nextEpisode, entry: anime?.entry,
            anilist: app.tracking.state?.anilist.connected == true, seerr: app.seerr.connected
        )
    }

    private func load(_ part: Part) async {
        switch part {
        case .title: await load()
        case .tracking: await loadTracking()
        case .averages: await loadAverages()
        case .quality: await loadQuality()
        case .facts: await loadFacts()
        case .seasonEnd: await loadSeasonEnd()
        case .airing: await loadAiring()
        case .friends: await loadFriends()
        case .seasons: await loadOnSeerr()
        case .similar: await loadSimilar()
        case .collection: await loadCollection()
        case .bonus: await loadBonus()
        }
    }

    /// The answer to `ask`, or `nil` if there is none now. Then `part` is
    /// asked for again when it's time.
    private func answer<T>(_ part: Part, _ ask: () async throws -> T) async -> T? {
        var answer: T?
        await loading[part]?.load(app, animation: Theme.move, pictures: false) { _ in try await ask() } show: {
            answer = $0
        } failed: { _ in
            settled.insert(part)
        }
        return answer
    }

    /// What Seerr's answer about the title depends on.
    private struct OnSeerr: Equatable {
        var title: String?
        var seerr: Seerr?
        var reloads: Int
    }

    /// What each part of the page about its files and dates depends on.
    private struct File: Equatable {
        var episode: String?
        var reloads: Int
    }

    private struct Rated: Equatable {
        var loaded: String?
        var standings: [Standing]?
        var isCurrent: Bool
        var basedOn: BasedOn?
        var reloads: Int
    }

    private struct Dates: Equatable {
        var show: String?
        var seerr: Bool
        var reloads: Int
    }

    private struct Ends: Equatable {
        var show: String?
        var simkl, seerr: Bool
        var reloads: Int
    }

    private struct Airs: Equatable {
        var show: String?
        var episode: String?
        var tracks: Bool
        var reloads: Int
    }

    private struct About: Equatable {
        var entry: String?
        var scope: String?
        var answered: Bool
        var standings: Int
        var reloads: Int
    }

    private var show: String? { details.flatMap { $0.kind == "series" ? $0.id : nil } }

    /// Where it stands on AniList, or MyAnimeList without it.
    private var anime: Standing? { tracked?.standings.first { $0.service != "Simkl" && !$0.entry.isEmpty } }

    /// What the rows under the page depend on.
    private struct Beside: Equatable {
        var title: String?
        var seerr: Bool
        var wanted: Bool?
        var changes: UInt32?
        var reloads: Int
    }

    /// The film or show, once the page is there.
    private var beside: String? { details.flatMap { $0.kind == "movie" || $0.kind == "series" ? $0.id : nil } }

    /// What the answer about the services depends on.
    private struct Tracked: Equatable {
        var season: String?
        var loaded: String?
        var standings: Int
        var reloads: Int
    }

    /// The page as the marks that wait make it, but for one just made here.
    private var shown: Details? {
        details.map {
            var new = app.marked($0)
            if saving > 0, marksHere { new.played = $0.played }
            return new
        }
    }

    private func head(_ room: GeometryProxy) -> some View {
        let details = shown
        return VStack(alignment: .leading, spacing: 18) {
            // Home's banner leads to its own picture, not from it to another.
            TitleBackdrop(address: route.picture?.isLarge == true ? nil : backdrop, early: route.picture, room: room)
            VStack(spacing: 18) {
                VStack(spacing: 6) {
                    // At the end of a place as high as any logo, so what is under
                    // it stays where it is when the logo comes in.
                    TitleLogo(title: details?.title ?? kept?.title ?? route.title, address: details == nil ? earlyLogo : details?.logoUrl, isOpen: route.logoIsOpen && awaits)
                        .frame(minHeight: TitleLogo.room.height, alignment: .bottom)
                    // The episode that Play starts, or what is left of a film.
                    let safe = app.look.hideSpoilers
                    let named = details.map { safe ? $0.safeProgressLabel : $0.progressLabel } ?? kept.map { safe ? $0.safeProgressLabel : $0.progressLabel } ?? route.line
                    // Not the server's next one while Play starts another.
                    let label = details.flatMap(goesOnHere) == nil ? named : ""
                    if !label.isEmpty {
                        ZStack {
                            Group {
                                if let left = secondsLeft { EndTime(before: label, secondsLeft: left) } else { Text(label) }
                            }
                            // The old words and the new ones at once can't be read. As a
                            // view of their own, or they would glide in from beside the middle.
                            .id(label)
                            .transition(.identity)
                        }
                        .font(.headline)
                        .foregroundStyle(.white)
                        .onAppear { hadLine = true }
                    } else if hadLine || awaits && (route.keepsLine || (route.progress ?? 0) > 0 || local != nil) {
                        // Its place, so Play doesn't move when it comes. Nor when it
                        // goes: after a mark, what is next may not be known.
                        Text(" ").font(.headline).accessibilityHidden(true)
                    }
                    // One line for what was kept and for the server's word, or both
                    // would show while the one takes the other's place.
                    let meta = details?.meta ?? kept?.meta ?? ""
                    if !meta.isEmpty {
                        VStack(spacing: 2) {
                            let genres = details?.genres ?? kept?.genres ?? ""
                            let facts = genres.isEmpty || !meta.hasSuffix(genres) ? meta : String(meta.dropLast(genres.count))
                            let ends = facts.trimmingCharacters(in: CharacterSet(charactersIn: " ·"))
                            FactsLine(facts: ends, averages: averages, isStale: !isCurrent, basedOn: basedOn, waits: !showsFacts && (details?.kind == "movie" || details?.kind == "series"))
                                // On a line of their own, the scores show as the
                                // genres make room, not under them.
                                .clipped()
                            if facts != meta { Text(genres) }
                        }
                        .font(.subheadline)
                        .foregroundStyle(Theme.secondary)
                        .transition(.opacity)
                    } else if awaits {
                        // Its place, so the page doesn't move when it comes.
                        Text(" \n ").font(.subheadline).accessibilityHidden(true)
                    }
                    let badges = details.map { $0.badges.isEmpty ? quality : $0.badges } ?? kept?.badges ?? []
                    let ends = (details?.progressLabel ?? kept?.progressLabel ?? "").isEmpty ? secondsLeft : nil
                    if !badges.isEmpty || ends != nil {
                        QualityLine(badges: badges, secondsLeft: ends).transition(.opacity)
                    } else if details.map({ $0.nextEpisode != nil && !settled.contains(.quality) }) ?? awaits {
                        // The same for this, which comes last.
                        Text(" ").font(.subheadline).accessibilityHidden(true)
                    }
                }
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
                VStack(spacing: 18) {
                    if problem != nil, details == nil, !isLoading {
                        // Without the server, what is on the iPhone still plays.
                        OnlyDownloadsLine(alignment: .center, retry: retry).padding(.horizontal, -Theme.margin).transition(.opacity)
                    }
                    // All a collection has is in the "…".
                    if details.map(holdsTitles) != true { actions(details) }
                    // It comes late: above, it would push Play away from a finger.
                    if details != nil, isRefused, let problem {
                        StaleStrip(message: problem, retry: retry).padding(.horizontal, -Theme.margin)
                    } else if let details, saysRest, !details.rest.isEmpty, !(holdsTitles(details) && details.items.isEmpty) {
                        WaitsLine(text: details.rest).padding(.horizontal, -Theme.margin).transition(.opacity)
                    }
                    let text = details.map(overview) ?? kept?.overview ?? ""
                    if !text.isEmpty {
                        Overview(text: text).transition(.opacity)
                    } else if awaits {
                        Text(" ").font(.subheadline).lineSpacing(2).lineLimit(3, reservesSpace: true).accessibilityHidden(true)
                    }
                }
            }
            .padding(.horizontal, Theme.margin)
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity)
        }
    }

    /// Only what the card knew is there, with places for the rest.
    private var isLoading: Bool { details == nil && local == nil && kept == nil }

    /// What isn't there waits for the server to be back. Before that is known,
    /// it may only be slow.
    private var saysRest: Bool { app.isCutOff || problem != nil }

    /// What only the server knows has its place, so nothing moves when it comes.
    private var awaits: Bool { isLoading || details == nil && !isAlone }

    /// Hide spoilers, for an episode that was opened and wasn't started.
    private func hides(_ details: Details) -> Bool {
        details.opened.map { app.look.hideSpoilers && !$0.played && details.progress == 0 } ?? false
    }

    /// Of a film, for when it ends: nothing while it can't play.
    private var secondsLeft: Double? {
        guard let id = details?.id ?? kept?.key, !app.waits(id) else { return nil }
        return details == nil ? kept?.secondsLeft : details?.secondsLeft
    }

    /// The show's, also for one of its episodes: that has its own picture in the
    /// row of the season.
    private var backdrop: String? {
        guard let details else { return kept?.backdropUrl ?? local?.backdropUrl ?? kept?.posterUrl }
        return details.backdropUrl ?? details.posterUrl ?? local?.backdropUrl
    }

    /// Before the page is loaded. Asked for here and not as the page opens: the
    /// logo has to be there the first time this is drawn, or it comes in late.
    private var earlyLogo: String? { route.logo ?? app.ahead.logo(route.id) }

    private func overview(_ details: Details) -> String {
        guard let opened = details.opened, !hides(details), !opened.overview.isEmpty else { return details.overview }
        return opened.overview
    }

    /// The server's, and those that only downloads are left of.
    private var seasons: [Season] { (details?.seasons ?? []).with(local) }
    private var hasSeasons: Bool { !seasons.isEmpty }

    /// The season for whoever asks the server about it.
    private var asked: String? {
        guard let details else { return nil }
        return details.seasons.contains { $0.id == season } ? season : details.firstSeason
    }

    /// The seasons that Seerr can get.
    private var request: SeasonRequest? {
        guard let details, let onSeerr, !onSeerr.missing.isEmpty else { return nil }
        return SeasonRequest(label: onSeerr.missing) { manage(onSeerr, details) }
    }

    /// Where it stands on Simkl and AniList.
    @ViewBuilder private func listed(_ details: Details) -> some View {
        // Only Simkl knows about every kind of title. Without an answer from
        // it, there is no telling.
        let onSimkl = app.tracking.state?.simkl.connected == true
        let isUnknown = tracked.map { $0.standings.isEmpty && $0.again == nil } == true && canMatch(details) && onSimkl
        // Its place before that is known, so the others don't move.
        let isComing = tracked == nil && !settled.contains(.tracking) && canMatch(details) && (details.mayStand || onSimkl)
        if tracked?.standings.isEmpty == false || isUnknown || isComing {
            StandingButton(standings: tracked?.standings ?? [], fix: tracked != nil && canMatch(details) && !app.isCutOff ? { matched = MatchPick(id: details.id, title: details.title, season: asked) } : nil, names: textSize.isAccessibilitySize) { entry in
                edited = EntryPick(id: entry, title: details.title)
            } open: { visit($0) }
            // The last season's, until this one's are in.
            .disabled(!isCurrent)
        }
    }

    /// Play, how far it is, and the round buttons for what is used most, as in
    /// Infuse. The rest is in the "…" of the bar.
    /// Without `details`, Play works already if the card said it can.
    private func actions(_ details: Details?) -> some View {
        VStack(spacing: 14) {
            let start = start(details)
            // Not known yet if it can: only its place.
            if start != nil || details == nil && awaits {
                Button {
                    // The second of two taps on the tick, not one on Play.
                    if let movedAt, movedAt.duration(to: .now) < .seconds(0.6) { return }
                    if let start { app.play(start.id) }
                } label: {
                    PlayLabel(title: start?.label ?? "Play", progress: start?.progress ?? 0).contentTransition(.opacity)
                }
                .buttonStyle(PlayButtonStyle())
                // Otherwise a new "Resume" stands where the button is going, half out of it.
                .geometryGroup()
                .disabled(start.map { app.waits($0.id) } ?? false)
                .opacity(start == nil ? 0 : 1)
                .allowsHitTesting(start != nil)
                .accessibilityHidden(start == nil)
            }
            if let details, !details.rewatchLabel.isEmpty {
                Label(details.rewatchLabel, systemImage: "repeat")
                    .font(.footnote.weight(.semibold))
                    .contentTransition(Theme.numberChange())
                    .transition(.opacity)
            }
            if details != nil || awaits {
                HStack(spacing: 10) {
                    if let details {
                        tools(details).transition(.opacity)
                    } else {
                        tool("", "checkmark", on: false) {}.hidden()
                    }
                }
                .symbolButtons()
                // The same for a new star.
                .geometryGroup()
            }
            if let versions = details?.versions { VersionMenu(versions: versions, pick: pickVersion).disabled(app.isCutOff).transition(.opacity) }
            // A show's are said over its downloads.
            if let details, details.kind == "movie", let newer = app.downloads.page?.marks[details.id]?.newer, !newer.isEmpty {
                NewerMenu(text: newer, ids: [details.id]).transition(.opacity)
            }
        }
        // Narrower than the page, as in Infuse.
        .frame(maxWidth: 320)
        .frame(maxWidth: .infinity)
    }

    /// A show's episode is named over it already.
    private func playLabel(_ label: String, series: Bool, line: String) -> String {
        guard series, !line.isEmpty else { return label }
        return label.hasPrefix("Resume") ? "Resume" : "Play"
    }

    /// Without the server a show goes on with the next episode that is here,
    /// which Play then names.
    private func goesOnHere(_ details: Details) -> (id: String, label: String)? {
        guard app.isCutOff, details.kind == "series", details.opened == nil, let next = details.nextEpisode, app.waits(next),
              let local, let here = local.card.playId else { return nil }
        return (here, local.card.playLabel)
    }

    /// What Play starts, says and how far that is, as far as it's known. What
    /// is on the iPhone plays without the server.
    private func start(_ details: Details?) -> (id: String, label: String, progress: Float)? {
        if let details {
            guard details.canPlay else { return nil }
            if let here = goesOnHere(details) { return (here.id, here.label, 0) }
            return (details.opened?.id ?? (app.isCutOff ? details.nextEpisode : nil) ?? details.id, playLabel(details.playLabel, series: details.kind == "series", line: details.progressLabel), details.progress)
        }
        if let kept, let id = kept.opened ?? (kept.series ? local?.card.playId : kept.key) {
            return (id, playLabel(kept.playLabel, series: kept.series, line: kept.progressLabel), kept.progress)
        }
        if let local {
            guard let id = local.card.playId else { return nil }
            return (id, local.card.playLabel, 0)
        }
        guard kept == nil, let progress = route.progress else { return nil }
        return (route.id, progress > 0 ? "Resume" : "Play", progress)
    }

    @ViewBuilder private func tools(_ details: Details) -> some View {
        if details.kind == "series", details.toMark.count > 1 {
            let watched = details.isWatched
            // Specials can be left when everything else is watched.
            let all = details.toMark.allSatisfy(\.played)
            Menu {
                Section {
                    if details.toMark.count(where: { $0.number != 0 }) > 1 {
                        Button {
                            tickedAt = .now
                            Task { await app.markSeasons(of: details.id, !watched) }
                        } label: {
                            Text("All Seasons")
                            if watched, !all { Text("Watched") }
                        }
                    }
                    ForEach(details.toMark, id: \.id) { one in
                        Button {
                            tickedAt = .now
                            Task { await app.markSeason(one.id, of: details.id, !one.played) }
                        } label: {
                            Text(one.name)
                            // Said once over them when it is all of them.
                            if !all {
                                Text(one.played ? "Watched" : one.unplayed > 0 ? "\(one.unplayed) left" : "")
                            }
                        }
                    }
                } header: {
                    if all { Text("Mark Unwatched") }
                }
            } label: {
                ToolSymbol(name: watched ? "Watched" : "Mark Watched", symbol: "checkmark", on: watched)
            }
            // As the seasons run, also when it opens upwards.
            .menuOrder(.fixed)
            .sensoryFeedback(.selection, trigger: watched)
            .accessibilityAddTraits(watched ? .isSelected : [])
        } else {
            tool(details.played ? "Watched" : "Mark Watched", "checkmark", on: details.played) {
                let played = !details.played
                if let question = AppModel.question(id: details.id, kind: details.kind, played: played, started: details.canRestart) {
                    app.question = question
                } else if details.kind == "series" {
                    tickedAt = .now
                    Task { await app.markEpisodes(of: details.id, played) }
                } else {
                    setPlayed(played)
                }
            }
        }
        if details.kind == "movie" || details.kind == "series" { DownloadButton(title: details) }
        listed(details)
        let place = tracked?.rating
        // Its place before that is known, so the others don't move, and one
        // button for both, or the star would fade out and in again.
        if place != nil || tracked == nil && !settled.contains(.tracking) && canMatch(details) && details.mayStand {
            let score = place?.shownScore(outOfHundred: app.tracking.state?.ratesOutOfHundred == true)
            tool(score.map { "Rated \($0)" } ?? "Rate", score == nil ? "star" : "star.fill", on: score != nil, clicks: false) { if isCurrent { rating = place } }
                .disabled(place == nil || !isCurrent)
        }
    }

    /// `clicks`: `on` only changes by a tap, and not because it was loaded.
    private func tool(_ name: String, _ symbol: String, on: Bool, clicks: Bool = true, action: @escaping () -> Void) -> some View {
        Button(action: action) { ToolSymbol(name: name, symbol: symbol, on: on) }
            .sensoryFeedback(.selection, trigger: on) { _, _ in clicks }
            .accessibilityAddTraits(on ? .isSelected : [])
    }

    /// A collection or a folder, which isn't watched itself.
    private func holdsTitles(_ details: Details) -> Bool { details.kind == "collection" || details.kind == "folder" }

    /// The services leave a completed film alone unless told.
    private func rewatchesFilm(_ details: Details) -> Bool { details.kind == "movie" && details.played && tracked?.filmAgain == true }

    /// The "…" of the bar: what is needed now and then.
    private func moreMenu(_ details: Details) -> some View {
        Menu("More", systemImage: "ellipsis") {
            if details.canRestart {
                FromStartButton(id: details.id)
            } else if rewatchesFilm(details) {
                Button("Rewatch", systemImage: "repeat") { app.rewatchFilm(details.id) }.offInMenu(app.waits(details.id))
            } else if details.kind == "series", details.rewatch.count > 1 {
                Menu("Rewatch", systemImage: "repeat") {
                    ForEach(details.rewatch, id: \.season) { choice in
                        Button { rewatch(details, choice) } label: {
                            Text(choice.name)
                            if !choice.detail.isEmpty { Text(choice.detail) }
                        }
                    }
                }
                .menuOrder(.fixed)
                .offInMenu(app.isCutOff)
            } else if details.kind == "series", let all = details.rewatch.first {
                Button("Rewatch", systemImage: "repeat") { rewatch(details, all) }.offInMenu(app.isCutOff)
            }
            Section {
                FavouriteButton(isFavourite: details.favourite) { setFavourite(!details.favourite) }
                if let trailer = details.trailer {
                    Button("Trailer", systemImage: "movieclapper") { watch(trailer, of: details) }.offInMenu(findsTrailer || (trailer == .file ? app.isCutOff : !app.reach.online))
                }
            }
            if details.kind == "series" {
                Section {
                    Button("Skip Settings", systemImage: "forward.end") { setsSkips = true }
                    Button("Download Settings", systemImage: "slider.horizontal.3") { setsDownloads = true }
                }
            }
            Section {
                if canMatch(details) {
                    Button("Fix Match", systemImage: "magnifyingglass") { matched = MatchPick(id: details.id, title: details.title, season: asked) }
                        .offInMenu(app.isCutOff)
                }
                if let onSeerr {
                    Button { manage(onSeerr, details) } label: {
                        Label("Manage on Seerr", systemImage: "tray.full")
                        if !onSeerr.waiting.isEmpty { Text(onSeerr.waiting) }
                    }
                    .offInMenu(app.lacksSeerr)
                }
                if hasSongs(details) {
                    SongsButton { songs = SongsPick(of: .title(id: details.id, season: asked), title: details.title) }
                        .offInMenu(app.isCutOff)
                }
                openIn
            }
            if details.canDelete {
                Section {
                    DeleteButton("Delete from Server…", symbol: ServerDeletePick.symbol) { deleted = ServerDeletePick(id: details.id, isShow: show != nil) }
                        .disabled(app.isCutOff)
                }
            }
        }
        .menuOrder(.fixed)
        .tint(.primary)
    }

    /// It is on one of the lists that only have anime, too.
    private func hasSongs(_ details: Details) -> Bool {
        details.hasSongs || tracked?.standings.contains { !$0.url.isEmpty && ($0.service == "AniList" || $0.service == "MyAnimeList") } == true
    }

    private var openIn: some View {
        let pages = (tracked?.standings ?? []).compactMap { one in WebPage(one.url).map { (service: one.service, page: $0) } }
        return OpenInMenu(pages: pages, fit: pagesFit, visit: visit, onSeerr: onSeerr.map { one in { visit(one) } })
    }

    /// Not the last season's, or those of a match that was corrected since.
    private var pagesFit: Bool { isCurrent && !(rematched && trackedAt != app.tracking.standings) }

    private func visit(_ shown: WebPage) {
        app.tracking.opened(shown)
        page = shown
    }

    private func visit(_ found: LibraryOnSeerr) {
        Task { if let shown = await app.seerr.page(of: found.id), isInFront { page = shown } }
    }

    private func manage(_ found: LibraryOnSeerr, _ details: Details) {
        asksSeasons = SeerrPick(id: found.id, title: details.title, isInLibrary: true)
    }

    // MARK: Changes

    private func pickVersion(_ version: Version, of versions: Versions) {
        guard let at = versions.files.firstIndex(of: version), details?.versions == versions else { return }
        details?.versions?.chosen = UInt32(at)
        Task {
            // Its quality, facts and resume point come with the page.
            if await !app.pickVersion(version, of: versions) { await load() }
        }
    }

    private func watch(_ trailer: Trailer, of title: Details) {
        switch trailer {
        case let .link(url): page = WebPage(url, isTrailer: true)
        case .file:
            guard let rust = app.rust else { return }
            findsTrailer = true
            Task {
                do {
                    let video = try await rust.trailerFile(id: title.id)
                    // The page may be gone by now.
                    guard findsTrailer else { return }
                    if let video { app.play(video, fromStart: true) } else { app.toasts.say("The trailer is no longer on the server.", error: true) }
                } catch {
                    if findsTrailer { app.toasts.say(AppModel.message(of: error), error: true) }
                }
                findsTrailer = false
            }
        }
    }

    private func rewatch(_ show: Details, _ choice: RewatchChoice) {
        // One tap is enough. If it fails, the button comes back.
        withAnimation(Theme.appear) { details?.rewatch = [] }
        Task {
            if await !app.rewatch(show.id, title: show.title, choice), details?.id == show.id {
                withAnimation(Theme.appear) { details?.rewatch = show.rewatch }
            }
        }
    }

    /// Shows at once; a failure puts it back and says so.
    private func setPlayed(_ played: Bool) {
        guard let id = details?.id else { return }
        marksHere = true
        withAnimation(Theme.appear) { details?.played = played }
        saving += 1
        Task {
            if await app.setPlayed(id, played) { confirmed?.played = played }
            settle()
        }
    }

    private func setFavourite(_ favourite: Bool) {
        guard let id = details?.id else { return }
        withAnimation(Theme.appear) { details?.favourite = favourite }
        saving += 1
        Task {
            if await app.setFavourite(id, favourite) { confirmed?.favourite = favourite }
            settle()
        }
    }

    /// Once the last change is through, shows what the server really has.
    private func settle() {
        saving -= 1
        guard saving == 0 else { return }
        marksHere = false
        guard let confirmed else { return }
        details?.played = confirmed.played
        details?.favourite = confirmed.favourite
    }

    private func canMatch(_ details: Details) -> Bool {
        app.tracking.connected && (details.kind == "movie" || details.kind == "series" && asked != nil)
    }

    /// What is known about the services is about the season that is picked.
    private var isCurrent: Bool { trackedSeason == asked }

    private func loadTracking() async {
        guard let rust = app.rust, let details, details.kind == "movie" || details.kind == "series" else { return }
        guard app.tracking.connected else {
            withAnimation(Theme.appear) { tracked = nil }
            loading[.tracking]?.clear()
            return
        }
        let (wanted, at) = (asked, app.tracking.standings)
        let shown = isCurrent && !rematched ? tracked?.standings ?? [] : []
        let new = await answer(.tracking) { try await rust.titleTracking(id: details.id, season: wanted, shown: shown) }
        // Without an answer, what was known stays, if it's about this season.
        guard !Task.isCancelled, wanted == asked, new != nil || !isCurrent else { return }
        // One of the services may not have answered.
        if let new { loading[.tracking]?.misses(new.again) }
        withAnimation(Theme.move) {
            settled.insert(.tracking)
            tracked = new
            rematched = matched != nil
            trackedSeason = asked
            trackedAt = at
        }
    }

    /// Waits while the top is scrolled away: what arrives there would push
    /// down what is being read.
    private func topShows() async {
        while titleGone, !Task.isCancelled { try? await Task.sleep(for: .milliseconds(200)) }
    }

    private func loadAverages() async {
        // Without an answer, what was known stays.
        guard let rust = app.rust, let tracked else {
            if isCurrent || !app.tracking.connected {
                loading[.averages]?.clear()
                await show([], isLast: details != nil && !app.tracking.connected)
            }
            return
        }
        guard isCurrent else { return }
        let entry = tracked.standings.first { $0.service == "Simkl" }?.entry ?? ""
        let there = tracked.standings.filter { !$0.average.isEmpty }.map { FactsLine.Average(service: $0.service, score: $0.average) }
        let onSimklNow = entry == simklRated ? averages : []
        await show(there + onSimklNow.filter { $0.service == "Simkl" }, isLast: entry.isEmpty || entry == simklRated)
        guard !Task.isCancelled else { return }
        guard !entry.isEmpty else {
            loading[.averages]?.clear()
            return
        }
        guard let onSimkl = await answer(.averages, { try await rust.simklAverage(entry: entry) }) else {
            // Without it, the rest needn't wait any longer.
            if !Task.isCancelled { showsFacts = true }
            return
        }
        simklRated = entry
        await show(there + (onSimkl.map { [FactsLine.Average(service: "Simkl", score: $0)] } ?? []), isLast: true)
    }

    /// What it was made from. AniList knows more of it than the server.
    private var madeFrom: BasedOn? { tracked?.standings.lazy.compactMap(\.basedOn).first ?? details?.basedOn }

    /// `isLast`: no more of them are on their way.
    private func show(_ new: [FactsLine.Average], isLast: Bool) async {
        let made = madeFrom
        guard new != averages || made != basedOn || isLast && !showsFacts else { return }
        await topShows()
        guard !Task.isCancelled else { return }
        withAnimation(Theme.move) {
            (averages, basedOn) = (new, made)
            if isLast { showsFacts = true }
        }
    }

    private func loadQuality() async {
        guard let rust = app.rust, let details, details.badges.isEmpty, let episode = details.nextEpisode else { return }
        // Without an answer, what was known stays.
        guard let new = await answer(.quality, { try await rust.quality(episode: episode) }) else { return }
        if new != quality { await topShows() }
        guard !Task.isCancelled else { return }
        withAnimation(Theme.move) {
            settled.insert(.quality)
            quality = new
        }
    }

    private func loadFacts() async {
        guard let rust = app.rust, let show else { return }
        guard app.seerr.connected else {
            withAnimation(Theme.move) { facts = nil }
            loading[.facts]?.clear()
            return
        }
        guard let new = await answer(.facts, { try await rust.showFacts(id: show) }) else { return }
        withAnimation(Theme.move) { facts = new }
    }

    private func loadSeasonEnd() async {
        guard let rust = app.rust, let show else { return }
        guard app.tracking.state?.simkl.connected == true else {
            withAnimation(Theme.move) { seasonEnds = nil }
            loading[.seasonEnd]?.clear()
            return
        }
        guard let new = await answer(.seasonEnd, { try await rust.seasonEnd(show: show) }), !Task.isCancelled else { return }
        withAnimation(Theme.move) { seasonEnds = new }
    }

    private func loadAiring() async {
        guard let rust = app.rust, let show else { return }
        guard app.tracking.state?.anilist.connected == true else {
            withAnimation(Theme.move) { airing = nil }
            loading[.airing]?.clear()
            return
        }
        // Without an answer, what was there stays.
        guard let new = await answer(.airing, { try await rust.nextAiring(show: show, episode: details?.nextEpisode) }) else { return }
        if (new == nil) != (airing == nil) { await topShows() }
        guard !Task.isCancelled else { return }
        withAnimation(Theme.move) { airing = new }
    }

    private func leaveIfGone() {
        if isInFront, let details, app.deletes.gone.contains(details.id) { dismiss() }
    }

    private func loadFriends() async {
        // What is known about the services may still be about another season.
        guard let rust = app.rust, isCurrent else { return }
        guard let entry = anime?.entry, let scope = anime?.scope else {
            // AniList may just not have answered this time.
            if asked != friendsSeason || app.tracking.state?.anilist.connected != true {
                withAnimation(Theme.appear) { friends = nil }
            }
            loading[.friends]?.clear()
            return
        }
        if entry != friendsEntry { withAnimation(Theme.appear) { friends = nil } }
        friendsEntry = entry
        friendsSeason = asked
        let shown = friends?.people.map(\.name) ?? []
        guard let new = await answer(.friends, { try await rust.friends(entry: entry, scope: scope, shown: shown) }) else { return }
        withAnimation(Theme.move) { friends = new }
    }

    private func loadOnSeerr() async {
        guard let rust = app.rust, let title = beside else { return }
        var new: LibraryOnSeerr?
        if app.seerr.connected {
            // Without an answer, what was there stays.
            guard let found = await answer(.seasons, { try await rust.libraryOnSeerr(itemId: title) }) else { return }
            new = found
        } else {
            loading[.seasons]?.clear()
        }
        // In the menu of the season it moves nothing.
        if !hasSeasons, (new?.missing ?? "").isEmpty != (onSeerr?.missing ?? "").isEmpty { await topShows() }
        guard !Task.isCancelled else { return }
        withAnimation(Theme.move) { onSeerr = new }
    }

    /// Either can be missing without a word: the page is whole without them.
    private func loadBeside() async {
        async let films: Void = loadCollection()
        async let extras: Void = loadBonus()
        await loadSimilar()
        await films
        // Before the title is there, nothing was asked. Another try goes on by itself.
        if beside != nil, !Task.isCancelled { withAnimation(Theme.move) { showsBonus = true } }
        await extras
    }

    private func loadSimilar() async {
        guard let rust = app.rust, let title = beside else { return }
        guard let new = await answer(.similar, { try await rust.similar(id: title, shown: similar.map(\.id)) }) else { return }
        withAnimation(Theme.move) { similar = new }
    }

    private func loadCollection() async {
        guard let rust = app.rust, let film = beside, details?.kind == "movie" else { return }
        // Without an answer, what was there stays.
        guard let new = await answer(.collection, { try await rust.filmCollection(id: film) }) else { return }
        loading[.collection]?.misses(new?.again)
        withAnimation(Theme.move) { collection = new }
    }

    private func loadBonus() async {
        guard let rust = app.rust, let title = beside else { return }
        // Without an answer, what was there stays.
        guard let new = await answer(.bonus, { try await rust.titleExtras(id: title, shown: bonus) }) else { return }
        loading[.bonus]?.misses(new?.again)
        withAnimation(Theme.move) { bonus = new?.cards ?? [] }
    }

    /// Shows at once what was asked for before the page opened.
    private func openWhole() {
        if details == nil, app.rust?.serverIsAway() == true { isAlone = true }
        guard details == nil, !route.downloaded, let kept = app.ahead.page(route.id) else { return }
        aheadAt = app.changes
        season = kept.firstSeason
        confirmed = kept
        details = kept
    }

    private func load() async {
        guard let rust = app.rust, let loading = loading[.title] else { return }
        let asked = isSeen ? details?.id ?? kept?.key ?? route.id : route.id
        let key = app.ahead.key(asked)
        // An answer that it isn't there can take long.
        if rust.serverIsAway() {
            if details == nil { await standIn(asked, rust) } else { await goOn(rust) }
        }
        let silent = details == nil ? app.whenSilent { await standIn(asked, rust) } : nil
        defer { silent?.cancel() }
        await loading.load(app, animation: Theme.move) { rust in
            var new: Details
            do {
                if details == nil, let coming = try await app.ahead.coming(asked) {
                    new = coming
                } else {
                    new = try await rust.details(id: asked)
                }
            } catch {
                if error.isOffline {
                    await remember(asked, rust)
                    await goOn(rust)
                }
                throw error
            }
            app.ahead.keep(new, for: key)
            try Task.checkCancellation()
            if aheadAt != app.changes, let opened = details?.opened, !opened.played, new.opened?.played == true {
                // The episode it was opened for was watched here: on with the show.
                isSeen = true
                new = try await rust.details(id: new.id)
            }
            return new
        } show: { answer in
            var new = answer
            confirmed = new
            if saving > 0, let details {
                new.played = details.played
                new.favourite = details.favourite
            }
            // With the details, so what depends on both loads once. What the
            // page opened with had it load already.
            if aheadAt != app.changes { loads += 1 }
            // A reload keeps the season that was picked. The one the page
            // opened at by itself may be over by now.
            let isPicked = aheadAt == nil || season != details?.firstSeason
            season = isPicked ? new.seasons.with(local).now(season, in: seasons) ?? new.firstSeason : new.firstSeason
            aheadAt = nil
            details = new
            app.deletes.isBack(new.id)
            // Its facts can be read already.
            if kept?.meta.isEmpty == false { showsFacts = true }
            // What was downloaded only stood in for it.
            kept = nil
        } failed: { error in
            isAlone = true
            if details == nil, kept == nil, error.isOffline { kept = rust.downloadedTitle(id: route.id) }
        }
    }

    /// Shows what is known of the title until the server answers.
    private func standIn(_ id: String, _ rust: Kuragari) async {
        await remember(id, rust)
        // Only now: the page would move twice if this showed for a moment.
        guard !Task.isCancelled, details == nil else { return }
        withAnimation(Theme.appear) {
            isAlone = true
            if kept == nil { kept = rust.downloadedTitle(id: route.id) }
        }
    }

    /// A mark that waits for the server can change which episode of the show is
    /// next: takes that one from what is known, and leaves the rest as it is.
    private func goOn(_ rust: Kuragari) async {
        guard let show = details, show.kind == "series", show.opened == nil, let known = await rust.rememberedDetails(id: show.id) else { return }
        guard !Task.isCancelled, known.opened == nil, known.nextEpisode != nil, var new = details, new.id == known.id, new.opened == nil,
              new.nextEpisode != known.nextEpisode else { return }
        (new.nextEpisode, new.nextCode, new.playLabel, new.canPlay, new.canRestart) = (known.nextEpisode, known.nextCode, known.playLabel, known.canPlay, known.canRestart)
        (new.progress, new.progressLabel, new.safeProgressLabel) = (known.progress, known.progressLabel, known.safeProgressLabel)
        (new.badges, new.versions) = (known.badges, known.versions)
        withAnimation(Theme.appear) { details = new }
    }

    /// Without the server, the page as it was when it said something last. What
    /// is kept with the downloads counts more than what only lists told.
    private func remember(_ id: String, _ rust: Kuragari) async {
        guard details == nil, !route.downloaded, let known = await rust.rememberedDetails(id: id) else { return }
        if !known.rest.isEmpty, kept ?? rust.downloadedTitle(id: id) != nil { return }
        // Its episodes come with it, or those that are downloaded would stand
        // there alone for a moment.
        if let first = known.seasons.with(local).now(season, in: seasons) ?? known.firstSeason, app.ahead.episodes(of: first) == nil {
            let key = app.ahead.key(first)
            if let list = await rust.rememberedEpisodes(seriesId: known.id, seasonId: first) { app.ahead.keep(list, for: key) }
        }
        guard !Task.isCancelled, details == nil else { return }
        withAnimation(Theme.appear) {
            isAlone = true
            season = known.seasons.with(local).now(season, in: seasons) ?? known.firstSeason
            (confirmed, details, kept) = (known, known, nil)
        }
    }
}

extension View {
    /// Nothing behind the bar's buttons but the page.
    @ViewBuilder func plainTopBar(_ plain: Bool) -> some View {
        if #available(iOS 26, *) {
            scrollEdgeEffectHidden(plain, for: .top)
        } else {
            toolbarBackgroundVisibility(plain ? .hidden : .automatic, for: .navigationBar)
        }
    }
}

/// The title as the picture it's known by, or in words. One that is in memory is
/// there from the start, and another fades in where nothing stood before.
struct TitleLogo: View {
    let title: String
    let address: String?
    /// Whether there is a picture isn't known yet.
    var isOpen = false

    @Environment(AppModel.self) private var app
    @Environment(\.displayScale) private var scale
    @State private var picture: UIImage?
    /// The words show, and stay until the picture is there: it took too long or
    /// couldn't be loaded, or there seemed to be none.
    @State private var saysWords = false
    @State private var tries = 0

    private struct Wanted: Equatable {
        var address: String?
        var tries: Int
    }

    static let room = CGSize(width: 280, height: 110)
    static func pixels(_ scale: CGFloat) -> Int { Int(room.width * scale) }
    private var pixels: Int { Self.pixels(scale) }

    private var image: UIImage? { picture ?? address.flatMap { ArtworkLoader.shared.ready($0, pixels: pixels) } }
    /// The words would only show for a moment before the picture.
    private var waits: Bool { image == nil && (address != nil || isOpen) && !saysWords }

    var body: some View {
        ZStack(alignment: .bottom) {
            if let picture = image {
                Image(uiImage: picture)
                    .resizable()
                    .scaledToFit()
                    .frame(maxWidth: Self.room.width, maxHeight: Self.room.height)
                    // A dark one on a dark picture, and a light one on a bright one.
                    .shadow(color: .white.opacity(0.25), radius: 6)
                    .shadow(color: .black.opacity(0.5), radius: 12)
                    // Once the words are gone: both at once can't be read.
                    .transition(.opacity.animation(Theme.appear.delay(saysWords ? 0.12 : 0)))
            } else {
                Text(title)
                    .font(.largeTitle.bold())
                    .foregroundStyle(.white)
                    .minimumScaleFactor(0.7)
                    .lineLimit(4)
                    .opacity(waits ? 0 : 1)
                    .animation(Theme.appear, value: waits)
                    .transition(.opacity.animation(.easeOut(duration: 0.12)))
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(title)
        .accessibilityAddTraits(.isHeader)
        .onChange(of: app.reloads) {
            // The page was loaded again: maybe the server has it now.
            if address != nil, picture == nil { tries += 1 }
        }
        .task(id: Wanted(address: address, tries: tries)) {
            guard let address else { return picture = nil }
            let new = await ArtworkLoader.shared.image(address, pixels: pixels)
            guard !Task.isCancelled else { return }
            withAnimation(Theme.appear) { picture = new }
            if new == nil { saysWords = true }
        }
        .task(id: waits) {
            // On a slow line or without the server the title isn't left out for long.
            if waits { try? await Task.sleep(for: .milliseconds(700)) }
            if !Task.isCancelled, image == nil { saysWords = true }
        }
    }
}

private extension Details {
    /// The seasons that can be marked.
    var toMark: [Season] { seasons.filter { !$0.empty } }

    /// What the tick says. With more seasons, Specials aside.
    var isWatched: Bool {
        guard kind == "series", toMark.count > 1 else { return played }
        let regular = toMark.filter { $0.number != 0 }
        return (regular.isEmpty ? toMark : regular).allSatisfy(\.played)
    }
}

/// In one of the buttons below Play.
struct ToolSymbol: View {
    let name: String
    let symbol: String
    var on = false

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Label {
            Text(name)
        } icon: {
            Group {
                if symbol == "checkmark" { tick } else { Image(systemName: symbol).foregroundStyle(on ? Theme.accent : Theme.text) }
            }
                .fontWeight(.semibold)
                .contentTransition(Theme.symbolChange)
                // All the same size, whatever symbol is in them.
                .frame(maxWidth: .infinity, minHeight: 30)
                // A checkmark says "selected" by itself. Only the button knows.
                .accessibilityRemoveTraits(.isSelected)
        }
        .labelStyle(.iconOnly)
    }

    /// Switched on, it draws itself in the accent. Off, it is whole at once.
    private var tick: some View {
        ZStack {
            Image(systemName: symbol).foregroundStyle(Theme.text).opacity(on ? 0 : 1).animation(nil, value: on)
            Image(systemName: symbol)
                .foregroundStyle(Theme.accent)
                .modifier(Reveal(part: on ? 1 : 0))
                .animation(on && !reduceMotion ? Theme.draw : nil, value: on)
        }
    }
}

/// The description, cut to a few lines until it's tapped.
struct Overview: View {
    let text: String

    @State private var whole = false
    @State private var shortHeight = 0.0
    @State private var fullHeight = 0.0

    /// Where the text fades before "MORE".
    private let fade = 28.0

    private var isCut: Bool { fullHeight > shortHeight + 1 }

    var body: some View {
        Button { withAnimation(Theme.move) { whole.toggle() } } label: {
            Text(text)
                .lineLimit(whole ? nil : 3)
                .lineSpacing(2)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background { if !whole { height($shortHeight) } }
                .background {
                    // The same text uncut, only to measure it.
                    Text(text)
                        .lineSpacing(2)
                        .fixedSize(horizontal: false, vertical: true)
                        .background { height($fullHeight) }
                        .hidden()
                        .accessibilityHidden(true)
                }
                .foregroundStyle(Theme.text)
                // At the end of its last line, as in the App Store and TV. The
                // text makes room for it, on whatever ground it is.
                .mask {
                    Rectangle()
                        .overlay(alignment: .bottomTrailing) {
                            if isCut, !whole {
                                more.hidden().background {
                                    HStack(spacing: 0) {
                                        LinearGradient(colors: [.clear, .black], startPoint: .leading, endPoint: .trailing).frame(width: fade)
                                        Color.black
                                    }
                                    .compositingGroup()
                                    .blendMode(.destinationOut)
                                }
                            }
                        }
                        .compositingGroup()
                }
                .overlay(alignment: .bottomTrailing) { if isCut, !whole { more } }
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .font(.subheadline)
        .allowsHitTesting(isCut)
        .accessibilityLabel(text)
        .accessibilityRemoveTraits(.isButton)
    }

    private var more: some View {
        // As high as the line it ends, so nothing of that shows above it.
        ZStack(alignment: Alignment(horizontal: .trailing, vertical: .firstTextBaseline)) {
            Text(" ").accessibilityHidden(true)
            Text("MORE").font(.footnote.weight(.semibold)).foregroundStyle(Theme.secondary)
        }
        .padding(.leading, fade)
    }

    private func height(_ value: Binding<Double>) -> some View {
        Color.clear.onGeometryChange(for: Double.self) { $0.size.height } action: { value.wrappedValue = $0 }
    }
}
