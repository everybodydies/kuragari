@testable import KuragariiOS
import Testing

/// What stops the video, and what lets it go on, without a video. `== true`,
/// as `#expect` can't call what changes the gate by itself.
struct PlayGateTests {
    private var alone = PlayGate(inGroup: false)
    private var together = PlayGate(inGroup: true)

    @Test mutating func aSheetPausesOnlyWhatPlays() {
        #expect(alone.covered(by: .sheet, plays: false) == false)
        #expect(alone.uncovered(.sheet) == false)
        #expect(alone.covered(by: .sheet, plays: true) == true)
        #expect(alone.uncovered(.sheet) == true)
        #expect(alone.uncovered(.sheet) == false, "only once")
    }

    @Test mutating func aSheetTakesOverFromTheFinger() {
        #expect(alone.covered(by: .finger, plays: true) == true)
        #expect(alone.covered(by: .sheet, plays: false) == true)
        #expect(alone.uncovered(.finger) == false)
        #expect(alone.uncovered(.sheet) == true)
    }

    @Test mutating func aFingerDoesNotTakeOverFromASheet() {
        #expect(alone.covered(by: .sheet, plays: true) == true)
        // The player says only later that it is paused.
        #expect(alone.covered(by: .finger, plays: true) == false)
        #expect(alone.uncovered(.finger) == false)
        #expect(alone.uncovered(.sheet) == true)
    }

    @Test mutating func playUnderASheetIsNotUndoneByClosingIt() {
        #expect(alone.covered(by: .sheet, plays: true) == true)
        alone.goesOn()
        #expect(alone.uncovered(.sheet) == false)
    }

    @Test mutating func whatStoppedItMeanwhileKeepsItPaused() {
        #expect(alone.covered(by: .sheet, plays: true) == true)
        #expect(alone.stops(returns: false) == false, "no group has to hear of it")
        #expect(alone.uncovered(.sheet) == false)
    }

    @Test mutating func nothingGoesOnWhileTheAppIsAway() {
        #expect(alone.covered(by: .finger, plays: true) == true)
        alone.leaves()
        #expect(alone.uncovered(.finger) == false)
    }

    @Test mutating func nothingGoesOnOnceClosed() {
        #expect(alone.covered(by: .sheet, plays: true) == true)
        alone.closes()
        #expect(alone.uncovered(.sheet) == false)
        #expect(alone.covered(by: .finger, plays: true) == false)
    }

    @Test mutating func aGroupIsNotPausedForOnePerson() {
        #expect(together.covered(by: .sheet, plays: true) == false)
        #expect(together.covered(by: .finger, plays: true) == false)
        #expect(!together.startsByItself)
        // Joined under the sheet: what happens is up to the group.
        #expect(alone.covered(by: .sheet, plays: true) == true)
        alone.joinsGroup()
        #expect(alone.uncovered(.sheet) == false)
    }

    @Test mutating func leavingTheAppStepsOutUntilItIsBack() {
        together.leaves()
        #expect(together.stops(returns: true) == true)
        #expect(together.isApart)
        #expect(together.stops(returns: false) == false, "the group knows already")
        #expect(together.returned() == true)
    }

    @Test mutating func aCallStepsOutUntilPlay() {
        #expect(together.stops(returns: false) == true)
        together.leaves()
        #expect(together.returned() == false)
        together.groupSays(isOut: false)
        #expect(!together.isApart)
    }

    @Test mutating func itGoesOnAfterACall() {
        #expect(alone.interruptionEnded() == false, "nothing was stopped")
        _ = alone.stops(returns: false)
        alone.interrupted()
        #expect(alone.hasToStop(plays: false), "the sleep timer may run out meanwhile")
        #expect(alone.interruptionEnded() == true)
        #expect(alone.interruptionEnded() == false, "only once")
        alone.leaves()
        alone.interrupted()
        #expect(alone.interruptionEnded() == true, "the sound with the phone locked")
    }

    @Test mutating func somethingElseMeanwhileKeepsItPausedAfterACall() {
        for returns in [false, true] {
            alone.interrupted()
            _ = alone.stops(returns: returns)
            #expect(alone.interruptionEnded() == false, "headphones unplugged, or the app left")
        }
        alone.interrupted()
        alone.pausedByHand()
        #expect(alone.interruptionEnded() == false)
        alone.interrupted()
        // In the small window. What it does then is up to its buttons.
        alone.played()
        #expect(alone.interruptionEnded() == false)
        alone.interrupted()
        _ = alone.covered(by: .sheet, plays: false)
        #expect(alone.interruptionEnded() == false, "a sheet lies over it")
        alone.interrupted()
        alone.closes()
        #expect(alone.interruptionEnded() == false)
        together.interrupted()
        #expect(together.interruptionEnded() == false, "Play brings one back to a group")
    }

    @Test mutating func theSleepTimerTellsOnlyOfWhatItStopped() {
        #expect(!alone.hasToStop(plays: false))
        #expect(alone.hasToStop(plays: true))
        #expect(together.hasToStop(plays: false))
        #expect(alone.covered(by: .sheet, plays: true) == true)
        #expect(alone.hasToStop(plays: false))
    }

    @Test mutating func playGoesBackALittleOnlyAfterAPause() {
        alone.opened(paused: true)
        #expect(!alone.rewinds)
        alone.played()
        #expect(alone.rewinds)
        alone.jumped(paused: false)
        #expect(alone.rewinds)
        alone.jumped(paused: true)
        #expect(!alone.rewinds)
        #expect(!together.rewinds)
    }

    @Test mutating func afterACallItWaitsForATap() {
        #expect(alone.startsByItself)
        alone.waits(true)
        #expect(!alone.startsByItself)
        alone.opened(paused: true)
        #expect(!alone.waitsForTap)
    }
}
