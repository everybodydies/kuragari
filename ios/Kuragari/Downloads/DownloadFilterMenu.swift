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

    var body: some View {
        Menu {
            Section("View") {
                Toggle("Posters", systemImage: "square.grid.2x2", isOn: Binding { posters } set: { _ in show(true) })
                Toggle("List", systemImage: "list.bullet", isOn: Binding { !posters } set: { _ in show(false) })
            }
            // Not pickers, which leave the heading out in a menu.
            Section("Sort By") {
                sort("Date added", .added, descends: true)
                sort("Title", .title, descends: false)
                sort("Size", .size, descends: true)
            }
            OrderSection(words: order, descending: filters.descending) { new in change { $0.descending = new } }
            Section("Watched") {
                pick("Unwatched", \.seen, .unwatched)
                pick("In Progress", \.seen, .progress)
                pick("Watched", \.seen, .watched)
            }
            Section("Auto-download") {
                pick("On", \.auto, true)
                pick("Off", \.auto, false)
            }
            // Always there: when it came, the open menu would go back to its top.
            Button("Clear Filters", systemImage: "xmark") {
                change {
                    $0.seen = nil
                    $0.auto = nil
                }
            }
            .disabled(!isOn)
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
