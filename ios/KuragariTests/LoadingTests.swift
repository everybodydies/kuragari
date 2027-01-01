import KuragariKit
@testable import KuragariiOS
import Synchronization
import Testing

/// Its seasons answer when they are let, and as they are told to.
private nonisolated final class Seasons: Demo, @unchecked Sendable {
    private let state = Mutex<(gates: [String: Gate], failing: Set<String>)>(([:], []))
    private let isSilent = Mutex(false)

    /// Nothing is answered any more, and nothing fails yet.
    func fallSilent() { isSilent.withLock { $0 = true } }
    override func playsWithoutServer() -> Bool { isSilent.withLock { $0 } }

    /// Holds up the next answers about `season`.
    func hold(_ season: String, fails: Bool = false) -> Gate {
        let gate = Gate()
        state.withLock {
            $0.gates[season] = gate
            if fails { $0.failing.insert(season) } else { $0.failing.remove(season) }
        }
        return gate
    }

    /// What was opened before the server went away.
    override func rememberedEpisodes(seriesId _: String, seasonId: String) async -> [Episode]? {
        seasonId == "opened" ? [] : nil
    }

    override func episodes(seriesId _: String, seasonId: String) async throws -> [Episode] {
        let (gate, fails) = state.withLock { ($0.gates[seasonId], $0.failing.contains(seasonId)) }
        await gate?.wait()
        if fails { throw silent }
        return []
    }
}

private nonisolated let silent = KuragariError.Failed(message: "Home can't be reached.", offline: true, again: Again(pauses: [5], limit: false))

/// What becomes of the answers that the pages ask for.
@Suite(.timeLimit(.minutes(1)))
struct LoadingTests {
    private let app = AppModel(rust: Demo(.usual))
    private let loading = Loading()

    private func fail() async {
        await loading.load(app) { _ in throw silent } show: { (_: Int) in Issue.record("there is no answer") }
    }

    @Test func aFailureStaysUntilThereIsAnAnswer() async {
        await fail()
        #expect(loading.problem == "Home can't be reached. Kuragari keeps trying.")
        #expect(loading.isOffline)
        #expect(loading.missed != nil)
        var shown = 0
        await loading.load(app) { _ in 7 } show: { shown = $0 }
        #expect(shown == 7)
        #expect(loading.problem == nil)
        #expect(!loading.isOffline)
        #expect(loading.missed == nil)
    }

    @Test func aPartThatIsMissingIsAskedForAgain() async {
        await loading.load(app) { _ in 7 } show: { _ in loading.misses(silent.again) }
        #expect(loading.problem == nil)
        #expect(loading.missed == silent.again)
    }

    @Test func picturesAreTriedAgainOnlyWithAnAnswerThatBringsSome() async {
        let before = app.reloads
        await fail()
        await loading.load(app, pictures: false) { _ in 7 } show: { _ in }
        #expect(app.reloads == before)
        await loading.load(app) { _ in 7 } show: { _ in }
        #expect(app.reloads == before + 1)
    }

    /// `meanwhile` happens while the answer is on its way.
    private func late(_ meanwhile: (Task<Void, Never>) async -> Void, wants: @escaping () -> Bool = { true }) async throws {
        let gate = Gate()
        let late = Task {
            await loading.load(app, wants: wants) { _ in
                await gate.wait()
                throw silent
            } show: { (_: Int) in }
        }
        try await eventually("it is asked for") { gate.isWaitedFor }
        await meanwhile(late)
        gate.open()
        await late.value
        #expect(loading.problem == nil)
        #expect(loading.missed == nil)
    }

    @Test func nobodyHearsOfAnAnswerThatWasAskedForAgain() async throws {
        try await late { _ in await loading.load(app) { _ in 7 } show: { _ in } }
    }

    /// The later one may take long, or fail.
    @Test func anAnswerCountsUntilALaterOneIsIn() async throws {
        let (first, second) = (Gate(), Gate())
        var shown: [Int] = []
        let asked = [first, second].enumerated().map { n, gate in
            Task {
                await loading.load(app) { _ in
                    await gate.wait()
                    return n
                } show: { shown.append($0) }
            }
        }
        try await eventually("both are asked for") { first.isWaitedFor && second.isWaitedFor }
        first.open()
        await asked[0].value
        #expect(shown == [0])
        second.open()
        await asked[1].value
        #expect(shown == [0, 1])
    }

    @Test func aCancelledTryDoesntTakeThePlaceOfTheOneAfterIt() async {
        let gate = Gate()
        let last = Task {
            await loading.load(app) { _ in
                await gate.wait()
                throw silent
            } show: { (_: Int) in }
        }
        while !gate.isWaitedFor { await Task.yield() }
        let cancelled = Task {
            while !Task.isCancelled { await Task.yield() }
            await loading.load(app) { _ in 7 } show: { _ in }
        }
        cancelled.cancel()
        await cancelled.value
        gate.open()
        await last.value
        #expect(loading.problem != nil)
    }

    @Test func nobodyHearsOfOneThatWasCancelled() async throws {
        try await late { $0.cancel() }
    }

    @Test func nobodyHearsOfOneThatIsntWantedAnyMore() async throws {
        try await late { _ in loading.clear() }
        var wants = true
        try await late({ _ in wants = false }, wants: { wants })
    }

    /// Who left a season doesn't hear on the next one that it didn't load.
    @Test func aSeasonThatFailsLateSaysNothingOnTheNext() async throws {
        let server = Seasons(.usual)
        let (app, seasons) = (AppModel(rust: server), SeasonsModel())
        let gate = server.hold("1", fails: true)
        let first = Task { await seasons.load("1", of: "show", app) }
        try await eventually("the first is asked for") { gate.isWaitedFor }
        await seasons.load("2", of: "show", app)
        gate.open()
        await first.value
        #expect(seasons.problem == nil)
        #expect(seasons.missed == nil)
        #expect(seasons.list(of: "2")?.season == "2")
    }

    /// It would come and go over the rows with each try, and move them.
    @Test func whyASeasonFailedShowsUntilTheNextAnswer() async throws {
        let server = Seasons(.usual)
        let (app, seasons) = (AppModel(rust: server), SeasonsModel())
        await seasons.load("1", of: "show", app)
        let fails = server.hold("1", fails: true)
        fails.open()
        await seasons.load("1", of: "show", app)
        #expect(seasons.problem != nil)
        let gate = server.hold("1", fails: false)
        let again = Task { await seasons.load("1", of: "show", app) }
        try await eventually("it is asked for again") { gate.isWaitedFor }
        #expect(seasons.problem != nil)
        gate.open()
        await again.value
        #expect(seasons.problem == nil)
    }

    @Test func whyASeasonFailedIsGoneOnAnother() async throws {
        let server = Seasons(.usual)
        let (app, seasons) = (AppModel(rust: server), SeasonsModel())
        await seasons.load("1", of: "show", app)
        let fails = server.hold("2", fails: true)
        fails.open()
        await seasons.load("2", of: "show", app)
        #expect(seasons.problem != nil)
        let gate = server.hold("1", fails: false)
        let back = Task { await seasons.load("1", of: "show", app) }
        try await eventually("the first is asked for again") { gate.isWaitedFor }
        #expect(seasons.problem == nil)
        gate.open()
        await back.value
    }

    @Test func aSeasonOpenedBeforeShowsWithoutTheServer() async {
        let server = Seasons(.usual)
        let (app, seasons) = (AppModel(rust: server), SeasonsModel())
        for season in ["opened", "new"] { server.hold(season, fails: true).open() }
        await seasons.load("opened", of: "show", app)
        #expect(seasons.list(of: "opened")?.season == "opened")
        // Nothing is known of the other: it waits, and the first doesn't stand in for it.
        await seasons.load("new", of: "show", app)
        #expect(seasons.waits)
        #expect(seasons.list(of: "new")?.season != "new")
    }

    /// The request only ends after many seconds.
    @Test func aSeasonOpenedBeforeShowsWhileTheServerIsSilent() async throws {
        let server = Seasons(.usual)
        let (app, seasons) = (AppModel(rust: server), SeasonsModel())
        let gate = server.hold("opened")
        let load = Task { await seasons.load("opened", of: "show", app) }
        try await eventually("it is asked for") { gate.isWaitedFor }
        #expect(seasons.list(of: "opened") == nil)
        server.fallSilent()
        try await eventually("what is known shows") { seasons.list(of: "opened") != nil }
        #expect(!seasons.waits && seasons.problem == nil)
        gate.open()
        await load.value
        #expect(seasons.list(of: "opened")?.season == "opened")
    }

    @Test func anExpiredSignInOpensTheSignIn() async throws {
        let server = FakeServer()
        let app = AppModel(rust: server)
        server.answer { $0.saved = .success(Account(serverUrl: "", serverName: "Home", userId: "u", userName: "Kim", serverId: "s")) }
        await app.start()
        await loading.load(app) { _ in throw KuragariError.SignedOut } show: { (_: Int) in }
        #expect(app.stage == .signedOut(notice: "Your session has expired. Sign in again."))
        #expect(loading.problem == nil)
    }
}
