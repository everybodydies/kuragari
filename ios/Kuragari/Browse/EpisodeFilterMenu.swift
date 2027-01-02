import KuragariKit
import SwiftUI

/// The order of a season's list, and what shows.
struct EpisodeFilterMenu: View, Equatable {
    let filters: EpisodeFilters
    /// The season has episodes that are marked as filler.
    let hasFiller: Bool
    let set: (EpisodeFilters) -> Void

    /// The page draws itself again while the menu is open, which would send
    /// the menu back to its top.
    static func == (one: Self, other: Self) -> Bool { (one.filters, one.hasFiller) == (other.filters, other.hasFiller) }

    private var picks: MenuPicks<EpisodeFilters> { MenuPicks(filters: filters, set: set) }
    private var seenName: String? {
        switch filters.seen {
        case .unwatched: "Unwatched"
        case .watched: "Watched"
        case .progress: "In Progress"
        case nil: nil
        }
    }

    var body: some View {
        Menu {
            MenuGroup("Order", picked: [OrderWords.episode.name(filters.descending)]) {
                picks.one(OrderWords.episode.ascending, \.descending, false)
                picks.one(OrderWords.episode.descending, \.descending, true)
            }
            MenuGroup("Watched", picked: seenName.map { [$0] } ?? []) {
                picks.one("All", \.seen, nil)
                picks.one("Unwatched", \.seen, .unwatched)
                picks.one("In Progress", \.seen, .progress)
                picks.one("Watched", \.seen, .watched)
            }
            Section("Only") { picks.only("Downloaded", \.downloaded) }
            if hasFiller || filters.hidesFiller { Section("Hide") { picks.only("Filler", \.hidesFiller) } }
            // Always there and never off: when it came or turned off, the open menu would go back to its top.
            Button("Clear Filters") { picks.change { $0 = $0.cleared } }
        } label: {
            FilterGlyph(isOn: filters.isOn)
        }
        .filterMenu(isOn: filters.isOn)
    }
}
