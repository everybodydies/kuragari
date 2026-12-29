import KuragariKit
import SwiftUI

nonisolated extension LibraryFilters {
    /// A library nobody has sorted or filtered.
    static let all = LibraryFilters(sort: .title, descending: false, watched: "", favourites: false, genres: [], decades: [], rating: 0, uhd: false, hdr: false)

    /// Some of the library is left out.
    var isOn: Bool { self != cleared }

    /// All of the library, in the same order.
    var cleared: LibraryFilters {
        var new = Self.all
        (new.sort, new.descending) = (sort, descending)
        return new
    }

    /// What is in both lists is in the same order.
    func isSorted(as other: Self) -> Bool { sort == other.sort && descending == other.descending }

    static func name(_ decade: Int32) -> String { "\(String(decade))s" }
}

/// The order of a library, and what shows.
struct LibraryFilterMenu: View, Equatable {
    let filters: LibraryFilters
    /// The library has films or videos.
    let films: Bool
    /// `nil` until the server has said.
    let choices: LibraryChoices?
    let set: (LibraryFilters) -> Void

    static func == (one: Self, other: Self) -> Bool {
        one.filters == other.filters && one.films == other.films && one.choices == other.choices
    }

    private var picks: MenuPicks<LibraryFilters> { MenuPicks(filters: filters, set: set) }

    var body: some View {
        Menu {
            MenuGroup("Sort by", picked: [sortName, order.name(filters.descending)]) {
                Section {
                    sort("Title", .title)
                    sort("Date added", .added)
                    sort("Release date", .released)
                    sort("Rating", .rating)
                    sort("Last watched", .watched)
                }
                OrderSection(words: order, descending: filters.descending) { new in picks.change { $0.descending = new } }
            }
            MenuGroup("Show", picked: watchedName.map { [$0] } ?? []) {
                picks.one("All", \.watched, "")
                picks.one("Unwatched", \.watched, "unwatched")
                picks.one("Watched", \.watched, "watched")
                if films { picks.one("In Progress", \.watched, "progress") }
            }
            MenuGroup("Only", picked: only, otherwise: "None") {
                picks.only("Favourites", \.favourites)
                // A show's quality is that of its episodes.
                if films {
                    picks.only("4K", \.uhd)
                    picks.only("HDR", \.hdr)
                }
            }
            Group {
                if !genres.isEmpty {
                    MenuGroup("Genre", picked: filters.genres.sorted()) {
                        ForEach(genres, id: \.self) { picks.several($0, \.genres, $0) }
                    }
                }
                if !decades.isEmpty {
                    MenuGroup("Released", picked: filters.decades.sorted(by: >).map(LibraryFilters.name)) {
                        ForEach(decades, id: \.self) { picks.several(LibraryFilters.name($0), \.decades, $0) }
                    }
                }
                MenuGroup("Minimum rating", picked: filters.rating > 0 ? ["\(filters.rating) or higher"] : [], otherwise: "Any") {
                    picks.one("Any", \.rating, 0)
                    ForEach([6, 7, 8] as [UInt8], id: \.self) { picks.one("\($0) or higher", \.rating, $0) }
                }
            }
            // Always there and never off: when it came or turned off, the open menu would go back to its top.
            // With none on it does nothing, or an order that only Home asked for would be kept.
            Button("Clear Filters") { picks.change { $0 = $0.cleared } }
        } label: {
            FilterGlyph(isOn: filters.isOn)
        }
        .filterMenu(isOn: filters.isOn)
    }

    private var sortName: String {
        switch filters.sort {
        case .title: "Title"
        case .added: "Date added"
        case .released: "Release date"
        case .rating: "Rating"
        case .watched: "Last watched"
        }
    }

    private var watchedName: String? { ["unwatched": "Unwatched", "watched": "Watched", "progress": "In Progress"][filters.watched] }

    private var only: [String] {
        [(filters.favourites, "Favourites"), (filters.uhd, "4K"), (filters.hdr, "HDR")].filter(\.0).map(\.1)
    }

    private var order: OrderWords {
        switch filters.sort {
        case .title: .title
        case .added, .released: .date
        case .rating: .number
        case .watched: .recent
        }
    }

    /// What is picked stays in the list, so it can be taken out again, also
    /// while the server hasn't answered or when it has none of it any more.
    private var genres: [String] {
        let known = choices?.genres ?? []
        return filters.genres.filter { !known.contains($0) }.sorted() + known
    }

    private var decades: [Int32] { Set((choices?.decades ?? []) + filters.decades).sorted(by: >) }

    private func sort(_ title: String, _ by: LibrarySort) -> some View {
        Toggle(title.titleCased, isOn: Binding { filters.sort == by } set: { _ in
            picks.change { new in
                guard new.sort != by else { return }
                // The order people mean first: A to Z, but newest and best.
                (new.sort, new.descending) = (by, by != .title)
            }
        })
    }
}
