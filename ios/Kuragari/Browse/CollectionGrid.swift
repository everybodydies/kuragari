import KuragariKit
import SwiftUI

/// What is in a collection or a folder, sorted and filtered as a library is.
/// Each time it's opened, it is all there, oldest first.
struct CollectionGrid: View {
    let details: Details
    let zoom: Namespace.ID
    /// The page's title is gone, so its top is out of sight.
    let isDown: Bool

    @Environment(AppModel.self) private var app
    @Environment(\.titlePage) private var page
    @State private var filters = Self.usual
    @State private var choices: LibraryChoices?
    /// What another order or filter left, `nil` for all of it.
    @State private var found: [Card]?
    /// The filters that `found` is of. Until the new ones are in, it stays, dimmed.
    @State private var shown = Self.usual
    @State private var loading = Loading()
    @State private var loadingChoices = Loading()

    private static let usual: LibraryFilters = {
        var all = LibraryFilters.all
        all.sort = .released
        return all
    }()

    private static let top = "top of the covers"

    private struct Wanted: Equatable {
        var filters: LibraryFilters
        var changes: Int
    }

    private var library: Library { Library(id: details.id, name: details.title, kind: "collection", films: true) }
    private var wanted: Wanted { Wanted(filters: filters, changes: app.changes) }
    private var isStale: Bool { shown != filters }

    var body: some View {
        let cards = found ?? details.items
        VStack(alignment: .leading, spacing: 16) {
            Color.clear.frame(height: 0).id(Self.top).padding(.bottom, -16)
            if let problem = loading.problem { StaleStrip(message: problem) { await load() } }
            if cards.isEmpty {
                NothingMatches(hides: "everything in here") { filters = filters.cleared }.dims(isStale)
            } else {
                CardGrid(cards: cards, zoom: zoom)
                    .id(shown)
                    .transition(.opacity)
                    .dims(isStale)
                    .allowsHitTesting(!isStale)
            }
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                LibraryFilterMenu(filters: filters, films: true, choices: choices) { filters = $0 }.equatable()
            }
        }
        // Another list starts at its top, a little under the bar.
        .onChange(of: filters) { if isDown { page?.scrollTo(Self.top, anchor: UnitPoint(x: 0.5, y: 0.15)) } }
        .task(id: wanted) { await load() }
        .task(id: details.id) { await loadChoices() }
        .keepsTrying(loadingChoices.missed) { await loadChoices() }
        .keepsTrying(loading.missed) { await load() }
    }

    /// Without them the menu still sorts and filters by the rest.
    private func loadChoices() async {
        await loadingChoices.load(app, pictures: false) { try await $0.libraryChoices(library: library) } show: { choices = $0 }
    }

    private func load() async {
        let asked = wanted
        guard filters != Self.usual else {
            withAnimation(Theme.appear) {
                loading.clear()
                (found, shown) = (nil, filters)
            }
            return
        }
        await loading.load(app, wants: { asked == wanted }) { rust in
            var cards: [Card] = []
            var start: UInt32? = 0
            while let from = start {
                let page = try await rust.libraryPage(library: library, filters: asked.filters, start: from, most: 1000)
                guard asked == wanted else { throw CancellationError() }
                cards += page.cards
                start = page.next
            }
            return cards.unique
        } show: { cards in
            (found, shown) = (cards, asked.filters)
        }
    }
}
