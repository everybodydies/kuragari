import KuragariKit
import SwiftUI

/// Deleted scenes, interviews and the like. They have no page: a tap plays one.
struct ExtrasRow: View {
    let cards: [Card]

    @Environment(AppModel.self) private var app
    @ScaledMetric(relativeTo: .subheadline) private var scaled = 1.0

    var body: some View {
        let size = CGSize.still(grow: scaled)
        SideScroller(title: "Extras") {
            ForEach(cards, id: \.id) { card in
                Button { app.play(card.id) } label: {
                    VStack(alignment: .leading, spacing: 8) {
                        CardPicture(card: card, size: size).overlay { PlayGlyph() }
                        CardText(title: card.title, subtitle: card.subtitle)
                    }
                    .frame(width: size.width, alignment: .leading)
                    .contentShape(.rect)
                }
                .buttonStyle(CardButtonStyle())
                .disabled(app.isCutOff)
                .opacity(app.isCutOff ? 0.5 : 1)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(app.marked(card).spoken)
                .accessibilityHint("Plays it")
                .accessibilityAddTraits(.isButton)
                .liftsWhole()
                .holdMenu { CardMenu(card: card) }
            }
        }
    }
}

/// The films of a collection, on the page of one of them.
struct CollectionRow: View {
    let collection: FilmCollection
    /// The film whose page it is.
    let film: String
    let zoom: Namespace.ID

    @Environment(AppModel.self) private var app
    @ScaledMetric(relativeTo: .subheadline) private var scaled = 1.0

    var body: some View {
        let size = app.look.cardSize.poster(grow: scaled)
        SideScroller(title: collection.name.isEmpty ? "Collection" : collection.name, note: collection.note) {
            ForEach(collection.films, id: \.card.id) { one in
                if one.card.id == film {
                    VStack(alignment: .leading, spacing: 8) {
                        CardPicture(card: one.card, size: size)
                            .overlay { RoundedRectangle(cornerRadius: Theme.artRadius).strokeBorder(Theme.accent, lineWidth: 2) }
                        CardText(title: one.card.title, subtitle: "This Movie")
                    }
                    .frame(width: size.width, alignment: .leading)
                    .accessibilityElement(children: .combine)
                } else if one.card.kind == "request" {
                    SeerrCardView(card: one, size: size, source: "\(film) collection \(one.card.id)", zoom: zoom)
                } else {
                    CardView(card: one.card, size: size, source: "\(film) collection \(one.card.id)", zoom: zoom)
                }
            }
        }
    }
}

/// Titles of the library like the one whose page it is.
struct SimilarRow: View {
    let cards: [Card]
    /// Whose page it is.
    let title: String
    let zoom: Namespace.ID

    @Environment(AppModel.self) private var app
    @ScaledMetric(relativeTo: .subheadline) private var scaled = 1.0

    var body: some View {
        SideScroller(title: "More Like This") {
            ForEach(cards, id: \.id) { card in
                CardView(card: card, size: app.look.cardSize.poster(grow: scaled), source: "\(title) similar \(card.id)", zoom: zoom)
            }
        }
    }
}
