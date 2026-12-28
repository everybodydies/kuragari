import KuragariKit
@testable import KuragariiOS
import Synchronization
import Testing

/// Tells what can't be reached, as the Rust side does.
private nonisolated final class Teller: Demo, @unchecked Sendable {
    private let listener = Mutex<(any ReachListener)?>(nil)

    override func watchReach(listener: ReachListener) {
        self.listener.withLock { $0 = listener }
        tell([])
    }

    func tell(_ away: [Party], online: Bool = true) {
        listener.withLock(\.self)?.changed(away: away, online: online)
    }
}

@Suite(.timeLimit(.minutes(1)))
struct ReachTests {
    @Test func pagesHearWhenSomethingIsBackAndNotWhenItGoes() async throws {
        let (server, reach) = (Teller(.usual), ReachModel())
        reach.start(server)
        server.tell([.jellyfin, .seerr])
        try await eventually("both are away") { reach.away == [.jellyfin, .seerr] }
        #expect(reach.returns == 0)
        server.tell([.seerr, .aniList])
        try await eventually("the server is back, though AniList went") { reach.away == [.seerr, .aniList] }
        #expect(reach.returns == 1)
    }

    @Test func theSettingsListSaysWhichServiceIsAway() {
        let tracking = TrackingModel(toasts: Toasts())
        #expect(tracking.summary(away: [.simkl]) == "Not connected")
        tracking.start(Demo(.usual))
        #expect(tracking.summary(away: [.jellyfin, .seerr]) == "Connected to Simkl, AniList and MyAnimeList")
        #expect(tracking.summary(away: [.aniList]) == "Connected to Simkl and MyAnimeList. AniList can't be reached right now")
        #expect(tracking.summary(away: [.simkl, .aniList]) == "Connected to MyAnimeList. Simkl and AniList can't be reached right now")
    }

    @Test func theConnectionOfTheiPhoneIsOneOfThem() async throws {
        let (server, reach) = (Teller(.usual), ReachModel())
        reach.start(server)
        server.tell([], online: false)
        try await eventually("it is offline") { !reach.online }
        #expect(reach.returns == 0)
        server.tell([])
        try await eventually("it is online again") { reach.online }
        #expect(reach.returns == 1)
    }
}
