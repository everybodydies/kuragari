import KuragariKit
import SwiftUI

extension Stand {
    /// In the same words on every screen. "" when it is simply missing.
    var label: String {
        switch self {
        case .missing: ""
        case .partial: "Partly in library"
        case .requested: "Requested"
        case .onItsWay: "On its way"
        case .inLibrary: "In library"
        }
    }

    var symbol: String {
        switch self {
        case .missing: "nosign"
        case .partial: "circle.lefthalf.filled"
        case .requested: "clock"
        case .onItsWay: "clock.fill"
        case .inLibrary: "checkmark"
        }
    }

    /// On a picture, without words.
    var mark: String? {
        switch self {
        case .missing: nil
        case .inLibrary: "books.vertical"
        case .partial, .requested, .onItsWay: symbol
        }
    }

    /// Seerr has been asked for it.
    var isAsked: Bool { self == .requested || self == .onItsWay }
}

/// What the symbol on a picture means, at the top of the menu a card has when held.
struct StandNote: View {
    let stand: Stand

    var body: some View {
        if let mark = stand.mark {
            Section { Button(stand.label.titleCased, systemImage: mark) {}.offInMenu(true) }
        }
    }
}

/// Where a title stands, small and under the words of the white button that asks
/// for more of it.
struct StandLine: View {
    let stand: Stand

    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        // Not a Label, which leaves as much room after the symbol as a list needs.
        HStack(alignment: .firstTextBaseline, spacing: 5) {
            Image(systemName: stand.symbol).imageScale(.small).accessibilityHidden(true)
            Text(stand.label.titleCased).lineLimit(textSize.isAccessibilitySize ? 2 : 1).minimumScaleFactor(0.6)
        }
        .font(.caption.weight(.semibold))
        // The accent is too light to read on white.
        .foregroundStyle(stand.isAsked ? Theme.brand : .black.opacity(0.65))
    }
}

/// A title Seerr lists. One the library lacks opens what Seerr knows of it.
struct SeerrCardView: View {
    let card: SeerrCard
    let size: CGSize
    /// Unlike any other card's on the screen.
    let source: String
    let zoom: Namespace.ID
    var tall = false

    @Environment(AppModel.self) private var app
    /// The title to request.
    @State private var requested: SeerrPick?

    private var stand: Stand { app.seerr.stand(of: card) }
    private var canRequest: Bool { stand == .missing || stand == .partial }

    var body: some View {
        if card.card.kind == "request" {
            NavigationLink(value: SeerrPick(card.card, size: size, source: source)) { label }
                .buttonStyle(CardButtonStyle())
                .accessibilityElement(children: .ignore)
                .accessibilityLabel([card.card.title, card.card.subtitle, stand.label].filter { !$0.isEmpty }.joined(separator: ", "))
                .accessibilityHint(canRequest ? "Shows it, to request it" : "Shows what Seerr knows of it")
                .accessibilityAddTraits(.isButton)
                .liftsWhole()
                .holdMenu {
                    StandNote(stand: stand)
                    let pick = SeerrPick(card.card)
                    if app.seerr.canRequest(stand, isFilm: pick.isFilm) { RequestButton(isAsked: stand.isAsked) { requested = pick } }
                }
                .sheet(item: $requested) { RequestSheet(pick: $0) }
        } else {
            CardView(card: card.card, size: size, source: source, zoom: zoom, tall: tall, stand: stand)
        }
    }

    private var label: some View {
        VStack(alignment: .leading, spacing: 8) {
            CardPicture(card: card.card, size: size, stand: stand)
                .animation(Theme.appear, value: stand)
                .matchedTransitionSource(id: source, in: zoom) { $0.clipShape(.rect(cornerRadius: Theme.artRadius)) }
            CardText(title: card.card.title, subtitle: card.card.subtitle, notes: CardNotes(stand: stand), tall: tall)
                .animation(Theme.appear, value: stand)
        }
        .frame(width: size.width, alignment: .leading)
        .contentShape(.rect)
    }
}

/// One of Seerr's rows on Home.
struct SeerrHomeRow: View {
    let row: SeerrRow
    /// The first one says where they come from.
    let leads: Bool
    let zoom: Namespace.ID

    @Environment(AppModel.self) private var app
    @ScaledMetric(relativeTo: .subheadline) private var scaled = 1.0

    var body: some View {
        SideScroller(title: row.title, note: leads ? "From Seerr. Request anything that isn't on your server yet." : "") {
            ForEach(row.cards, id: \.card.id) { card in
                SeerrCardView(
                    card: card, size: app.look.cardSize.poster(grow: scaled),
                    source: "\(row.key) \(card.card.id)", zoom: zoom
                )
            }
        }
    }
}
