import KuragariKit
import Observation
import SwiftUI

/// My list as it was last read, and which of its lists is open.
@Observable
final class MyListModel {
    /// `nil` until it has loaded.
    private(set) var page: MyList?
    /// The filters that the titles in `page` are of: its own are already the
    /// next ones while those load.
    private(set) var shown = ""
    private let loading = Loading()
    var problem: String? { loading.problem }
    var missed: Again? { loading.missed }
    /// The last load has ended, so without a `page` there is nothing to show.
    private(set) var isDone = false
    private var picked: String?
    private var loads = 0
    @ObservationIgnored private let latest = Latest<MyList?>()

    /// Before the page is drawn, or its grey blocks would flash.
    func showAhead(_ app: AppModel) {
        guard page == nil, picked == nil, let list = app.ahead.list else { return }
        show(list)
    }

    func open(_ list: String, _ app: AppModel) {
        // The one before may still be on its way.
        guard list != page?.open || list != picked else { return }
        picked = list
        Task { await read(app, Theme.appear) }
    }

    func filter(_ filters: ListFilters, _ app: AppModel) {
        app.rust?.setListFilters(filters: filters)
        // The next pick changes these, and can come before the list.
        page?.filters = filters
        // Those that stay glide to their new places.
        Task { await read(app, Theme.move) }
    }

    /// `again`: also what was loaded a moment ago. `quietly`: nobody asked, so
    /// what shows stays until there is more.
    func load(_ app: AppModel, again: Bool = false, quietly: Bool = false) async {
        if page == nil, !quietly {
            loading.clear()
            isDone = false
            // Loaded before the page was opened.
            await read(app)
        }
        var new: MyList?
        await loading.load(app, animation: page == nil ? Theme.appear : nil) { rust in
            // One of the services may have answered all the same.
            var failure: (any Error)?
            loads += 1
            do { try await rust.openMyList(again: again) } catch { failure = error }
            loads -= 1
            new = await loaded(rust)
            if let failure { throw failure }
        } show: {
            isDone = true
            show(new)
            loading.misses(page?.again)
        } failed: { _ in
            isDone = true
            show(new)
        }
    }

    /// Shows what is loaded, without asking anyone.
    func read(_ app: AppModel, _ animation: Animation? = nil) async {
        guard let rust = app.rust else { return }
        let session = app.session
        let new = await loaded(rust)
        guard session == app.session else { return }
        withAnimation(animation) { show(new) }
    }

    private func loaded(_ rust: Kuragari) async -> MyList? {
        await latest.read { [self] in
            let picked = picked
            return { rust.myList(open: picked) }
        }
    }

    private func show(_ new: MyList?) {
        // There is none while one service loads for the first time. What the
        // other one has stays until then.
        guard new != nil || loads == 0 else { return }
        page = new
        shown = new.map { String(describing: $0.filters) } ?? ""
    }
}
