import KuragariKit
@testable import KuragariiOS
import Testing

/// When the pages load again without the user asking.
struct ReloadTests {
    private let server = FakeServer()
    private let app: AppModel

    init() async {
        app = AppModel(rust: server)
        server.answer { $0.saved = .success(Account(serverUrl: "", serverName: "Home", userId: "u", userName: "Kim", serverId: "s")) }
        await app.start()
    }

    @Test func theyDoOnceTheServerHasSomethingNew() async throws {
        let before = app.changes
        server.listening?.serverMoved()
        try await eventually("they load again") { app.changes == before + 1 }
    }
}
