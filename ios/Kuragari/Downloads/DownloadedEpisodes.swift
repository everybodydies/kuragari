import KuragariKit
import SwiftUI

/// What is downloaded of a show, on its page: its episodes side by side, at the
/// one to watch next. As a list, to pick or swipe away, they are on a page of
/// their own.
struct DownloadedEpisodes: View {
    let show: DownloadedShow
    let picked: DownloadedSeason
    /// What the server says of an episode, once it has.
    let known: (DownloadedEpisode) -> KnownEpisode?

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                ShowSize(key: show.card.key, meta: show.meta)
                    .padding(.horizontal, Theme.margin)
                if show.card.next > 0 {
                    HStack(alignment: .firstTextBaseline, spacing: 5) {
                        Image(systemName: "arrow.triangle.2.circlepath")
                        Text("Auto-download: \(DownloadChoice.next(show.card.next).lowercased())")
                    }
                    .font(.footnote)
                    .foregroundStyle(Theme.secondary)
                    .padding(.horizontal, Theme.margin)
                }
            }
            // It belongs to the heading.
            .padding(.top, -8)
            let episodes = picked.episodes.map { $0.knowing(known($0)) }
            EpisodeStrip(episodes: episodes, id: \.id, at: show.next(of: episodes)?.id) {
                DownloadedLine(episode: $0, show: show.card.key, left: show.hasLeft(before: $0, known($0)), frame: $1)
            }
                .id(picked.number)
                .transition(.opacity)
        }
    }
}

/// What the server knows of a downloaded episode.
struct KnownEpisode {
    let played: Bool
    /// It was unwatched there after it was watched here, not the other way round.
    let unwatches: Bool
    /// One before it still is to be watched, whether it is downloaded or not.
    let left: Bool
}

extension DownloadedShow {
    /// All up to `episode` can be marked, and one before it still is to be watched.
    func hasLeft(before episode: DownloadedEpisode, _ known: KnownEpisode?) -> Bool {
        marksTogether && (episode.behind || known?.left == true)
    }

    /// The one of `episodes`, a season of it, to watch next.
    func next(of episodes: [DownloadedEpisode]) -> DownloadedEpisode? {
        let left = episodes.filter { !$0.played }
        return left.first { $0.id == card.playId } ?? left.first(where: \.mark.isDone) ?? left.first ?? episodes.first { $0.id == card.playId }
    }
}

extension DownloadedEpisode {
    /// The downloads hear of several marked at once only when Undo is over.
    func knowing(_ known: KnownEpisode?) -> DownloadedEpisode {
        guard let known, known.played != played, known.played || known.unwatches, !mark.unsynced else { return self }
        var new = self
        (new.played, new.watched, new.started) = (known.played, 0, false)
        return new
    }

    /// As in a list of the server's. It can't be played before all of it is here.
    var asEpisode: Episode {
        Episode(
            id: id, number: number, title: title, safeTitle: safeTitle, overview: overview, runtime: runtime, imageUrl: imageUrl,
            progress: watched, started: started, played: played, behind: behind, apart: false, missing: !mark.isDone
        )
    }
}
