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
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var filters = Self.usual
    @State private var choices: LibraryChoices?
    /// What another order or filter left, `nil` for all of it.
    @State private var found: [Card]?
    /// The filters that `found` is of. Until the new ones are in, it stays, dimmed.
    @State private var shown = Self.usual
    /// Counts the lists that came in over the one before.
    @State private var walls = 0
    @State private var places = PosterPlaces()
    /// `isDown` as it is when an answer comes, not as it was when it was asked for.
    @State private var isLeft = false
    @State private var loading = Loading()
    @State private var loadingChoices = Loading()
    @State private var saysStale = false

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
            // Others were asked for, and didn't come.
            if saysStale || isStale, let problem = loading.problem { StaleStrip(message: problem) { await load() } }
            if cards.isEmpty {
                NothingMatches(hides: "everything in here") { filters = filters.cleared }.dims(isStale)
            } else {
                CardGrid(cards: cards, zoom: zoom, filters: String(describing: shown), places: places)
                    .dims(isStale, then: Theme.move)
                    .allowsHitTesting(!isStale)
                    .id(walls)
                    .transition(.wall(arrives: places.isNext))
            }
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                LibraryFilterMenu(filters: filters, films: true, choices: choices) { filters = $0 }.equatable()
            }
        }
        .onChange(of: isDown, initial: true) { isLeft = isDown }
        // Another list starts at its top, a little under the bar.
        .onChange(of: filters) { if isDown { page?.scrollTo(Self.top, anchor: UnitPoint(x: 0.5, y: 0.15)) } }
        .task(id: wanted) { await load() }
        .task(id: details.id) { await loadChoices() }
        .keepsTrying(loadingChoices.missed) { await loadChoices() }
        .keepsTrying(loading.missed) { await load() }
        .saysLate(loading.problem != nil, $saysStale)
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
            }
            take(nil, of: filters)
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
        } show: { take($0, of: asked.filters) }
    }

    /// The covers that stay glide to their new places. From further down, the new
    /// ones arrive over the old.
    private func take(_ cards: [Card]?, of new: LibraryFilters) {
        let isNew = new != shown
        let glides = isNew && !isLeft && !reduceMotion
        let wasEmpty = (found ?? details.items).isEmpty
        withAnimation(glides ? Theme.move : Theme.appear) {
            // After none there is no grid, so the next one is a new one too.
            if isNew && !glides || wasEmpty {
                walls += 1
                places = PosterPlaces(isNext: !reduceMotion)
            }
            (found, shown) = (cards, new)
        }
    }
}
