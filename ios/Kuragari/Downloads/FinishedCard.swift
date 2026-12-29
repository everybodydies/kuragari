import KuragariKit
import SwiftUI

/// What is asked after finishing something: to request the show's next season
/// (nobody answered the message in the player), to rate it, or "Finished with
/// Meridian?" once a show or season is watched and no service hears of it
/// (Settings, Delete when completed). A card over the tab bar, not a sheet: it
/// can turn up during something else, and stays until it is answered.
struct FinishedCard: View {
    /// How high the card is with the gap under it, 0 without one.
    @Binding var covered: CGFloat

    @Environment(AppModel.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var rated: RatingOffer?
    /// It was asked here: starting something else is a no.
    @State private var asked: SeasonOffer?
    /// What the iPhone itself takes at the bottom, 0 with a Home button.
    @State private var edge: CGFloat = 34

    /// Between the card and the end of a page.
    private static let gap: CGFloat = 16

    /// Not under the player, where it would come and go unseen.
    private var isFree: Bool { app.playing == nil && !app.downloads.isSelecting }
    private var season: SeasonOffer? { isFree ? app.seerr.season : nil }
    private var offer: RatingOffer? { isFree && season == nil ? app.tracking.offer : nil }
    private var question: FinishedQuestion? { isFree && season == nil && offer == nil ? app.downloads.finished : nil }
    private var title: String? { season?.title ?? offer.map { "Rate \($0.title)" } ?? question?.title }

    var body: some View {
        ZStack(alignment: .bottom) {
            if let title {
                Group {
                    if let season {
                        SeasonCard(offer: season)
                    } else if let offer {
                        OfferCard(offer: offer) { rated = offer }
                    } else if let question {
                        QuestionCard(question: question)
                    }
                }
                // Larger, it would cover the page.
                .dynamicTypeSize(...DynamicTypeSize.accessibility1)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { covered = $0 + Self.gap }
                .padding(.bottom, TabBar.height(over: edge) + (TabBar.holdsSwitch ? app.toasts.lift : 0))
                .id(title)
                .transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(y: 12)))
            }
        }
        .animation(Theme.move, value: title)
        .animation(Theme.move, value: app.toasts.lift)
        .frame(maxHeight: .infinity, alignment: .bottom)
        .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.bottom } action: { edge = $0 }
        // Typing in Search doesn't lift it over the results.
        .ignoresSafeArea(.keyboard)
        .sheet(item: $rated) { offer in
            RateSheet(title: offer.title, rating: offer.rating, outOfHundred: app.tracking.state?.ratesOutOfHundred == true, offered: true) { app.tracking.endOffer() }
        }
        .onDisappear { app.tracking.endOffer() }
        .onChange(of: season, initial: true) { _, season in if let season { asked = season } }
        .onChange(of: app.playing != nil) { _, plays in
            guard plays, let asked else { return }
            if app.seerr.season == asked { app.seerr.answer(asked, yes: false) }
            self.asked = nil
        }
        .onChange(of: title) { _, title in
            if title == nil { covered = 0 }
            if let title { AccessibilityNotification.Announcement("\(title) You can answer above the tab bar.").post() }
        }
    }
}

enum TabBar {
    /// With the gap over it, from what the iPhone itself takes at the bottom.
    /// The floating bar of iOS 26 is as far from the screen's edge on every
    /// iPhone, the one before sits on what the iPhone takes.
    static func height(over edge: CGFloat) -> CGFloat {
        if #available(iOS 26, *) { max(64, 98 - edge) } else { 64 }
    }

    /// Whether Library's switch is a part of it. iOS 26.0 can't take that away
    /// again on the other tabs.
    static var holdsSwitch: Bool {
        if #available(iOS 26.1, *) { true } else { false }
    }

    /// The switch over the tabs, with its gap.
    static let switchHeight: CGFloat = 56
}

extension EnvironmentValues {
    /// How much of a page's end the card takes.
    @Entry var coveredByCard: CGFloat = 0
}

extension View {
    /// Leaves room for the card at the end of a page. For the scroll view or
    /// list itself: a navigation stack doesn't pass it on.
    func clearsFinishedCard() -> some View { modifier(ClearsFinishedCard()) }
}

private struct ClearsFinishedCard: ViewModifier {
    @Environment(\.coveredByCard) private var covered

    func body(content: Content) -> some View { content.safeAreaPadding(.bottom, covered) }
}

private struct QuestionCard: View {
    let question: FinishedQuestion

    @Environment(AppModel.self) private var app

    var body: some View {
        AskingCard(title: question.title, text: question.text) {
            Button("Keep") { app.downloads.answer(question, delete: false) }
                .buttonStyle(SecondaryButtonStyle())
        } other: {
            Button(role: .destructive) { app.downloads.answer(question, delete: true) } label: {
                Text("Delete \(DownloadChoice.episodes(question.count))")
            }
            .buttonStyle(SecondaryButtonStyle())
        }
    }
}

private struct SeasonCard: View {
    let offer: SeasonOffer

    @Environment(AppModel.self) private var app

    var body: some View {
        AskingCard(title: offer.title, text: offer.what, poster: offer.posterUrl) {
            Button("No Thanks") { app.seerr.answer(offer, yes: false) }
                .buttonStyle(SecondaryButtonStyle())
        } other: {
            Button("Request") { app.seerr.answer(offer, yes: true) }
                .buttonStyle(PrimaryButtonStyle())
        }
    }
}

private struct OfferCard: View {
    let offer: RatingOffer
    let rate: () -> Void

    @Environment(AppModel.self) private var app

    var body: some View {
        AskingCard(title: "Rate \(offer.title)", text: offer.what, poster: offer.posterUrl) {
            Button("Not Now") { app.tracking.endOffer() }
                .buttonStyle(SecondaryButtonStyle())
        } other: {
            Button { rate() } label: { Label("Rate", systemImage: "star") }
                .buttonStyle(PrimaryButtonStyle())
        }
    }
}

extension RatingOffer: @retroactive Identifiable {
    public nonisolated var id: ObjectIdentifier { rating.id }
}

/// A question with two answers, the first one changing nothing.
private struct AskingCard<No: View, Other: View>: View {
    let title: String
    let text: String
    var poster: String?
    @ViewBuilder let no: No
    @ViewBuilder let other: Other

    /// A tap meant for what was here before must not answer.
    @State private var isSettled = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 12) {
                if let poster {
                    Artwork(address: poster, side: 66)
                        .frame(width: 44, height: 66)
                        .clipShape(.rect(cornerRadius: 4))
                        .accessibilityHidden(true)
                }
                VStack(alignment: .leading, spacing: 6) {
                    Text(title)
                        .font(.headline)
                        .foregroundStyle(Theme.text)
                        .lineLimit(3)
                        .accessibilityAddTraits(.isHeader)
                    Text(text)
                        .font(.subheadline)
                        // On glass, grey is lost over a bright poster.
                        .foregroundStyle(Theme.text)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            ViewThatFits(in: .horizontal) {
                // The first takes what it needs, the longer one the rest.
                HStack(spacing: 8) { no.fixedSize(horizontal: true, vertical: false); other }
                VStack(spacing: 8) { no; other }
            }
            .allowsHitTesting(isSettled)
        }
        .task {
            try? await Task.sleep(for: .milliseconds(500))
            isSettled = true
        }
        .padding(16)
        .frame(maxWidth: 480, alignment: .leading)
        .background(.black.opacity(0.65), in: .rect(cornerRadius: 28))
        .glass(in: .rect(cornerRadius: 28), interactive: false)
        // Larger, it would cover the page it only sits on.
        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
        .padding(.horizontal, Theme.margin)
        .accessibilityElement(children: .contain)
    }
}
