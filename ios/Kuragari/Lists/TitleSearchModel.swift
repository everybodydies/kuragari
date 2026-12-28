import KuragariKit
import Observation
import SwiftUI

/// What one of Search's sections has from AniList and Simkl, or from one of
/// them.
@Observable
final class TitleSearchModel {
    /// What else would make it another search.
    struct Wanted: Equatable {
        var words: String
        /// The services it asks, by name.
        var services: String
        var anime: AnimePlaces?
    }

    /// The key of the section.
    let section: String
    /// What was found, and for which words.
    private(set) var found: (words: String, titles: FoundTitles)?
    /// Why the services couldn't be asked, and for which words.
    private(set) var failed: (words: String, why: String)?
    private(set) var isLoadingMore = false

    @ObservationIgnored private var search: (wanted: Wanted, search: TitleSearch)?
    @ObservationIgnored private var loads: TitleSearch?

    init(section: String) { self.section = section }

    /// Asks once the typing rests. Coming back to the page asks nothing again.
    func start(_ wanted: Wanted, _ app: AppModel, request: @escaping () -> [SeerrCard]) async {
        guard !wanted.words.isEmpty, !wanted.services.isEmpty else {
            (search, found, failed) = (nil, nil, nil)
            return
        }
        guard search?.wanted != wanted else { return }
        // AniList takes as few as 30 requests a minute.
        try? await Task.sleep(for: .milliseconds(500))
        guard !Task.isCancelled else { return }
        await ask(wanted, app, request: request)
    }

    /// Asks for all of it again.
    func again(_ wanted: Wanted, _ app: AppModel, request: @escaping () -> [SeerrCard]) async {
        guard !wanted.words.isEmpty, !wanted.services.isEmpty else { return }
        await ask(wanted, app, request: request)
    }

    private func ask(_ wanted: Wanted, _ app: AppModel, request: @escaping () -> [SeerrCard]) async {
        do {
            guard let new = try app.rust?.titleSearch(text: wanted.words, section: section) else { return }
            search = (wanted, new)
        } catch {
            fail(wanted.words, app.failure(error, asked: app.session))
            return
        }
        await load(app, request: request)
    }

    /// The first titles, or more of them. This goes on while another page is
    /// over this one.
    func load(_ app: AppModel, request: @escaping () -> [SeerrCard]) async {
        guard let (wanted, search) = search, loads !== search else { return }
        loads = search
        isLoadingMore = found?.words == wanted.words
        defer {
            if loads === search { (loads, isLoadingMore) = (nil, false) }
        }
        let session = app.session
        do {
            try await search.load()
            await read(app, request: request)
        } catch {
            guard search === self.search?.search else { return }
            fail(wanted.words, app.failure(error, asked: session))
        }
    }

    /// Asks for what a service didn't answer.
    func tryAgain(_ app: AppModel, request: @escaping () -> [SeerrCard]) async {
        guard let search = search?.search else { return }
        try? await search.tryAgain()
        await read(app, request: request)
    }

    /// Shows what is there, without asking anyone. `request`: what Seerr
    /// found, which shows in the upper one of the two sections.
    func read(_ app: AppModel, request: () -> [SeerrCard]) async {
        guard let (wanted, search) = search else { return }
        let cards = request()
        // The user's lists can be long.
        let new = await Task.detached { search.found(request: cards) }.value
        guard search === self.search?.search, cards == request() else { return }
        // The answer before stays until there is one.
        if new.waiting, new.titles.isEmpty, found?.words != wanted.words { return }
        guard found?.words != wanted.words || found?.titles != new || failed != nil else { return }
        withAnimation(found?.words == wanted.words ? nil : Theme.appear) {
            (found, failed) = ((wanted.words, new), nil)
        }
    }

    private func fail(_ words: String, _ why: String?) {
        guard let why else { return }
        if found?.words != words { found = nil }
        failed = (words, why)
    }
}
