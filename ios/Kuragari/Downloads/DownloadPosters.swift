import KuragariKit
import SwiftUI

/// The downloads as posters, like Library.
struct DownloadPosters<Top: View>: View {
    let page: DownloadsPage
    let zoom: Namespace.ID
    /// Several are being picked: a tap picks instead of opening.
    let isPicking: Bool
    @Binding var picked: Set<String>
    let open: (Route) -> Void
    /// What stands over them.
    @ViewBuilder let top: Top

    /// Posters are deleted here, so they mustn't be lazy. More than most have, but
    /// not all of them: each of these keeps its picture in memory.
    private static var rows: Int { 20 }

    /// Of Shows, whose grid goes when there are none.
    @State private var shows = PosterPlaces()
    /// Of Movies, which is under Shows and goes likewise.
    @State private var places = PosterPlaces()

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                top
                section("Series", page.shows, id: "Series", places: shows)
                let movies = places.section("Movies", after: page.shows.count, filters: String(describing: page.filters))
                section("Movies", page.films, id: movies, places: places.below)
            }
            .padding(.top, 8)
            .padding(.bottom, Theme.pageEnd)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .keepsPlace()
    }

    @ViewBuilder private func section(_ title: String, _ cards: [DownloadCard], id: String, places: PosterPlaces) -> some View {
        if cards.isEmpty {
            let _ = places.empty(filters: String(describing: page.filters))
        } else {
            VStack(alignment: .leading, spacing: 12) {
                SectionHeading(title: title)
                PosterGrid(items: cards, id: \.key, filters: String(describing: page.filters), places: places, rows: Self.rows) { card, size in
                    DownloadPoster(card: card, size: size, zoom: zoom, isPicked: isPicking ? picked.contains(card.key) : nil, open: open) {
                        if picked.remove(card.key) == nil { picked.insert(card.key) }
                    }
                }
            }
            .id(id)
            // As its posters go when only some of them do.
            .transition(.asymmetric(insertion: .opacity, removal: .opacity.animation(Theme.appear)))
        }
    }
}

private struct DownloadPoster: View {
    let card: DownloadCard
    let size: CGSize
    let zoom: Namespace.ID
    /// `nil` while none are being picked.
    let isPicked: Bool?
    let open: (Route) -> Void
    let pick: () -> Void

    var body: some View {
        // As in `DownloadRow`: each step in here would make the open menu anew.
        let face = DownloadPosterFace(shown: card, size: size, zoom: zoom, isPicked: isPicked, open: open, pick: pick)
        // Without anything in it there is no menu. With and without one would be two
        // posters, and the old one would fade where it was instead of gliding.
        face.liftsWhole().holdMenu { if isPicked == nil { DownloadCardMenu(card: card, open: open) } }
    }
}

/// What a poster shows, which moves while it downloads.
private struct DownloadPosterFace: View {
    let shown: DownloadCard
    let size: CGSize
    let zoom: Namespace.ID
    let isPicked: Bool?
    let open: (Route) -> Void
    let pick: () -> Void

    @Environment(AppModel.self) private var app

    private var card: DownloadCard { app.downloads.now(shown) }
    private var hasSwitch: Bool { isPicked == nil && (card.canPause || card.canResume) }

    var body: some View {
        Button {
            if isPicked != nil { pick() } else { open(card.route) }
        } label: {
            VStack(alignment: .leading, spacing: 8) {
                picture
                CardText(title: card.title, subtitle: card.line, tall: true, isWrong: card.state == "failed")
            }
            .frame(width: size.width, alignment: .leading)
            .contentShape(.rect)
        }
        .buttonStyle(CardButtonStyle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(card.spoken)
        .accessibilityHint(isPicked == nil && card.series ? "Opens the episodes" : "")
        .accessibilityAddTraits(isPicked == true ? [.isButton, .isSelected] : .isButton)
        // Over the button, not in it: it has a tap of its own.
        .overlay(alignment: .topLeading) {
            if hasSwitch {
                DownloadSwitch(state: card.state, progress: card.progress, title: card.title, ids: card.ids, pauses: card.canPause)
                    .background { Circle().fill(Theme.overPicture).padding(4) }
                    .frame(width: size.width, height: size.height, alignment: .bottomTrailing)
                    .transition(.opacity)
            }
        }
    }

    private var picture: some View {
        Artwork(address: card.imageUrl, side: max(size.width, size.height), symbol: card.series ? "tv" : "film")
            .frame(width: size.width, height: size.height)
            .overlay {
                // Nothing of it plays yet.
                Color.black.opacity(card.isComing && card.playId == nil ? 0.4 : 0)
            }
            .overlay(alignment: .bottom) { if card.watched > 0, !card.played { ProgressLine(value: card.watched) } }
            .overlay(alignment: .topTrailing) { if card.played, isPicked == nil { Badge(played: true, unplayed: 0) } }
            .overlay(alignment: .bottomTrailing) {
                if let isPicked {
                    // As in Photos.
                    Image(systemName: isPicked ? "checkmark.circle.fill" : "circle")
                        .font(.title2)
                        .symbolRenderingMode(.palette)
                        .foregroundStyle(.white, isPicked ? Theme.brand : .white)
                        .shadow(color: .black.opacity(0.5), radius: 3)
                        .padding(8)
                        .transition(.opacity)
                }
            }
            .clipShape(.rect(cornerRadius: Theme.artRadius))
            .overlay {
                RoundedRectangle(cornerRadius: Theme.artRadius).strokeBorder(isPicked == true ? Theme.accent : Theme.edge, lineWidth: isPicked == true ? 3 : 1)
            }
            .matchedTransitionSource(id: card.route.source, in: zoom) { $0.clipShape(.rect(cornerRadius: Theme.artRadius)) }
    }
}

private extension DownloadCard {
    /// Under a poster there is only room for what matters most: "6 episodes",
    /// "3 of 6 episodes", "1.4 GB", "45%".
    var line: String {
        if series { return subtitle.components(separatedBy: " · ").first ?? subtitle }
        switch state {
        case "": return size
        case "downloading": return "\(Int(progress * 100))%"
        case "paused": return "Paused"
        // Why is in its menu, which has the room.
        case "failed": return "Failed"
        // What it waits for.
        default: return subtitle
        }
    }
}
