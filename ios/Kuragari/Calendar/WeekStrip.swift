import KuragariKit
import SwiftUI

/// The days of a week to tap, a page for each week.
struct WeekStrip: View {
    let weeks: [CalendarWeek]
    /// The one the list is at.
    let week: Int32?
    let selected: Int32
    let go: (Int32) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var shown: Int32?
    /// A finger moves it, or it still runs on from that.
    @State private var swiped = false
    @State private var swipe = Swipe()

    var body: some View {
        ScrollView(.horizontal) {
            // Not lazy: a quick swipe would show a week before it is there.
            HStack(spacing: 0) {
                ForEach(weeks, id: \.id) { week in
                    HStack(spacing: 0) {
                        ForEach(week.days, id: \.id) { day in
                            DayButton(day: day, selected: day.id == selected) { go(day.id) }
                        }
                    }
                    .padding(.horizontal, 8)
                    .containerRelativeFrame(.horizontal)
                }
            }
            .scrollTargetLayout()
        }
        // Not paging: turned sideways, a page is wider than a week.
        .scrollTargetBehavior(OneWeek(swipe: swipe, weeks: weeks.map(\.id), still: week))
        .onScrollGeometryChange(for: CGFloat.self, of: { $0.contentOffset.x + $0.contentInsets.leading }) { swipe.offset = $1 }
        .onScrollGeometryChange(for: CGFloat.self, of: { $0.contentSize.width }) { swipe.length = $1 }
        .scrollPosition(id: $shown)
        .scrollIndicators(.hidden)
        .fixedSize(horizontal: false, vertical: true)
        // Nor the next week beside it then.
        .clipped()
        .onAppear { shown = week }
        .onChange(of: week) { _, week in
            guard !swiped, week != shown else { return }
            withAnimation(reduceMotion ? nil : Theme.move) { shown = week }
        }
        .onScrollPhaseChange { _, phase in
            switch phase {
            case .interacting:
                swiped = true
                swipe.on = true
            case .decelerating where swiped:
                // Takes the list along, from when the finger lets go.
                if let to = swipe.week, weeks.contains(where: { $0.id == to }) { follow(to) }
            case .idle where swiped:
                follow(shown)
                swiped = false
                swipe.on = false
                swipe.week = nil
            case .idle: settle()
            default: break
            }
        }
    }

    /// iOS stops it halfway when its tab is tapped again.
    private func settle() {
        guard let week, let place = weeks.firstIndex(where: { $0.id == week }), swipe.length > 0 else { return }
        let width = swipe.length / CGFloat(weeks.count)
        guard abs(swipe.offset - CGFloat(place) * width) > 1 else { return }
        // It may still say it is there.
        shown = nil
        Task { withAnimation(reduceMotion ? nil : Theme.move) { shown = week } }
    }

    private func follow(_ to: Int32?) {
        if let to, to != week { go(to) }
    }
}

/// Where a finger has the strip, and the week it runs on to.
@MainActor private final class Swipe {
    var on = false
    /// Not a state: it changes with every frame.
    var offset: CGFloat = 0
    /// Of all weeks together.
    var length: CGFloat = 0
    var week: Int32?
}

/// A swipe moves it a week at most. One that is flicked back stays at its
/// week: `viewAligned` goes past that, to the week on the other side.
private struct OneWeek: ScrollTargetBehavior {
    let swipe: Swipe
    let weeks: [Int32]
    /// The week it stays at when it is turned.
    let still: Int32?
    /// Slower, a finger lets go of it where it is. In points a millisecond.
    private static let flick: CGFloat = 0.2

    func updateTarget(_ target: inout ScrollTarget, context: TargetContext) {
        guard !weeks.isEmpty else { return }
        let width = context.contentSize.width / CGFloat(weeks.count)
        guard width > 0 else { return }
        guard swipe.on else {
            if let still = place(still) { target.rect.origin.x = still * width }
            return
        }
        // Caught while it runs on, it counts from the week it runs to.
        let grabbed = context.originalTarget.rect.minX, speed = context.velocity.dx
        let start = place(swipe.week) ?? (grabbed / width).rounded()
        let moved = swipe.offset - grabbed
        let next = abs(speed) < Self.flick ? (swipe.offset / width).rounded() : speed * moved < 0 ? start : start + (speed > 0 ? 1 : -1)
        let to = min(max(next, start - 1, 0), start + 1, CGFloat(weeks.count - 1))
        target.rect.origin.x = to * width
        swipe.week = weeks[Int(to)]
    }

    private func place(_ week: Int32?) -> CGFloat? {
        week.flatMap(weeks.firstIndex(of:)).map { CGFloat($0) }
    }
}

private struct DayButton: View {
    let day: CalendarDay
    let selected: Bool
    let action: () -> Void

    private var isShown: Bool { day.today || !day.entries.isEmpty }

    var body: some View {
        Button(action: action) {
            VStack(spacing: 2) {
                Text(day.weekday)
                    .font(.caption2.weight(.medium))
                    .foregroundStyle(Theme.secondary)
                Text(day.number)
                    .font(.body.weight(selected || day.today ? .bold : .regular).monospacedDigit())
                    .foregroundStyle(selected ? .white : day.today ? Theme.accent : isShown ? Theme.text : Theme.secondary)
                    .frame(width: 36, height: 36)
                    .background { Circle().fill(Theme.brand).opacity(selected ? 1 : 0) }
                Circle()
                    .fill(day.today ? Theme.accent : Theme.secondary)
                    .frame(width: 5, height: 5)
                    .opacity(day.entries.isEmpty ? 0 : 1)
            }
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity)
            .contentShape(.rect)
        }
        .buttonStyle(CardButtonStyle())
        // Seven have to fit beside each other.
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        .animation(Theme.press, value: selected)
        // The list can be at one without anything: an empty week's first.
        .disabled(!isShown && !selected)
        .accessibilityShowsLargeContentViewer { Text("\(day.weekday) \(day.number)") }
        .accessibilityLabel(day.today ? "Today, \(day.label)" : day.label)
        .accessibilityValue(day.entries.isEmpty ? "Nothing" : day.entries.count == 1 ? "1 title" : "\(day.entries.count) titles")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}
