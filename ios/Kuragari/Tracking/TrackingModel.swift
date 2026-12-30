import KuragariKit
import Observation
import SwiftUI

/// Simkl, AniList and MyAnimeList, as the Rust side last said.
@Observable
final class TrackingModel {
    /// `nil` until the Rust side is up.
    private(set) var state: Tracking?
    /// Counts changes to where titles stand, so pages ask again.
    private(set) var standings = 0
    /// Counts changes to what My list shows of what is loaded.
    private(set) var lists = 0
    /// Asks for a rating of what was just finished.
    private(set) var offer: RatingOffer?
    /// Counts changes to which rows Discover has.
    private(set) var discoverRows = 0
    /// The pages to sign in on, while that is under way. Each shows on its
    /// service's screen, also if that is opened later.
    var signInPages: [TrackingService: WebPage] = [:]

    private var rust: Kuragari?
    private var listening: Task<Void, Never>?
    private let toasts: Toasts

    init(toasts: Toasts) { self.toasts = toasts }

    /// Whether a service is signed in to.
    var connected: Bool { !connectedServices.isEmpty }

    var connectedServices: [TrackingService] { TrackingService.all.filter { state(of: $0)?.connected == true } }

    /// Whether AniList or MyAnimeList has the user's anime. Without that, anime
    /// is on Simkl alone.
    var hasAnimeList: Bool {
        guard let state else { return false }
        return state.anilist.connected || state.mal.connected
    }

    /// The services to fix a match on. AniList and MyAnimeList go by the same
    /// one.
    var matchedServices: [TrackingService] {
        connectedServices.filter { $0 != .myAnimeList || state?.anilist.connected != true }
    }

    /// The connected services with the user's anime.
    var animeServices: [TrackingService] { connectedServices.filter { state?.anime.has($0) == true } }

    /// The one whose anime shows: MyAnimeList only where AniList doesn't count.
    var animeList: TrackingService { animeServices.contains(.myAnimeList) && !animeServices.contains(.aniList) ? .myAnimeList : .aniList }

    /// How they stand, for the row that leads to them.
    func summary(away: Set<Party>) -> String {
        let isAway = { (service: TrackingService) in away.contains(service.party) }
        let names = { (services: [TrackingService]) in services.map(\.name).listed }
        let (there, gone) = (connectedServices.filter { !isAway($0) }, connectedServices.filter(isAway))
        let parts = [
            there.isEmpty ? nil : "Connected to \(names(there))",
            gone.isEmpty ? nil : "\(names(gone)) can't be reached right now",
        ].compactMap(\.self)
        return parts.isEmpty ? "Not connected" : parts.joined(separator: ". ")
    }

    /// Signs back in to the services. Only the first call does anything.
    func start(_ rust: Kuragari) {
        guard listening == nil else { return }
        self.rust = rust
        state = rust.tracking()
        let (heard, listener) = AsyncStream.makeStream(of: Heard.self)
        listening = Task { [weak self] in
            for await one in heard { self?.hear(one) }
        }
        do {
            try rust.startTracking(listener: Listener(heard: listener))
        } catch {
            say("Tracking couldn't start.", error: true)
        }
    }

    private func hear(_ heard: Heard) {
        switch heard {
        case let .changed(new):
            withAnimation(Theme.appear) { state = new }
            // Signed in, or given up.
            for service in TrackingService.all where !isSigningIn(service) { signInPages[service] = nil }
        case let .said(message, error, group, about, told): toasts.say(message, error: error, group: group, about: about, told: told)
        case let .sendsWatched(message, offer):
            toasts.say(message, error: false, offer: Toasts.Offer(id: .random(in: 0 ... .max), label: "Undo") { [toasts] in
                let undone = offer.undo()
                toasts.say(undone.message, error: undone.error)
            })
        case let .open(address):
            guard let page = WebPage(address) else { return }
            signInPages[TrackingService.all.first { page.url.host()?.hasSuffix($0.host) == true } ?? .simkl] = page
        case .standings:
            standings += 1
            // Maybe it was rated on its page.
            if let offer, !offer.rating.stillUnrated() { self.offer = nil }
        case .lists: lists += 1
        case let .offered(new):
            if new?.rating.stillUnrated() != false { offer = new }
        }
    }

    private func say(_ message: String, error: Bool) { toasts.say(message, error: error) }

    // MARK: What the user does

    func state(of service: TrackingService) -> ServiceState? {
        switch service {
        case .simkl: state?.simkl
        case .aniList: state?.anilist
        case .myAnimeList: state?.mal
        }
    }

    private func isSigningIn(_ service: TrackingService) -> Bool {
        guard let one = state(of: service), !one.connected else { return false }
        return one.busy || service == .simkl && state?.code != nil
    }

    func connect(_ service: TrackingService, clientID: String = "") {
        rust?.connectTracking(service: service, clientId: clientID)
    }

    func cancel(_ service: TrackingService) {
        signInPages[service] = nil
        rust?.cancelTracking(service: service)
    }

    func disconnect(_ service: TrackingService) {
        rust?.disconnectTracking(service: service)
    }

    func setUpdates(_ service: TrackingService, _ on: Bool) {
        save { try $0.setTrackingUpdates(service: service, on: on) }
    }

    func setRewatches(_ on: Bool) {
        save { try $0.setSimklRewatches(on: on) }
    }

    func setAnime(on service: TrackingService, _ on: Bool) {
        save { try $0.setAnimeOn(service: service, on: on) }
    }

    /// One change of an anime is for all services that have it.
    func setAnimeTogether(_ on: Bool) {
        save { try $0.setAnimeTogether(on: on) }
    }

    func setLibrary(_ library: String, tracked: Bool, on service: TrackingService) {
        save { try $0.setLibraryTracked(service: service, library: library, on: tracked) }
    }

    func setElsewhere(_ on: Bool) {
        save { try $0.setSendsElsewhere(on: on) }
    }

    func setAsksRating(_ on: Bool) {
        save { try $0.setAsksRating(on: on) }
        if !on { offer = nil }
    }

    func setRatesOutOfHundred(_ on: Bool) { save { try $0.setRatesOutOfHundred(on: on) } }

    /// Rated, or not now.
    func endOffer() { offer = nil }

    /// Which rows Discover has, and in what order.
    var discoverSettings: DiscoverSettings? {
        // Read again after a change, and with another service.
        _ = (discoverRows, state)
        return rust?.discoverSettings()
    }

    func changeDiscover(_ change: (Kuragari) throws -> Void) {
        save(change)
        withAnimation(Theme.move) { discoverRows += 1 }
    }

    private func save(_ setting: (Kuragari) throws -> Void) {
        guard let rust else { return }
        do {
            try setting(rust)
        } catch let KuragariError.Failed(message, _, _) {
            say(message, error: true)
        } catch {
            say(error.localizedDescription, error: true)
        }
    }

    func sendNow() { rust?.syncTracking() }

    /// The app is in front again.
    func resume() {
        if listening != nil { rust?.resumeTracking() }
    }

    /// After a visit there, titles may stand elsewhere.
    func opened(_ page: WebPage) { rust?.openedPage(url: page.url.absoluteString) }
}

private nonisolated enum Heard: Sendable {
    case changed(Tracking)
    case said(String, error: Bool, group: MessageGroup?, about: MessageAbout?, told: ToldOf?)
    case sendsWatched(String, WatchedOffer)
    case open(String)
    case standings
    case lists
    case offered(RatingOffer?)
}

/// Hears the Rust side on its threads and passes it on in order.
private nonisolated final class Listener: TrackingListener {
    let heard: AsyncStream<Heard>.Continuation

    init(heard: AsyncStream<Heard>.Continuation) { self.heard = heard }

    func changed(tracking: Tracking) { heard.yield(.changed(tracking)) }
    func said(message: String, error: Bool, group: MessageGroup?, about: MessageAbout?, told: ToldOf?) {
        heard.yield(.said(message, error: error, group: group, about: about, told: told))
    }
    func sendsWatched(message: String, offer: WatchedOffer) { heard.yield(.sendsWatched(message, offer)) }
    func showPage(url: String) { heard.yield(.open(url)) }
    func standingsChanged() { heard.yield(.standings) }
    func listsChanged() { heard.yield(.lists) }
    func ratingOffered(offer: RatingOffer?) { heard.yield(.offered(offer)) }
}

extension TrackingService {
    nonisolated var name: String {
        switch self {
        case .simkl: "Simkl"
        case .aniList: "AniList"
        case .myAnimeList: "MyAnimeList"
        }
    }

    static let all: [TrackingService] = [.simkl, .aniList, .myAnimeList]

    fileprivate var host: String {
        switch self {
        case .simkl: "simkl.com"
        case .aniList: "anilist.co"
        case .myAnimeList: "myanimelist.net"
        }
    }

    var party: Party {
        switch self {
        case .simkl: .simkl
        case .aniList: .aniList
        case .myAnimeList: .myAnimeList
        }
    }
}

extension AnimePlaces {
    func has(_ service: TrackingService) -> Bool {
        switch service {
        case .simkl: simkl
        case .aniList: aniList
        case .myAnimeList: myAnimeList
        }
    }
}

extension [String] {
    /// "Simkl, AniList and MyAnimeList"
    var listed: String {
        guard count > 1, let last else { return first ?? "" }
        return "\(dropLast().joined(separator: ", ")) and \(last)"
    }
}
