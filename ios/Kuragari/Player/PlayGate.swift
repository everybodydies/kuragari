/// Whether the video may play: what stopped it, and whether it goes on by
/// itself once that is over. `PlayerModel` tells it what happens and does
/// what it answers, so that no two reasons to stop get in each other's way.
nonisolated struct PlayGate: Equatable {
    /// What stops the video only for as long as it is there.
    nonisolated enum Cover {
        /// A sheet over the whole picture.
        case sheet
        /// A finger on the timeline, at the end of the video.
        case finger
    }

    /// It plays for a group: play, pause and seek are asked for, and happen
    /// for everyone at once.
    private(set) var inGroup: Bool
    /// The group goes on without this iPhone, until Play.
    private(set) var isApart = false
    /// Something took the sound between two videos, so nothing starts by itself.
    private(set) var waitsForTap = false
    /// The app isn't in front.
    private(set) var isAway = false
    /// For good, though the picture may still be sliding away.
    private(set) var isClosed = false
    /// It hasn't played since it opened or was moved while paused: Play starts
    /// right there, without "Rewind when resuming".
    private(set) var startsHere = false
    private var cover: Cover?
    /// Leaving the app is why the group goes on without it, so coming back is
    /// enough to join it again.
    private var returnsToGroup = false
    /// It played and was stopped only by a call, an alarm or Siri.
    private(set) var isInterrupted = false

    init(inGroup: Bool) {
        self.inGroup = inGroup
    }

    /// Whether an opened video starts by itself. A group starts everyone at once.
    var startsByItself: Bool { !waitsForTap && !inGroup }

    /// Whether playing on after a pause goes back a little first.
    var rewinds: Bool { !inGroup && !startsHere }

    /// Whether there is something to stop, if it `plays` or not. A group may
    /// play on at any time, and so may what is only covered.
    func hasToStop(plays: Bool) -> Bool { plays || inGroup || cover != nil || isInterrupted }

    // MARK: Stopping and going on

    /// Whether it has to pause for `cover`. A group's playback is everyone's.
    mutating func covered(by new: Cover, plays: Bool) -> Bool {
        guard !inGroup, !isClosed else { return false }
        // The end of a call mustn't start it under a sheet.
        if new == .sheet { isInterrupted = false }
        switch new {
        // It takes over from the finger, which it interrupts.
        case .sheet: guard plays || cover == .finger else { return false }
        // The player may only not have paused yet for the sheet.
        case .finger: guard plays, cover != .sheet else { return false }
        }
        cover = new
        return true
    }

    /// Whether it goes on, now that `cover` is gone.
    mutating func uncovered(_ old: Cover) -> Bool {
        guard cover == old else { return false }
        cover = nil
        return !inGroup && !isAway && !isClosed
    }

    /// Something other than the user's Pause stops it for good. Whether the
    /// group has to hear that it goes on without this iPhone. `returns`: until
    /// the app is opened again, and else until Play.
    mutating func stops(returns: Bool) -> Bool {
        cover = nil
        isInterrupted = false
        guard inGroup, !isApart else { return false }
        returnsToGroup = returns
        isApart = true
        return true
    }

    /// Whether it waits for a tap once it is open.
    mutating func waits(_ on: Bool) { waitsForTap = on }

    /// Play was asked for, whatever covers it.
    mutating func goesOn() {
        cover = nil
        isInterrupted = false
    }

    /// A call, an alarm or Siri has just stopped what played. A group goes on
    /// without this iPhone.
    mutating func interrupted() { isInterrupted = !inGroup && !isClosed }

    /// Whether it goes on now that this is over. Not if anything else stopped
    /// it meanwhile, such as leaving the app.
    mutating func interruptionEnded() -> Bool {
        defer { isInterrupted = false }
        return isInterrupted && !inGroup
    }

    /// It was paused by hand meanwhile.
    mutating func pausedByHand() { isInterrupted = false }

    // MARK: What the player says

    mutating func opened(paused: Bool) {
        startsHere = paused
        if !inGroup { waitsForTap = false }
    }

    mutating func played() {
        startsHere = false
        isInterrupted = false
    }

    mutating func jumped(paused: Bool) { if paused { startsHere = true } }

    // MARK: The app and the group

    mutating func leaves() { isAway = true }

    /// Whether that is enough to join the group again.
    mutating func returned() -> Bool {
        isAway = false
        return inGroup && isApart && returnsToGroup
    }

    mutating func joinsGroup() {
        inGroup = true
        isInterrupted = false
    }

    /// As the group says it stands.
    mutating func groupSays(isOut: Bool) { if inGroup { isApart = isOut } }

    mutating func leavesGroup() {
        inGroup = false
        // What the screen says stays while it slides away.
        if !isClosed { isApart = false }
    }

    mutating func closes() {
        isClosed = true
        cover = nil
        isInterrupted = false
    }
}
