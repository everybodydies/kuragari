import AVFoundation
import Foundation
import KuragariKit
@testable import KuragariiOS
import Testing

/// The player with a real video. One at a time, as they share the sound.
@Suite(.serialized, .timeLimit(.minutes(2)))
struct PlayerTests {
    private let server = FakeServer()

    /// Opens the video, and closes it when `test` is done with it.
    private func play(
        _ answers: FakePlayback.Answers = .init(), skipDelay: UInt32 = 0, joined: Bool = true, hideSkipAfter: UInt32 = 5, rewind: UInt32 = 0,
        onlyWhilePlaying: Bool = false,
        _ test: (PlayerModel, FakePlayback) async throws -> Void
    ) async throws {
        let playback = FakePlayback(answers)
        server.answer { $0.playback = playback }
        var settings = server.playerSettings()
        settings.skipDelay = skipDelay
        settings.skipJoined = joined
        settings.hideSkipAfter = hideSkipAfter
        settings.rewindOnResume = rewind
        settings.autoplayNext = true
        settings.countdown = 10
        settings.countdownOnlyWhilePlaying = onlyWhilePlaying
        try server.setPlayerSettings(settings: settings)
        try await show(PlayerModel(rust: server, id: "e1", fromStart: false, before: nil)) { try await test($0, playback) }
    }

    private func show(_ model: PlayerModel, _ test: (PlayerModel) async throws -> Void) async throws {
        let screen = try Screen(model)
        await model.open { "\($0)" }
        do {
            try await eventually("the video opens") { model.phase == .open && model.canSeek && model.position > 0 }
            try await test(model)
        } catch {
            await model.saved()
            screen.close()
            throw error
        }
        await model.saved()
        screen.close()
    }

    /// Waits for the ones that were picked: mpv may first show others in the video.
    private func showsSubtitles(_ at: Int, in model: PlayerModel) async throws {
        try await eventually("they are on") {
            let all = model.subtitleChoices
            return all.indices.contains(at) && model.subtitles == all[at].id
        }
    }

    private func part(_ kind: PartKind, _ start: Double, _ end: Double, automatic: Bool = true) -> Segment {
        Segment(kind: kind, label: "", name: "", watch: "", start: start, end: end, automatic: automatic, timed: false)
    }

    private let next = NextEpisode(
        id: "e2", title: "Meridian", subtitle: "S1 · E2", safeSubtitle: "S1 · E2", started: false, imageUrl: nil, progress: 0, played: false
    )

    /// As iOS says that a call or an alarm begins, or is over.
    private func interruption(_ type: AVAudioSession.InterruptionType, resumes: Bool = false) {
        let options: AVAudioSession.InterruptionOptions = resumes ? .shouldResume : []
        NotificationCenter.default.post(name: AVAudioSession.interruptionNotification, object: AVAudioSession.sharedInstance(), userInfo: [
            AVAudioSessionInterruptionTypeKey: type.rawValue, AVAudioSessionInterruptionOptionKey: options.rawValue,
        ])
    }

    // MARK: Calls

    @Test func itGoesOnAfterACallIfItMay() async throws {
        try await play { model, _ in
            try await eventually("it plays") { !model.player.isPaused }
            interruption(.began)
            try await eventually("a call stops it") { model.player.isPaused }
            interruption(.ended)
            try await always("iOS doesn't say that it may go on", for: .seconds(1)) { model.player.isPaused }
            model.togglePlayback()
            try await eventually("it plays again") { !model.player.isPaused }
            interruption(.began)
            try await eventually("another one") { model.player.isPaused }
            interruption(.ended, resumes: true)
            try await eventually("it goes on") { !model.player.isPaused }
        }
    }

    @Test func whatWasPausedStaysSoAfterACall() async throws {
        try await play { model, _ in
            try await eventually("it plays") { !model.player.isPaused }
            model.togglePlayback()
            try await eventually("it is paused") { model.player.isPaused }
            interruption(.began)
            interruption(.ended, resumes: true)
            try await always("it stays paused", for: .seconds(1)) { model.player.isPaused }
        }
    }

    // MARK: Jumping

    @Test func aJumpLandsWhereItShould() async throws {
        try await play { model, _ in
            model.seek(to: 30)
            #expect(model.position == 30)
            // mpv still tells the times from before for a moment.
            try await always("the timeline stays there", for: .seconds(1)) { model.position > 28 && model.position < 34 }
            try await eventually("mpv is there") { abs(model.player.position.seconds - 30) < 4 }
            model.seek(to: 10)
            try await always("also after a jump back", for: .seconds(1)) { model.position > 8 && model.position < 14 }
            try await eventually("mpv is there too") { abs(model.player.position.seconds - 10) < 4 }
        }
    }

    @Test func aJumpStaysInsideTheVideo() async throws {
        try await play { model, _ in
            model.seek(to: -20)
            #expect(model.position == 0)
            model.seek(to: 500)
            #expect(model.position == model.length)
            #expect(abs(model.length - 60) < 1)
        }
    }

    @Test func aLongPullOnTheTimelineCanBeTakenBack() async throws {
        try await play { model, _ in
            model.pull(from: 0, to: model.length)
            // Not at the very end, where the video would be over.
            #expect(model.position > 50 && model.position < 58)
            #expect(model.pulledFrom == 0)
            model.undoPull()
            #expect(model.position == 0)
            #expect(model.pulledFrom == nil)
        }
    }

    @Test func aShortPullOffersNoWayBack() async throws {
        try await play { model, _ in
            model.pull(from: 0, to: 30)
            #expect(model.position == 30)
            #expect(model.pulledFrom == nil)
        }
    }

    // MARK: Leaving the app

    /// The simulator of an iPhone has no picture in picture.
    @Test func leavingTheAppWithoutASmallWindowPauses() async throws {
        try await play { model, _ in
            model.left()
            try await eventually("it pauses") { model.player.isPaused }
            model.returned()
            try await always("it stays paused", for: .seconds(1)) { model.player.isPaused }
        }
    }

    /// The window's buttons ask mpv, and not the model.
    @Test func aJumpByTheSmallWindowWhilePausedIsWhereItGoesOn() async throws {
        try await play(rewind: 10) { model, _ in
            model.togglePlayback()
            try await eventually("it pauses") { model.player.isPaused }
            model.player.seek(to: .seconds(40))
            try await eventually("the timeline follows") { abs(model.position - 40) < 2 }
            let there = model.position
            model.togglePlayback()
            #expect(model.position == there)
        }
    }

    @Test func aJumpToTheEndByTheSmallWindowEndsTheVideo() async throws {
        try await play { model, playback in
            model.seek(to: 48)
            try await eventually("it plays there") { model.player.state == .playing && model.position > 48 }
            model.player.seek(to: .seconds(60))
            try await eventually("it ends") { model.phase == .finished }
            try await eventually("as watched to the end") { (playback.saved.last ?? 0) > 58 }
        }
    }

    @Test func aGroupsVideoStaysOutOfTheSmallWindow() async throws {
        try await play { model, _ in
            #expect(model.mayFloat && model.floatsByItself)
            #expect(model.joinGroup("e1", at: 5))
            #expect(!model.mayFloat && !model.floatsByItself)
            model.leftGroup()
            #expect(model.mayFloat)
        }
    }

    @Test func theSmallWindowOpensByItselfUnlessSettingsSayNo() async throws {
        var settings = server.playerSettings()
        settings.smallWindow = false
        try server.setPlayerSettings(settings: settings)
        try await play { model, _ in
            #expect(model.mayFloat)
            #expect(!model.floatsByItself)
        }
    }

    // MARK: Loading

    @Test func moreIsLoadedAheadOnlyWhereDataIsFree() {
        let wifi = PlayerModel.configuration(options: [:], readsAhead: true)
        let cellular = PlayerModel.configuration(options: [:], readsAhead: false)
        #expect(wifi.networkCacheDuration == .seconds(120))
        #expect(cellular.networkCacheDuration == .seconds(10))
        #expect(wifi.cache.maximumBytes > cellular.cache.maximumBytes)
        for each in [wifi, cellular] {
            #expect(each.rebufferDuration == .seconds(5))
            #expect(each.cache.seekBufferDuration == .seconds(1))
        }
    }

    // MARK: Pausing

    @Test func playingOnAfterAPauseGoesBackALittle() async throws {
        try await play(rewind: 10) { model, _ in
            model.seek(to: 30)
            try await eventually("it plays there") { model.player.state == .playing && model.player.position.seconds > 30 }
            model.togglePlayback()
            try await eventually("it pauses") { model.player.isPaused }
            let paused = model.position
            model.togglePlayback()
            #expect(abs(model.position - (paused - 10)) < 1)
            try await eventually("it plays on") { !model.player.isPaused }
        }
    }

    @Test func anotherAppThatOpensPausesOnce() async throws {
        try await play { model, _ in
            model.pauseToLeave()
            try await eventually("it pauses") { model.player.isPaused }
            model.pauseToLeave()
            try await always("it stays paused", for: .seconds(1)) { model.player.isPaused }
        }
    }

    @Test func playingOnAfterAJumpWhilePausedStartsRightThere() async throws {
        try await play(rewind: 10) { model, _ in
            model.togglePlayback()
            try await eventually("it pauses") { model.player.isPaused }
            model.seek(to: 40)
            model.togglePlayback()
            #expect(model.position == 40)
            try await always("it stays there", for: .seconds(1)) { model.position > 38 }
        }
    }

    @Test func holdingAFingerOnThePictureOnlyHurriesMeanwhile() async throws {
        try await play { model, _ in
            model.rate = 1.25
            model.hurry(true)
            try await eventually("it hurries") { model.player.playbackRate == 2 }
            model.hurry(false)
            try await eventually("it is as fast as before") { model.player.playbackRate == 1.25 }
            #expect(model.rate == 1.25)
        }
    }

    @Test func aTimeFromBeforeASeekIsNoLanding() {
        // Back at 10 right after a jump to 25, which mpv hasn't begun yet.
        var landing = PlayerModel.Landing(target: 10, until: .now + .seconds(10), begun: false)
        #expect(!landing.isOver(at: 10, isSeeking: false))
        landing.begun = true
        #expect(!landing.isOver(at: 10, isSeeking: true))
        #expect(!landing.isOver(at: 25, isSeeking: false))
        #expect(landing.isOver(at: 10.1, isSeeking: false))
        #expect(PlayerModel.Landing(target: 10, until: .now - .seconds(1), begun: false).isOver(at: 40, isSeeking: false))
    }

    @Test func aQuickJumpThereAndBackStaysAndPlaysOn() async throws {
        try await play { model, _ in
            for gap in [0, 20] {
                model.seek(to: 10)
                try await eventually("it plays there") { model.player.state == .playing && model.position > 10 && model.position < 12 }
                let here = model.position
                model.seek(to: 30)
                try await Task.sleep(for: .milliseconds(gap))
                model.seek(to: here)
                try await always("it stays there", for: .seconds(1)) { model.position < 20 }
                try await eventually("the timeline moves on", within: .seconds(5)) { model.position > here + 0.5 }
            }
        }
    }

    // MARK: Subtitles

    @Test func pictureSubtitlesComeBackAfterAJump() async throws {
        try await play(.init(subtitles: 0)) { model, _ in
            try await showsSubtitles(0, in: model)
            model.seek(to: 30)
            #expect(model.hidesSubtitles)
            try await eventually("they are back", within: .seconds(5)) { !model.hidesSubtitles }
            #expect(abs(model.player.position.seconds - 30) < 4)
        }
    }

    @Test func pictureSubtitlesComeBackAfterManyQuickJumps() async throws {
        try await play(.init(subtitles: 0)) { model, _ in
            try await showsSubtitles(0, in: model)
            for target in [40.0, 10, 35, 5, 20] {
                model.seek(to: target)
                #expect(model.hidesSubtitles)
                try await Task.sleep(for: .milliseconds(120))
            }
            try await eventually("they are back", within: .seconds(5)) { !model.hidesSubtitles }
            #expect(model.subtitles != nil)
        }
    }

    @Test func pictureSubtitlesComeBackAfterAVeryShortJump() async throws {
        try await play(.init(subtitles: 0)) { model, _ in
            try await showsSubtitles(0, in: model)
            model.seek(to: model.position + 0.5)
            #expect(model.hidesSubtitles)
            try await eventually("they are back", within: .seconds(5)) { !model.hidesSubtitles }
        }
    }

    @Test func textSubtitlesStayDuringAJump() async throws {
        try await play(.init(subtitles: 1)) { model, _ in
            try await showsSubtitles(1, in: model)
            model.seek(to: 30)
            #expect(!model.hidesSubtitles)
        }
    }

    // MARK: Skipping parts

    @Test func aSkipLandsAtTheEndAndGoBackReturns() async throws {
        try await play(.init(segments: [part(.intro, 10, 25)])) { model, _ in
            model.seek(to: 9)
            try await eventually("the intro is skipped") { model.position >= 25 }
            #expect(model.position < 28)
            #expect(model.wayBack?.to == 25)
            model.goBack()
            #expect(model.position >= 9.5 && model.position < 12)
            #expect(model.wayBack == nil)
            try await always("it isn't skipped again", for: .seconds(2)) { model.position < 20 }
        }
    }

    @Test func theQuestionAfterGoingBackIsClosedForGood() async throws {
        var intro = part(.intro, 10, 25)
        intro.timed = true
        try await play(.init(segments: [intro])) { model, playback in
            model.seek(to: 9)
            try await eventually("the intro is skipped") { model.position >= 25 }
            model.goBack()
            let doubt = try #require(model.doubt)
            #expect(doubt.question == "Is the intro somewhere else?")
            try model.closeQuestion(about: doubt)
            #expect(model.doubt == nil)
            #expect(playback.closed.withLock { $0 } == [.intro])
            try await always("it isn't skipped again", for: .seconds(2)) { model.position < 20 && model.doubt == nil }
        }
    }

    @Test func connectedPartsAreSkippedAndTakenBackTogether() async throws {
        try await play(.init(segments: [part(.preview, 5, 20), part(.intro, 21, 40)]), skipDelay: 3) { model, _ in
            model.seek(to: 5)
            try await eventually("one countdown for both") { model.skipsIn == 2 }
            #expect(model.skippable?.start == 5 && model.skippable?.end == 40)
            try await eventually("both are skipped") { model.position >= 40 }
            #expect(model.wayBack?.to == 40)
            model.goBack()
            #expect(model.position >= 7 && model.position < 11)
            #expect(model.wayBack == nil && model.skipsIn == nil)
            #expect(model.skippable?.end == 20)
        }
    }

    @Test func twoPartsInARowAreTakenBackOneByOne() async throws {
        try await play(.init(segments: [part(.recap, 5, 20), part(.intro, 20, 40)]), joined: false) { model, _ in
            model.seek(to: 4)
            try await eventually("both are skipped") { model.position >= 40 }
            model.goBack()
            #expect(model.position >= 19 && model.position < 23)
            #expect(model.wayBack?.to == 20)
            model.goBack()
            #expect(model.position >= 4.5 && model.position < 8)
            #expect(model.wayBack == nil)
        }
    }

    @Test func aSkipThatIsCalledOffStaysOff() async throws {
        try await play(.init(segments: [part(.intro, 5, 30)]), skipDelay: 3) { model, _ in
            model.seek(to: 4.5)
            try await eventually("it counts down") { model.skipsIn != nil }
            model.cancelSkip()
            try await always("the intro plays", for: .seconds(5)) { model.skipsIn == nil && model.position < 15 }
        }
    }

    @Test func pausingCallsTheSkipOff() async throws {
        try await play(.init(segments: [part(.intro, 5, 40)]), skipDelay: 3) { model, _ in
            model.seek(to: 5)
            try await eventually("it counts down") { model.skipsIn == 2 }
            model.togglePlayback()
            #expect(model.skipsIn == nil)
            #expect(model.skippable?.kind == .intro)
            try await eventually("it pauses") { model.player.isPaused }
            model.togglePlayback()
            try await always("the intro plays", for: .seconds(4)) { model.skipsIn == nil && model.position < 15 }
        }
    }

    @Test func aSkipButtonNobodyTapsLeavesAndAPauseHoldsIt() async throws {
        try await play(.init(segments: [part(.intro, 5, 40, automatic: false)]), hideSkipAfter: 3) { model, _ in
            model.seek(to: 5)
            try await eventually("the button is there") { model.skippable?.kind == .intro }
            #expect(!model.skipIsOld)
            model.togglePlayback()
            try await eventually("it pauses") { model.player.isPaused }
            try await always("its time waits", for: .seconds(4)) { !model.skipIsOld }
            model.togglePlayback()
            try await eventually("it leaves") { model.skipIsOld }
            // The controls still show it.
            #expect(model.skippable?.kind == .intro)
            #expect(model.position < 20)
        }
    }

    @Test func aSkipButtonStaysIfSettingsSayNever() async throws {
        try await play(.init(segments: [part(.intro, 5, 40, automatic: false)]), hideSkipAfter: 0) { model, _ in
            model.seek(to: 5)
            try await eventually("the button is there") { model.skippable?.kind == .intro }
            try await always("it stays", for: .seconds(4)) { !model.skipIsOld && model.skippable != nil }
        }
    }

    @Test func aPauseInTheGroupCallsTheSkipOffHereToo() async throws {
        try await play(.init(segments: [part(.intro, 5, 40)]), skipDelay: 4) { model, _ in
            #expect(model.joinGroup("e1", at: 6))
            model.follow([.play])
            try await eventually("it counts down") { model.skipsIn == 3 }
            server.answer { $0.groupIsPaused = true }
            model.follow([.pause])
            try await eventually("it is called off") { model.skipsIn == nil }
            server.answer { $0.groupIsPaused = false }
            model.follow([.play])
            try await always("the intro plays", for: .seconds(5)) { model.skipsIn == nil && model.position < 20 }
        }
    }

    @Test func joiningAPausedGroupCallsNoSkipOff() async throws {
        try await play(.init(segments: [part(.intro, 5, 40)]), skipDelay: 4) { model, _ in
            server.answer { $0.groupIsPaused = true }
            #expect(model.joinGroup("e1", at: 6))
            try await always("it waits", for: .seconds(1)) { model.skipsIn == nil && model.position < 7 }
            server.answer { $0.groupIsPaused = false }
            model.follow([.play])
            try await eventually("it counts down") { model.skipsIn == 3 }
        }
    }

    @Test func aJumpCallsOffASkipThatCountsDown() async throws {
        try await play(.init(segments: [part(.intro, 5, 50)]), skipDelay: 3) { model, _ in
            model.seek(to: 5)
            try await eventually("it counts down") { model.skipsIn == 2 }
            model.pull(from: model.position, to: 20)
            #expect(model.skipsIn == nil && model.skippable?.kind == .intro)
            try await always("it plays there", for: .seconds(4)) { model.skipsIn == nil && model.position < 30 }
        }
    }

    @Test func aJumpOverAPartThatMovesCanBeTakenBack() async throws {
        try await play(.init(moving: part(.recap, 10, 30, automatic: false))) { model, _ in
            model.seek(to: 10)
            model.jumpAhead()
            #expect(model.position == 30)
            #expect(model.wayBack?.to == 30)
            model.goBack()
            #expect(model.position == 10)
        }
    }

    @Test func theNextOneIsOfferedOverCreditsUntilTheyAreToBeWatched() async throws {
        try await play(.init(segments: [part(.credits, 46, 59, automatic: false)], following: [next])) { model, _ in
            try await eventually("the next one is known") { model.next != nil }
            model.seek(to: 47)
            #expect(model.showsNext)
            model.watchCredits()
            #expect(!model.showsNext && model.skippable == nil)
            try await always("it stays away", for: .seconds(2)) { !model.showsNext }
        }
    }

    @Test func aJumpIntoTheNextPartCallsThatOffToo() async throws {
        try await play(.init(segments: [part(.recap, 5, 20), part(.intro, 20, 50)]), skipDelay: 4, joined: false) { model, _ in
            model.seek(to: 5)
            try await eventually("the recap counts down") { model.skipsIn == 2 }
            model.seek(to: 25)
            #expect(model.skippable?.kind == .intro)
            try await always("the intro plays", for: .seconds(5)) { model.skipsIn == nil && model.position < 40 }
        }
    }

    @Test func goingBackToTheCreditsStaysWithThem() async throws {
        try await play(.init(segments: [part(.credits, 46, 54)], following: [next])) { model, _ in
            try await eventually("the next one is known") { model.next != nil }
            model.seek(to: 45)
            try await eventually("the credits are skipped") { model.wayBack != nil }
            model.goBack()
            #expect(model.skippable?.kind == .credits)
            try await always("the next one isn't offered over them", for: .seconds(2)) { !model.showsNext }
        }
    }

    @Test func goingBackToCreditsHalfwayStillOffersTheNextAtTheEnd() async throws {
        try await play(.init(segments: [part(.credits, 10, 20), part(.credits, 46, 59)], following: [next]), skipDelay: 5) { model, _ in
            try await eventually("the next one is known") { model.next != nil }
            model.seek(to: 10)
            try await eventually("the first ones are skipped") { model.wayBack != nil }
            model.goBack()
            model.seek(to: 47)
            try await eventually("the last ones count down") { model.skipsIn != nil }
            #expect(model.skippable?.start == 46)
        }
    }

    @Test func aPartThatTheGroupSkippedIsNotSkippedAgain() async throws {
        try await play(.init(segments: [part(.intro, 10, 30)]), skipDelay: 1) { model, _ in
            model.seek(to: 10)
            try await eventually("the intro plays") { model.skippable != nil }
            #expect(model.joinGroup("e1", at: 11))
            // Someone else's player skips it, and they go back to it.
            model.follow([.jump(seconds: 30)])
            #expect(model.position == 30)
            model.follow([.jump(seconds: 12), .play])
            try await eventually("it plays there") { model.player.state == .playing && model.position > 12.5 }
            try await always("it isn't skipped", for: .seconds(3)) { model.skipsIn == nil && model.position < 20 }
        }
    }

    @Test func goBackIsOfferedForAWhile() async throws {
        try await play(.init(segments: [part(.intro, 5, 20)])) { model, _ in
            model.seek(to: 4.5)
            try await eventually("the intro is skipped") { model.wayBack != nil }
            try await always("it is offered", for: .seconds(4)) { model.wayBack != nil }
            // 6 seconds, or 20 for who takes longer, as with VoiceOver.
            try await eventually("it goes", within: .seconds(20)) { model.wayBack == nil }
        }
    }

    // MARK: Closing and ending

    @Test func closingSavesThePlaceOnce() async throws {
        try await play { model, playback in
            model.seek(to: 30)
            try await eventually("it is there") { abs(model.player.position.seconds - 30) < 4 }
            model.close()
            model.close()
            await model.saved()
            let place = try #require(playback.saved.first)
            #expect(playback.saved.count == 1)
            #expect(place >= 30 && place < 36)
        }
    }

    /// Only the model: what a screen holds on to doesn't show here.
    @Test func aClosedVideoIsLetGo() async throws {
        weak var closed: PlayerModel?
        try await play { model, _ in closed = model }
        try await eventually("nothing holds on to it") { closed == nil }
    }

    @Test func aVideoClosedWhileItOpensNeverStarts() async throws {
        let playback = FakePlayback()
        let gate = Gate()
        server.answer { $0.playback = playback }
        server.playing.withLock { $0 = gate }
        let model = PlayerModel(rust: server, id: "e1", fromStart: false, before: nil)
        let opening = Task { await model.open { "\($0)" } }
        try await eventually("the server is asked") { gate.isWaitedFor }
        model.close()
        gate.open()
        await opening.value
        #expect(!model.hasOpened)
        // It gets one as it starts.
        #expect(model.title.isEmpty)
        #expect(playback.saved.isEmpty)
    }

    @Test func aSilentServerDoesNotHoldUpTheNextVideo() async throws {
        let gate = Gate()
        try await play { before, playback in
            // Closing it waits for the server too.
            defer { gate.open() }
            playback.stopping.withLock { $0 = gate }
            server.answer { $0.isSilent = true }
            let model = PlayerModel(rust: server, id: "e2", fromStart: false, before: before)
            let tapped = ContinuousClock.now
            await model.open { "\($0)" }
            #expect(ContinuousClock.now - tapped < .seconds(2))
            #expect(!model.title.isEmpty)
            #expect(playback.saved.count == 1, "the iPhone has the place first")
            #expect(gate.isWaitedFor)
            model.close()
        }
    }

    @Test func theScreenMayLockWhileARewatchIsAskedAbout() async {
        let offer = RewatchOffer(series: "s1", title: "Meridian", detail: "", choices: [])
        server.answer { $0.playback = FakePlayback(.init(offer: offer)) }
        let model = PlayerModel(rust: server, id: "e1", fromStart: false, before: nil)
        #expect(model.keepsAwake)
        await model.open { "\($0)" }
        #expect(model.asks == offer)
        #expect(!model.keepsAwake)
        model.close()
        #expect(model.asks == nil)
    }

    @Test func theEndWaitsForAFingerOnTheTimeline() async throws {
        try await play(.init(following: [next])) { model, playback in
            model.seek(to: 56)
            try await eventually("it plays there") { model.player.state == .playing && model.position > 56 }
            model.isScrubbing = true
            try await always("it isn't over", for: .seconds(6)) { model.phase == .open }
            #expect(model.player.isPaused)
            // As letting go does it.
            model.pull(from: model.position, to: 20)
            model.isScrubbing = false
            try await eventually("it plays on from there") { !model.player.isPaused && model.position > 20.5 }
            #expect(model.position < 30)
            #expect(playback.saved.isEmpty)
        }
    }

    @Test func aFingerThatOnlyRestsOnTheTimelineLetsItEnd() async throws {
        try await play { model, _ in
            model.seek(to: 57)
            model.isScrubbing = true
            // The real end counts as paused too.
            try await always("it waits", for: .seconds(5)) { model.phase == .open }
            #expect(model.player.isPaused)
            model.isScrubbing = false
            try await eventually("it ends") { model.phase == .finished }
        }
    }

    @Test func aSheetOverAFingerOnTheTimelineKeepsItPaused() async throws {
        try await play { model, _ in
            model.seek(to: 56)
            model.isScrubbing = true
            try await eventually("it waits") { model.player.isPaused }
            model.pauseUnderSheet()
            model.isScrubbing = false
            try await always("it stays paused under the sheet", for: .seconds(1)) { model.player.isPaused }
            model.sheetClosed(goesOn: true)
            try await eventually("it plays on") { !model.player.isPaused }
        }
    }

    @Test func theEndAsksAgainWhatFollows() async throws {
        try await play(.init(following: [next], silences: 1)) { model, _ in
            #expect(model.next == nil)
            model.seek(to: 57)
            try await eventually("it ends") { model.phase == .ended }
            #expect(model.next?.id == "e2")
        }
    }

    @Test func theNextSeasonIsOfferedOnceAtTheVeryEnd() async throws {
        try await play(.init(following: [next])) { model, playback in
            try await eventually("the next one is known") { model.next != nil }
            playback.seasons.withLock { $0.isKnown = false }
            model.offerNextSeason()
            #expect(playback.seasons.withLock { $0.asked } == 1)
            playback.seasons.withLock { $0.isKnown = true }
            model.seek(to: 57)
            try await eventually("it ends") { model.phase == .ended }
            #expect(playback.seasons.withLock { $0.asked } == 2)
            model.offerNextSeason(after: playback)
            #expect(playback.seasons.withLock { $0.asked } == 2)
        }
    }

    @Test func theNextSeasonIsOfferedOnceTheNextEpisodeIsKnown() async throws {
        try await play(.init(following: [next], silences: 1)) { model, playback in
            model.seek(to: 57)
            try await eventually("it ends") { model.phase == .ended }
            #expect(playback.seasons.withLock { $0.asked } == 1)
        }
    }

    @Test func aClosedVideoOffersNoSeason() async throws {
        let lookup = Gate()
        defer { lookup.open() }
        try await play(.init(following: [next], lookup: lookup)) { model, playback in
            model.seek(to: 57)
            try await eventually("it waits for the next one") { model.phase == .ending }
            model.close()
            lookup.open()
            try await eventually("the next one is known") { model.phase == .ended }
            #expect(playback.seasons.withLock { $0.asked } == 0)
        }
    }

    @Test func aDownloadGoesOnWithTheNextOneWhileTheServerIsSilent() async throws {
        let lookup = Gate()
        defer { lookup.open() }
        try await play(.init(following: [next], downloaded: [next], lookup: lookup)) { model, _ in
            #expect(model.next?.id == "e2")
            model.seek(to: 57)
            try await eventually("it ends") { model.phase == .ended }
            #expect(lookup.isWaitedFor)
        }
    }

    @Test func theServerNamesAnEpisodeBetweenTwoDownloads() async throws {
        let lookup = Gate()
        defer { lookup.open() }
        var later = next
        later.id = "e3"
        try await play(.init(following: [next, later], downloaded: [later], lookup: lookup)) { model, _ in
            #expect(model.next?.id == "e3")
            lookup.open()
            try await eventually("the one in between is known") { model.next?.id == "e2" }
        }
    }

    @Test func withoutTheServerTheNextDownloadedOneIsOffered() async throws {
        var later = next
        later.id = "e3"
        try await play(.init(following: [next, later], downloaded: [later])) { model, _ in
            try await eventually("the one in between is known") { model.next?.id == "e2" }
            server.answer { $0.isAway = true }
            model.seek(to: 57)
            try await eventually("it ends") { model.phase == .ended }
            #expect(model.next?.id == "e3")
        }
    }

    @Test func aDownloadEndsWhenTheServerSaysThatNothingFollows() async throws {
        let lookup = Gate()
        defer { lookup.open() }
        try await play(.init(downloaded: [next], lookup: lookup)) { model, _ in
            model.seek(to: 57)
            try await eventually("it offers the downloaded one") { model.phase == .ended }
            lookup.open()
            try await eventually("it is over") { model.phase == .finished }
            #expect(model.next == nil && !model.mayFollow)
        }
    }

    @Test func theCountdownWaitsForTheEndUnlessToldNotTo() async throws {
        try await play(.init(following: [next])) { model, _ in
            try await eventually("the next one is known") { model.next != nil }
            model.seek(to: 57)
            #expect(!model.showsNext)
            try await eventually("it ends") { model.phase == .ended }
            #expect(model.countdown == 10)
        }
    }

    @Test func theLastSecondsCountDownAndTheEndGoesStraightOn() async throws {
        try await play(.init(following: [next]), onlyWhilePlaying: true) { model, _ in
            try await eventually("the next one is known") { model.next != nil }
            model.seek(to: 40)
            #expect(!model.showsNext)
            model.seek(to: 55)
            #expect(model.showsNext)
            #expect((4 ... 6).contains(model.endsIn ?? 0))
            try await eventually("it ends") { model.phase == .ended }
            #expect(model.countdown == 0)
        }
    }

    @Test func creditsSkippedToTheEndGoStraightOn() async throws {
        try await play(.init(segments: [part(.credits, 46, 60)], following: [next]), onlyWhilePlaying: true) { model, _ in
            try await eventually("the next one is known") { model.next != nil }
            model.seek(to: 47)
            try await eventually("it ends") { model.phase == .ended }
            #expect(model.countdown == 0)
        }
    }

    /// Rust deletes no watched download while its playback is there.
    @Test func theFileStaysWhileTheSkippedEndIsOffered() async throws {
        weak var playback: FakePlayback?
        var settings = server.playerSettings()
        settings.skipDelay = 0
        try server.setPlayerSettings(settings: settings)
        do {
            let made = FakePlayback(.init(segments: [part(.credits, 46, 60)], following: [next]))
            server.answer { $0.playback = made }
            playback = made
        }
        try await show(PlayerModel(rust: server, id: "e1", fromStart: false, before: nil)) { model in
            server.answer { $0.playback = nil }
            try await eventually("the next one is known") { model.next != nil }
            model.seek(to: 47)
            try await eventually("it ends") { model.phase == .ended }
            await model.saved()
            #expect(model.skippedEnd != nil)
            // Whoever else still had it lets go of it.
            try await Task.sleep(for: .milliseconds(500))
            #expect(playback != nil)
        }
    }

    @Test func settingsShowWhatWasChangedInThePlayer() {
        let app = AppModel(rust: server)
        app.setPlayer { $0.subtitleSize = 55 }
        app.playing = PlayerModel(rust: server, id: "e1", fromStart: false, before: nil)
        app.playing?.subtitleSize = 80
        app.playing?.subtitlePosition = 90
        app.playing = nil
        #expect(app.playerSettings.subtitleSize == 80)
        #expect(app.playerSettings.subtitlePosition == 90)
    }

    @Test func stoppingAfterThisLeavesAtTheEnd() async throws {
        try await play(.init(following: [next]), onlyWhilePlaying: true) { model, _ in
            try await eventually("the next one is known") { model.next != nil }
            model.seek(to: 55)
            model.stopAfterThis()
            #expect(!model.showsNext)
            try await eventually("it ends") { model.phase != .open }
            #expect(model.phase == .finished)
        }
    }

    @Test func whatWasCalledOffStaysOffAfterTryAgain() async throws {
        try await play(.init(segments: [part(.intro, 5, 30)], isWhole: false), skipDelay: 2) { model, _ in
            model.seek(to: 5)
            try await eventually("it counts down") { model.skipsIn != nil }
            model.cancelSkip()
            model.seek(to: 57)
            try await eventually("it breaks off") { model.phase != .open }
            try await show(PlayerModel(rust: server, again: model, converted: false)) { again in
                again.seek(to: 6)
                try await always("the intro plays", for: .seconds(4)) { again.skipsIn == nil && again.position < 15 }
            }
        }
    }

    @Test func aFileThatEndsTooEarlyIsNotTheEnd() async throws {
        try await play(.init(following: [next], isWhole: false)) { model, playback in
            model.seek(to: 57)
            try await eventually("it stops") { model.phase != .open }
            #expect(model.phase == .failed("The downloaded file ends too early. Delete the download and get it again."))
            await model.saved()
            #expect(playback.saved.count == 1)
            #expect(playback.saved.allSatisfy { $0 > 50 })
        }
    }

    @Test func aVideoThatCannotBeOpenedOffersToConvertIt() async throws {
        server.answer { $0.playback = FakePlayback(.init(isThere: false)) }
        let model = PlayerModel(rust: server, id: "e1", fromStart: false, before: nil)
        let screen = try Screen(model)
        defer { screen.close() }
        await model.open { "\($0)" }
        try await eventually("it fails") { model.phase != .opening }
        #expect(model.phase == .failed("The video couldn't be opened."))
        #expect(model.canConvert)
    }

    @Test func anotherAudioTrackOfAConvertedVideoIsAskedFor() async throws {
        let audio = [Track(index: 1, title: "Japanese"), Track(index: 2, title: "English")]
        try await play(.init(subtitles: 0, audio: audio)) { model, playback in
            try await showsSubtitles(0, in: model)
            #expect(model.audioToAskFor == audio)
            #expect(try await model.withAudio(1) == nil, "it plays already")
            model.subtitles = nil
            model.rate = 1.5
            model.seek(to: 20)
            try await eventually("it is there") { model.position > 20 }
            let other = try #require(try await model.withAudio(2))
            #expect(playback.asked.withLock { $0 } == [2])
            #expect(model.convertedAudio == 2)
            let again = PlayerModel(rust: server, switchedAudioOf: model, to: other)
            #expect(!again.waitsForTap)
            model.togglePlayback()
            try await eventually("it pauses") { model.player.isPaused }
            #expect(PlayerModel(rust: server, switchedAudioOf: model, to: other).waitsForTap)
            try await show(again) { again in
                #expect(again.position >= 19)
                #expect(again.convertedAudio == 2)
                try await always("the subtitles stay off", for: .seconds(1)) { again.subtitles == nil }
                #expect(again.player.playbackRate == 1.5)
            }
        }
    }

    @Test func theNextEpisodeKeepsTheSpeed() async throws {
        try await play(.init(following: [next])) { model, _ in
            model.rate = 1.5
            model.subtitleSync = 250
            model.seek(to: 57)
            try await eventually("it ends") { model.phase == .ended }
            let next = try #require(model.next)
            try await show(PlayerModel(rust: server, next: next, after: model)) { after in
                #expect(after.sitting === model.sitting)
                #expect(after.subtitleSync == 250)
                try await eventually("it is as fast") { after.player.playbackRate == 1.5 }
            }
        }
    }

    @Test func onlyAFollowingEpisodeStartsWithoutTheControls() async throws {
        try await play(.init(following: [next])) { model, _ in
            #expect(model.wentOnTo == nil)
            try await show(PlayerModel(rust: server, next: next, after: model)) { after in
                #expect(after.wentOnTo?.id == "e2")
                // It was asked for by hand.
                #expect(PlayerModel(rust: server, again: after, converted: false).wentOnTo == nil)
            }
        }
    }

    @Test func thePreviousEpisodeIsKnownAlsoAfterTheLastOne() async throws {
        try await play(.init(previous: next)) { model, _ in
            try await eventually("nothing follows") { !model.mayFollow }
            #expect(model.previous?.id == "e2" && model.next == nil)
        }
    }

    @Test func theFileInfoSaysWhichTracksPlay() async throws {
        try await play(.init(subtitles: 0)) { model, _ in
            try await showsSubtitles(0, in: model)
            let info = model.fileInfo
            #expect(info.map(\.label) == ["Video", "Audio", "Subtitles"])
            #expect(info.first?.value.contains("×") == true)
            model.subtitles = nil
            try await eventually("they are off") { model.fileInfo.map(\.label) == ["Video", "Audio"] }
        }
    }

    @Test func theSleepTimerStopsAtTheEnd() async throws {
        try await play(.init(following: [next])) { model, playback in
            model.sitting.sleep(.atEnd)
            #expect(model.countdown == nil)
            model.seek(to: 57)
            try await eventually("it ends") { model.phase != .open }
            #expect(model.phase == .finished)
            #expect(model.sleeps == 1)
            #expect(model.sitting.sleep == .off)
            #expect(playback.seasons.withLock { $0.asked } == 0)
        }
    }

    @Test func aSleepTimerThatRunsOutWhilePausedSaysNothing() async throws {
        try await play { model, _ in
            model.togglePlayback()
            try await eventually("it pauses") { model.player.isPaused }
            model.sitting.ring()
            #expect(model.sleeps == 0)
            model.togglePlayback()
            try await eventually("it plays") { !model.player.isPaused }
            model.sitting.ring()
            #expect(model.sleeps == 1)
            try await eventually("it pauses for the timer") { model.player.isPaused }
        }
    }

    @Test func aSleepTimerThatRanOutWhileTheAppSleptIsForgotten() {
        let sitting = Sitting()
        sitting.sleep(.after(minutes: 30))
        sitting.forgetRunOut()
        #expect(sitting.sleep == .after(minutes: 30))
        sitting.sleep(.after(minutes: 0))
        sitting.forgetRunOut()
        #expect(sitting.sleep == .off)
    }
}
