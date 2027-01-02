import KuragariKit

/// An episode of a season: one that the server lists, one that is downloaded,
/// or both.
nonisolated struct ShownEpisode: Equatable {
    var episode: Episode
    /// The server doesn't have it, or can't say: only its download plays.
    var isOnlyHere = false
    /// One before it, also in an earlier season, still is to be watched.
    var left: Bool

    var id: String { episode.id }

    /// The server lists it without having the file.
    var isMissing: Bool { episode.missing || isOnlyHere }

    var isFiller: Bool { episode.filler == "Filler" }

    /// `mark`: `nil` if it isn't downloaded.
    func plays(_ mark: DownloadMark?) -> Bool { mark?.isHere == true || !isMissing }
}

nonisolated extension Season {
    /// Of one that only downloads are left of, for which the server has no id.
    static let here = "here:"

    var isOnlyHere: Bool { id.hasPrefix(Self.here) }

    init(_ downloaded: DownloadedSeason) {
        self.init(id: "\(Self.here)\(downloaded.number)", name: downloaded.name, number: downloaded.number, played: false, unplayed: 0, behind: false)
    }
}

nonisolated extension [Season] {
    /// The one that downloads count as `number`. They have 0 for one without a
    /// number too.
    func numbered(_ number: Int32) -> Season? {
        first { $0.number == number } ?? (number == 0 ? first { $0.number == nil } : nil)
    }

    /// With those that only downloads are left of.
    func with(_ show: DownloadedShow?) -> [Season] {
        var all = self
        for one in show?.seasons ?? [] where numbered(one.number) == nil {
            let next = one.number == 0 ? nil : all.firstIndex { ($0.number ?? 0) > one.number }
            all.insert(Season(one), at: next ?? all.endIndex)
        }
        return all
    }

    /// The season `id` of `old`, which can have another id here: the server's
    /// in place of the download's, or the other way round.
    func now(_ id: String?, in old: [Season]) -> String? {
        if contains(where: { $0.id == id }) { return id }
        return old.first { $0.id == id }.flatMap { numbered($0.number ?? 0)?.id }
    }
}

nonisolated extension DownloadedShow {
    /// What is downloaded of `season`, one of `seasons`.
    func season(_ season: String, of seasons: [Season]) -> DownloadedSeason? {
        self.seasons.first { seasons.numbered($0.number)?.id == season }
    }
}

nonisolated extension [ShownEpisode] {
    /// What the server lists of a season, with the downloads that it no longer
    /// has where their number puts them.
    init(_ list: [Episode], in season: String, of seasons: [Season], with show: DownloadedShow?) {
        let here = show?.season(season, of: seasons)
        let own = Dictionary((here?.episodes ?? []).map { ($0.id, $0) }) { first, _ in first }
        self = list.map { episode in
            var one = episode
            // The server hasn't heard yet what was watched without it.
            if let mine = own[one.id], mine.mark.unsynced { (one.progress, one.started, one.played) = (mine.watched, mine.started, mine.played) }
            return ShownEpisode(episode: one, left: one.isBehind(in: season, of: seasons))
        }
        let listed = Set(list.map(\.id))
        for one in here.map({ [ShownEpisode]($0, of: show) }) ?? [] where !listed.contains(one.id) {
            let place = one.episode.place.flatMap { place in firstIndex { !$0.episode.apart && ($0.episode.place ?? 0) > place } }
            insert(one, at: place ?? endIndex)
        }
    }

    /// Only what is downloaded of a season.
    init(_ season: DownloadedSeason, of show: DownloadedShow?) {
        self = season.episodes.map { ShownEpisode(episode: $0.asEpisode, isOnlyHere: true, left: $0.behind && show?.marksTogether == true) }
    }

    /// The downloaded one to watch next, rather one that is all here.
    func nextDownloaded(of show: DownloadedShow?, _ marks: [String: DownloadMark]) -> String? {
        let left = filter { !$0.episode.played && marks[$0.id] != nil }
        return (left.first { $0.id == show?.card.playId } ?? left.first { marks[$0.id]?.isHere == true } ?? left.first)?.id
    }
}

private nonisolated extension Episode {
    /// 3 for "E3".
    var place: Int? { Int(number.drop { !$0.isNumber }.prefix(while: \.isNumber)) }
}

private nonisolated extension DownloadedEpisode {
    /// As in a list of the server's.
    var asEpisode: Episode {
        Episode(
            id: id, number: number, title: title, safeTitle: safeTitle, overview: overview, runtime: runtime, filler: filler, imageUrl: imageUrl,
            progress: watched, started: started, played: played, behind: behind, apart: false, missing: false
        )
    }
}

nonisolated extension Episode {
    /// One before it, also in an earlier season, still is to be watched.
    func isBehind(in season: String, of seasons: [Season]) -> Bool {
        behind || !apart && seasons.contains { $0.id == season && $0.behind }
    }
}

/// The order of a season's list, and what shows of it.
nonisolated struct EpisodeFilters: Equatable {
    var descending = false
    /// `nil` for all.
    var seen: DownloadSeen?
    var downloaded = false
    /// Without filler. Recaps stay.
    var hidesFiller = false

    /// Some episodes are left out.
    var isOn: Bool { self != cleared }

    /// All of them, in the same order.
    var cleared: Self { Self(descending: descending) }

    func of(_ list: [ShownEpisode], _ marks: [String: DownloadMark]) -> [ShownEpisode] {
        let left = list.filter { (!downloaded || marks[$0.id] != nil) && !(hidesFiller && $0.isFiller) && shows($0.episode) }
        return descending ? left.reversed() : left
    }

    /// As a library's: one that was begun is unwatched too.
    private func shows(_ episode: Episode) -> Bool {
        switch seen {
        case .unwatched: !episode.played
        case .progress: episode.started || episode.progress > 0
        case .watched: episode.played
        case nil: true
        }
    }
}
