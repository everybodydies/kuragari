import Foundation
import KuragariKit
@testable import KuragariiOS
import Testing

/// What the pages see of the downloads. The limits, the queue and the clean-up
/// are tested in Rust.
struct DownloadsTests {
    private let server = FakeServer()
    private let toasts = Toasts()
    private let model: DownloadsModel

    init() { model = DownloadsModel(toasts: toasts) }

    private func page(_ state: String, _ progress: Float = 0) -> DownloadsPage {
        DownloadsPage(
            shows: [], films: [], filters: DownloadFilters(sort: .added, descending: true, seen: nil, auto: nil), hiding: false,
            summary: "", waiting: "", unreadable: false, auto: false,
            marks: ["m1": DownloadMark(state: state, progress: progress, status: "")]
        )
    }

    /// Started, with all it reads at first behind it.
    private func start() async throws {
        server.answer { $0.page = page("downloading", 0.1) }
        model.start(server)
        // At once, and again once it's known how much space is free.
        try await eventually("it is read") { server.told.pageReads >= 2 }
        try await Task.sleep(for: .milliseconds(300))
    }

    @Test func manyChangesAreReadTogether() async throws {
        try await start()
        let before = server.told.pageReads
        server.answer { $0.page = page("done", 1) }
        for _ in 0 ..< 50 { server.listening?.changed() }
        try await eventually("the change shows") { model.page?.marks["m1"]?.state == "done" }
        try await Task.sleep(for: .milliseconds(500))
        #expect(server.told.pageReads - before <= 2)
    }

    @Test func aStepLeavesThePageAlone() async throws {
        try await start()
        let (page, changes) = (model.page, model.changes)
        server.answer { $0.page = self.page("downloading", 0.6) }
        server.listening?.progressed()
        try await eventually("the step shows") { model.mark("m1")?.progress == 0.6 }
        #expect(model.page == page)
        #expect(model.changes == changes)
    }

    @Test func aLateAnswerDoesNotReplaceANewerOne() async throws {
        try await start()
        let hold = DispatchSemaphore(value: 0)
        server.reading.withLock { $0 = hold }
        let before = server.told.pageReads
        server.answer { $0.page = page("paused", 0.2) }
        server.listening?.changed()
        try await eventually("the first is being read") { server.told.pageReads == before + 1 }
        // The user does something meanwhile, which is read at once.
        server.reading.withLock { $0 = nil }
        server.answer { $0.page = page("done", 1) }
        model.filter(DownloadFilters(sort: .title, descending: false, seen: nil, auto: nil))
        #expect(model.page?.marks["m1"]?.state == "done")
        hold.signal()
        try await always("the newer one stays", for: .milliseconds(500)) { model.page?.marks["m1"]?.state == "done" }
    }

    @Test func aSettingThatIsNotSavedStaysAsItWas() async throws {
        try await start()
        model.set { $0.limitGb = 20 }
        #expect(model.settings.limitGb == 20)
        server.answer { $0.savesSettings = false }
        model.set { $0.limitGb = 50 }
        #expect(model.settings.limitGb == 20)
        #expect(toasts.shown.first?.error == true)
    }

    @Test func undoKeepsTheFiles() async throws {
        try await start()
        model.delete(["m1"])
        toasts.take(try #require(toasts.shown.first?.offer))
        #expect(server.told.undone == [7])
        let wait = Int(Toasts.offerSeconds) + 3
        try await always("they aren't deleted", for: .seconds(wait)) { server.told.deletedForGood.isEmpty }
    }

    @Test func withoutUndoTheFilesGoOnceItIsOver() async throws {
        try await start()
        model.delete(["m1"])
        let shows = Int(Toasts.offerSeconds) - 1
        try await always("they stay while Undo shows", for: .seconds(shows)) { server.told.deletedForGood.isEmpty }
        try await eventually("they go") { server.told.deletedForGood == [7] }
        #expect(toasts.shown.isEmpty)
    }
}
