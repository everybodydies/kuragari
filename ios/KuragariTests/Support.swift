import Foundation
import KuragariKit
@testable import KuragariiOS
import Synchronization
import Testing

/// Waits until `check` holds, and fails the test if it doesn't in time.
func eventually(
    _ what: Comment, within limit: Duration = .seconds(15), at place: SourceLocation = #_sourceLocation, _ check: () -> Bool
) async throws {
    let end = ContinuousClock.now + limit
    while !check() {
        try #require(ContinuousClock.now < end, what, sourceLocation: place)
        try await Task.sleep(for: .milliseconds(20))
    }
}

/// `check` holds the whole time.
func always(
    _ what: Comment, for time: Duration, at place: SourceLocation = #_sourceLocation, _ check: () -> Bool
) async throws {
    let end = ContinuousClock.now + time
    while ContinuousClock.now < end {
        try #require(check(), what, sourceLocation: place)
        try await Task.sleep(for: .milliseconds(20))
    }
}

/// Holds up whoever waits, until it is opened.
nonisolated final class Gate: Sendable {
    private let state = Mutex<(open: Bool, waiting: [CheckedContinuation<Void, Never>])>((false, []))

    func wait() async {
        await withCheckedContinuation { one in
            let open = state.withLock { state in
                if !state.open { state.waiting.append(one) }
                return state.open
            }
            if open { one.resume() }
        }
    }

    var isWaitedFor: Bool { state.withLock { !$0.waiting.isEmpty } }

    func open() {
        let waiting = state.withLock { state in
            defer { state = (true, []) }
            return state.waiting
        }
        waiting.forEach { $0.resume() }
    }
}

/// The demo's server, with the answers a test is about, and what it was told.
nonisolated final class FakeServer: Demo, @unchecked Sendable {
    /// What the app did, in order.
    struct Told {
        var ends: [(id: String, end: TransferEnd)] = []
        var restores = 0
        var signOuts = 0
        var marks: [String] = []
        var pageReads = 0
        var undone: [UInt64] = []
        var deletedForGood: [UInt64] = []
    }

    struct Answers {
        /// The saved sign-in.
        var saved: Result<Account?, KuragariError> = .success(nil)
        var signOut: KuragariError?
        /// What it says of a mark, and what takes it back.
        var markSays = ""
        var markUndo: UInt64?
        /// The offers that still stand.
        var undoes: Set<UInt64> = []
        /// What those make of titles.
        var marksWaiting: [String: WaitingMark] = [:]
        /// Whether an arrived file is still wanted.
        var wantsFile = true
        var page: DownloadsPage?
        var savesSettings = true
        var playback: Playback?
        var isSilent = false
        var isAway = false
        var lastHome: LastHome?
        var downloadedHome: [HomeRow] = []
        /// Someone in the group pressed pause.
        var groupIsPaused = false
    }

    private let state = Mutex<(told: Told, answers: Answers)>((Told(), Answers()))
    private let listener = Mutex<(any DownloadsListener)?>(nil)
    /// Each holds up one kind of answer.
    let restoring = Mutex<Gate?>(nil)
    let marking = Mutex<Gate?>(nil)
    let playing = Mutex<Gate?>(nil)
    /// Holds up reading the downloads away from the main thread.
    let reading = Mutex<DispatchSemaphore?>(nil)

    init() { super.init(.usual) }

    required init(unsafeFromHandle handle: UInt64) { fatalError("a made-up server has no handle") }

    var told: Told { state.withLock { $0.told } }
    func answer(_ change: (inout Answers) -> Void) { state.withLock { change(&$0.answers) } }
    private func tell(_ change: (inout Told) -> Void) { state.withLock { change(&$0.told) } }

    // MARK: Signing in

    override func restore() async throws -> Account? {
        tell { $0.restores += 1 }
        let gate = restoring.withLock { $0 }
        await gate?.wait()
        return try state.withLock { $0.answers.saved }.get()
    }

    override func signOut() async throws {
        tell { $0.signOuts += 1 }
        if let error = state.withLock({ $0.answers.signOut }) { throw error }
    }

    override func setPlayed(id: String, played _: Bool, undoSeconds _: UInt32) async throws -> MarkDone {
        tell { $0.marks.append("\(id) asked") }
        // Only the first is held up.
        let gate = marking.withLock { gate in
            defer { gate = nil }
            return gate
        }
        await gate?.wait()
        tell { $0.marks.append("\(id) done") }
        return state.withLock { MarkDone(message: $0.answers.markSays, error: false, undo: $0.answers.markUndo) }
    }

    override func canUndo(id: UInt64) -> Bool { state.withLock { $0.answers.undoes.contains(id) } }

    override func marksWaiting() -> [String: WaitingMark] { state.withLock { $0.answers.marksWaiting } }

    // MARK: Transfers

    override func transferEnded(id: String, end: TransferEnd) -> Bool {
        state.withLock {
            $0.told.ends.append((id, end))
            return $0.answers.wantsFile
        }
    }

    override func transferProgress(id _: String, bytes _: UInt64, total _: UInt64?) {}

    // MARK: Downloads

    override func startDownloads(folder _: String, transfers _: Transfers, listener: DownloadsListener) throws {
        self.listener.withLock { $0 = listener }
    }

    var listening: (any DownloadsListener)? { listener.withLock { $0 } }

    override func downloads(free: UInt64?) -> DownloadsPage {
        let hold = Thread.isMainThread ? nil : reading.withLock { $0 }
        // What it is as this was asked, however long the answer takes.
        let page = state.withLock {
            $0.told.pageReads += 1
            return $0.answers.page
        }
        hold?.wait()
        return page ?? super.downloads(free: free)
    }

    override func finishedQuestion() -> FinishedQuestion? { nil }

    override func setDownloadSettings(settings: DownloadSettings) throws {
        guard state.withLock({ $0.answers.savesSettings }) else { throw KuragariError.Failed(message: "Full.", offline: false, again: nil) }
        try super.setDownloadSettings(settings: settings)
    }

    override func deleteDownloads(ids _: [String], shows _: Bool) -> Deleted? { Deleted(message: "Deleted", batch: 7) }
    override func undoDelete(batch: UInt64) { tell { $0.undone.append(batch) } }
    override func finishDelete(batch: UInt64) { tell { $0.deletedForGood.append(batch) } }

    // MARK: Playing

    override func play(id _: String, fromStart _: Bool) async throws -> Playback { try await playback() }
    override func playAt(id _: String, seconds _: Double, inGroup _: Bool) async throws -> Playback { try await playback() }

    // MARK: Watching together

    override func groupFileLoaded() {}
    override func groupTick(position _: Double, paused _: Bool, buffering _: Bool, seeking _: Bool) -> [GroupAct] { [] }
    override func groupPausedByHand() -> Bool { state.withLock { $0.answers.groupIsPaused } }
    override func groupPlayerClosed(failed _: Bool) {}
    override func stepOut() {}

    override func lastHome() -> LastHome? { state.withLock { $0.answers.lastHome } }
    override func downloadedHome() -> [HomeRow] { state.withLock { $0.answers.downloadedHome } }
    override func serverIsAway() -> Bool { state.withLock { $0.answers.isAway } }
    override func playsWithoutServer() -> Bool { state.withLock { $0.answers.isSilent } }

    private func playback() async throws -> Playback {
        let gate = playing.withLock { $0 }
        await gate?.wait()
        guard let playback = state.withLock({ $0.answers.playback }) else {
            throw KuragariError.Failed(message: "Nothing to play.", offline: false, again: nil)
        }
        return playback
    }
}
