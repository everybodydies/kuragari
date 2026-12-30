import KuragariKit
@testable import KuragariiOS
import Testing

/// Which messages are up, in what order and for how long.
struct ToastTests {
    private let toasts = Toasts()

    private var words: [String] { toasts.shown.map(\.message) }

    private func undo(_ id: UInt64, _ action: @escaping () -> Void = {}) -> Toasts.Offer {
        Toasts.Offer(id: id, label: "Undo", action: action)
    }

    private func synced(_ items: String...) {
        toasts.say("S1E1: Marked watched", error: false, group: .sync, about: .init(what: "sync", items: items, several: "Synced {} episodes"))
    }

    @Test func theNewestIsInFrontAndNoneIsLost() async throws {
        for word in ["A", "B", "C", "D"] { toasts.say(word, error: false) }
        #expect(words == ["D", "C", "B"])
        try await eventually("each has its turn") { words == ["C", "B", "A"] }
        try await always("for its whole time", for: .seconds(2)) { words.first == "C" }
    }

    @Test func undoStaysInFront() {
        toasts.say("Deleted", error: false, offer: undo(1))
        toasts.say("Couldn't save", error: true)
        toasts.say("Saved", error: false)
        #expect(words == ["Deleted", "Saved", "Couldn't save"])
        toasts.say("Deleted another", error: false, offer: undo(2))
        #expect(words == ["Deleted another", "Deleted", "Saved"])
    }

    @Test func undoLeavesOnTimeAlsoWhileSpread() async throws {
        toasts.say("Deleted", error: false, offer: undo(1))
        toasts.say("Couldn't save", error: true)
        toasts.spread(true)
        try await always("it shows for its time", for: .seconds(Int(Toasts.offerSeconds) - 1)) { words.first == "Deleted" }
        try await eventually("it goes when its time is up") { words == ["Couldn't save"] }
        #expect(!toasts.isSpread)
        try await always("the error's time starts only now", for: .seconds(5)) { words == ["Couldn't save"] }
    }

    @Test func noTimeRunsWhileSpread() async throws {
        toasts.say("A", error: false)
        toasts.say("B", error: false)
        toasts.spread(true)
        try await always("both stay", for: .seconds(4)) { words == ["B", "A"] }
        toasts.spread(false)
        try await eventually("then it goes on") { words == ["A"] }
    }

    @Test func theSameThingIsOneMessage() {
        synced("a")
        #expect(words == ["S1E1: Marked watched"])
        synced("b")
        #expect(words == ["Synced 2 episodes"])
        toasts.say("Saved", error: false)
        synced("b", "c", "d", "e")
        #expect(words == ["Synced 5 episodes", "Saved"])
        toasts.say("Saved", error: false)
        toasts.say("Saved", error: true)
        #expect(words == ["Saved", "Saved", "Synced 5 episodes"])
    }

    @Test func logosGoOnceItCountsTitles() {
        let told = ToldOf(title: "S1E1", told: [Told(services: [.simkl], text: "Marked watched")])
        let say = { (item: String) in
            toasts.say("S1E1: Marked watched on Simkl", error: false, group: .sync, about: .init(what: "sync", items: [item], several: "Synced {} episodes"), told: told)
        }
        say("a")
        #expect(toasts.shown.map(\.told) == [told])
        say("b")
        #expect(words == ["Synced 2 episodes"])
        #expect(toasts.shown.map(\.told) == [nil])
    }

    @Test func whatNoLongerHoldsDoesNotComeBack() {
        toasts.say("Starting…", error: false, about: .latest("start"))
        toasts.say("Couldn't start", error: true, about: .latest("start"))
        #expect(toasts.shown.map(\.message) == ["Couldn't start"])
        #expect(toasts.shown.map(\.error) == [true])
    }

    @Test func anOfferIsTakenOnce() {
        var taken = 0
        let offer = undo(1) { taken += 1 }
        toasts.say("Deleted", error: false, offer: offer)
        toasts.take(offer)
        #expect(taken == 1)
        #expect(toasts.shown.isEmpty)
    }

    @Test func aDoubleTapTakesOnlyOneOffer() async throws {
        var taken: [Int] = []
        let (first, second) = (undo(1) { taken.append(1) }, undo(2) { taken.append(2) })
        toasts.say("Deleted", error: false, offer: first)
        try await Task.sleep(for: Toasts.settling)
        toasts.say("Deleted another", error: false, offer: second)
        toasts.take(second)
        #expect(taken.isEmpty, "the tap was meant for the one before")
        try await Task.sleep(for: Toasts.settling)
        toasts.take(second)
        toasts.take(first)
        #expect(taken == [2])
        #expect(words == ["Deleted"])
        try await Task.sleep(for: Toasts.settling)
        toasts.take(first)
        #expect(taken == [2, 1])
    }

    @Test func oneThatWasSwipedAwayMakesRoom() {
        toasts.say("A", error: false)
        toasts.say("B", error: false)
        toasts.dismiss(toasts.shown[0].id)
        #expect(words == ["A"])
    }

    @Test func aSwitchTurnsOffOnlyItsOwnMessages() {
        toasts.settings.lists = false
        toasts.say("Saved", error: false, group: .lists)
        #expect(words.isEmpty)
        toasts.say("Synced", error: false, group: .sync)
        toasts.say("Back", error: false)
        #expect(words == ["Back", "Synced"])
    }

    @Test func errorsAndButtonsShowEitherWay() {
        toasts.settings.lists = false
        toasts.say("Couldn't save", error: true, group: .lists)
        #expect(words == ["Couldn't save"])
        toasts.say("Removed", error: false, offer: undo(1), group: .lists)
        #expect(words == ["Removed", "Couldn't save"])
    }
}
