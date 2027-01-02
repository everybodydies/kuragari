import KuragariKit
import SwiftUI

/// Where a card leads: a title's page.
struct Route: Hashable {
    let id: String
    /// Which card was tapped, as one title can be in several rows.
    let source: String
    /// Shown until the page has loaded.
    let title: String
    /// The card's, already loaded, to show until the page has its own.
    var picture: Picture?
    /// The title as a picture, if the card had it.
    var logo: String?
    /// The card can't tell whether there is one.
    var logoIsOpen = false
    /// The episode it's about: "S2 · E5 · Undercurrent".
    var line = ""
    /// Its page names an episode this doesn't know yet: a show that goes on.
    var keepsLine = false
    /// How far it is, if Play can start it before the page has loaded.
    var progress: Float?
    /// It's about what is downloaded of a show, which also shows offline.
    var downloaded = false
    /// It was opened where the downloads are: what was kept of it shows until
    /// the server has answered.
    var showsKept = false

    struct Picture: Hashable {
        let address: String
        /// The size the card loaded it at.
        let side: CGFloat
        /// As large as the page's own, in whose place it stays.
        var isLarge = false
    }
}

/// How far something was watched, along the bottom of its picture.
struct ProgressLine: View {
    let value: Float

    var body: some View {
        GeometryReader { room in
            ZStack(alignment: .leading) {
                Color.white.opacity(0.22)
                Theme.accent.frame(width: room.size.width * CGFloat(min(max(value, 0), 1)))
            }
        }
        .frame(height: 4)
        .accessibilityHidden(true)
    }
}

/// Watched, or how many episodes are left.
struct Badge: View {
    let played: Bool
    let unplayed: Int32
    /// Rows are being picked: a tick here would look like the one of a picked
    /// row, so it is said in a word.
    var isPicking = false

    var body: some View {
        ZStack {
            if played {
                // In two, as the tick draws itself over the circle. Only hidden
                // while picking, or it would draw itself again after it.
                mark(.clear, Theme.brand).opacity(isPicking ? 0 : 1).transition(.opacity)
                mark(.white, .clear).opacity(isPicking ? 0 : 1).transition(.drawn)
                if isPicking { pill("Watched") }
            } else if unplayed > 0 {
                pill(unplayed > 999 ? "999+" : "\(unplayed)")
            }
        }
        .animation(Theme.appear, value: played)
        // Larger, it would cover the picture.
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        .padding(6)
        .accessibilityHidden(true)
    }

    private func mark(_ tick: Color, _ circle: Color) -> some View {
        Image(systemName: "checkmark.circle.fill")
            .font(.title3)
            .symbolRenderingMode(.palette)
            .foregroundStyle(tick, circle)
    }

    private func pill(_ words: String) -> some View {
        Text(words)
            .font(.caption.weight(.semibold))
            .foregroundStyle(.white)
            .padding(.horizontal, 7)
            .frame(minWidth: 22, minHeight: 22)
            .background(Theme.overPicture, in: .capsule)
    }
}

/// What Simkl or AniList say of a title: everyone's average and the user's
/// own score, each "" while there is none.
struct CardScores {
    let service: String
    let average: String
    let own: String

    /// As VoiceOver reads it.
    var spoken: [String] {
        let most = service == "AniList" ? 100 : 10
        return [
            average.isEmpty ? "" : "average \(average) out of \(most) on \(service)",
            own.isEmpty ? "" : "your score \(own) out of \(most)",
        ].filter { !$0.isEmpty }
    }
}

/// What else there is to say of a title, under its card: that it ends its
/// season. Where it stands and the scores are on the picture
/// (`PictureMarks`), but very large text needs the room under it.
struct CardNotes: View {
    var stand = Stand.missing
    /// Instead of `stand`'s own.
    var words: String?
    var finale = false
    var scores: CardScores?

    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        Group {
            if finale { FinaleLabel().foregroundStyle(Theme.secondary) }
            if textSize.isAccessibilitySize, !stand.label.isEmpty, stand != .inLibrary {
                Text(words ?? stand.label).foregroundStyle(stand.isAsked ? Theme.accent : Theme.secondary).lineLimit(1).minimumScaleFactor(0.8)
            }
            if let scores, textSize.isAccessibilitySize { Stars(scores: scores, average: Theme.secondary) }
        }
        .font(.footnote)
        .accessibilityHidden(true)
    }
}

/// On a title's picture: where it stands, as a symbol, and its scores, the user's
/// own in the accent. The card they are on says them to VoiceOver.
struct PictureMarks: View {
    var stand = Stand.missing
    /// Its request failed.
    var failed = false
    var scores: CardScores?
    /// The line along the lower edge is there, which the scores stay clear of.
    var isStarted = false

    @Environment(\.dynamicTypeSize) private var textSize

    /// Very large ones are under the card.
    private var hasScores: Bool { !textSize.isAccessibilitySize && scores.map { !$0.average.isEmpty || !$0.own.isEmpty } == true }

    private var symbol: String? {
        // The words are under the card then (`CardNotes`), but not for the library.
        if textSize.isAccessibilitySize, stand != .inLibrary { return nil }
        return failed ? "exclamationmark.triangle.fill" : stand.mark
    }

    var body: some View {
        ZStack {
            if hasScores {
                // Posters often have their title there, in any colour.
                LinearGradient(
                    // So deep that the accent can be read on a white one too.
                    stops: [.init(color: .clear, location: 0.4), .init(color: .black.opacity(0.55), location: 0.75), .init(color: .black.opacity(0.88), location: 1)],
                    startPoint: .top, endPoint: .bottom
                )
            }
            if let symbol {
                ZStack {
                    // The corner is dark for the symbol, as the lower edge is for the scores.
                    RadialGradient(colors: [.black.opacity(0.65), .clear], center: .topLeading, startRadius: 12, endRadius: 72)
                    Group {
                        if stand.isAsked, !failed {
                            ClockMark(isFilled: stand == .onItsWay)
                        } else {
                            Image(systemName: symbol).contentTransition(.opacity)
                        }
                    }
                    .font(.subheadline.weight(.bold))
                    // White for all of them: the accent can't be read on a bright poster.
                    .foregroundStyle(.white)
                    .shadow(color: .black.opacity(0.7), radius: 1)
                    .shadow(color: .black.opacity(0.7), radius: 6)
                    .padding(8)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                }
                // They fade as one.
                .compositingGroup()
                .transition(.opacity.animation(Theme.appear))
            }
            if let scores, hasScores {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 8) { Stars(scores: scores, average: .white) }
                    VStack(alignment: .leading, spacing: 1) { Stars(scores: scores, average: .white) }
                }
                .font(.footnote.weight(.semibold))
                .shadow(color: .black.opacity(0.7), radius: 2)
                .padding(.horizontal, 8)
                .padding(.bottom, isStarted ? 10 : 7)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomLeading)
            }
        }
        // Larger, they would cover the picture.
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// A clock, like the symbol "clock" but with hands that can move. It says nine, and
/// filled ten: if that changes in view, an hour goes by, once. One that went on
/// moving would say that the app is busy.
private struct ClockMark: View {
    let isFilled: Bool

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            Image(systemName: "circle")
                .overlay { hands(filled: false) }
                .opacity(isFilled ? 0 : 1)
            Image(systemName: "circle.fill")
                // Cut out of it, as the symbol "clock.fill" has them.
                .overlay { hands(filled: true).blendMode(.destinationOut) }
                .compositingGroup()
                .opacity(isFilled ? 1 : 0)
        }
        .animation(Theme.appear, value: isFilled)
    }

    /// With Reduce Motion each clock keeps its own hour, and one fades into the other.
    private func hands(filled: Bool) -> some View {
        ClockHands(hour: (reduceMotion ? filled : isFilled) ? 10 : 9).animation(reduceMotion ? nil : Theme.hour, value: isFilled)
    }
}

/// Both hands of a clock at an hour, which may lie between two.
private nonisolated struct ClockHands: Shape {
    var hour: Double

    var animatableData: Double {
        get { hour }
        set { hour = newValue }
    }

    func path(in rect: CGRect) -> Path {
        let side = min(rect.width, rect.height)
        // As long, thick and low as in Apple's symbol.
        let middle = CGPoint(x: rect.midX, y: rect.midY + side * 0.02)
        /// `round`: how far round it points, from the top.
        func tip(_ round: Double, _ length: Double) -> CGPoint {
            CGPoint(x: middle.x + sin(round * 2 * .pi) * length * side, y: middle.y - cos(round * 2 * .pi) * length * side)
        }
        var path = Path()
        path.move(to: tip(hour, 0.25))
        path.addLine(to: middle)
        path.addLine(to: tip(hour / 12, 0.19))
        return path.strokedPath(StrokeStyle(lineWidth: side * 0.08, lineCap: .round, lineJoin: .round))
    }
}

/// The average and the user's own score, a star each.
private struct Stars: View {
    let scores: CardScores
    let average: Color

    @Environment(\.accessibilityDifferentiateWithoutColor) private var tellsApart

    var body: some View {
        star(scores.average, "star.fill", average)
        star(scores.own, tellsApart ? "person.fill" : "star.fill", Theme.accent)
    }

    @ViewBuilder private func star(_ score: String, _ symbol: String, _ color: Color) -> some View {
        if !score.isEmpty {
            HStack(spacing: 2) {
                Image(systemName: symbol).imageScale(.small)
                Text(score).monospacedDigit()
            }
            .foregroundStyle(color)
            .lineLimit(1)
            .fixedSize()
        }
    }
}

/// "In library" beside words, as a picture. What it is on says so to VoiceOver.
struct LibraryMark: View {
    var body: some View {
        Image(systemName: "books.vertical").font(.caption2.bold()).foregroundStyle(Theme.success)
    }
}

struct FinaleLabel: View {
    var body: some View {
        HStack(spacing: 3) {
            Image(systemName: "flag").imageScale(.small)
            Text("Finale")
        }
        .lineLimit(1)
    }
}

/// A card's picture with its marks, progress, badge and edge.
struct CardPicture: View {
    let card: Card
    let size: CGSize
    /// Said on it. For pages that also have titles the library lacks.
    var stand = Stand.missing
    var scores: CardScores?

    @Environment(AppModel.self) private var app

    var body: some View {
        let card = app.marked(self.card)
        Artwork(address: card.imageUrl, side: max(size.width, size.height), symbol: card.symbol, blurs: card.still && app.hides(card))
            .frame(width: size.width, height: size.height)
            .overlay { PictureMarks(stand: stand, scores: scores, isStarted: card.progress > 0) }
            .overlay(alignment: .bottom) {
                if card.progress > 0 { ProgressLine(value: card.progress) }
            }
            .overlay(alignment: .topTrailing) { Badge(played: card.played, unplayed: card.unplayed) }
            .clipShape(.rect(cornerRadius: Theme.artRadius))
            .overlay { RoundedRectangle(cornerRadius: Theme.artRadius).strokeBorder(Theme.edge) }
    }
}

/// The lines under a card's picture.
struct CardText: View {
    let title: String
    let subtitle: String
    var notes = CardNotes()
    var tall = false
    /// The second line ends in a time, which has to be readable.
    var timed = false
    /// The second line says what went wrong.
    var isWrong = false

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize

    private var small: Bool { app.look.cardSize == .small }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
                // On the narrowest ones, single words would break apart.
                .font(small && tall ? .footnote : .subheadline)
                .foregroundStyle(Theme.text)
                .lineLimit(textSize.isAccessibilitySize ? 3 : tall ? 2 : 1, reservesSpace: textSize.isAccessibilitySize)
            if timed, !textSize.isAccessibilitySize {
                // The time goes on a line of its own rather than being cut off.
                // There is always room for that or a note, as a row is only as
                // high as its first cards.
                ZStack(alignment: .topLeading) {
                    Text(" ").font(.footnote).lineLimit(2, reservesSpace: true).hidden()
                    VStack(alignment: .leading, spacing: 2) {
                        fitted
                        notes
                    }
                    // With both, a line more than the row has, over the gap under it.
                    .fixedSize(horizontal: false, vertical: true)
                }
            } else if small, tall, !textSize.isAccessibilitySize {
                fitted
                notes
            } else {
                second
                    .font(.footnote)
                    .lineLimit(textSize.isAccessibilitySize ? (timed ? 3 : 2) : 1, reservesSpace: true)
                    .minimumScaleFactor(timed || small ? 0.8 : 1)
                notes
            }
        }
        .multilineTextAlignment(.leading)
        // "Hide spoilers" has other words once it is watched: both at once can't be read.
        .contentTransition(.identity)
    }

    private var fitted: some View {
        ViewThatFits(in: .horizontal) {
            second.font(.footnote).lineLimit(1)
            second.font(.caption2).lineLimit(1)
            second.font(.footnote).lineLimit(2)
        }
    }

    private var second: some View {
        Text(subtitle.isEmpty ? " " : subtitle).foregroundStyle(isWrong ? Theme.danger : Theme.secondary)
    }
}

/// What a row or a wall of cards is, with a quieter line under it.
struct SectionHeading: View {
    let title: String
    var note = ""
    /// Where all of it is.
    var more: CatalogueLink?
    /// Shows all of it on another tab.
    var open: (() -> Void)?

    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            if let more {
                NavigationLink(value: more) { leading }
                    .buttonStyle(CardButtonStyle())
                    .accessibilityHint("Shows all of them")
            } else if let open {
                Button(action: open) { leading }
                    .buttonStyle(CardButtonStyle())
                    .accessibilityHint("Shows all of them")
            } else {
                name
            }
            if !note.isEmpty {
                Text(note)
                    .font(.subheadline)
                    .foregroundStyle(Theme.secondary)
            }
        }
        .padding(.horizontal, Theme.margin)
    }

    private var leading: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            name
            Image(systemName: "chevron.right")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Theme.secondary)
        }
        // The finger gets more room than the eye sees.
        .padding(.vertical, 10)
        .contentShape(.rect)
        .padding(.vertical, -10)
    }

    private var name: some View {
        Text(title)
            .font(.title2.bold())
            .multilineTextAlignment(.leading)
            .lineLimit(textSize.isAccessibilitySize ? 4 : 2)
            .accessibilityAddTraits(.isHeader)
    }
}

/// A row of cards under its title, scrolling sideways.
struct SideScroller<Cards: View>: View {
    let title: String
    var note = ""
    var more: CatalogueLink?
    var open: (() -> Void)?
    @ViewBuilder let cards: Cards

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionHeading(title: title, note: note, more: more, open: open)
            ScrollView(.horizontal) {
                LazyHStack(alignment: .top, spacing: 12) { cards }
                    .scrollTargetLayout()
            }
            .contentMargins(.horizontal, Theme.margin, for: .scrollContent)
            .scrollTargetBehavior(.viewAligned)
            .scrollIndicators(.hidden)
            // It is as high as the first cards: a later one can have a line more.
            .scrollClipDisabled()
        }
    }
}

/// A picture with two lines under it. It opens the title; on a wide one, the
/// triangle in the middle plays it.
struct CardView: View {
    /// As the server has it.
    let card: Card
    let size: CGSize
    /// Unlike any other card's on the screen.
    let source: String
    let zoom: Namespace.ID
    var plays = false
    /// Room for a second line of the title, where cards aren't in a row.
    var tall = false
    /// Its second line ends in a time, which is never cut off.
    var timed = false
    /// Its menu offers to mark it watched.
    var marks = true
    /// It's in Continue Watching, and its menu can take it out.
    var resumes = false
    /// Where it stands, on pages that also have titles the library lacks.
    var stand = Stand.missing
    var scores: CardScores?
    /// What its menu offers for its entry on Simkl or AniList.
    var listed: ListLink?

    @Environment(AppModel.self) private var app
    @Environment(\.openPages) private var path
    @Environment(\.displayScale) private var scale

    /// Set so in Settings. The rows whose cards play are those to go on with.
    private var playsOnTap: Bool { showsPlay && app.look.continuePlays }
    /// Not while it waits for the server: then its page opens.
    private var showsPlay: Bool { plays && app.playId(of: card) != nil }
    private var hides: Bool { app.hides(app.marked(card)) }
    private var title: String { hides ? card.safeTitle : card.title }
    private var subtitle: String { hides ? card.safeSubtitle : card.subtitle }

    /// What its page opens with: of an episode with its own picture the show's, or
    /// the one would change into the other on the way.
    private var early: String? { card.still ? card.backdropUrl : card.imageUrl }
    private var side: CGFloat { max(size.width, size.height) }

    private var route: Route {
        let picture = early.map { Route.Picture(address: $0, side: side) }
        return Route(
            id: card.id, source: source, title: card.isNamedApart ? card.series : title, picture: picture,
            // One on a list only has what the list says.
            logo: card.logoUrl, logoIsOpen: scores != nil,
            line: card.missing ? "" : hides ? card.safeSubtitle : card.line, keepsLine: card.goesOn, progress: card.early
        )
    }

    var body: some View {
        tapped
            .buttonStyle(CardButtonStyle())
            // The card doesn't show it, so it would only come once the page is open.
            .task(id: card.still ? early : nil) {
                if card.still, let early { _ = await ArtworkLoader.shared.image(early, pixels: Int(side * scale)) }
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(([app.marked(card).spoken(title, subtitle), stand.label].filter { !$0.isEmpty } + (scores?.spoken ?? [])).joined(separator: ", "))
            .accessibilityHint(playsOnTap ? "Plays it" : "")
            .accessibilityAddTraits(.isButton)
            // VoiceOver's double tap lands on this point: beside the triangle, or it would play.
            .accessibilityActivationPoint(showsPlay ? UnitPoint(x: 0.08, y: 0.5) : .center)
            .overlay(alignment: .topLeading) {
                if showsPlay { playButton }
            }
            .liftsWhole()
            .holdMenu {
                StandNote(stand: stand)
                CardMenu(card: card, marks: marks, resumes: resumes, opens: playsOnTap ? { path?.wrappedValue.append(route) } : nil, listed: listed)
            }
    }

    @ViewBuilder private var tapped: some View {
        if playsOnTap {
            Button { app.play(card.id) } label: { face }
        } else {
            NavigationLink(value: route) { face }
        }
    }

    private var face: some View {
        VStack(alignment: .leading, spacing: 8) {
            CardPicture(card: card, size: size, stand: stand, scores: scores)
                .matchedTransitionSource(id: source, in: zoom) {
                    $0.clipShape(.rect(cornerRadius: Theme.artRadius))
                }
            CardText(title: title, subtitle: subtitle, notes: CardNotes(stand: stand, finale: card.finale, scores: scores), tall: tall, timed: timed)
        }
        .frame(width: size.width, alignment: .leading)
        .contentShape(.rect)
    }

    private var playButton: some View {
        Button { app.play(card.id) } label: {
            PlayGlyph()
                .frame(width: 56, height: 56)
                .contentShape(.circle)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Play \(title)")
        // The card itself does the same.
        .accessibilityHidden(playsOnTap)
        .frame(width: size.width, height: size.height)
    }
}

/// The triangle in the middle of a wide picture.
struct PlayGlyph: View {
    var body: some View {
        // Nothing behind it but shadow: a tight one that draws its edge on
        // bright pictures, and a wide one that calms busy ones.
        Image(systemName: "play.fill")
            .font(.system(size: 34))
            .foregroundStyle(.white)
            .shadow(color: .black.opacity(0.7), radius: 1.5)
            .shadow(color: .black.opacity(0.7), radius: 14)
    }
}

/// A title's entry on a service.
struct ListLink {
    /// Puts it on the list of titles to watch, while it's on none.
    var add: (() -> Void)?
    /// Asks Seerr for it, while the library lacks it.
    var request: (() -> Void)?
    /// Some of it was requested already.
    var isAsked = false
    let edit: () -> Void
}

/// Asks Seerr for a title, in a menu.
struct RequestButton: View {
    /// Some of it was requested already.
    let isAsked: Bool
    let request: () -> Void

    @Environment(AppModel.self) private var app

    var body: some View {
        Button(isAsked ? "Request More" : "Request", systemImage: "plus.app", action: request).offInMenu(app.lacksSeerr)
    }
}

struct ListButtons: View {
    let link: ListLink

    var body: some View {
        if let request = link.request { RequestButton(isAsked: link.isAsked, request: request) }
        if let add = link.add {
            Button("Add to Planning", systemImage: "plus", action: add)
            Button("Add to Another List", systemImage: "list.star", action: link.edit)
        } else {
            Button("Edit List Entry", systemImage: "pencil", action: link.edit)
        }
    }
}

/// Plays what was begun from its start, in a menu.
struct FromStartButton: View {
    let id: String

    @Environment(AppModel.self) private var app

    var body: some View {
        Button("Play from Start", systemImage: "arrow.counterclockwise") { app.play(id, fromStart: true) }.offInMenu(app.waits(id))
    }
}

/// What a long press on a card offers.
struct CardMenu: View {
    let card: Card
    /// Offers to mark it watched.
    var marks = true
    /// It's in Continue Watching.
    var resumes = false
    /// Opens its page, if a tap doesn't.
    var opens: (() -> Void)?
    /// Its entry on a service, on Lists.
    var listed: ListLink?

    @Environment(AppModel.self) private var app

    /// Its download comes last, as that ends with Delete.
    var body: some View {
        let card = app.marked(self.card)
        if card.canPlay {
            let playId = app.playId(of: card)
            Button(card.progress > 0 ? "Resume" : "Play", systemImage: "play") { if let playId { app.play(playId) } }.offInMenu(playId == nil)
            // Of a show or season it says how much was watched, not where Play goes on.
            if card.progress > 0, card.kind != "series", card.kind != "season" { FromStartButton(id: card.id) }
        }
        if marks, card.kind != "collection", card.kind != "folder" {
            Button(card.played ? "Mark Unwatched" : "Mark Watched", systemImage: card.played ? "circle" : "checkmark.circle") {
                app.askPlayed(card.id, kind: card.kind, !card.played, started: card.started)
            }
            // A checkmark says "selected" by itself.
            .accessibilityRemoveTraits(.isSelected)
        }
        if card.kind == "movie" || card.kind == "series" || card.kind == "collection" {
            FavouriteButton(isFavourite: card.favourite) {
                Task { await app.setFavourite(card.id, !card.favourite) }
            }
        }
        if let opens { Button("Open Details", systemImage: "info.circle", action: opens) }
        if let listed { ListButtons(link: listed) }
        if resumes {
            Button("Remove from Continue Watching", systemImage: "rectangle.stack.badge.minus") { Task { await app.removeFromResume(card.id) } }
                .offInMenu(app.isCutOff)
        }
        if card.kind == "movie" || card.kind == "episode" {
            DownloadActions(id: card.id, mark: app.downloads.page?.marks[card.id])
        } else if card.kind == "series", !card.missing {
            WholeShowActions(id: card.id)
        }
    }
}

extension Card {
    var canPlay: Bool { !missing && ["movie", "series", "season", "episode", "extra"].contains(kind) }

    /// How far what Play starts is, before the page has loaded. A show's own
    /// says how much of it was watched, not whether the next episode was started.
    var early: Float? { canPlay ? (kind == "series" || kind == "season" ? 0 : progress) : nil }

    /// A show or season whose page names the episode that Play starts. The
    /// Calendar's cards don't know whether a show was watched.
    var goesOn: Bool { (kind == "series" || kind == "season") && !missing && !played }

    /// `title` is an episode's own, not its show's.
    var isNamedApart: Bool { kind == "episode" && !series.isEmpty }

    /// What its page says of an episode: "S2 · E5 · Undercurrent".
    var line: String {
        guard kind == "episode" else { return "" }
        guard isNamedApart else { return subtitle }
        let start = "\(series) · "
        return [subtitle.hasPrefix(start) ? String(subtitle.dropFirst(start.count)) : "", title].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    var symbol: String {
        switch kind {
        case "series", "season", "episode": "tv"
        case "collection": "square.stack"
        case "folder": "folder"
        // Seerr's, such as "tv:1396".
        case "request": id.hasPrefix("tv:") ? "tv" : "film"
        default: "film"
        }
    }

    /// The card as VoiceOver reads it.
    var spoken: String { spoken(title, subtitle) }

    /// The same with these words for its title and what is under it.
    func spoken(_ title: String, _ subtitle: String) -> String {
        var parts = [title, subtitle, finale ? "season finale" : ""].filter { !$0.isEmpty }
        if progress > 0 { parts.append("\(Int(progress * 100))% watched") }
        if played { parts.append("Watched") } else if unplayed > 0 { parts.append("\(unplayed) unwatched") }
        return parts.joined(separator: ", ")
    }
}

extension AppModel {
    /// Hide spoilers: an episode that wasn't started keeps its name, its
    /// picture and what happens in it to itself.
    func hides(_ card: Card) -> Bool {
        look.hideSpoilers && card.kind == "episode" && !card.played && !card.started && card.progress <= 0
    }

    func hides(_ episode: Episode) -> Bool { look.hideSpoilers && !episode.played && !episode.started && episode.progress <= 0 }
    func hides(_ episode: DownloadedEpisode) -> Bool { look.hideSpoilers && !episode.played && episode.watched <= 0 }
    func hides(_ episode: NextEpisode) -> Bool { look.hideSpoilers && !episode.started }
}

extension CGSize {
    /// Of a wide picture in a row, wider for bigger text, within reason.
    static func still(grow: Double) -> CGSize { CGSize(width: 248 * min(grow, 1.4), height: 139.5 * min(grow, 1.4)) }
}

extension CardSize {
    /// Of a poster in a row. Bigger text gets wider ones, within reason.
    func poster(grow: Double) -> CGSize {
        let width = switch self {
        case .small: 102.0
        case .medium: 122.0
        case .large: 148.0
        }
        return CGSize(width: width * min(grow, 1.4), height: width * 1.5 * min(grow, 1.4))
    }

    /// The least width of a poster where they fill the page.
    var least: Double {
        switch self {
        case .small: 76
        case .medium: 104
        case .large: 140
        }
    }

    /// The same with bigger text.
    func least(grow: Double) -> Double { min(least * grow, 160) }
}

extension View {
    /// With room around it when its menu opens: iOS rounds the corners, which
    /// would cut into the text at the bottom, and cuts off the frame around an
    /// episode. The page's ground is under it, unseen until iOS moves the card
    /// over its neighbour, whose words would show through. The room is less than
    /// the space between cards.
    func liftsWhole() -> some View {
        let shape = RoundedRectangle(cornerRadius: Theme.artRadius + 8).inset(by: -8)
        return background { shape.fill(Theme.background).allowsHitTesting(false) }
            .contentShape(.contextMenuPreview, shape)
    }
}

/// A page that couldn't load.
struct LoadFailure: View {
    let title: String
    let message: String
    /// What is downloaded plays without the server too.
    var offersDownloads = false
    let retry: () async -> Void

    @Environment(AppModel.self) private var app

    var body: some View {
        ContentUnavailableView {
            Label(title, systemImage: "exclamationmark.triangle")
        } description: {
            Text(message)
        } actions: {
            Button("Try Again") { Task { await retry() } }
                .buttonStyle(PrimaryButtonStyle(fills: false))
            // Some of these pages also open from there.
            if offersDownloads, app.hasDownloads, app.tab != .downloads {
                Button("Open Downloads") { app.tab = .downloads }
                    .buttonStyle(SecondaryButtonStyle(fills: false))
            }
        }
        .onAppear { app.reach.pageFailed(true) }
        .onDisappear { app.reach.pageFailed(false) }
    }
}

extension AppModel {
    /// Nothing comes from the server for now, whatever else a page asks.
    var isCutOff: Bool { !reach.online || reach.away.contains(.jellyfin) }

    /// Nothing can be requested for now.
    var lacksSeerr: Bool { !reach.online || reach.away.contains(.seerr) }

    /// It can't be played before the server is back: it isn't downloaded.
    func waits(_ id: String?) -> Bool {
        guard isCutOff else { return false }
        guard let id else { return true }
        // Its download may go by the id of another version, or it is a show.
        return downloads.page?.marks[id]?.isHere != true && rust?.playsHere(id: id) != true
    }

    /// What Play on this card starts: without the server, what is downloaded.
    /// `nil`: nothing for now.
    func playId(of card: Card) -> String? {
        guard card.canPlay else { return nil }
        guard isCutOff else { return card.id }
        return card.kind == "series" ? downloads.show(card.id)?.card.playId : waits(card.id) ? nil : card.id
    }

    var hasDownloads: Bool { downloads.page?.marks.values.contains(where: \.isHere) == true }
}

/// The filters leave nothing of a list.
struct NothingMatches: View {
    /// What they hide, "everything on this list".
    let hides: String
    let clear: () -> Void

    var body: some View {
        ContentUnavailableView {
            Label("Nothing Here Matches", systemImage: "line.3.horizontal.decrease")
        } description: {
            Text("The filters hide \(hides).")
        } actions: {
            Button("Clear Filters", action: clear)
                .buttonStyle(PrimaryButtonStyle(fills: false))
        }
    }
}

/// Why a form or a list has nothing to show: two of its rows.
struct SheetFailure: View {
    let message: String
    let retry: () -> Void

    var body: some View {
        Label(message, systemImage: "exclamationmark.circle.fill").foregroundStyle(Theme.danger)
        Button("Try Again", action: retry)
    }
}

/// A part of a page couldn't be loaded, or not what the user just picked. That
/// somebody can't be reached is said by `AwayNotice`, once for all pages.
struct StaleStrip: View {
    var title = "Couldn't refresh"
    /// Why, if there is more to say.
    var message = ""
    let retry: () async -> Void

    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        let isLarge = textSize.isAccessibilitySize
        // Large text needs the whole width, so the button goes under it.
        let layout = isLarge ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(HStackLayout(spacing: 8))
        layout {
            words(isLarge).frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 4)
            if isLarge { button } else { button.labelStyle(.iconOnly) }
        }
        .padding(.leading, 14)
        // The button brings room of its own.
        .padding(.trailing, isLarge ? 14 : 4)
        .padding(.vertical, 4)
        .background(Theme.raised, in: .rect(cornerRadius: Theme.radius))
        .padding(.horizontal, Theme.margin)
    }

    private func words(_ isLarge: Bool) -> some View {
        let layout = isLarge ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 10))
        return layout {
            Image(systemName: "exclamationmark.triangle.fill").font(.subheadline).foregroundStyle(Theme.warning)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.subheadline.weight(.semibold))
                if !message.isEmpty { Text(message).font(.footnote).foregroundStyle(Theme.secondary) }
            }
        }
    }

    private var button: some View {
        Button { Task { await retry() } } label: {
            Label("Try Again", systemImage: "arrow.clockwise")
                .multilineTextAlignment(.leading)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(.rect)
        }
        // In a List, a tap anywhere on the row would press it otherwise.
        .buttonStyle(.borderless)
        .font(.body.weight(.semibold))
    }
}

/// Says that the rest of a page or a list waits for the server. It comes by
/// itself then, so there is nothing to tap.
struct WaitsLine: View {
    let text: String
    var alignment = Alignment.center

    var body: some View {
        Text(text)
            .font(.subheadline)
            .foregroundStyle(Theme.secondary)
            .frame(maxWidth: .infinity, alignment: alignment)
            .multilineTextAlignment(alignment == .center ? .center : .leading)
            .padding(.horizontal, Theme.margin)
    }
}

/// On what a title or a season shows without the server: one line, as it is on
/// every one of them then.
struct OnlyDownloadsLine: View {
    var alignment = Alignment.leading
    let retry: () async -> Void

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { words }
            VStack(alignment: alignment.horizontal, spacing: 8) { words }.padding(.bottom, 8)
        }
        .font(.footnote)
        .multilineTextAlignment(alignment == .center ? .center : .leading)
        .frame(maxWidth: .infinity, alignment: alignment)
        .padding(.horizontal, Theme.margin)
    }

    @ViewBuilder private var words: some View {
        Text("Only your downloads show").foregroundStyle(Theme.secondary)
        Button { Task { await retry() } } label: {
            Text("Try Again").fontWeight(.semibold).frame(minHeight: 44).contentShape(.rect)
        }
        // In a List, a tap anywhere on the row would press it otherwise.
        .buttonStyle(.borderless)
        // Its room to tap reaches past the line.
        .padding(.vertical, -12)
    }
}

/// A pulsing block in the place of something that loads.
struct Skeleton: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var dim = false

    var body: some View {
        RoundedRectangle(cornerRadius: Theme.artRadius)
            .fill(.white.opacity(0.12))
            // Only the opacity: its place would swing back and forth with it.
            .animation(reduceMotion ? nil : .easeInOut(duration: 0.9).repeatForever()) { $0.opacity(dim ? 0.5 : 1) }
            .onAppear { dim = true }
            .accessibilityHidden(true)
    }
}

/// Lines of small text that load, as high as they will be.
struct TextSkeleton: View {
    let lines: Int

    var body: some View {
        Text(" ")
            .font(.subheadline)
            .lineSpacing(3)
            .lineLimit(lines, reservesSpace: true)
            .frame(maxWidth: .infinity)
            .overlay { Skeleton().padding(.vertical, 2) }
            .accessibilityHidden(true)
    }
}

/// A poster that loads, with the room its two lines will take.
struct PosterSkeleton: View {
    let size: CGSize
    var tall = false
    /// Keeps the place of a title of two lines, as one in a row mostly has.
    var isLong = false
    /// As `CardText` has it.
    var timed = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Skeleton().frame(width: size.width, height: size.height)
            CardText(title: isLong ? " \n " : " ", subtitle: " ", tall: tall, timed: timed).hidden()
        }
        .frame(width: size.width, alignment: .leading)
    }
}
