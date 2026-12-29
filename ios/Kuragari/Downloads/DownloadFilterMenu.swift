import KuragariKit
import SwiftUI

/// Sorts and filters the downloads.
struct DownloadFilterMenu: View, Equatable {
    let filters: DownloadFilters
    /// They show as posters, not as a list.
    let posters: Bool
    let set: (DownloadFilters) -> Void
    let show: (_ posters: Bool) -> Void

    /// The page draws itself again while the menu is open, which would send
    /// the menu back to its top.
    static func == (one: Self, other: Self) -> Bool { one.filters == other.filters && one.posters == other.posters }

    private var isOn: Bool { filters.seen != nil || filters.auto != nil }

    private var order: OrderWords {
        switch filters.sort {
        case .added: .date
        case .title: .title
        case .size: .size
        }
    }

    private var sortName: String {
        switch filters.sort {
        case .added: "Date added"
        case .title: "Title"
        case .size: "Size"
        }
    }

    private var seenName: String? {
        switch filters.seen {
        case .unwatched: "Unwatched"
        case .progress: "In Progress"
        case .watched: "Watched"
        case nil: nil
        }
    }

    var body: some View {
        Menu {
            MenuGroup("View", picked: [posters ? "Posters" : "List"]) {
                Toggle("Posters", isOn: Binding { posters } set: { _ in show(true) })
                Toggle("List", isOn: Binding { !posters } set: { _ in show(false) })
            }
            MenuGroup("Sort by", picked: [sortName, order.name(filters.descending)]) {
                Section {
                    sort("Date added", .added, descends: true)
                    sort("Title", .title, descends: false)
                    sort("Size", .size, descends: true)
                }
                OrderSection(words: order, descending: filters.descending) { new in change { $0.descending = new } }
            }
            MenuGroup("Watched", picked: seenName.map { [$0] } ?? []) {
                pick("Unwatched", \.seen, .unwatched)
                pick("In Progress", \.seen, .progress)
                pick("Watched", \.seen, .watched)
            }
            MenuGroup("Auto-download", picked: filters.auto.map { [$0 ? "On" : "Off"] } ?? []) {
                pick("On", \.auto, true)
                pick("Off", \.auto, false)
            }
            // Always there and never off: when it came or turned off, the open menu would go back to its top.
            Button("Clear Filters") {
                change {
                    $0.seen = nil
                    $0.auto = nil
                }
            }
        } label: {
            FilterGlyph(isOn: isOn)
        }
        .filterMenu(isOn: isOn)
    }

    private func change(_ edit: (inout DownloadFilters) -> Void) {
        var new = filters
        edit(&new)
        set(new)
    }

    private func sort(_ name: String, _ by: DownloadSort, descends: Bool) -> some View {
        Toggle(name.titleCased, isOn: Binding { filters.sort == by } set: { _ in
            // Picked again, it keeps its direction.
            guard filters.sort != by else { return }
            change {
                $0.sort = by
                $0.descending = descends
            }
        })
    }

    /// One of a group at most: a second tap lets all of it show again.
    private func pick<Value: Equatable>(_ name: String, _ which: WritableKeyPath<DownloadFilters, Value?>, _ value: Value) -> some View {
        Toggle(name, isOn: Binding { filters[keyPath: which] == value } set: { on in change { $0[keyPath: which] = on ? value : nil } })
    }
}
