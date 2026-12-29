#if DEBUG
import Foundation
import KuragariKit

/// The calendar.
nonisolated class DemoCalendar: DemoTitles, @unchecked Sendable {
    private var calendarWeeks = isQuiet ? -1 ..< 1 : -1 ..< 4
    private var calendarFilters = CalendarFilters(sources: [], kinds: [], statuses: [], byTitle: false)
    private var calendarOpened = false

    /// Nothing airs after today.
    private static let isQuiet = ProcessInfo.processInfo.arguments.contains("-demo-quiet")
    static let today = Int32(Date.now.timeIntervalSince1970 / 86400)
    /// Day 0 was a Thursday.
    private static let monday = today - (today + 3) % 7

    override func openCalendar(day: Int32?, again: Bool) async throws {
        try await answer()
        calendarOpened = true
    }

    override func moreCalendar(before: Bool) async throws {
        try await answer()
        calendarWeeks = before ? -9 ..< calendarWeeks.upperBound : calendarWeeks.lowerBound ..< min(calendarWeeks.upperBound + 4, 16)
    }

    override func setCalendarFilters(filters: CalendarFilters) { calendarFilters = filters }

    override func calendar() -> CalendarPage? {
        guard calendarOpened else { return nil }
        var hiding = false
        let weeks = calendarWeeks.map { n in
            let id = Self.monday + Int32(n) * 7
            let days = (id ..< id + 7).map { day in
                let all = calendarEntries(day)
                let entries = all.filter { calendarFilters.statuses.isEmpty || calendarFilters.statuses.contains($0.status) }
                hiding = hiding || entries.count < all.count
                return CalendarDay(
                    id: day, number: Self.format(day, "d"), weekday: Self.format(day, "EEE"), label: Self.format(day, "EEEE d MMMM"),
                    month: Self.format(day, "MMMM yyyy"), today: day == Self.today, past: day < Self.today, entries: entries
                )
            }
            return CalendarWeek(id: id, title: "\(Self.format(id, "d MMM")) to \(Self.format(id + 6, "d MMM yyyy"))", days: days)
        }
        return CalendarPage(
            weeks: weeks, today: Self.today, hasEarlier: kind != .empty && calendarWeeks.lowerBound > -9, hasLater: kind != .empty && !Self.isQuiet && calendarWeeks.upperBound < 16,
            endTitle: "That's everything with a date so far", endText: "Dates go up to 20 Jan 2027 on AniList and 4 Mar 2027 on Seerr. New ones show up here once they're known.",
            failed: kind == .worst ? "Couldn't reach AniList just now, so its titles are missing." : "",
            missing: kind == .empty || ownApps ? ["AniList", "Seerr"] : [], filters: calendarFilters, hiding: hiding
        )
    }

    private static func format(_ day: Int32, _ pattern: String) -> String {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_GB")
        format.timeZone = .gmt
        format.dateFormat = pattern
        return format.string(from: Date(timeIntervalSince1970: Double(day) * 86400))
    }

    private func calendarEntries(_ day: Int32) -> [CalendarEntry] {
        let ahead = Int(day - Self.today)
        // Two weeks in the middle have nothing.
        guard kind != .empty, !Self.isQuiet || ahead <= 0, !(15 ... 28).contains(ahead), ahead % 3 != 1 || kind == .worst else { return [] }
        return (0 ..< (kind == .worst ? (ahead == 0 ? 40 : 6) : 1 + abs(ahead) % 4)).map { n in
            let which = (n + abs(ahead)) % 4
            let number = (n + abs(ahead)) % 6
            var card = self.card(number)
            card.kind = ["episode", "anime", "request", "series"][which]
            if which == 1 { card.id = "al:\(number + 1)" }
            if which == 2 { card.id = "movie:\(number)" }
            card.subtitle = which == 2 ? "Movie" : "S2 · E\(n + 1) · \(names[(number + 1) % names.count])"
            card.played = which == 0 && ahead < 0
            card.unplayed = 0
            card.finale = which % 2 == 1 && n % 2 == 0
            let time = which == 2 ? "" : "\(10 + n % 12):30"
            return CalendarEntry(
                key: "\(day) \(n)", card: card, time: time,
                status: ["available", "airing", "requested", "airing"][which],
                statusLabel: ["In library", ahead < 0 ? "Aired" : ahead == 0 ? "In 40 min" : time, "Requested", ahead < 0 ? "Aired" : time][which],
                soon: which == 1 && ahead == 0, source: ["Jellyfin", "AniList", "Seerr", "AniList · Jellyfin"][which],
                service: which == 1 ? "AniList" : "", url: which == 1 ? "https://anilist.co/anime/1" : ""
            )
        }
    }
}
#endif
