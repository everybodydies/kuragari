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
/// of each.
struct FactsLine: View {
    let facts: String
    let averages: [Average]
    /// They are still about another season.
    let isStale: Bool

    struct Average: Equatable {
        let service: String
        /// "84" on AniList, "8.4" on Simkl.
        let score: String
    }

    @ScaledMetric(relativeTo: .subheadline) private var icon = 12.0

    var body: some View {
        // One line with and without them, or its words would show twice while
        // they come.
        if !facts.isEmpty || !averages.isEmpty {
            // They come later than the rest: rather a little smaller than on a
            // line of their own, which would move the page.
            ZStack {
                // As high as the line was without them.
                Text(" ").accessibilityHidden(true)
                ViewThatFits(in: .horizontal) {
                    line
                    line.font(.footnote)
                    VStack(spacing: 2) {
                        if !facts.isEmpty { Text(facts) }
                        if !averages.isEmpty { HStack(spacing: 10) { ForEach(averages, id: \.service) { score($0) } } }
                    }
                }
            }
        }
    }

    private var line: some View {
        HStack(spacing: 0) {
            Text(facts)
            ForEach(averages, id: \.service) { one in
                if !facts.isEmpty || one.service != averages.first?.service { Text("·").padding(.horizontal, 4) }
                score(one)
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

/// "Episode 8 airs in 3 days · Sat 18:30", gone once it aired.
struct AiringLine: View {
    let next: AiringEpisode

    var body: some View {
        TimelineView(.everyMinute) { _ in
            if let left = countdown(next: next) {
                Label {
                    Text("Episode \(String(next.episode)) airs \(Text(left.when).fontWeight(.semibold).foregroundStyle(left.soon ? Theme.accent : Theme.text)) · \(left.at)")
                } icon: {
                    Image(systemName: "clock").foregroundStyle(left.soon ? Theme.accent : Theme.secondary)
                }
                .font(.footnote)
                .foregroundStyle(Theme.secondary)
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
