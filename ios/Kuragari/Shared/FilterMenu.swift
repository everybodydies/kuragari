import SwiftUI

/// The picture of a menu that sorts and filters a page.
struct FilterGlyph: View {
    /// Some filter is on.
    let isOn: Bool

    var body: some View {
        // Both, as another picture would close the open menu.
        ZStack {
            Image(systemName: "line.3.horizontal.decrease").opacity(isOn ? 0 : 1)
            Image(systemName: "line.3.horizontal.decrease.circle.fill").foregroundStyle(Theme.accent).opacity(isOn ? 1 : 0)
        }
        .animation(Theme.appear, value: isOn)
    }
}

/// What a menu that sorts and filters a page has in it. Not pickers, which
/// leave the heading of their section out in a menu.
struct MenuPicks<Filters: Equatable> {
    let filters: Filters
    let set: (Filters) -> Void

    func change(_ edit: (inout Filters) -> Void) {
        var new = filters
        edit(&new)
        if new != filters { set(new) }
    }

    /// One of a few.
    func one<Value: Equatable>(_ title: String, _ key: WritableKeyPath<Filters, Value>, _ value: Value) -> some View {
        Toggle(title.titleCased, isOn: Binding { filters[keyPath: key] == value } set: { _ in change { $0[keyPath: key] = value } })
    }

    func only(_ title: String, _ key: WritableKeyPath<Filters, Bool>) -> some View {
        Toggle(title.titleCased, isOn: Binding { filters[keyPath: key] } set: { on in change { $0[keyPath: key] = on } })
    }

    /// Any number of them.
    func several<Value: Equatable>(_ title: String, _ key: WritableKeyPath<Filters, [Value]>, _ value: Value) -> some View {
        Toggle(title, isOn: Binding { filters[keyPath: key].contains(value) } set: { on in
            change { new in
                new[keyPath: key].removeAll { $0 == value }
                if on { new[keyPath: key].append(value) }
            }
        })
    }
}

/// A list of its own in a menu, with what is picked in it under its name. Every
/// group of a menu that filters is one: in a menu too long for its room, iOS
/// moves the list with each pick.
struct MenuGroup<Content: View>: View {
    let title: String
    let picked: [String]
    /// Said while nothing is picked: a line that comes and goes would move the
    /// rows under it.
    let otherwise: String
    @ViewBuilder let content: Content

    init(_ title: String, picked: [String], otherwise: String = "All", @ViewBuilder content: () -> Content) {
        (self.title, self.picked, self.otherwise, self.content) = (title, picked, otherwise, content())
    }

    var body: some View {
        Menu {
            content
        } label: {
            Text(title.titleCased)
            Text(picked.isEmpty ? otherwise : picked.map(\.titleCased).formatted(.list(type: .and, width: .narrow)))
        }
    }
}

/// What the two directions of an order are called, as on the desktop.
struct OrderWords {
    let ascending: String
    let descending: String
    /// The one that people mean first.
    var descends = true

    func name(_ descends: Bool) -> String { descends ? descending : ascending }

    static let title = OrderWords(ascending: "A to Z", descending: "Z to A", descends: false)
    static let date = OrderWords(ascending: "Oldest first", descending: "Newest first")
    static let recent = OrderWords(ascending: "Longest ago", descending: "Most recent")
    static let number = OrderWords(ascending: "Lowest first", descending: "Highest first")
    static let size = OrderWords(ascending: "Smallest first", descending: "Largest first")
    static let episode = OrderWords(ascending: "First to last", descending: "Last to first", descends: false)
    static let progress = OrderWords(ascending: "Least watched first", descending: "Most watched first")
}

/// The two directions of an order, for a menu.
struct OrderSection: View {
    let words: OrderWords
    let descending: Bool
    let set: (Bool) -> Void

    var body: some View {
        Section("Order") {
            choice(words.descends)
            choice(!words.descends)
        }
    }

    private func choice(_ descends: Bool) -> some View {
        Toggle(words.name(descends).titleCased, isOn: Binding { descending == descends } set: { _ in set(descends) })
    }
}

extension View {
    /// How every menu that sorts and filters a page behaves, in its
    /// navigation bar.
    func filterMenu(isOn: Bool) -> some View {
        // Several can be picked in one go.
        menuActionDismissBehavior(.disabled)
            .menuOrder(.fixed)
            .tint(.primary)
            .accessibilityLabel("Filter and sort")
            .accessibilityValue(isOn ? "Filters on" : "")
    }

    /// The menu that a tap on the page's title opens. iOS draws the arrow for
    /// one with nothing in it too, so `shows` leaves it out.
    func titleMenu(_ shows: Bool, @ViewBuilder _ menu: () -> some View) -> some View {
        // Behind the page: around it, the page would be made anew when `shows`
        // changes.
        background { if shows { Color.clear.toolbarTitleMenu(content: menu) } }
    }

    /// A page's title with a quiet line under it, such as how many titles
    /// there are. `opensMenu`: a tap on it opens a menu, which before iOS 26
    /// only the bar's own title does, and that has one line.
    @ViewBuilder func titled(_ title: String, _ line: String, opensMenu: Bool = false) -> some View {
        if #available(iOS 26, *) {
            navigationTitle(title).navigationSubtitle(line)
        } else if opensMenu {
            navigationTitle(line.allSatisfy(\.isWhitespace) ? title : "\(line) · \(title)")
        } else {
            navigationTitle(title).toolbar {
                ToolbarItem(placement: .principal) {
                    VStack(spacing: 0) {
                        Text(title).font(.headline)
                        if !line.isEmpty { Text(line).font(.caption).foregroundStyle(Theme.secondary) }
                    }
                    .lineLimit(1)
                    .accessibilityElement(children: .combine)
                    .accessibilityAddTraits(.isHeader)
                }
            }
        }
    }
}
