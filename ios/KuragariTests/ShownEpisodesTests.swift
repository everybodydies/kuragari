import KuragariKit
@testable import KuragariiOS
import Testing

/// What a season shows of the server's episodes and the downloads together.
struct ShownEpisodesTests {
    private func episode(_ number: Int, played: Bool = false, started: Bool = false, missing: Bool = false) -> Episode {
        Episode(
            id: "e\(number)", number: "E\(number)", title: "", safeTitle: "", overview: "", runtime: "", filler: "", imageUrl: nil, progress: started ? 0.5 : 0,
            started: started, played: played, behind: false, apart: false, missing: missing
        )
    }

    private func mark(_ state: String = "done", unsynced: Bool = false) -> DownloadMark {
        DownloadMark(state: state, progress: 0, status: "", unsynced: unsynced)
    }

    private func download(_ number: Int, played: Bool = false, _ mark: DownloadMark) -> DownloadedEpisode {
        DownloadedEpisode(
            id: "e\(number)", number: "E\(number)", title: "", safeTitle: "", overview: "", runtime: "", filler: "", imageUrl: nil, played: played, watched: 0,
            started: false, behind: true, mark: mark
        )
    }

    private func show(_ seasons: [Int32: [DownloadedEpisode]], next: String? = nil, marksTogether: Bool = true) -> DownloadedShow {
        let card = DownloadCard(
            key: "s1", series: true, title: "", subtitle: "", imageUrl: nil, state: "", progress: 0, watched: 0, played: false, unwatched: 0, next: 0,
            ids: [], canPause: false, canResume: false, playId: next, playLabel: "", size: ""
        )
        let seasons = seasons.sorted { $0.key < $1.key }.map { DownloadedSeason(name: "Season \($0.key)", number: $0.key, episodes: $0.value) }
        return DownloadedShow(card: card, meta: "", backdropUrl: nil, seasons: seasons, season: 0, marksTogether: marksTogether)
    }

    private func season(_ number: Int32?) -> Season {
        Season(id: "id\(number ?? -1)", name: "", number: number, played: false, unplayed: 0, behind: false)
    }

    @Test func aDownloadTheServerNoLongerHasStaysInItsPlace() {
        let list = [ShownEpisode]([episode(1), episode(3), episode(10)], in: "id1", of: [season(1)], with: show([1: [download(2, mark()), download(3, mark()), download(11, mark())]]))
        #expect(list.map(\.id) == ["e1", "e2", "e3", "e10", "e11"])
        #expect(list.filter(\.isOnlyHere).map(\.id) == ["e2", "e11"])
    }

    @Test func onlyWhatTheServerHasNotHeardComesFromTheDownload() {
        let here = show([1: [download(1, played: true, mark(unsynced: true)), download(2, played: true, mark())]])
        let list = [ShownEpisode]([episode(1, started: true), episode(2)], in: "id1", of: [season(1)], with: here)
        #expect(list.map(\.episode.played) == [true, false])
        #expect(list[0].episode.progress == 0)
    }

    @Test func aSeasonThatOnlyDownloadsAreLeftOfIsAmongTheOthers() {
        let all = [season(1), season(3), season(0)].with(show([0: [], 1: [], 2: [], 4: []]))
        #expect(all.map(\.number) == [1, 2, 3, 0, 4])
        #expect(all.filter(\.isOnlyHere).map(\.number) == [2, 4])
        #expect([Season]().with(show([1: [], 2: []])).map(\.number) == [1, 2])
    }

    @Test func downloadsOfASeasonWithoutANumberBelongToIt() {
        #expect([season(1), season(nil)].with(show([0: []])).count == 2)
    }

    @Test func theSeasonStaysWhenTheServerIsBack() {
        let alone = [Season]().with(show([2: []]))
        #expect([season(1), season(2)].now(alone[0].id, in: alone) == "id2")
        #expect([season(1)].now(alone[0].id, in: alone) == nil)
    }

    @Test func onlyADownloadThatIsAllHerePlaysWithoutTheServer() {
        let gone = ShownEpisode(episode: episode(1), isOnlyHere: true, left: false)
        #expect(gone.plays(mark()) && !gone.plays(mark("queued")))
        let listed = ShownEpisode(episode: episode(1), left: false)
        #expect(listed.plays(nil) && listed.plays(mark("queued")))
        let missing = ShownEpisode(episode: episode(1, missing: true), left: false)
        #expect(!missing.plays(nil) && missing.plays(mark()))
    }

    @Test func itStartsAtTheNextDownload() {
        let list = [episode(1), episode(2), episode(3), episode(4)].map { ShownEpisode(episode: $0, left: false) }
        #expect(list.nextDownloaded(of: show([:], next: "e4"), ["e3": mark(), "e4": mark()]) == "e4")
        #expect(list.nextDownloaded(of: show([:]), ["e2": mark("queued"), "e3": mark()]) == "e3")
        #expect(list.nextDownloaded(of: show([:]), ["e2": mark("queued")]) == "e2")
        #expect(list.nextDownloaded(of: show([:]), [:]) == nil)
    }

    @Test func withoutTheShowsIdNothingIsMarkedTogether() {
        let season = DownloadedSeason(name: "", number: 1, episodes: [download(2, mark())])
        #expect([ShownEpisode](season, of: show([:])).map(\.left) == [true])
        #expect([ShownEpisode](season, of: show([:], marksTogether: false)).map(\.left) == [false])
    }

    @Test func filtersLeaveOutTheRest() {
        let list = [episode(1, played: true), episode(2, started: true), episode(3)].map { ShownEpisode(episode: $0, left: false) }
        let marks = ["e1": mark(), "e3": mark("queued")]
        func ids(_ filters: EpisodeFilters) -> [String] { filters.of(list, marks).map(\.id) }
        #expect(ids(.init()) == ["e1", "e2", "e3"])
        #expect(ids(.init(descending: true)) == ["e3", "e2", "e1"])
        #expect(ids(.init(seen: .unwatched)) == ["e2", "e3"])
        #expect(ids(.init(seen: .progress)) == ["e2"])
        #expect(ids(.init(seen: .watched)) == ["e1"])
        #expect(ids(.init(downloaded: true)) == ["e1", "e3"])
        #expect(ids(.init(seen: .unwatched, downloaded: true)) == ["e3"])
    }

    @Test func onlyFillerIsHidden() {
        var list = [episode(1), episode(2), episode(3)].map { ShownEpisode(episode: $0, left: false) }
        (list[1].episode.filler, list[2].episode.filler) = ("Filler", "Recap")
        let filters = EpisodeFilters(hidesFiller: true)
        #expect(filters.of(list, [:]).map(\.id) == ["e1", "e3"])
        #expect(filters.isOn && !filters.cleared.hidesFiller)
    }

    @Test func theOrderIsNoFilter() {
        let filters = EpisodeFilters(descending: true, seen: .watched, downloaded: true)
        #expect(filters.isOn && !filters.cleared.isOn && filters.cleared.descending)
    }
}
