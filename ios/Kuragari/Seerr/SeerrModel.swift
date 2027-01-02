import KuragariKit
import Observation
import SwiftUI
import UIKit

/// Seerr, as the Rust side last said, and its rows for Home.
@Observable
final class SeerrModel {
    /// `nil` until the Rust side is up.
    private(set) var state: Seerr?
    private(set) var rows: [SeerrRow] = []
    /// Seerr's rows couldn't be loaded, and none are there from before.
    private(set) var rowsProblem: String?
    /// Why they didn't load, if it can pass.
    private(set) var rowsMissed: Again?
    /// They have been asked for since they were wanted.
    var rowsAnswered: Bool { rowsLoaded != nil }
    private(set) var requests: SeerrRequests?
    /// Counts changes to which requests there are and how they stand.
    private(set) var answers = 0
    /// They were read a moment ago, and have changed since.
    @ObservationIgnored private var isResting = false
    @ObservationIgnored private var isStale = false
    /// The next season of what was just watched, to request or not.
    private(set) var season: SeasonOffer?
    /// How many of everyone's requests wait for this account's answer.
    private(set) var waiting = 0

    /// It was connected or disconnected.
    @ObservationIgnored var linkChanged: () -> Void = {}

    private let toasts: Toasts
    private var rust: Kuragari?
    private var listening: Task<Void, Never>?
    /// When `rows` were loaded, and what for.
    private var rowsLoaded: (at: ContinuousClock.Instant, wanted: RowsWanted)?

    init(toasts: Toasts) { self.toasts = toasts }

    var connected: Bool { state?.connected == true }
    var showsInSearch: Bool { connected && state?.settings.inSearch == true }

    /// Connects to the saved Seerr. Only the first call does anything.
    func start(_ rust: Kuragari) {
        guard listening == nil else { return }
        self.rust = rust
        state = rust.seerr()
        let (heard, listener) = AsyncStream.makeStream(of: Heard.self)
        listening = Task { [weak self] in
            for await one in heard { self?.hear(one) }
        }
        do {
            rust.undoLasts(seconds: Toasts.offerSeconds)
            try rust.startSeerr(listener: Listener(heard: listener))
        } catch {
            toasts.say("Seerr couldn't start.", error: true)
        }
    }

    private func hear(_ heard: Heard) {
        switch heard {
        case let .changed(new):
            defer { linkChanged() }
            withAnimation(Theme.appear) {
                state = new
                if !new.connected { take(nil) }
            }
        case let .said(message, error, offer, group):
            toasts.say(message, error: error, offer: offer.map { offer in
                Toasts.Offer(id: offer.id, label: offer.label) { [weak self] in self?.rust?.takeOffer(id: offer.id) }
            }, group: group)
        case let .offerOver(id): toasts.end(offer: id)
        case .requests: readSoon()
        case let .season(offer): season = offer
        }
    }

    /// The app is in front again.
    func resume() {
        guard listening != nil else { return }
        // VoiceOver may be on now.
        rust?.undoLasts(seconds: Toasts.offerSeconds)
        rust?.resumeSeerr()
    }

    /// The app is about to be suspended. What was just requested still goes
    /// to Seerr.
    func leave() {
        guard let rust, connected else { return }
        let app = UIApplication.shared
        var time = UIBackgroundTaskIdentifier.invalid
        time = app.beginBackgroundTask(withName: "Send requests to Seerr") {
            app.endBackgroundTask(time)
            time = .invalid
        }
        Task {
            await rust.finishSeerr(seconds: 15)
            app.endBackgroundTask(time)
        }
    }

    // MARK: Settings

    func connect(address: String, key: String) { rust?.connectSeerr(address: address, apiKey: key) }

    /// Also stops connecting.
    func disconnect() { rust?.disconnectSeerr() }

    func set(_ change: (inout SeerrSettings) -> Void) {
        guard var settings = state?.settings else { return }
        change(&settings)
        do {
            try rust?.setSeerrSettings(settings: settings)
        } catch {
            say(error)
        }
    }

    // MARK: Titles

    /// Where a title stands, with what was requested here since it was loaded.
    func stand(of card: SeerrCard) -> Stand { stand(card.stand, of: card.card.id) }

    func stand(_ stand: Stand, of id: String) -> Stand {
        guard stand == .missing || stand == .partial, state?.requested.contains(id) == true else { return stand }
        return .requested
    }

    /// The same of a title on a list that the library lacks: what is asked for
    /// may be another season of its show.
    func stand(of one: ListCard) -> Stand { stand(.missing, of: one) }

    /// `stand`: what Seerr said of it.
    func stand(_ stand: Stand, of one: ListCard) -> Stand { self.stand(stand, of: one.askedAs.isEmpty ? one.card.id : one.askedAs) }

    /// A title that stands so can be requested, or more of a show that was.
    func canRequest(_ stand: Stand, isFilm: Bool) -> Bool {
        connected && (stand == .missing || stand == .partial || stand.isAsked && !isFilm)
    }

    /// Its page on Seerr's site, or the search for its name there if Seerr
    /// doesn't have it. `id`: Seerr's, or that of its entry on a list.
    func page(of id: String) async -> WebPage? {
        let address = try? await rust?.seerrWebPage(id: id)
        let page = address.flatMap { WebPage($0) }
        if page == nil, !Task.isCancelled { toasts.say("Couldn't open Seerr.", error: true) }
        return page
    }

    /// What Home's rows depend on.
    struct RowsWanted: Equatable {
        var shown: Bool
        var changes: UInt32
        /// Some of the titles are the server's.
        var session: Int
    }

    func rowsWanted(_ app: AppModel) -> RowsWanted {
        RowsWanted(shown: app.showsSeerrOnHome, changes: state?.changes ?? 0, session: app.session)
    }

    /// Loads Home's rows, unless they are from the last 15 minutes.
    func loadRows(_ app: AppModel, again: Bool = false) async {
        let wanted = rowsWanted(app)
        guard let rust, wanted.shown else {
            withAnimation(Theme.move) { rows = [] }
            rowsProblem = nil
            (rowsLoaded, rowsMissed) = (nil, nil)
            return
        }
        if let rowsLoaded, !again, rowsMissed == nil, rowsLoaded.wanted == wanted, ContinuousClock.now - rowsLoaded.at < .seconds(15 * 60) { return }
        if let rowsLoaded, rowsLoaded.wanted.session != wanted.session { rows = [] }
        var new: SeerrRows?
        var (missed, problem): (Again?, String?) = (nil, nil)
        do {
            new = try await rust.seerrRows()
            missed = new?.again
        } catch {
            (missed, problem) = (error.again, Self.message(of: error))
        }
        guard !Task.isCancelled, wanted == rowsWanted(app) else { return }
        withAnimation(Theme.move) {
            // Without an answer, what was there stays.
            if let new {
                let rows = missed == nil ? new.rows : Self.joined(self.rows, new.rows)
                if rows != self.rows { self.rows = rows }
            }
        }
        (rowsMissed, rowsProblem) = (missed, problem)
        if new != nil { rowsLoaded = (.now, wanted) }
    }

    /// `old`, with those of its rows that `new` has. Something of `new` is
    /// missing.
    private static func joined(_ old: [SeerrRow], _ new: [SeerrRow]) -> [SeerrRow] {
        guard new.allSatisfy({ row in old.contains { $0.key == row.key } }) else { return new }
        return old.map { row in new.first { $0.key == row.key } ?? row }
    }

    /// False when it can't be requested now. Why is said.
    func request(_ title: SeerrTitle, seasons: [UInt32], quality: SeerrQuality?, entry: String? = nil) -> Bool {
        guard let rust else { return false }
        do {
            try rust.requestTitle(
                id: title.id, title: title.title, seasons: seasons, quality: quality, undoSeconds: Toasts.offerSeconds, entry: entry
            )
            return true
        } catch {
            say(error)
            return false
        }
    }

    /// It isn't asked about again either way.
    func answer(_ offer: SeasonOffer, yes: Bool) {
        season = nil
        rust?.answerSeason(show: offer.show, season: offer.season, yes: yes)
    }

    /// Something else plays instead: it is asked once more another time.
    func leaveOpen(_ offer: SeasonOffer) {
        rust?.leaveSeasonOpen(show: offer.show, season: offer.season)
    }

    // MARK: The list of requests

    /// At once, but not again for each of the titles that come in one by one.
    private func readSoon() {
        guard !isResting else { return isStale = true }
        readRequests()
        isResting = true
        Task {
            while true {
                try? await Task.sleep(for: .milliseconds(200))
                guard isStale else { break }
                readRequests()
            }
            isResting = false
        }
    }

    private func readRequests() {
        isStale = false
        let new = rust?.seerrRequests()
        withAnimation(Theme.move) { take(new) }
    }

    private func take(_ new: SeerrRequests?) {
        guard new != requests else { return }
        if new?.rows.map(\.id) != requests?.rows.map(\.id) || new?.rows.map(\.status) != requests?.rows.map(\.status) { answers += 1 }
        requests = new
    }

    func loadRequests(more: Bool = false) async throws {
        try await rust?.loadSeerrRequests(more: more)
    }

    /// Quietly: without an answer, what was known stays.
    func countWaiting() async {
        guard let rust, connected else { return waiting = 0 }
        guard let count = try? await rust.seerrWaiting(), !Task.isCancelled else { return }
        waiting = Int(count)
    }

    func showRequests(onlyMine: Bool) {
        rust?.showMyRequests(onlyMine: onlyMine)
        // Not a moment later: the switch would go back in between.
        readRequests()
    }

    func change(_ request: SeerrRequest, _ change: RequestChange) {
        guard let rust else { return }
        Task { await rust.changeRequest(id: request.id, change: change) }
    }

    /// The same from the sheet of a title. Ends when the title can be read again.
    func change(_ title: SeerrTitle, _ request: SeerrWindowRequest, _ change: RequestChange) async {
        await rust?.changeTitleRequest(titleId: title.id, name: title.title, id: request.id, change: change)
    }

    private func say(_ error: any Error) { toasts.say(Self.message(of: error), error: true) }

    static func message(of error: any Error) -> String {
        if case let KuragariError.Failed(message, _, _) = error { return message }
        return error.localizedDescription
    }
}

private nonisolated enum Heard: Sendable {
    case changed(Seerr)
    case said(String, error: Bool, offer: SeerrOffer?, group: MessageGroup?)
    case offerOver(UInt64)
    case requests
    case season(SeasonOffer?)
}

/// Hears the Rust side on its threads and passes it on in order.
private nonisolated final class Listener: SeerrListener {
    let heard: AsyncStream<Heard>.Continuation

    init(heard: AsyncStream<Heard>.Continuation) { self.heard = heard }

    func changed(seerr: Seerr) { heard.yield(.changed(seerr)) }
    func said(message: String, error: Bool, offer: SeerrOffer?, group: MessageGroup?) {
        heard.yield(.said(message, error: error, offer: offer, group: group))
    }
    func offerOver(id: UInt64) { heard.yield(.offerOver(id)) }
    func requestsChanged() { heard.yield(.requests) }
    func seasonOffered(offer: SeasonOffer?) { heard.yield(.season(offer)) }
}
