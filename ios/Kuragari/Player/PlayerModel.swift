import AVFAudio
import KuragariKit
import MPVUI
import Observation
import UIKit

/// One playback, used once: mpv shows it, and Rust tells the server how far it got.
@Observable
final class PlayerModel: Identifiable {
    enum Phase: Equatable {
        case opening
        case open
        case failed(String)
        /// Over, and it isn't known yet if there's another.
        case ending
        /// Over, with another episode to go on with.
        case ended
        case finished
    }

    /// An audio or subtitle track as the menu lists it.
    struct Choice: Identifiable {
        let id: MPVMediaTrackIdentifier
        let title: String
    }

    /// Typed for a part that has no place yet, kept until it has one.
    var nameToBe = ""

    /// A part whose start and end are being set.
    struct Marking: Equatable {
        let kind: PartKind
        /// "the recap"
        let phrase: String
        /// What one of the user's own is to be called, if it isn't there yet.
        let name: String
        /// "Season 2"
        let scope: String
        var start: Double?
        var end: Double?
        var moves: Bool

        var isValid: Bool {
            guard let start, let end else { return false }
            return end - start >= shortestPart()
        }

        /// As a longer or shorter episode has it, in a video of `length`.
        func countsFromEnd(length: Double) -> Bool {
            switch kind {
            case .credits, .preview: true
            case .recap, .intro: false
            case .own: (start ?? 0) + (end ?? 0) > length
            }
        }
    }

    /// Where someone marked a part that was just skipped in the wrong place.
    struct Doubt: Hashable {
        let kind: PartKind
        /// "the recap"
        let phrase: String
        let times: String

        var they: Bool { kind == .credits }
        var question: String { "\(they ? "Are" : "Is") \(phrase) somewhere else?" }
    }

    let player: MPVPlayer
    let sitting: Sitting
    private(set) var phase: Phase = .opening { didSet { look() } }
    private(set) var title = ""
    private(set) var subtitle = ""
    /// The same with "Hide spoilers" on.
    private(set) var safeSubtitle = ""
    /// The episode this went on to from another one, by itself or not. It
    /// starts without the controls.
    private(set) var wentOnTo: NextEpisode?
    /// The last position and length mpv gave: it clears its own at the end.
    private(set) var position = 0.0 {
        didSet {
            if abs(position - shownPosition) >= 0.25 { shownPosition = position }
        }
    }
    /// The position for what shows it: mpv can tell of a new one with every
    /// frame, and nobody sees the timeline move by that little.
    private(set) var shownPosition = 0.0
    private(set) var length = 0.0
    /// It played, whatever became of it.
    private(set) var hasOpened = false
    private(set) var chapters: [Chapter] = []
    /// The small pictures over the timeline.
    let previews = Previews()
    /// The episodes after this one.
    private(set) var following: [NextEpisode] = []
    /// The same as the server said it, also while it can't be reached.
    @ObservationIgnored private var named: [NextEpisode]?
    var next: NextEpisode? { following.first }
    /// Whose openings and endings can be looked up, if it is anime.
    private(set) var songs: SongsOf?
    /// The song of the opening or ending that plays or was just skipped.
    private(set) var songNow: SongNow?
    /// Where they are heard in the video, for the timeline.
    private(set) var songParts: [SongPart] = []
    /// The episode before this one.
    private(set) var previous: NextEpisode?
    /// There are episodes after it, or it isn't known yet.
    private(set) var mayFollow = true
    /// What is skipped, taken back and offered. The desktop app goes by the
    /// same rules.
    @ObservationIgnored private var rules: SkipRules
    /// What they offer at this position.
    private var offer = SkipOffer.nothing
    /// Nobody tapped its button for as long as Settings say: it only shows with
    /// the controls from now on.
    private(set) var skipIsOld = false
    /// A panel or sheet hides what is offered, so the button's time waits.
    @ObservationIgnored var offersCovered = false
    /// The last skip, while it can be taken back.
    private(set) var wayBack: WayBack?
    /// How long a way back is offered.
    private static var offersFor: Duration { .seconds(UIAccessibility.takesTime ? 20 : 6) }
    /// Where the video was before the timeline was pulled far away from there,
    /// while the way back is offered.
    private(set) var pulledFrom: Double?
    /// How long that is still offered. By itself, or the whole screen would be
    /// drawn again each time the position is new.
    @ObservationIgnored private var pulledLeft = Duration.zero
    /// The button for a part that is somewhere around here: "Skip recap · 1:30 ahead".
    private(set) var ahead: String?
    /// The skip that ended the video by itself.
    private(set) var skippedEnd: SkippedEnd?
    /// While this is there, a download that was watched isn't deleted: the
    /// skipped end can still be played.
    @ObservationIgnored private var endedPlayback: Playback?
    /// What the next episode's card over the credits still counts. By itself,
    /// as only the rules need it.
    @ObservationIgnored var creditsLeft: Int?
    /// The part that is being marked. Playback stops short of the end meanwhile.
    var marking: Marking?
    /// The parts are being looked at or marked: nothing is skipped meanwhile.
    var setsParts = false {
        didSet {
            if setsParts { rules.hold() }
            look()
        }
    }
    var doubt: Doubt?
    /// Counts what changed about the parts, so that their pages follow.
    private var partChanges = 0
    /// Counts how often calling off a skip paused the group.
    private(set) var pausedToCancel = 0
    /// Counts how often the sleep timer stopped it.
    private(set) var sleeps = 0
    /// Whether it may play, and what stops it.
    private var gate: PlayGate
    /// Someone in the group pressed pause, and it wasn't played since. True to
    /// begin with, as joining a paused group is no new pause.
    @ObservationIgnored private var pausedByHand = true
    var inGroup: Bool { gate.inGroup }
    var isApart: Bool { gate.isApart }
    var waitsForTap: Bool { gate.waitsForTap }
    private var closed: Bool { gate.isClosed }
    /// A finger is held on the picture, and it plays at double speed.
    private(set) var isHurried = false
    /// The player couldn't open it, but the server could convert it.
    private(set) var canConvert = false
    @ObservationIgnored private var source: PlayerSource?
    /// Asks for the next episode, also after the video is closed.
    @ObservationIgnored private var lookup: Task<Void, Never>?
    @ObservationIgnored private var lookedUp = false
    /// The tracks picked for this show before still have to be switched to.
    @ObservationIgnored private var owesAudio = true
    /// The subtitles that were on before another audio track was asked for. They
    /// come back as a file, by its number.
    @ObservationIgnored private var shownBefore: ShownBefore?
    /// With another audio track, already asked for.
    @ObservationIgnored private var ready: Playback?
    /// The audio track of a converted video that was picked, by the server's
    /// number.
    @ObservationIgnored private var wantedAudio: Int32?
    /// That is on its way.
    private var asksForAudio: Int32?

    private enum ShownBefore {
        case off
        case file(String)
    }

    /// The audio files beside the video are there, or there are none.
    @ObservationIgnored private var audioDone = true
    @ObservationIgnored private var owesSubtitles = true
    /// Someone picked subtitles or turned them off, so they no longer go by
    /// the audio.
    @ObservationIgnored private var subtitlesPicked = false
    /// The audio track that was picked, by mpv's number.
    @ObservationIgnored private var audioPicked: Int64?
    @ObservationIgnored private var followedAt = ContinuousClock.now
    @ObservationIgnored private let nowPlaying = NowPlaying()
    /// Takes the player to another episode.
    @ObservationIgnored var goOn: (NextEpisode) -> Void = { _ in }
    /// The small window was opened from the menu, and the app not left since.
    @ObservationIgnored private var openedWindow = false
    /// Watches over the small window while the app is away.
    @ObservationIgnored private var floating: Task<Void, Never>?
    /// Tells Rust where the player is while a group plays.
    @ObservationIgnored private var ticking: Task<Void, Never>?
    /// The picture that was put away to go on with only the sound.
    @ObservationIgnored private var hiddenVideo: MPVMediaTrackIdentifier?
    @ObservationIgnored private var visible = CGSize(width: 1, height: 1)
    /// A finger is on the timeline.
    @ObservationIgnored var isScrubbing = false {
        didSet {
            guard isScrubbing != oldValue else { return }
            if isScrubbing { rules.drags(position: position) } else { rules.letsGo(); letGo() }
        }
    }
    /// The files beside the video are in, or didn't load.
    private var filesDone = false
    @ObservationIgnored private let goesOn: Bool
    private(set) var settings: PlayerSettings

    @ObservationIgnored private let rust: Kuragari
    @ObservationIgnored private let video: String
    @ObservationIgnored private let fromStart: Bool
    /// Where it starts to see what was skipped, if not where the server says.
    @ObservationIgnored private let unskippedFrom: Double?
    /// Where the group is, if this was opened for one.
    @ObservationIgnored private let groupStart: Double?
    /// Where one that broke off goes on.
    @ObservationIgnored private let brokeOffAt: Double?
    /// The server converts it, as it couldn't be opened otherwise.
    @ObservationIgnored private let isConverted: Bool
    @ObservationIgnored private var playback: Playback?
    /// "Start a rewatch?", before the first episode of a finished show.
    private(set) var asks: RewatchOffer?
    /// What plays once that is answered.
    @ObservationIgnored private var held: Playback?
    @ObservationIgnored private var watching: [Task<Void, Never>] = []
    @ObservationIgnored private var findingSongs: Task<Void, Never>?
    /// For what takes the sound: also while the next episode is about to start.
    @ObservationIgnored private var listening: [Task<Void, Never>] = []
    @ObservationIgnored private var saving: Task<Void, Never>?
    @ObservationIgnored private var isSaving = false
    /// Its place may still be on its way to the server.
    @ObservationIgnored private var before: PlayerModel?
    /// Where a seek is heading: until mpv gets there or gives up, it still
    /// tells the times from before.
    struct Landing {
        let target: Double
        let until: ContinuousClock.Instant
        /// mpv has set off. Until then, a time near the target says nothing:
        /// after two quick jumps there and back, it's the one from before the
        /// first.
        var begun: Bool

        func isOver(at position: Double, isSeeking: Bool) -> Bool {
            begun && !isSeeking && abs(position - target) < 2 || ContinuousClock.now > until
        }
    }

    @ObservationIgnored private var seeking: Landing? {
        // The way there doesn't count for what waits or runs out.
        didSet { if seeking == nil { followedAt = .now } }
    }
    @ObservationIgnored private var soughtAt: ContinuousClock.Instant?

    /// mpv jumps, and nothing here asked for it: a button of the small window.
    @ObservationIgnored private var jumpsByWindow = false

    /// Shows subtitles again that are hidden for a seek.
    @ObservationIgnored private var showing: Task<Void, Never>?

    /// How often the server hears of the position, also while paused, or it
    /// takes the playback for abandoned.
    private static let reportEvery = Duration.seconds(10)

    /// `before`: the one closed last, which may still save its place.
    /// `sitting`: its own, when this goes on from there. `readsAhead`: data
    /// costs nothing here, so more is loaded than may be watched.
    init(
        rust: Kuragari, id: String, fromStart: Bool, before: PlayerModel?, sitting: Sitting? = nil,
        unskippedFrom: Double? = nil, groupStart: Double? = nil, brokeOffAt: Double? = nil, isConverted: Bool = false,
        readsAhead: Bool = false
    ) {
        player = MPVPlayer(configuration: Self.configuration(options: rust.playerOptions(), readsAhead: readsAhead))
        let saved = rust.playerSettings()
        settings = saved
        let now = sitting ?? Sitting()
        if sitting == nil, saved.keepSpeed { now.rate = Double(saved.speedPercent) / 100 }
        self.sitting = now
        goesOn = sitting != nil
        self.before = before
        self.rust = rust
        video = id
        self.fromStart = fromStart
        self.unskippedFrom = unskippedFrom
        rules = SkipRules(keptFrom: unskippedFrom)
        self.groupStart = groupStart
        self.brokeOffAt = brokeOffAt
        self.isConverted = isConverted
        gate = PlayGate(inGroup: groupStart != nil)
        // So the one before doesn't give the sound away in between.
        if goesOn {
            Self.current = ObjectIdentifier(self)
            listen()
            // The timer may run out before this one plays.
            self.sitting.ring = { [weak self] in self?.fallAsleep() }
        }
        guard let before else { return }
        // Its player goes as soon as its place is saved.
        Task { [weak self] in
            await before.saved()
            self?.before = nil
        }
    }

    private static let farAhead = (time: Duration.seconds(120), bytes: Int64(256 * 1024 * 1024))
    private static let nearAhead = (time: Duration.seconds(10), bytes: Int64(128 * 1024 * 1024))

    /// The iPhone went on or off Wi-Fi while this plays.
    func reads(ahead: Bool) {
        let much = ahead ? Self.farAhead : Self.nearAhead
        player.setProperty("cache-secs", to: "\(Int(much.time.seconds))")
        player.setProperty("demuxer-max-bytes", to: "\(much.bytes)")
    }

    static func configuration(options: [String: String], readsAhead: Bool) -> MPVPlayerConfiguration {
        let much = readsAhead ? farAhead : nearAhead
        return MPVPlayerConfiguration(
            additionalOptions: options,
            cache: .init(
                // In memory. A film in 4K fills it long before the two minutes.
                maximumBytes: much.bytes,
                // Nothing is loaded there yet, so a wait after a jump is normal.
                seekBufferDuration: .seconds(1)
            ),
            // Without it, copies of 4K Blu-rays (Dolby Vision profile 7) are refused.
            dolbyVisionPolicy: .profile7Compatibility,
            networkCacheDuration: much.time,
            // After running dry, a second's worth would soon be used up again.
            // The desktop app waits as long (`rebuffer.rs`).
            rebufferDuration: .seconds(5)
        )
    }

    /// The next episode, as `before` was watched.
    convenience init(rust: Kuragari, next: NextEpisode, after before: PlayerModel, readsAhead: Bool = false) {
        self.init(rust: rust, id: next.id, fromStart: false, before: before, sitting: before.sitting, readsAhead: readsAhead)
        title = next.title
        subtitle = next.subtitle
        rules.goesOnFrom(last: before.rules)
        safeSubtitle = next.safeSubtitle
        wentOnTo = next
    }

    /// The one `before` was, from where its end was skipped.
    convenience init?(rust: Kuragari, skippedEndOf before: PlayerModel, readsAhead: Bool = false) {
        guard let end = before.skippedEnd else { return nil }
        self.init(rust: rust, id: before.itemID ?? before.video, fromStart: false, before: before, sitting: before.sitting, unskippedFrom: end.from, isConverted: before.isConverted, readsAhead: readsAhead)
        title = before.title
        subtitle = before.subtitle
        safeSubtitle = before.safeSubtitle
        // Until this one has opened the file itself.
        endedPlayback = before.endedPlayback
    }

    /// The same once more, after `before` failed. From where it was, if it
    /// played at all. `converted`: by the server this time. One that was
    /// converted and didn't open is tried as it is again.
    convenience init(rust: Kuragari, again before: PlayerModel, converted: Bool, readsAhead: Bool = false) {
        self.init(
            rust: rust, id: before.itemID ?? before.video, fromStart: before.fromStart, before: before, sitting: before.sitting,
            unskippedFrom: before.unskippedFrom, brokeOffAt: before.position > 0 ? before.position : before.brokeOffAt,
            isConverted: converted || before.isConverted && before.hasOpened, readsAhead: readsAhead
        )
        title = before.title
        subtitle = before.subtitle
        safeSubtitle = before.safeSubtitle
        // What was called off stays that way.
        rules = before.rules.again(position: before.position)
        wantedAudio = before.wantedAudio
        if before.owesSubtitles { shownBefore = before.shownBefore }
        // The timeline stays where it was meanwhile.
        position = before.position
        length = before.length
    }

    /// The same video from where it is, as `playback`, which has another audio
    /// track.
    convenience init(rust: Kuragari, switchedAudioOf before: PlayerModel, to playback: Playback, readsAhead: Bool = false) {
        self.init(rust: rust, again: before, converted: true, readsAhead: readsAhead)
        ready = playback
        playback.takesOver()
        // For trying again: it did play.
        hasOpened = true
        wantedAudio = playback.source().convertedAudio
        subtitlesPicked = before.subtitlesPicked
        // While they are still to be chosen, that goes on. So it does when they
        // go by the audio.
        if before.subtitlesFollow {
            shownBefore = nil
        } else if !before.owesSubtitles {
            let shown = before.player.selectedSubtitle()
            shownBefore = shown.map { $0.clientID.map(ShownBefore.file) } ?? .off
        }
        gate.waits(before.player.isPaused)
    }

    /// What a group is on, which is `seconds` in. `sitting`: when another video
    /// makes way for it.
    convenience init(rust: Kuragari, groupTitle: String, at seconds: Double, after before: PlayerModel?, sitting: Sitting?, readsAhead: Bool = false) {
        self.init(rust: rust, id: groupTitle, fromStart: false, before: before, sitting: sitting, groupStart: seconds, readsAhead: readsAhead)
    }

    /// Closed, which the task that opens it hears of only once the screen has
    /// slid away.
    private var isGone: Bool { closed || Task.isCancelled }

    /// `failure` turns an error into a message; it signs out if it has to.
    func open(failure: (any Error) -> String?) async {
        guard playback == nil else { return }
        if let ready {
            self.ready = nil
            return start(ready, at: position)
        }
        // This one may start where that one stopped.
        if !goesOn, groupStart == nil { await before?.savedSoon(orWhile: rust.playsWithoutServer) }
        guard !isGone else { return }
        do {
            let playback = if isConverted {
                try await rust.playConverted(id: video, seconds: brokeOffAt ?? unskippedFrom ?? (fromStart ? 0 : nil))
            } else if let from = groupStart ?? brokeOffAt ?? unskippedFrom {
                try await rust.playAt(id: video, seconds: from, inGroup: groupStart != nil)
            } else {
                try await rust.play(id: video, fromStart: fromStart)
            }
            // Closed while the server was answering.
            guard !isGone else { return }
            // Only a title opened from a page, not what a sitting or a group goes on with.
            if !goesOn, groupStart == nil, unskippedFrom == nil, let offer = await playback.rewatchOffer() {
                guard !isGone else { return }
                held = playback
                asks = offer
                return
            }
            guard !isGone else { return }
            // Picked before it broke off, which needn't have been remembered.
            if let wantedAudio, let now = playback.source().convertedAudio, now != wantedAudio,
               let other = try? await playback.withAudio(index: wantedAudio) {
                guard !isGone else { return }
                other.takesOver()
                return start(other)
            }
            start(playback)
        } catch {
            guard !isGone else { return }
            if inGroup { rust.groupPlayerClosed(failed: true) }
            phase = failure(error).map(Phase.failed) ?? .finished
        }
    }

    /// Puts the question away for its answer, and gives what waited for it.
    func answered() -> Playback? {
        defer {
            asks = nil
            held = nil
        }
        return held
    }

    /// The answer was to just play, or the rewatch couldn't be started.
    func justPlay(_ held: Playback) {
        if !closed { start(held) }
    }

    /// A rewatch was started. The episode is asked for again, as the server now
    /// has it: unwatched.
    func playAgain(failure: (any Error) -> String?) async {
        guard !closed else { return }
        do {
            let playback = try await rust.play(id: video, fromStart: true)
            if !closed { start(playback) }
        } catch {
            if !closed { phase = failure(error).map(Phase.failed) ?? .finished }
        }
    }

    /// `at`: in seconds, `nil` for where the playback says.
    private func start(_ playback: Playback, at: Double? = nil) {
        let source = playback.source()
        guard let url = URL(string: source.url) else {
            return fail("The server's address for this video isn't valid.")
        }
        self.playback = playback
        self.source = source
        previews.of(playback)
        // Nothing follows a film.
        mayFollow = playback.parts() != nil
        title = source.title
        subtitle = source.subtitle
        safeSubtitle = source.safeSubtitle
        position = at ?? source.startAt
        length = source.duration
        Self.current = ObjectIdentifier(self)
        setAudioSession(active: true)
        // Opened while the app was being left, or without its sound: wait for a tap on Play.
        let inFront = UIApplication.shared.applicationState != .background
        let starts = inFront && gate.startsByItself
        if !inFront || waitsForTap, gate.stops(returns: !inFront) { tellGroupItIsOut() }
        listen()
        // Its library may have languages of its own.
        let own = playback.options()
        for (name, value) in own { player.setProperty(name, to: value) }
        player.load(url, playAutomatically: starts, startTime: .seconds(position))
        // Opening a video forgets this one.
        if case .off = shownBefore {
            // Nor do they come on until the tracks are chosen.
            player.setProperty("sid", to: "no")
        } else if let subtitles = own["sid"] {
            player.setProperty("sid", to: subtitles)
        }
        watch(playback, source)
        sitting.ring = { [weak self] in self?.fallAsleep() }
        showOutside(source)
    }

    private func know(_ around: Neighbours) {
        if let previous = around.previous { self.previous = previous }
        offerNext()
        // Nobody could say.
        guard let found = around.following else { return }
        named = found
        following = found
        lookedUp = true
        mayFollow = !found.isEmpty
        offerNext()
        // The downloaded one that was offered isn't next after all.
        if phase == .ended, found.isEmpty { phase = .finished }
    }

    /// Of what follows a download, only the downloaded ones can play while the
    /// server is gone.
    private func followWhatPlays() {
        // Not once the server has said that nothing follows.
        guard !inGroup, let named, !named.isEmpty, let playback, playback.isDownload() else { return }
        let own = rust.serverIsAway() ? playback.downloadedNeighbours().following ?? [] : []
        let new = own.isEmpty ? named : own
        guard new.map(\.id) != following.map(\.id) else { return }
        following = new
        offerNext()
    }

    /// The downloaded episodes around a download, until the server has said
    /// whether there are others in between.
    private func knowDownloads(around playback: Playback) {
        guard playback.isDownload() else { return }
        let around = playback.downloadedNeighbours()
        previous = around.previous
        following = around.following ?? []
        offerNext()
    }

    private func watch(_ playback: Playback, _ source: PlayerSource) {
        findSongs()
        audioDone = source.audioFiles.isEmpty
        knowDownloads(around: playback)
        lookup = Task { [weak self] in
            let found = await playback.neighbours()
            self?.know(found)
        }
        watching = [
            Task { [weak self] in
                let found = await playback.songsOf()
                guard !Task.isCancelled else { return }
                self?.songs = found
            },
            Task { [weak self, events = player.makeEventStream()] in
                for await event in events { self?.handle(event.change) }
            },
            Task { [weak self, timing = player.makeTimingStream()] in
                for await now in timing { self?.move(to: now) }
            },
            Task { [weak self] in
                while !Task.isCancelled {
                    try? await Task.sleep(for: Self.reportEvery)
                    guard !Task.isCancelled else { return }
                    self?.followWhatPlays()
                    self?.report()
                }
            },
            Task { [weak self, player] in
                // First, as which subtitles show depends on what is heard.
                for file in source.audioFiles {
                    guard let url = URL(string: file.url) else { continue }
                    let track = MPVExternalTrack(
                        url: url, type: .audio, clientID: String(file.index), title: file.title,
                        language: file.language, selection: .unselected
                    )
                    _ = try? await player.loadExternalTrack(track)
                    guard !Task.isCancelled else { return }
                }
                self?.audioDone = true
                self?.switchTracks()
                for file in source.subtitles {
                    guard let url = URL(string: file.url) else { continue }
                    let track = MPVExternalTrack(
                        url: url, type: .subtitle, clientID: String(file.index), title: file.title,
                        language: file.language, selection: .unselected
                    )
                    // The video plays without the ones that don't load.
                    // mpv gives up on a server that is silent for a minute, but
                    // one that takes them out of a large video goes on.
                    for _ in 0 ..< 5 {
                        let asked = ContinuousClock.now
                        let isThere = await (try? player.loadExternalTrack(track)) != nil
                        guard !Task.isCancelled else { return }
                        if isThere || asked.duration(to: .now) < .seconds(10) { break }
                    }
                    self?.switchTracks()
                }
                guard !Task.isCancelled, let self else { return }
                filesDone = true
                switchTracks()
                // Better ones may have been in a file that came after the pick.
                followAudio()
            },
        ]
    }

    private func listen() {
        guard listening.isEmpty else { return }
        listening = [
            // A call, an alarm or another app takes the sound.
            Task { [weak self] in
                let changes = NotificationCenter.default.notifications(named: AVAudioSession.interruptionNotification)
                    .map { ($0.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt, $0.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt) }
                for await (type, options) in changes {
                    switch type.flatMap({ AVAudioSession.InterruptionType(rawValue: $0) }) {
                    case .began: self?.interrupted()
                    case .ended: self?.interruptionEnded(resumes: AVAudioSession.InterruptionOptions(rawValue: options ?? 0).contains(.shouldResume))
                    default: break
                    }
                }
            },
            // Headphones unplugged: don't go on out loud.
            Task { [weak self] in
                let unplugged = AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue
                let changes = NotificationCenter.default.notifications(named: AVAudioSession.routeChangeNotification)
                    .map { $0.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt }
                for await reason in changes where reason == unplugged { self?.quiet() }
            },
        ]
    }

    private func interrupted() {
        // Another one can come before the first is over.
        let plays = phase == .open && !player.isPaused || gate.isInterrupted
        quiet()
        if plays { gate.interrupted() }
    }

    /// `resumes`: iOS says that it may go on.
    private func interruptionEnded(resumes: Bool) {
        if gate.interruptionEnded(), resumes, !sitting.hasRunOut { playHere() }
    }

    private func quiet() {
        gate.waits(phase != .open)
        stop(returns: false)
    }

    /// Something other than the user's Pause stops it. A group goes on.
    /// `returns`: until the app is opened again, and else until Play.
    private func stop(returns: Bool) {
        player.pause()
        if gate.stops(returns: returns) { tellGroupItIsOut() }
    }

    private func handle(_ change: MPVPlaybackEvent.Change) {
        switch change {
        case .readinessChanged(true):
            phase = .open
            hasOpened = true
            gate.opened(paused: player.isPaused)
            if inGroup { joinIn() }
            if sitting.rate != 1, !inGroup { player.setPlaybackRate(sitting.rate) }
            if sitting.subtitleSync != 0 { player.setSubtitleDelay(.milliseconds(sitting.subtitleSync)) }
            switchTracks()
            loadMarks()
            report()
        case let .pauseChanged(paused) where phase == .open:
            // The small window pauses without asking here.
            if paused, floats { pausingCallsOff() }
            if !paused {
                gate.played()
                // The small window plays without asking here.
                sitting.forgetRunOut()
                if floats { setAudioSession(active: true) }
            }
            report()
        case .stateChanged(.seeking) where phase == .open:
            if seeking == nil { jumpsByWindow = true } else { seeking?.begun = true }
        // It opens the file anew, and begins right at the target.
        case .stateChanged(.loading) where seeking != nil:
            seeking?.begun = true
        case .stateChanged(.ended):
            // It went to the very end, and no position came from there.
            if jumpsByWindow, windowReachesEnd { position = length }
            ended()
        case let .stateChanged(.failed(error)):
            // Not mpv's own words: they can hold the address with the token.
            fail(phase == .open ? "Playback stopped because of an error." : Self.reason(error))
        case .stateChanged where player.state != .seeking && !player.state.isTerminal:
            // While it's paused, no position may follow the jump.
            arriveByWindow(at: player.position.seconds)
        default:
            break
        }
    }

    private static func reason(_ error: MPVPlayerError) -> String {
        switch error {
        case .nativeVideoOutputUnavailable: "This iPhone can't show this video's format."
        default: "The video couldn't be opened."
        }
    }

    /// The small window's button jumps 15 seconds, and a few quick taps add up,
    /// so from here it may arrive at the end. From further away, the connection
    /// must have broken off.
    private var windowReachesEnd: Bool { length > 0 && position > length - 60 }

    /// It is somewhere else now, or on its way for as long as `takes`.
    private func jump(to new: Double, takes: Duration? = nil) {
        if new < position { playback?.wentBack(position: new) }
        position = new
        jumpsByWindow = false
        if let takes { seeking = Landing(target: new, until: .now + takes, begun: player.state == .seeking || player.state == .loading) }
        gate.jumped(paused: player.isPaused)
    }

    /// The small window has jumped by itself.
    private func arriveByWindow(at new: Double) {
        guard jumpsByWindow, seeking == nil, phase == .open else { return }
        jumpsByWindow = false
        // Far from the end, the full length means a broken connection.
        guard abs(new - position) > 1, new <= length - 1 || windowReachesEnd else { return }
        if let kind = rules.jumpsTo(target: new) { ask(about: kind) }
        jump(to: new)
        followParts()
    }

    private func move(to now: MPVPlaybackTiming) {
        guard phase == .open, !player.state.isTerminal else { return }
        if now.duration > .zero, length != now.duration.seconds { length = now.duration.seconds }
        let new = now.position.seconds
        if let seeking {
            guard seeking.isOver(at: new, isSeeking: player.state == .seeking) else { return }
            self.seeking = nil
        } else if jumpsByWindow {
            guard player.state != .seeking else { return }
            arriveByWindow(at: new)
        }
        if length > 0, new > length - 1, position < length - 5 {
            // At the end of the file mpv says it's at the full length, also
            // when the connection broke off halfway.
            return
        }
        position = new
        followParts()
    }

    private func loadMarks() {
        guard let playback else { return }
        let own = player.mediaInformation.chapters.map { Chapter(start: $0.startTime.seconds, name: $0.title ?? "Chapter \($0.id + 1)") }
        let length = player.mediaInformation.duration?.seconds ?? length
        watching.append(Task { [weak self] in
            let found = await playback.marks(chapters: own, duration: length)
            guard !Task.isCancelled, let self else { return }
            // One that is the whole video says nothing.
            chapters = found.chapters.count > 1 ? found.chapters : []
            rules.setParts(parts: found.segments, changedAt: nil)
            placeSongs()
            look()
            partChanges += 1
        })
    }

    private func ended() {
        guard let playback else { return }
        followWhatPlays()
        if playback.isEnd(position: position, duration: length) {
            if inGroup {
                // The next one comes from the group.
                if sitting.sleep == .atEnd { rust.groupPlayerClosed(failed: false) }
                phase = rust.groupFileEnded() ? .ending : .finished
            } else {
                skippedEnd = rules.skippedEnd(length: length)
                if skippedEnd != nil { endedPlayback = playback }
                if rules.stopsAfterThis() {
                    phase = .finished
                } else {
                    phase = !lookedUp && (next == nil || !rust.playsWithoutServer()) ? .ending : next == nil ? .finished : .ended
                }
            }
            // Saved now, as the phone may be locked over the card. The sound
            // stays with the app for the next episode.
            finish()
            if sitting.sleep == .atEnd {
                sitting.sleep(.off)
                fallAsleep()
            }
            if showsNext { offerNextSeason(after: playback) }
            guard phase == .ending else { return }
            Task {
                guard !inGroup else {
                    try? await Task.sleep(for: .seconds(20))
                    if phase == .ending { phase = .finished }
                    return
                }
                if next == nil {
                    await lookup?.value
                    if !lookedUp { await know(playback.neighbours()) }
                } else {
                    // A slow server may still name one before the downloaded one.
                    for _ in 0 ..< 20 where !lookedUp && !rust.playsWithoutServer() {
                        try? await Task.sleep(for: .milliseconds(100))
                    }
                }
                guard phase == .ending else { return }
                phase = next == nil ? .finished : .ended
                if showsNext, !closed { offerNextSeason(after: playback) }
            }
        } else {
            fail(source?.url.hasPrefix("file:") == true
                ? "The downloaded file ends too early. Delete the download and get it again."
                : "The connection to the server broke off.")
        }
    }

    /// Saves the resume point right away: the app may be left from here.
    private func fail(_ message: String) {
        canConvert = !hasOpened && !inGroup && playback?.canBeConverted() == true
        phase = .failed(message)
        if inGroup { rust.groupPlayerClosed(failed: true) }
        close()
    }

    private func report() {
        guard phase == .open, !player.state.isTerminal else { return }
        nowPlaying.show(position: position, length: length, rate: player.isPaused ? 0 : player.playbackRate)
        playback?.report(
            position: position, duration: length, paused: player.isPaused,
            audio: player.audioTracks.first { $0.isSelected }.flatMap { serverTrack($0)?.index },
            subtitle: player.selectedSubtitle().flatMap { $0.clientID.flatMap { Int32($0) } ?? serverTrack($0)?.index }
        )
    }

    // MARK: Tracks

    /// The server's word for a track inside the video: both list them in the
    /// video's order. `nil` when they don't list the same ones, as in a
    /// converted stream.
    private func serverTrack(_ track: MPVMediaTrack) -> Track? {
        guard let source else { return nil }
        // A smaller download with audio files: those have the server's number,
        // and the video has one track.
        if track.type == .audio, let kept = source.keptAudio {
            let index = track.clientID.flatMap { Int32($0) } ?? kept
            return source.audioTracks.first { $0.index == index }
        }
        guard !track.isExternal else { return nil }
        let (mine, theirs) = track.type == .audio
            ? (player.audioTracks, source.audioTracks)
            : (player.subtitleTracks, source.subtitleTracks)
        let inside = mine.filter { !$0.isExternal }
        guard inside.count == theirs.count, let at = inside.firstIndex(where: { $0.id == track.id }) else { return nil }
        return theirs[at]
    }

    private func choices(_ tracks: [MPVMediaTrack]) -> [Choice] {
        tracks.enumerated().map { number, track in
            let language = track.language.flatMap { Locale.current.localizedString(forLanguageCode: $0) ?? $0 }
            // One the server took out of the video is a file now.
            let file = track.clientID.flatMap { id in source?.subtitleTracks.first { String($0.index) == id } }
            let names = [serverTrack(track)?.title, file?.title, track.title, language].compactMap(\.self)
            return Choice(id: track.id, title: names.first { !$0.isEmpty } ?? "Track \(number + 1)")
        }
    }

    var audioChoices: [Choice] { choices(player.audioTracks) }

    /// The audio tracks of a video the server converts, which plays only
    /// `convertedAudio` of them. A group's players would wait for this one.
    var audioToAskFor: [Track] { convertedAudio == nil ? [] : source?.audioTracks ?? [] }
    /// The one that plays, or is on its way.
    var convertedAudio: Int32? { inGroup ? nil : source?.convertedAudio.map { asksForAudio ?? $0 } }

    /// Asks the server for the video with another one, while this goes on.
    /// `nil`: it plays already, or something else was picked or played since.
    func withAudio(_ index: Int32) async throws -> Playback? {
        guard phase == .open, !inGroup, let playback, let now = source?.convertedAudio else { return nil }
        // Back to the one that plays: the answer isn't wanted any more.
        asksForAudio = now == index ? nil : index
        guard now != index else { return nil }
        do {
            let other = try await playback.withAudio(index: index)
            guard asksForAudio == index, phase == .open, !closed, !inGroup else { return nil }
            return other
        } catch {
            guard asksForAudio == index, !closed else { return nil }
            asksForAudio = nil
            throw error
        }
    }

    /// What the file is and how it plays.
    var fileInfo: [Fact] {
        let picture = player.mediaInformation.presentationDimensions.map { "\(Int($0.effectiveWidth))×\(Int($0.effectiveHeight))" }
        // As the menu names them.
        let asked = audioToAskFor.enumerated().first { $1.index == source?.convertedAudio }.map { $1.title.isEmpty ? "Track \($0 + 1)" : $1.title }
        let heard = asked ?? audioChoices.first { $0.id == audio }?.title
        let read = choices(player.subtitleTracks).first { $0.id == subtitles }?.title
        return playback?.fileInfo(picture: picture, length: length, audio: heard, subtitles: read) ?? []
    }

    /// Without their format, unless it tells two apart.
    var subtitleChoices: [Choice] {
        let all = choices(player.subtitleTracks)
        return zip(all, subtitleNames(names: all.map(\.title))).map { Choice(id: $0.id, title: $1) }
    }

    /// Why there are no subtitles to choose from.
    var subtitlesMissing: String {
        guard let source, !source.subtitles.isEmpty else { return "None for this video" }
        return filesDone ? "Couldn't be loaded" : "Still loading"
    }

    var audio: MPVMediaTrackIdentifier? {
        get { player.audioTracks.first { $0.isSelected }?.id }
        set {
            guard let track = player.audioTracks.first(where: { $0.id == newValue }) else { return }
            owesAudio = false
            player.selectTrack(track.id)
            audioPicked = Int64(track.mpvID)
            followAudio()
            playback?.keepTrack(tracks: tracks, audio: true, picked: audioPicked)
        }
    }

    /// Shows the subtitles for the audio that was picked, if they go by it.
    private func followAudio() {
        guard let playback, let audioPicked, subtitlesFollow else { return }
        showSubtitles(playback.subtitlesFor(tracks: tracks, audio: audioPicked))
    }

    /// With "Only for other languages", until some are picked.
    private var subtitlesFollow: Bool {
        !subtitlesPicked && playback?.subtitlesFollow(tracks: tracks) == true
    }

    /// `nil`: off.
    var subtitles: MPVMediaTrackIdentifier? {
        get { player.selectedSubtitle()?.id }
        set {
            owesSubtitles = false
            subtitlesPicked = true
            player.selectSubtitle(newValue)
            let picked = player.subtitleTracks.first { $0.id == newValue }
            playback?.keepTrack(tracks: tracks, audio: false, picked: picked.map { Int64($0.mpvID) })
        }
    }

    /// As Rust tells them apart.
    private var tracks: [PlayerTrack] {
        (player.audioTracks + player.subtitleTracks).map { track in
            PlayerTrack(
                id: Int64(track.mpvID), audio: track.type == .audio, language: track.language, title: track.title,
                forced: track.isForced, selected: track.isSelected, file: track.clientID.flatMap { Int32($0) }
            )
        }
    }

    /// Picks what was picked for this show before. A video without such a
    /// track keeps its own.
    private func switchTracks() {
        guard phase == .open, let playback else { return }
        guard audioDone else { return }
        var tracks = tracks
        if owesAudio {
            owesAudio = false
            if let pick = playback.audioPick(tracks: tracks), let track = player.audioTracks.first(where: { $0.mpvID == pick }) {
                player.selectTrack(track.id)
                // The player still says the old one, and the subtitles depend
                // on what is heard.
                for i in tracks.indices where tracks[i].audio { tracks[i].selected = tracks[i].id == pick }
            }
        }
        guard owesSubtitles else { return }
        switch shownBefore {
        case nil: break
        case .off:
            owesSubtitles = false
            return player.selectSubtitle(nil)
        case let .file(id):
            let track = player.subtitleTracks.first { $0.clientID != nil && $0.clientID == id }
            // It may still be loading.
            owesSubtitles = track == nil && !filesDone
            if let track, !track.isSelected { player.selectSubtitle(track.id) }
            return
        }
        let pick = playback.subtitlePick(tracks: tracks)
        // Better ones may be in a file that is still loading: then once more.
        owesSubtitles = !filesDone && pick != .off
        showSubtitles(pick)
    }

    private func showSubtitles(_ pick: SubtitlePick) {
        switch pick {
        case .keep: break
        case .off: player.selectSubtitle(nil)
        case let .track(id):
            guard let track = player.subtitleTracks.first(where: { $0.mpvID == id }), !track.isSelected else { return }
            player.selectSubtitle(track.id)
        }
    }

    // MARK: Playback settings

    var rate: Double {
        get { player.playbackRate }
        set {
            sitting.rate = newValue
            player.setPlaybackRate(newValue)
            save { if $0.keepSpeed { $0.speedPercent = UInt32((newValue * 100).rounded()) } }
            report()
        }
    }

    /// Double speed for as long as a finger is held on the picture. A group
    /// plays at one speed for everyone.
    func hurry(_ on: Bool) {
        guard on != isHurried, !on || phase == .open && !inGroup && !player.isPaused && sitting.rate < 2 else { return }
        isHurried = on
        // One that was joined meanwhile sets its own.
        guard !inGroup else { return }
        player.setPlaybackRate(on ? 2 : sitting.rate)
        report()
    }

    /// How far the sound and the subtitles can be moved, in milliseconds.
    static let syncRange = -10000 ... 10000

    /// How much later the sound comes, in milliseconds. Kept for good, as it's
    /// the headphones that are late.
    var audioSync: Int {
        get { Int(settings.audioSyncMs) }
        set {
            settings.audioSyncMs = Int32(newValue)
            player.setAudioDelay(.milliseconds(newValue))
            save { $0.audioSyncMs = Int32(newValue) }
        }
    }

    var subtitleSync: Int {
        get { sitting.subtitleSync }
        set {
            sitting.subtitleSync = newValue
            player.setSubtitleDelay(.milliseconds(newValue))
        }
    }

    /// As in Settings, from now on for every video.
    var subtitleSize: UInt32 {
        get { settings.subtitleSize }
        set {
            settings.subtitleSize = newValue
            player.setProperty("sub-font-size", to: "\(newValue)")
            save { $0.subtitleSize = newValue }
        }
    }

    var subtitlePosition: UInt32 {
        get { settings.subtitlePosition }
        set {
            settings.subtitlePosition = newValue
            placeSubtitles(within: visible)
            save { $0.subtitlePosition = newValue }
        }
    }

    /// Not saved, it still counts for this video.
    private func save(_ change: (inout PlayerSettings) -> Void) {
        var saved = rust.playerSettings()
        change(&saved)
        try? rust.setPlayerSettings(settings: saved)
    }

    /// Keeps the subtitles in the part of the picture that is on screen.
    /// `visible`: its shares of the picture's width and height.
    func placeSubtitles(within visible: CGSize) {
        self.visible = visible
        guard let picture = player.mediaInformation.presentationDimensions else { return }
        setSubtitlePosition()
        // mpv counts in a picture 720 high, and has 19 of its own.
        let width = 720 * Double(picture.effectiveWidth) / Double(picture.effectiveHeight)
        player.setProperty("sub-margin-x", to: "\(Int(19 + (1 - visible.width) / 2 * width))")
        // As large on the screen as when the picture is shown whole.
        player.setProperty("sub-scale", to: "\(min(visible.width, visible.height))")
    }

    private func setSubtitlePosition() {
        let lowest = (1 + visible.height) / 2 * 100
        // As far up in a picture that is cut off as in a whole one.
        var place = min(Double(settings.subtitlePosition), 100)
        if place > 50 { place = 50 + (place - 50) * (lowest - 50) / 50 }
        player.setProperty("sub-pos", to: String(format: "%.2f", locale: Locale(identifier: "en_US_POSIX"), place))
    }

    private func fallAsleep() {
        switch phase {
        case .open:
            // Paused by hand already: there is nothing to tell of.
            let stops = gate.hasToStop(plays: !player.isPaused)
            stop(returns: false)
            if stops { sleeps += 1 }
        case .ending, .ended:
            sleeps += 1
            phase = .finished
        case .opening:
            sleeps += 1
            quiet()
        case .failed, .finished:
            break
        }
    }

    // MARK: Outside the app

    private func showOutside(_ source: PlayerSource) {
        nowPlaying.start(title: source.title, subtitle: rust.lookSettings().hideSpoilers ? source.safeSubtitle : source.subtitle, image: source.imageUrl, step: Double(settings.skipLength), actions: .init(
            play: { [weak self] in self?.play() },
            pause: { [weak self] in self?.pause() },
            toggle: { [weak self] in self?.togglePlayback() },
            jump: { [weak self] by in self.map { $0.seek(to: $0.position + by) } },
            seek: { [weak self] in self?.seek(to: $0) },
            next: { [weak self] in
                guard let self, let next else { return }
                goOn(next)
            },
            previous: { [weak self] in
                guard let self, let previous else { return }
                goOn(previous)
            }
        ))
    }

    /// The video may go on in iOS's small window over other apps (picture in
    /// picture). Not in a group: the window's buttons would act on this iPhone
    /// alone.
    var mayFloat: Bool { phase == .open && !inGroup }

    /// From the player's menu.
    func openWindow() {
        guard mayFloat else { return }
        openedWindow = true
        player.pictureInPicture.start()
    }

    /// Leaving the app opens that window.
    var floatsByItself: Bool { mayFloat && settings.smallWindow }

    /// It plays in the small window. While the iPhone is locked, the window is
    /// only suspended.
    private var floats: Bool {
        let window = player.pictureInPicture
        return (window.isActive || window.isTransitioning) && !window.isSuspended
    }

    /// The app is left: the video goes on in the small window, or else only
    /// from the lock screen.
    func left() {
        gate.leaves()
        offerNext()
        floating?.cancel()
        let window = player.pictureInPicture
        // One opened from the menu may be paused, and play on later.
        guard mayFloat, floats || !player.isPaused && window.allowsAutomaticStartFromInline && window.isPossible else {
            return stop(returns: true)
        }
        floating = Task { [weak self] in
            // iOS may open the window only now, and doesn't say if it won't.
            for _ in 0 ..< 5 where self?.floats == false {
                try? await Task.sleep(for: .milliseconds(100))
            }
            var floated = true
            while !Task.isCancelled, let self, gate.isAway, phase == .open {
                let floats = floats
                // None came, it was closed, or the iPhone was locked.
                if floated, !floats, UIApplication.shared.applicationState == .background { stop(returns: true) }
                // Unlocked again, after the sound went on alone.
                if floats, !floated { showPicture() }
                floated = floats
                let window = player.pictureInPicture
                guard window.isActive || window.isTransitioning else { return }
                try? await Task.sleep(for: .milliseconds(500))
            }
        }
    }

    /// Not from the lock screen, as another video can't be opened there.
    private func offerNext() {
        nowPlaying.hasNext = next != nil && !gate.isAway
        nowPlaying.hasPrevious = previous != nil && !gate.isAway
    }

    /// The app is back.
    func returned() {
        // Also comes after Control Centre: one from the menu stays then.
        if gate.isAway { openedWindow = false }
        let joinsAgain = gate.returned()
        offerNext()
        floating?.cancel()
        if !openedWindow { closeWindow() }
        if joinsAgain { play() }
        showPicture()
    }

    /// The small window stays open when the app is opened by its icon. Going
    /// back from the window itself closes it, which takes a moment.
    func closeWindow() {
        openedWindow = false
        let window = player.pictureInPicture
        guard window.isActive || window.isTransitioning else { return }
        Task {
            for _ in 0 ..< 20 where window.isTransitioning {
                try? await Task.sleep(for: .milliseconds(100))
            }
            // Left again meanwhile, it goes on there.
            let goesOn = gate.isAway && mayFloat && !closed
            if window.isActive, !goesOn { window.stop() }
        }
    }

    /// Brings back the picture that was put away for the sound alone.
    private func showPicture() {
        guard let video = hiddenVideo else { return }
        hiddenVideo = nil
        player.selectTrack(video)
        // Also shows it while paused. That doesn't move it.
        let before = gate
        move(to: position)
        gate = before
    }

    // MARK: Watching together

    var itemID: String? { source?.itemId }

    /// A group starts with what plays here already. Whether it does.
    func joinGroup(_ id: String, at seconds: Double) -> Bool {
        guard phase == .open, !inGroup, id == itemID else { return false }
        gate.joinsGroup()
        player.pause()
        player.setPlaybackRate(1)
        move(to: seconds)
        joinIn()
        return true
    }

    /// The video is there: from now on, it does what the group does.
    private func joinIn() {
        rust.groupFileLoaded()
        ticking?.cancel()
        ticking = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(250))
                guard !Task.isCancelled, let self, phase == .open, inGroup else { return }
                tick()
            }
        }
    }

    private func tick() {
        let now = player.position.seconds
        let state = player.state
        // mpv takes a moment to begin with a seek.
        let justSought = soughtAt.map { .now - $0 < .milliseconds(300) } ?? false
        if let seeking, !justSought, state != .seeking, abs(now - seeking.target) < 2 { self.seeking = nil }
        follow(rust.groupTick(
            position: now, paused: player.isPaused,
            buffering: state == .buffering || state == .loading, seeking: justSought || state == .seeking
        ))
        // Until it plays on: a seek in a paused group is no new pause.
        let byHand = player.isPaused && (pausedByHand || rust.groupPausedByHand())
        // A pause calls the skip off for everyone, as each of their players
        // counts down too.
        if byHand, !pausedByHand { pausingCallsOff() }
        pausedByHand = byHand
    }

    /// What everyone in the group does now.
    func follow(_ acts: [GroupAct]) {
        guard inGroup, phase == .open else { return }
        for act in acts {
            switch act {
            case let .seek(seconds): move(to: seconds)
            case let .jump(seconds):
                rules.groupJumpsTo(target: seconds)
                move(to: seconds)
            case .play: playHere()
            case .pause: player.pause()
            case let .rate(rate): player.setPlaybackRate(rate)
            }
        }
    }

    private func tellGroupItIsOut() {
        // The server has to hear of it before iOS stops the app.
        let app = UIApplication.shared
        var time = UIBackgroundTaskIdentifier.invalid
        time = app.beginBackgroundTask(withName: "Tell the group") {
            app.endBackgroundTask(time)
            time = .invalid
        }
        rust.stepOut()
        Task {
            try? await Task.sleep(for: .seconds(3))
            app.endBackgroundTask(time)
        }
    }

    /// As the group now says it stands.
    func groupChanged(_ group: Together) {
        gate.groupSays(isOut: group.isOut)
    }

    /// The video goes on here alone.
    func leftGroup() {
        guard inGroup else { return }
        gate.leavesGroup()
        pausedByHand = true
        ticking?.cancel()
        player.setPlaybackRate(sitting.rate)
        // It waited for a next one that doesn't come now.
        if phase == .ending { phase = .finished }
    }

    /// Another video takes its place, for the same group.
    func makesWay() {
        gate.leavesGroup()
        close()
    }

    // MARK: Skipping

    private func moment(passed: Duration = .zero) -> SkipMoment {
        SkipMoment(
            position: position, length: length, passed: passed.seconds,
            // It waits for the way back from a pull.
            wayBackHeld: pulledFrom != nil, wayBackFor: Self.offersFor.seconds,
            // The question about a part has its place, or a panel lies there.
            buttonCovered: doubt != nil || offersCovered,
            delay: settings.skipDelay, joined: settings.skipJoined, inGroup: inGroup, groupPaused: inGroup && pausedByHand,
            nextIn: next == nil ? nil : countdown.map { UInt32($0) },
            speed: settings.countdownOnlyWhilePlaying ? player.playbackRate : nil,
            creditsLeft: creditsLeft.map { UInt32($0) }
        )
    }

    /// Straight after a jump or a change, before playback goes on.
    private func look() {
        show(phase == .open && !setsParts ? rules.look(now: moment()) : .nothing)
    }

    /// Only what is another now, so that the screen isn't drawn again each time
    /// the position is.
    private func show(_ new: SkipOffer) {
        var new = new
        if case .skip = new, !canSeek { new = .quiet }
        if new != .next { creditsLeft = nil }
        if offer != new { offer = new }
        let old = rules.hidesButton(after: settings.hideSkipAfter)
        if skipIsOld != old { skipIsOld = old }
        let back = rules.wayBack()
        if wayBack != back { wayBack = back }
    }

    /// Follows what is skipped by itself, each time the position is new.
    private func followParts() {
        let now = ContinuousClock.now
        // More than that is a pause.
        let elapsed = min(now - followedAt, .seconds(1))
        followedAt = now
        // What is offered isn't in sight then, so none of it runs out.
        guard !isScrubbing else {
            look()
            return waitAtEnd()
        }
        if pulledFrom != nil {
            // The question about a part covers it.
            if skipsIn == nil, doubt == nil { pulledLeft -= elapsed }
            if pulledLeft <= .zero { pulledFrom = nil }
        }
        stayBeforeEnd()
        let acts = canSeek && !setsParts
        if acts {
            let turn = rules.follow(now: moment(passed: elapsed))
            if let kind = turn.ask { ask(about: kind) }
            if let end = turn.jump {
                doubt = nil
                seek(to: end, byItself: true)
            } else {
                show(turn.offer)
            }
        } else {
            look()
        }
        let near = offer == .nothing && acts ? playback?.partAhead(position: position) : nil
        if ahead != near { ahead = near }
        followSong(passed: elapsed.seconds)
    }

    private func followSong(passed: Double) {
        // It comes and goes with the button beside it.
        let button = wayBack != nil || skippable != nil && !skipIsOld || showsNext
        let song = rules.song(position: position, button: button, counts: skipsIn != nil, passed: passed)
        if songNow != song { songNow = song }
    }

    /// Also when "Show Songs While Playing" is switched, which this goes by.
    func findSongs() {
        findingSongs?.cancel()
        findingSongs = Task { [weak self, playback] in
            let heard = await playback?.heardSongs()
            guard let self, !Task.isCancelled else { return }
            if let heard { rules.setSongs(songs: heard) }
            placeSongs()
            // While it is paused, no new position asks for it.
            followSong(passed: 0)
        }
    }

    func hideSongs() {
        findingSongs?.cancel()
        rules.clearSongs()
        songNow = nil
        placeSongs()
    }

    private func placeSongs() {
        let parts = rules.songParts()
        if songParts != parts { songParts = parts }
    }

    /// What to offer to skip.
    var skippable: Segment? { if case let .skip(part, _) = offer { part } else { nil } }

    /// Whole seconds until that is skipped by itself.
    var skipsIn: Int? { if case let .skip(_, seconds) = offer { seconds.map { Int($0) } } else { nil } }

    /// Seconds left of the video, while they announce the next episode.
    var endsIn: Int? { if case let .ending(seconds) = offer { Int(seconds) } else { nil } }

    /// Whether to offer the next episode: over the credits or the last seconds,
    /// and at the end.
    var showsNext: Bool {
        // A group goes on by itself.
        guard next != nil, !inGroup, !setsParts else { return false }
        return phase == .ended || endsIn != nil || offer == .next && countdown != nil
    }

    /// Asks in a message whether to request the show's next season, if this is
    /// near enough to the end of its own. Once for each video, however often
    /// its end comes up. `ended`: the one that was let go at its very end.
    func offerNextSeason(after ended: Playback? = nil) {
        guard !offeredSeason, let playback = ended ?? playback else { return }
        // Not found out yet when someone skips to the credits.
        offeredSeason = playback.offerNextSeason()
    }

    @ObservationIgnored private var offeredSeason = false

    /// Seconds until the next episode starts by itself, `nil`: it doesn't.
    var countdown: Int? {
        guard settings.autoplayNext, sitting.sleep != .atEnd else { return nil }
        // It has run out by now, or never began, as after a skip.
        if phase == .ended, settings.countdownOnlyWhilePlaying { return 0 }
        // Straight on at the end, but not away from the credits.
        return settings.countdown > 0 || phase == .ended ? Int(settings.countdown) : nil
    }

    func skip() {
        guard canSeek, let end = rules.skip(length: length) else { return }
        // This is the last jump now.
        pulledFrom = nil
        doubt = nil
        seek(to: end)
    }

    /// The part plays after all.
    func cancelSkip() {
        guard rules.cancel() else { return }
        look()
        // The others' players count down too, and would skip for everyone.
        if inGroup {
            rust.pauseGroup(pause: true)
            pausedToCancel += 1
        }
    }

    func goBack() {
        guard canSeek, let back = rules.goBack() else { return }
        seek(to: back.to)
        if let kind = back.ask { ask(about: kind) }
    }

    /// Shorter ones are quickly made up for with the skip buttons.
    private static let longPull = 60.0
    /// A long one ends at least this far from the end.
    private static let pullsShort = 5.0

    /// The timeline was pulled from `start` and let go at `end`. After a long
    /// way it can be taken back.
    func pull(from start: Double, to end: Double) {
        guard canSeek else { return }
        // A second pull, to find the right spot, still leads back to where the
        // first one began.
        let from = pulledFrom ?? start
        guard !setsParts, abs(end - from) >= Self.longPull else {
            pulledFrom = nil
            seek(to: end)
            return
        }
        // At the very end the video would be over before it can be taken back.
        let target = min(end, max(length - Self.pullsShort, 0))
        // Looking for the right spot after going back, maybe.
        if let kind = rules.jumpsTo(target: target) ?? rules.leaveWayBack() { ask(about: kind) }
        pulledFrom = from
        pulledLeft = Self.offersFor
        seek(to: target)
    }

    func undoPull() {
        guard canSeek, let from = pulledFrom else { return }
        pulledFrom = nil
        // From a part that was skipped where the pull ended.
        _ = rules.leaveWayBack()
        seek(to: from)
    }

    /// Where the part is, after going back from a skip by its marked time.
    private func ask(about kind: PartKind) {
        guard let playback, let page = page(of: kind) else { return }
        doubt = Doubt(kind: kind, phrase: page.phrase, times: playback.partTimes(kind: kind))
    }

    /// It isn't asked again until the part is marked anew.
    func closeQuestion(about doubt: Doubt) throws {
        self.doubt = nil
        guard let playback else { return }
        try playback.closeQuestion(kind: doubt.kind)
        // They are where they were, only without the question.
        rules.setParts(parts: playback.skippedParts(), changedAt: nil)
        placeSongs()
    }

    /// Jumps over the part that is somewhere around here.
    func jumpAhead() {
        guard canSeek, let jump = playback?.jumpAhead(position: position) else { return }
        ahead = nil
        rules.jumpedOver(part: jump)
        seek(to: jump.end)
    }

    // MARK: Parts to skip

    /// `nil` for a film, and once the video is closed.
    var parts: Parts? {
        _ = partChanges
        return playback?.parts()
    }

    func page(of kind: PartKind) -> PartPage? {
        _ = partChanges
        return playback?.part(kind: kind)
    }

    /// Makes a change to the parts. What plays now goes on playing, even if
    /// it is one to skip from now on.
    func changeParts(_ change: (Playback) throws -> [Segment]) throws {
        guard let playback else { return }
        rules.setParts(parts: try change(playback), changedAt: position)
        placeSongs()
        // Whatever was to be asked is answered by the change.
        doubt = nil
        look()
        partChanges += 1
    }

    /// `change`, which may be the one that adds a part of the user's own. Then
    /// it gets the `name` that was typed for it.
    func place(_ kind: PartKind, named name: String, _ change: (Playback) throws -> [Segment]) throws {
        let isNew = page(of: kind)?.place == .nowhere
        try changeParts {
            let changed = try change($0)
            return isNew && !name.isEmpty ? try $0.renamePart(kind: kind, name: name) : changed
        }
        if isNew { nameToBe = "" }
    }

    /// Takes one of the user's own away. Its undo is for this video too.
    func remove(_ kind: PartKind) throws -> (message: String, undo: () throws -> Void)? {
        guard let removed = try playback?.removePart(kind: kind) else { return nil }
        try changeParts { $0.skippedParts() }
        return (removed.message(), { [weak self] in
            try removed.undo()
            try self?.changeParts { $0.skippedParts() }
        })
    }

    /// Starts to mark `kind`, from where it is known to be. `name`: see `place`.
    func mark(_ kind: PartKind, named name: String = "") {
        guard let parts, let page = page(of: kind) else { return }
        doubt = nil
        rules.forgetQuestion()
        let typed = page.place == .nowhere ? name.trimmingCharacters(in: .whitespaces) : ""
        marking = Marking(kind: kind, phrase: typed.isEmpty ? page.phrase : "“\(typed)”", name: name, scope: parts.scope, start: page.start, end: page.end, moves: page.moves)
        setsParts = true
    }

    /// Returns what the part is called now: "Recap".
    func saveMarking() throws -> String {
        guard let marking, let start = marking.start, let end = marking.end else { return "" }
        try place(marking.kind, named: marking.name) { try $0.markPart(kind: marking.kind, start: start, end: end, moves: marking.moves) }
        self.marking = nil
        return page(of: marking.kind)?.title ?? ""
    }

    /// While a part is marked or a finger is on the timeline, playback stays
    /// this far from the end, or the next episode would start over it. A
    /// group's playback is everyone's, and goes on.
    private static let keepsFromEnd = 1.5

    /// It plays, and is about to be over.
    private var isNearEnd: Bool {
        length > 0 && !player.isPaused && position > length - Self.keepsFromEnd * max(player.playbackRate, 1)
    }

    private func stayBeforeEnd() {
        guard marking != nil, !inGroup, isNearEnd else { return }
        player.pause()
        // Stopped early at a higher speed: on to where the end counts as marked.
        if position < length - Self.keepsFromEnd {
            seek(to: length)
            // The player says only later that it is paused.
            gate.jumped(paused: true)
        }
    }

    /// The video isn't over while a finger on the timeline may still take it
    /// back.
    private func waitAtEnd() {
        if isNearEnd, gate.covered(by: .finger, plays: true) { player.pause() }
    }

    /// The finger has left the timeline, after what it asked for.
    private func letGo() {
        if gate.uncovered(.finger), phase == .open { player.play() }
    }

    func watchCredits() {
        rules.watchCredits()
        look()
    }

    /// The next episode doesn't start once this one is over, unless playback
    /// goes back to before its last seconds.
    func stopAfterThis() {
        rules.stopAfterThis()
        look()
    }

    /// `byItself`: nobody asked for it, so it doesn't call off a skip that
    /// counts down.
    func seek(to seconds: Double, byItself: Bool = false) {
        guard canSeek else { return }
        let end = marking == nil ? length : max(length - Self.keepsFromEnd, 0)
        let target = length > 0 ? min(max(seconds, 0), end) : max(seconds, 0)
        if !byItself, let kind = rules.jumpsTo(target: target) { ask(about: kind) }
        guard !inGroup else {
            // The timeline stays there until the group has moved, or hasn't.
            jump(to: target, takes: .seconds(3))
            look()
            rust.seekGroup(seconds: target)
            return
        }
        move(to: target)
        report()
    }

    private func move(to target: Double) {
        jump(to: target, takes: .seconds(10))
        soughtAt = .now
        hideSubtitles(until: target)
        look()
        player.seek(to: .seconds(target))
    }

    var hidesSubtitles: Bool { showing != nil }

    /// Hides subtitles that would lose lines during a seek, until mpv is at
    /// `target` or gives up.
    private func hideSubtitles(until target: Double) {
        let pictures = player.selectedSubtitle()?.codec.map { hidesForSeek(codec: $0) } ?? false
        guard pictures || showing != nil else { return }
        let near = abs(player.position.seconds - target) < 2
        player.setSubtitlesVisible(false)
        showing?.cancel()
        showing = Task { [weak self] in
            let end = ContinuousClock.now + .seconds(3)
            // mpv takes a moment to begin with a seek. After a short one, the
            // position doesn't tell whether it has.
            if near { try? await Task.sleep(for: .milliseconds(300)) }
            while true {
                try? await Task.sleep(for: .milliseconds(50))
                guard !Task.isCancelled, let player = self?.player else { return }
                if player.state == .seeking { continue }
                if abs(player.position.seconds - target) < 2 || .now > end { break }
            }
            self?.player.setSubtitlesVisible(true)
            self?.showing = nil
        }
    }

    func togglePlayback() {
        if inGroup {
            // Not left to the group, whose answer can come too late.
            if !player.isPaused { pausingCallsOff() }
            rust.toggleGroup(paused: player.isPaused)
        } else if player.isPaused {
            play()
        } else {
            pause()
        }
    }

    /// Another app opens. A group isn't stopped for one of them.
    func pauseToLeave() {
        if phase == .open || phase == .opening, !inGroup, !player.isPaused { pause() }
    }

    private func pause() {
        pausingCallsOff()
        gate.pausedByHand()
        if inGroup { rust.pauseGroup(pause: true) } else { player.pause() }
    }

    /// A pause calls off the skip that was about to happen by itself. Its
    /// button stays.
    private func pausingCallsOff() {
        if rules.cancel() { look() }
    }

    /// Something lies over the whole picture: nothing plays on unseen.
    func pauseUnderSheet() {
        if phase == .open, gate.covered(by: .sheet, plays: !player.isPaused) { player.pause() }
    }

    /// It is gone. `goesOn`: not for a group, which says itself what happens.
    func sheetClosed(goesOn: Bool) {
        if gate.uncovered(.sheet), goesOn, phase == .open { player.play() }
    }

    private func play() {
        if inGroup { rust.pauseGroup(pause: false) } else { playHere() }
    }

    private func playHere() {
        // Headphones can still ask for it while the screen slides away.
        guard phase == .open, !closed else { return }
        gate.goesOn()
        // Or it would stop at once what is started now.
        sitting.forgetRunOut()
        // A call may have taken the sound away.
        setAudioSession(active: true)
        // iOS decodes no pictures for an app that isn't on screen.
        if UIApplication.shared.applicationState == .background, !floats, hiddenVideo == nil,
           let video = player.videoTracks.first(where: \.isSelected) {
            hiddenVideo = video.id
            player.disableTrack(.video)
        }
        // The whole way after every pause, however short a time it played.
        if player.isPaused, gate.rewinds, settings.rewindOnResume > 0 {
            let from = rules.playOn(position: position, rewind: settings.rewindOnResume)
            seek(to: from, byItself: true)
        }
        player.play()
    }

    var canSeek: Bool { phase == .open && player.isSeekable && !isApart }

    /// Whether the screen should stay on.
    var keepsAwake: Bool {
        switch phase {
        // The question can stay up for as long as nobody is there.
        case .opening: asks == nil
        case .open: !player.isPaused && !player.state.isTerminal
        case .ending: true
        case .failed, .finished, .ended: false
        }
    }

    /// Returns once the server has the resume point, or can't be reached.
    func saved() async {
        close()
        await saving?.value
        await before?.saved()
        before = nil
    }

    private var stillSaves: Bool { isSaving || before?.stillSaves == true }

    /// As `saved`, but gives up after a few seconds, or once `isPointless`: a
    /// silent server won't have the place soon, and this iPhone keeps it.
    func savedSoon(orWhile isPointless: () -> Bool = { false }) async {
        close()
        for _ in 0 ..< 50 where stillSaves {
            // At least once, in which it is kept here.
            try? await Task.sleep(for: .milliseconds(100))
            if isPointless() { return }
        }
    }

    /// The screen begins to slide away, and `close` comes once it has. Until
    /// then the picture stands still on it.
    func closes() {
        // Nothing to show yet, and it mustn't start on the way out.
        guard phase != .opening else { return close() }
        // Nor does it go on when the sheet over it goes too.
        gate.closes()
        // Or leaving the app now would open the small window.
        player.pictureInPicture.allowsAutomaticStartFromInline = false
        closeWindow()
        leavePlayingGroup()
        player.pause()
    }

    /// The group would start it again.
    private func leavePlayingGroup() {
        ticking?.cancel()
        guard inGroup else { return }
        rust.groupPlayerClosed(failed: false)
        gate.leavesGroup()
    }

    /// Puts the video away and saves the resume point, also if the app goes
    /// to the background meanwhile.
    /// `goesOn`: in another model, with another audio track.
    func close(goesOn: Bool = false) {
        gate.closes()
        floating?.cancel()
        closeWindow()
        asks = nil
        held = nil
        leavePlayingGroup()
        listening.forEach { $0.cancel() }
        listening = []
        finish(goesOn: goesOn)
        releaseSound()
    }

    private func finish(goesOn: Bool = false) {
        watching.forEach { $0.cancel() }
        findingSongs?.cancel()
        watching = []
        nowPlaying.end()
        player.stop()
        guard let playback else { return }
        self.playback = nil
        let (position, length) = (position, length)
        let app = UIApplication.shared
        var time = UIBackgroundTaskIdentifier.invalid
        time = app.beginBackgroundTask(withName: "Save the resume point") {
            app.endBackgroundTask(time)
            time = .invalid
        }
        isSaving = true
        saving = Task {
            // The server missing this only makes the resume point a little old.
            if goesOn {
                try? await playback.leave(position: position, duration: length)
            } else {
                _ = try? await playback.stop(position: position, duration: length)
            }
            isSaving = false
            // Simkl and AniList may still have to hear of it. Nothing waits for that.
            Task {
                await rust.finishTracking(seconds: 15)
                app.endBackgroundTask(time)
            }
        }
    }

    /// The one playing, or the last one that did.
    private static var current: ObjectIdentifier?

    /// Lets other apps' music go on. mpv stops on its own thread and may just
    /// have been opening the sound, so give it a moment.
    private func releaseSound() {
        let me = ObjectIdentifier(self)
        Task {
            try? await Task.sleep(for: .milliseconds(500))
            // Holding on to self keeps `me` from naming a newer one.
            if Self.current == me { self.setAudioSession(active: false) }
        }
    }

    private func setAudioSession(active: Bool) {
        let session = AVAudioSession.sharedInstance()
        if active {
            try? session.setCategory(.playback, mode: .moviePlayback, policy: .longFormVideo)
        }
        try? session.setActive(active, options: active ? [] : .notifyOthersOnDeactivation)
    }
}

extension Duration {
    var seconds: Double {
        Double(components.seconds) + Double(components.attoseconds) / 1e18
    }
}
