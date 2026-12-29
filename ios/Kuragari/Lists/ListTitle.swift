import KuragariKit
import SwiftUI

/// What opens from the titles of AniList and Simkl on a page. The page has
/// `opensListed` too.
@Observable
final class ListOpener {
    /// The title the library lacks whose page opens.
    fileprivate var found: FoundPick?
    /// The title to request.
    fileprivate var requested: SeerrPick?
    fileprivate var web: WebPage?
    fileprivate var edited: EntryPick?
    /// The library has it after all.
    fileprivate var route: Route?
    /// The one to request, which Seerr is asked for.
    fileprivate(set) var asked: ListCard?

    /// `source`: the card that was tapped.
    func open(_ card: Card, entry: String, _ size: CGSize, source: String) {
        found = FoundPick(card, entry: entry, size: size, source: source)
    }

    /// Shows what to request of it, once it is known which one it is on Seerr.
    func request(_ one: ListCard) {
        if one.card.kind == "request" { requested = SeerrPick(one.card, entry: one.entry) } else { asked = one }
    }

    /// The same for one of Seerr's.
    func request(_ card: Card) { requested = SeerrPick(card) }

    /// `isAsked` and `isFilm` are what the Calendar knows of it.
    func link(_ one: ListCard, _ app: AppModel, isAsked: Bool = false, isFilm: Bool = false) -> ListLink {
        let stand = isAsked ? .requested : app.seerr.stand(of: one)
        let canRequest = one.card.isMissing && app.seerr.canRequest(stand, isFilm: isFilm || SeerrPick(one.card).isFilm)
        return ListLink(
            service: one.service, add: one.canPlan ? { Task { try? await app.rust?.addToPlanning(entry: one.entry) } } : nil,
            request: canRequest ? { [self] in request(one) } : nil, isAsked: stand.isAsked
        ) { [self] in
            edited = EntryPick(id: one.entry, title: one.card.title)
        } open: { [self] in
            web = WebPage(one.url)
        }
    }

    fileprivate func findPlace(_ app: AppModel) async {
        guard let one = asked, let rust = app.rust else { return }
        let answer: Result<ListPlace, any Error>
        do { answer = .success(try await rust.listPlace(entry: one.entry)) } catch { answer = .failure(error) }
        guard !Task.isCancelled else {
            // The page was left: nothing opens by itself once it is back.
            if asked?.entry == one.entry { asked = nil }
            return
        }
        asked = nil
        switch answer {
        case let .success(place):
            if let card = place.library {
                route = Route(id: card.id, source: one.entry, title: card.title)
            } else if let seerr = place.seerr {
                requested = SeerrPick(seerr, entry: one.entry)
            } else {
                app.toasts.say("Couldn't find \(one.card.title) on Seerr.", error: true)
            }
        case let .failure(error): app.toasts.say(SeerrModel.message(of: error), error: true)
        }
    }
}

extension View {
    /// Shows what `opener` opens.
    func opensListed(_ opener: ListOpener) -> some View { modifier(OpensListed(opener: opener)) }
}

private struct OpensListed: ViewModifier {
    @Bindable var opener: ListOpener

    @Environment(AppModel.self) private var app

    func body(content: Content) -> some View {
        content
            .opens($opener.found)
            .opens($opener.route)
            .sheet(item: $opener.requested) { RequestSheet(pick: $0) }
            .showsPage($opener.web)
            .editsEntry($opener.edited)
            .task(id: opener.asked?.entry) { await opener.findPlace(app) }
    }
}

nonisolated extension Card {
    /// A title that isn't in the library.
    var isMissing: Bool { kind == "request" || kind == "anime" }
}

/// Over the picture of a title while Seerr is asked for it.
struct AskingMark: View {
    var body: some View {
        ProgressView()
            .padding(12)
            .background(Theme.overPicture, in: .circle)
            .transition(.opacity)
    }
}

/// A title on a list or in a catalogue of AniList's or Simkl's.
struct ListTitleCard: View {
    let one: ListCard
    let size: CGSize
    /// Unlike any other card's on the screen.
    let source: String
    let zoom: Namespace.ID
    var tall = false
    /// Says that the library has it, where titles that it lacks show too.
    var tellsLibrary = true
    let opener: ListOpener

    @Environment(AppModel.self) private var app

    private var scores: CardScores { CardScores(service: one.service, average: one.average, own: one.score) }
    private var stand: Stand { app.seerr.stand(of: one) }
    /// Seerr is asked for it.
    private var isAsking: Bool { opener.asked?.entry == one.entry }

    var body: some View {
        if one.card.isMissing {
            missing
        } else {
            CardView(
                card: one.card, size: size, source: source, zoom: zoom, tall: tall,
                // The list's marks aren't the library's, which its page has.
                marks: false, stand: tellsLibrary ? .inLibrary : .missing, scores: scores, listed: opener.link(one, app)
            )
        }
    }

    private var missing: some View {
        Button { opener.open(one.card, entry: one.entry, size, source: source) } label: {
            VStack(alignment: .leading, spacing: 8) {
                CardPicture(card: one.card, size: size, inLibrary: stand == .inLibrary, scores: scores)
                    .overlay {
                        if isAsking { AskingMark() }
                    }
                    .animation(Theme.appear, value: stand)
                    .animation(Theme.appear, value: isAsking)
                    .matchedTransitionSource(id: source, in: zoom) { $0.clipShape(.rect(cornerRadius: Theme.artRadius)) }
                CardText(title: one.card.title, subtitle: one.card.subtitle, notes: CardNotes(stand: stand, scores: scores), tall: tall)
            }
            .frame(width: size.width, alignment: .leading)
            .contentShape(.rect)
        }
        .buttonStyle(CardButtonStyle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(([one.card.spoken, stand.label] + scores.spoken).filter { !$0.isEmpty }.joined(separator: ", "))
        .accessibilityHint("Shows what \(one.service) knows of it")
        .accessibilityAddTraits(.isButton)
        .liftsWhole()
        .contextMenu { ListButtons(link: opener.link(one, app)) }
    }
}
