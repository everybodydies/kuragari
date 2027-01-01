import KuragariKit
import SwiftUI

/// A day with what it brings.
struct DayView: View {
    let day: CalendarDay
    /// Whose titles are missing, or "".
    var lacks = ""
    /// Filters leave something out.
    let hiding: Bool
    let zoom: Namespace.ID
    let opener: ListOpener
    /// Opens what isn't in the library.
    let open: (CalendarEntry) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(day.today ? "Today, \(day.label)" : day.label)
                .font(.title3.bold())
                .foregroundStyle(day.today ? Theme.accent : day.past ? Theme.secondary : Theme.text)
                .padding(.bottom, lacks.isEmpty ? 6 : 2)
                .accessibilityAddTraits(.isHeader)
            if !lacks.isEmpty {
                Text(lacks).font(.footnote).foregroundStyle(Theme.secondary).padding(.bottom, 6).transition(.opacity)
            }
            if day.entries.isEmpty {
                Text(hiding ? "Nothing here matches" : "Nothing scheduled")
                    .foregroundStyle(Theme.secondary)
                    .padding(.vertical, 6)
            }
            ForEach(day.entries, id: \.key) { entry in
                // As between the rows of a list.
                if entry.key != day.entries.first?.key { Divider().padding(.leading, 64) }
                EntryRow(entry: entry, past: day.past, zoom: zoom, opener: opener) { open(entry) }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Theme.margin)
        // A line that comes as the day moves comes with it, not where it ends up.
        .geometryGroup()
    }
}

/// A week without anything, in one line.
struct QuietWeek: View {
    let week: CalendarWeek

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { words }
            VStack(alignment: .leading, spacing: 2) { words }
        }
        .font(.subheadline)
        .foregroundStyle(Theme.secondary)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Theme.margin)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private var words: some View {
        Text(week.title).fontWeight(.semibold)
        Text("Nothing")
    }
}

extension CalendarEntry {
    /// How large its row shows the picture.
    static let poster = CGSize(width: 52, height: 78)
}

private struct EntryRow: View {
    let entry: CalendarEntry
    let past: Bool
    let zoom: Namespace.ID
    let opener: ListOpener
    let open: () -> Void

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize

    private var inLibrary: Bool { !entry.card.isMissing }
    /// Seerr is asked which title it is there.
    private var isAsking: Bool { opener.asked?.entry == entry.card.id }

    private var route: Route {
        let picture = entry.card.imageUrl.map { Route.Picture(address: $0, side: CalendarEntry.poster.height) }
        return Route(id: entry.card.id, source: entry.key, title: entry.card.title, picture: picture, logoIsOpen: true, line: entry.card.kind == "episode" ? detail : "", progress: entry.status != "airing" ? entry.card.early : nil)
    }

    /// Without the name of an episode that wasn't started: Hide spoilers.
    private var detail: String { app.look.hideSpoilers ? entry.card.safeSubtitle : entry.card.subtitle }

    /// The time has a place of its own.
    private var state: String { entry.status == "airing" && entry.statusLabel == entry.time ? "Airing" : entry.statusLabel }

    /// What stands beside its mark. That of the library needs no words.
    private var words: String {
        [textSize.isAccessibilitySize ? entry.time : "", entry.status == "available" ? "" : state].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    var body: some View {
        Group {
            if inLibrary {
                NavigationLink(value: route) { row }
                    // Its page marks a show as watched, not a single date.
                    .holdMenu { CardMenu(card: entry.card, marks: entry.card.kind != "series") }
            } else {
                Button(action: open) { row }
                    .holdMenu { missingMenu }
            }
        }
        .buttonStyle(CardButtonStyle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(spoken)
        .accessibilityAddTraits(.isButton)
    }

    @ViewBuilder private var missingMenu: some View {
        if entry.card.kind == "anime" {
            // The Calendar has those on the list only.
            let one = ListCard(entry: entry.card.id, card: entry.card, service: entry.service, url: entry.url, average: "", score: "", canPlan: false)
            ListButtons(link: opener.link(one, app, isAsked: entry.status == "requested", isFilm: entry.isFilm))
        } else {
            let stand: Stand = entry.status == "requested" ? .requested : app.seerr.stand(.missing, of: entry.card.id)
            if app.seerr.canRequest(stand, isFilm: SeerrPick(entry.card).isFilm) {
                RequestButton(isAsked: stand.isAsked) { opener.request(entry.card) }
            }
        }
    }

    private var row: some View {
        let layout = textSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 10)) : AnyLayout(HStackLayout(alignment: .center, spacing: 12))
        let marked = app.marked(entry.card)
        return layout {
            Artwork(address: entry.card.imageUrl, side: CalendarEntry.poster.height, symbol: entry.isFilm ? "film" : "tv")
                .frame(width: CalendarEntry.poster.width, height: CalendarEntry.poster.height)
                .overlay(alignment: .bottom) {
                    if marked.progress > 0 { ProgressLine(value: marked.progress) }
                }
                .opacity(past ? 0.6 : 1)
                .overlay(alignment: .topTrailing) { Badge(played: marked.played, unplayed: 0) }
                .clipShape(.rect(cornerRadius: Theme.artRadius))
                .overlay { RoundedRectangle(cornerRadius: Theme.artRadius).strokeBorder(Theme.edge) }
                .overlay { if isAsking { AskingMark() } }
                .animation(Theme.appear, value: isAsking)
                .matchedTransitionSource(id: route.source, in: zoom) {
                    $0.clipShape(.rect(cornerRadius: Theme.artRadius))
                }
            VStack(alignment: .leading, spacing: 3) {
                Text(entry.card.title)
                    .font(.headline)
                    .foregroundStyle(past ? Theme.secondary : Theme.text)
                    .lineLimit(textSize.isAccessibilitySize ? 3 : 2)
                if !detail.isEmpty {
                    Text(detail)
                        .font(.subheadline)
                        .foregroundStyle(Theme.secondary)
                        .lineLimit(textSize.isAccessibilitySize ? 3 : 1)
                }
                HStack(spacing: 6) {
                    StatusMark(status: entry.status, soon: entry.soon)
                    if !words.isEmpty { Text(words).foregroundStyle(entry.soon ? Theme.accent : Theme.secondary) }
                    if entry.card.finale { FinaleLabel().foregroundStyle(past ? Theme.secondary : Theme.text) }
                }
                .font(.subheadline.weight(entry.soon ? .semibold : .regular))
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if !textSize.isAccessibilitySize, !entry.time.isEmpty {
                Text(entry.time)
                    .font(.subheadline.monospacedDigit())
                    .foregroundStyle(past ? Theme.secondary : Theme.text)
            }
        }
        .multilineTextAlignment(.leading)
        .padding(.vertical, 10)
        .contentShape(.rect)
    }

    private var spoken: String {
        [app.marked(entry.card).spoken(entry.card.title, detail), entry.time, state, "from \(entry.source)"].filter { !$0.isEmpty }.joined(separator: ", ")
    }
}

/// Books for what is in the library, a dot for what airs, a ring for what
/// was asked for.
private struct StatusMark: View {
    let status: String
    let soon: Bool

    @ScaledMetric(relativeTo: .footnote) private var size = 7.0

    var body: some View {
        switch status {
        case "available": LibraryMark()
        case "requested": Circle().strokeBorder(Theme.secondary, lineWidth: 1.5).frame(width: size + 2, height: size + 2)
        default: Circle().fill(soon ? Theme.accent : Theme.secondary).frame(width: size, height: size)
        }
    }
}

/// The order inside each day, and what shows.
struct CalendarFilterMenu: View, Equatable {
    let filters: CalendarFilters
    let set: (CalendarFilters) -> Void

    /// The page draws itself again while the menu is open, which would send
    /// the menu back to its top.
    static func == (one: Self, other: Self) -> Bool { one.filters == other.filters }

    private var isOn: Bool { !(filters.sources.isEmpty && filters.kinds.isEmpty && filters.statuses.isEmpty) }

    private static let sources = [("anilist", "AniList"), ("jellyfin", "Jellyfin"), ("seerr", "Seerr")]
    private static let kinds = [("anime", "Anime"), ("show", "Series"), ("movie", "Movies")]
    private static let statuses = [("airing", "Airing"), ("available", "In library"), ("requested", "Requested")]

    var body: some View {
        Menu {
            MenuGroup("Sort each day by", picked: [filters.byTitle ? "Title" : "Air time"]) {
                Toggle("Air Time", isOn: Binding { !filters.byTitle } set: { _ in change { $0.byTitle = false } })
                Toggle("Title", isOn: Binding { filters.byTitle } set: { _ in change { $0.byTitle = true } })
            }
            group("From", \.sources, Self.sources)
            group("Type", \.kinds, Self.kinds)
            group("Status", \.statuses, Self.statuses)
            // Always there and never off: when it came or turned off, the open menu would go back to its top.
            Button("Clear Filters") {
                change {
                    $0.sources = []
                    $0.kinds = []
                    $0.statuses = []
                }
            }
        } label: {
            FilterGlyph(isOn: isOn)
        }
        .filterMenu(isOn: isOn)
    }

    private func change(_ edit: (inout CalendarFilters) -> Void) {
        var new = filters
        edit(&new)
        set(new)
    }

    private func group(_ title: String, _ list: WritableKeyPath<CalendarFilters, [String]>, _ choices: [(key: String, name: String)]) -> some View {
        MenuGroup(title, picked: choices.filter { filters[keyPath: list].contains($0.key) }.map(\.name)) {
            ForEach(choices, id: \.key) { choice in
                Toggle(choice.name, isOn: Binding {
                    filters[keyPath: list].contains(choice.key)
                } set: { on in
                    change { new in
                        new[keyPath: list].removeAll { $0 == choice.key }
                        if on { new[keyPath: list].append(choice.key) }
                    }
                })
            }
        }
    }
}

/// Laid out like the page, so nothing jumps when it arrives.
struct CalendarSkeleton: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            HStack(spacing: 0) {
                ForEach(0 ..< 7, id: \.self) { _ in
                    Skeleton().frame(width: 32, height: 52).frame(maxWidth: .infinity)
                }
            }
            .padding(.horizontal, 8)
            .padding(.top, 8)
            Skeleton().frame(width: 190, height: 18).padding(.horizontal, Theme.margin).padding(.top, 14)
            ForEach(0 ..< 5, id: \.self) { _ in
                HStack(spacing: 12) {
                    Skeleton().frame(width: 52, height: 78)
                    VStack(alignment: .leading, spacing: 8) {
                        Skeleton().frame(width: 170, height: 14)
                        Skeleton().frame(width: 110, height: 12)
                    }
                }
                .padding(.horizontal, Theme.margin)
            }
        }
        .accessibilityElement()
        .accessibilityLabel("Loading")
    }
}
