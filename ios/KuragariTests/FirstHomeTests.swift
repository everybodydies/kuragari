import Foundation
import KuragariKit
@testable import KuragariiOS
import Testing

/// What Home shows before the server has answered, so that it doesn't change
/// to something else right after the app was opened.
struct FirstHomeTests {
    private let server = FakeServer()
    private let last = LastHome(home: Home(heroes: [], rows: [HomeRow(key: "next-up", title: "Next Up", wide: true, cards: [])]), at: .now)
    private let rows = [HomeRow(key: "downloads:movies", title: "Downloaded Movies", wide: false, cards: [])]

    /// "last", the first row of the downloads, or `nil`.
    private var first: String? {
        switch server.firstHome {
        case let .downloads(rows): rows.first?.key
        case .last: "last"
        case nil: nil
        }
    }

    @Test func withoutTheServerItIsTheDownloads() {
        server.answer { ($0.lastHome, $0.downloadedHome, $0.isAway) = (last, rows, true) }
        #expect(first == "downloads:movies")
    }

    @Test func withTheServerItIsTheLastHome() {
        server.answer { ($0.lastHome, $0.downloadedHome) = (last, rows) }
        #expect(first == "last")
    }

    @Test func withoutDownloadsItIsTheLastHomeEitherWay() {
        server.answer { ($0.lastHome, $0.isAway) = (last, true) }
        #expect(first == "last")
        server.answer { $0.lastHome = nil }
        #expect(first == nil)
    }

    /// Home asks as it appears, and would start with the wrong one.
    @Test func theConnectionIsKnownBeforeHomeShows() async {
        server.answer { $0.saved = .success(Account(serverUrl: "", serverName: "Home", userId: "u", userName: "Kim", serverId: "s")) }
        let app = AppModel(rust: server)
        await app.start()
        #expect(app.downloads.online != nil)
    }
}
