import KuragariKit
@testable import KuragariiOS
import Testing

/// Who is signed in. That a sign-in itself is kept and read is tested in Rust.
struct SignInTests {
    private let server = FakeServer()
    private let app: AppModel
    private let account = Account(serverUrl: "", serverName: "Home", userId: "u", userName: "Kim", serverId: "s")

    init() { app = AppModel(rust: server) }

    private func signedIn() async {
        server.answer { $0.saved = .success(account) }
        await app.start()
    }

    @Test func aSavedSignInIsUsed() async {
        await signedIn()
        #expect(app.stage == .signedIn(account))
    }

    @Test func startingTwiceReadsItOnce() async throws {
        server.answer { $0.saved = .success(account) }
        let gate = Gate()
        server.restoring.withLock { $0 = gate }
        let first = Task { await app.start() }
        try await eventually("it is being read") { gate.isWaitedFor }
        let second = Task { await app.start() }
        try await always("it is read once", for: .milliseconds(200)) { server.told.restores == 1 }
        gate.open()
        await first.value
        await second.value
        #expect(server.told.restores == 1)
        #expect(app.stage == .signedIn(account))
    }

    @Test func withoutOneTheSignInScreenShows() async {
        await app.start()
        #expect(app.stage == .signedOut(notice: nil))
    }

    @Test func aSignInThatNoLongerWorksSaysWhy() async {
        server.answer { $0.saved = .failure(.SignIn(message: "Sign in again.", field: nil)) }
        await app.start()
        #expect(app.stage == .signedOut(notice: "Sign in again."))
    }

    @Test func anErrorIsNotTakenForSignedOut() async {
        server.answer { $0.saved = .failure(.Failed(message: "The keychain is busy.", offline: false, again: nil)) }
        await app.start()
        #expect(app.stage == .broken("The keychain is busy."))
        // "Try again"
        await signedIn()
        #expect(app.stage == .signedIn(account))
    }

    @Test func aSessionThatEndedShowsTheSignInScreenOnce() async {
        await signedIn()
        let asked = app.session
        #expect(app.failure(KuragariError.SignedOut, asked: asked) == nil)
        let notice = AppModel.Stage.signedOut(notice: "Your session has expired. Sign in again.")
        #expect(app.stage == notice)
        // The other pages' requests fail as well.
        #expect(app.failure(KuragariError.SignedOut, asked: asked) == nil)
        #expect(app.session == asked + 1)
    }

    @Test func anAnswerFromBeforeSigningInAgainChangesNothing() async {
        await signedIn()
        let asked = app.session
        await app.signOut()
        app.signedIn(SignedIn(account: account, notRemembered: nil))
        #expect(app.failure(KuragariError.SignedOut, asked: asked) == nil)
        #expect(app.failure(KuragariError.Failed(message: "Late.", offline: false, again: nil), asked: asked) == nil)
        #expect(app.stage == .signedIn(account))
    }

    @Test func signingOutWorksWithoutTheServer() async {
        await signedIn()
        server.answer { $0.signOut = .Failed(message: "The server can't be reached.", offline: true, again: nil) }
        await app.signOut()
        #expect(server.told.signOuts == 1)
        #expect(app.stage == .signedOut(notice: "The server can't be reached."))
    }

    @Test func marksReachTheServerInTheirOrder() async throws {
        await signedIn()
        let gate = Gate()
        server.marking.withLock { $0 = gate }
        let first = Task { await app.setPlayed("a", true) }
        try await eventually("the first is on its way") { gate.isWaitedFor }
        let second = Task { await app.setPlayed("b", true) }
        try await always("the second waits", for: .milliseconds(200)) { server.told.marks == ["a asked"] }
        gate.open()
        #expect(await first.value)
        #expect(await second.value)
        #expect(server.told.marks == ["a asked", "a done", "b asked", "b done"])
    }
    @Test func aMarkThatWaitsForTheServerIsSaid() async {
        await signedIn()
        #expect(await app.setPlayed("a", true))
        #expect(app.toasts.shown.isEmpty)
        server.answer { $0.markSays = "Marked as watched. It's sent once your server is back" }
        #expect(await app.setPlayed("a", true))
        #expect(app.toasts.shown.map(\.message) == ["Marked as watched. It's sent once your server is back"])
    }

    @Test func aMarkOffersUndoUntilALaterOneEndsIt() async {
        await signedIn()
        server.answer { ($0.markSays, $0.markUndo, $0.undoes) = ("Marked S1 · E2 as watched", 7, [7]) }
        await app.setPlayed("a", true)
        #expect(app.toasts.shown.map(\.offer?.id) == [7])
        server.answer { ($0.markSays, $0.markUndo) = ("", nil) }
        await app.setPlayed("b", false)
        #expect(app.toasts.shown.map(\.offer?.id) == [7])
        server.answer { $0.undoes = [] }
        await app.setPlayed("a", false)
        #expect(app.toasts.shown.isEmpty)
    }

    /// The page can't load again meanwhile.
    @Test func anOpenPageShowsAMarkThatWaits() async {
        await signedIn()
        let episode = Episode(
            id: "a", number: "E1", title: "", safeTitle: "", overview: "", runtime: "", filler: "", imageUrl: nil,
            progress: 0.5, started: true, played: false, behind: false, apart: false, missing: false
        )
        #expect(app.marked(episode) == episode)
        server.answer { $0.marksWaiting = ["a": WaitingMark(played: true, clears: true)] }
        await app.setPlayed("a", true)
        let shown = app.marked(episode)
        #expect(shown.played && !shown.started && shown.progress == 0)
        server.answer { $0.marksWaiting = [:] }
        await app.setPlayed("a", false)
        #expect(app.marked(episode) == episode)
    }
}
