@testable import KuragariiOS
import Testing

/// What is asked before something is marked.
@MainActor
struct MarkQuestionTests {
    private func asks(_ kind: String, played: Bool, started: Bool) -> Bool {
        AppModel.question(id: "1", kind: kind, played: played, started: started) != nil
    }

    @Test(arguments: ["movie", "episode"]) func onlyWhatHasNoUndoAsks(kind: String) {
        #expect(!asks(kind, played: true, started: true), "Undo brings back where it stopped")
        #expect(asks(kind, played: false, started: true))
        #expect(!asks(kind, played: false, started: false))
    }

    @Test func aSeasonAsksAndAShowDoesNot() {
        #expect(asks("season", played: true, started: false))
        #expect(!asks("series", played: true, started: true))
    }
}
