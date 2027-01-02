import KuragariKit
import SwiftUI

/// The quality of a file, "4K" and "Atmos", and when a film ends.
struct QualityLine: View {
    let badges: [String]
    /// Of a film that isn't started; one that is says it where its progress is.
    let secondsLeft: Double?

    var body: some View {
        let badges = badges.joined(separator: " · ")
        Group {
            if let secondsLeft {
                ViewThatFits(in: .horizontal) {
                    EndTime(before: badges, secondsLeft: secondsLeft).lineLimit(1)
                    VStack(spacing: 2) {
                        if !badges.isEmpty { Text(badges) }
                        EndTime(secondsLeft: secondsLeft)
                    }
                }
            } else {
                Text(badges)
            }
        }
        .font(.subheadline)
        .foregroundStyle(Theme.secondary)
        .accessibilityElement(children: .combine)
    }
}

/// "2019–2024 · 4 seasons · TV-14 · ★ 8.4", and after it what AniList's and
/// Simkl's users give the title on average, with the service's icon as the star
/// of each. The last is the score of what it was made from, behind an icon for
/// that kind of work.
struct FactsLine: View {
    let facts: String
    let averages: [Average]
    /// They are still about another season.
    let isStale: Bool
    var basedOn: BasedOn?
    /// The averages may be there in a moment: the line shows with them.
    var waits = false

    struct Average: Equatable {
        let service: String
        /// "84" on AniList, "8.4" on Simkl.
        let score: String
    }

    @ScaledMetric(relativeTo: .subheadline) private var icon = 12.0
    /// Here, as another of the layouts below may fit while it is open.
    @State private var tellsSource = false
    /// The scores as it opened: another line would close it.
    @State private var told: [String]?
    /// The work's page, and the same while the popover is still closing.
    @State private var web: WebPage?
    @State private var next: WebPage?

    var body: some View {
        if !facts.isEmpty || hasMore {
            // They come later than the rest: rather a little smaller than on a
            // line of their own, which would move the page.
            ZStack {
                // As high as the line was without them.
                Text(" ").accessibilityHidden(true)
                // In the middle, the words would slide aside for scores that
                // come: another line takes the place of the one without them.
                ViewThatFits(in: .horizontal) {
                    line
                    line.font(.footnote)
                    VStack(spacing: 2) {
                        if !facts.isEmpty { Text(facts) }
                        if hasMore {
                            ViewThatFits(in: .horizontal) {
                                HStack(spacing: 10) {
                                    ForEach(averages, id: \.service) { score($0) }
                                    source
                                }
                                // The source under the services with very large text.
                                VStack(spacing: 2) {
                                    HStack(spacing: 10) { ForEach(averages, id: \.service) { score($0) } }
                                    source
                                }
                            }
                        }
                    }
                }
                .id(told ?? scores)
                // Not while it can't be seen: the old one would show as it goes.
                .transition(waits ? .identity : Self.swap)
            }
            .animation(Theme.appear) { $0.opacity(waits ? 0 : 1) }
            .onChange(of: tellsSource) { told = tellsSource ? scores : nil }
            .showsPage($web)
        }
    }

    /// The old one is gone before the new one comes, or both could be read
    /// through each other.
    private static let swap = AnyTransition.asymmetric(
        insertion: .opacity.animation(Theme.appear.delay(0.1)), removal: .opacity.animation(.easeOut(duration: 0.1))
    )

    /// Another of these, and the words stand elsewhere.
    private var scores: [String] { averages.flatMap { [$0.service, $0.score] } + (isMade ? [basedOn?.icon ?? "", basedOn?.score ?? ""] : []) }

    /// An original story is only among the details.
    private var isMade: Bool { basedOn?.icon.isEmpty == false }
    private var hasMore: Bool { !averages.isEmpty || isMade }

    @ViewBuilder private var source: some View {
        if let basedOn, isMade { SourceScore(basedOn: basedOn, tells: $tellsSource, next: $next, web: $web).dims(isStale) }
    }

    private var line: some View {
        HStack(spacing: 0) {
            Text(facts)
            ForEach(averages, id: \.service) { one in
                if !facts.isEmpty || one.service != averages.first?.service { Text("·").padding(.horizontal, 4) }
                score(one)
            }
            if isMade {
                if !facts.isEmpty || !averages.isEmpty { Text("·").padding(.horizontal, 4) }
                source
            }
        }
        .lineLimit(1)
        .fixedSize()
    }

    private func score(_ one: Average) -> some View {
        HStack(spacing: 4) {
            // Both are named after their service.
            Image(one.service).resizable().scaledToFit().frame(width: icon, height: icon)
            Text(one.score)
        }
        .dims(isStale)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(one.score) out of \(one.service == "AniList" ? 100 : 10) on \(one.service)")
    }
}

/// An icon for the kind of work with its score. A tap says what kind it is and
/// names it, as hovering does on a computer, and one on that opens its page.
private struct SourceScore: View {
    let basedOn: BasedOn
    @Binding var tells: Bool
    @Binding var next: WebPage?
    @Binding var web: WebPage?
    @Environment(AppModel.self) private var app

    private var icon: String {
        switch basedOn.icon {
        case "comic": "rectangle.split.2x2"
        case "light-novel": "text.book.closed"
        case "book": "book"
        case "game": "gamecontroller"
        default: "square.stack.3d.up"
        }
    }
    private var score: String? { basedOn.score.isEmpty ? nil : "\(basedOn.score) out of 100 on AniList" }

    var body: some View {
        Button { (next, tells) = (nil, true) } label: {
            HStack(spacing: 4) {
                Image(systemName: icon).font(.caption)
                if !basedOn.score.isEmpty { Text(basedOn.score) }
            }
            // Room for a finger, without moving what is beside it.
            .padding(12)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .padding(-12)
        .popover(isPresented: $tells) {
            ScrollView {
                Group {
                    if let page = WebPage(basedOn.url) {
                        Button {
                            next = page
                            tells = false
                        } label: { words(opens: true) }
                            .buttonStyle(.plain)
                            .accessibilityHint("Opens it in \(basedOn.site)")
                    } else {
                        words(opens: false)
                    }
                }
                // Not the one line and the centring of the page.
                .lineLimit(nil)
                .multilineTextAlignment(.leading)
            }
            .scrollBounceBehavior(.basedOnSize)
            .presentationCompactAdaptation(.popover)
            // Two can't show at once: the page comes once this is gone.
            .onDisappear {
                guard let page = next else { return }
                app.tracking.opened(page)
                (web, next) = (page, nil)
            }
        }
        .accessibilityLabel([basedOn.said, score].compactMap { $0 }.joined(separator: ", "))
    }

    private func words(opens: Bool) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(basedOn.said).font(.subheadline.weight(.semibold)).foregroundStyle(.white)
            if let score { Text(score).font(.footnote).foregroundStyle(Theme.secondary) }
            if opens {
                HStack(spacing: 4) {
                    Text("Open in \(basedOn.site)")
                    Image(systemName: "arrow.up.right").imageScale(.small)
                }
                .font(.footnote.weight(.semibold))
                .foregroundStyle(Theme.accent)
                .padding(.top, 4)
            }
        }
        // Its height is asked for at this width, or a long name is cut off.
        .frame(width: 260, alignment: .leading)
        .padding()
        // All of it can be tapped.
        .contentShape(Rectangle())
    }
}

/// "42 min left · Ends at 23:07", right as long as it is on screen.
struct EndTime: View {
    var before = ""
    let secondsLeft: Double

    var body: some View {
        TimelineView(.everyMinute) { _ in
            Text(before.isEmpty ? "Ends at \(endsAt(secondsLeft: secondsLeft))" : "\(before) · Ends at \(endsAt(secondsLeft: secondsLeft))")
        }
    }
}

/// "Episode 8 of 12 airs in 3 days · Sat 18:30 · Ends around 30 Jan", gone once
/// it aired. The end goes under it where both don't fit.
struct AiringLine: View {
    let next: AiringEpisode

    var body: some View {
        TimelineView(.everyMinute) { _ in
            if let left = countdown(next: next) {
                let airs = Text("\(left.lead) \(Text(left.when).fontWeight(.semibold).foregroundStyle(left.soon ? Theme.accent : Theme.text)) · \(left.at)")
                Label {
                    if left.end.isEmpty {
                        airs
                    } else {
                        ViewThatFits(in: .horizontal) {
                            Text("\(airs) · \(left.end)").lineLimit(1)
                            VStack(alignment: .leading, spacing: 2) {
                                airs
                                Text(left.end)
                            }
                        }
                    }
                } icon: {
                    Image(systemName: "clock").foregroundStyle(left.soon ? Theme.accent : Theme.secondary)
                }
                .font(.footnote)
                .foregroundStyle(Theme.secondary)
                .accessibilityElement(children: .combine)
            }
        }
    }
}

/// Dates, studio and what the file holds, at the end of a title's page: quiet
/// lines on the page itself, as in Infuse.
struct FactList: View {
    let facts: [Fact]

    @Environment(\.dynamicTypeSize) private var textSize
    @ScaledMetric(relativeTo: .subheadline) private var labels = 112.0

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(facts, id: \.label) { FactLine(fact: $0, labels: textSize.isAccessibilitySize ? nil : labels) }
        }
        .padding(.horizontal, Theme.margin)
        .frame(maxWidth: 640, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Details")
    }
}

private struct FactLine: View {
    let fact: Fact
    /// How wide the labels are; `nil` puts them over the values.
    let labels: CGFloat?

    @Environment(AppModel.self) private var app
    @State private var whole = false

    /// The next episode's goes without its name: Hide spoilers.
    private var value: String { app.look.hideSpoilers ? fact.safeValue : fact.value }

    var body: some View {
        if fact.full.isEmpty {
            line(value)
                .accessibilityElement(children: .combine)
        } else {
            Button { withAnimation(Theme.move) { whole.toggle() } } label: {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    line(whole ? fact.full : value)
                    Image(systemName: "chevron.down")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Theme.secondary)
                        .rotationEffect(.degrees(whole ? 180 : 0))
                }
                .frame(minHeight: 44)
                .contentShape(.rect)
            }
            .buttonStyle(CardButtonStyle())
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(fact.label)
            // Nothing to unfold for who hears it.
            .accessibilityValue(fact.full)
        }
    }

    private func line(_ value: String) -> some View {
        let layout = labels == nil ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2)) : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 12))
        return layout {
            Text(fact.label)
                .foregroundStyle(Theme.secondary)
                .frame(width: labels, alignment: .leading)
            Text(value)
                .foregroundStyle(Theme.text)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .font(.subheadline)
        .multilineTextAlignment(.leading)
        .padding(.vertical, 6)
    }
}
