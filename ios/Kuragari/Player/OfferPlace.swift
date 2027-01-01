import Foundation

/// How far up what the player offers sits, as space under it.
enum OfferPlace {
    /// Over the timeline, while the controls show.
    static let overTimeline: CGFloat = 89
    /// Down at the edge, where nothing is in the way.
    static let low: CGFloat = 8

    /// How the picture sits on the screen, in points.
    struct Picture: Equatable {
        /// Between the bottom of the space for buttons and the picture's end.
        /// Below zero where the picture goes further down.
        var bottom: CGFloat
        /// As much of it as is on the screen.
        var height: CGFloat
        /// All of it, also what is cut off.
        var whole: CGFloat
        /// Its text is this much smaller, as `PlayerModel.placeSubtitles` has it.
        var scale: CGFloat
    }

    /// Just above two lines of subtitles, or at the edge if a button fits under
    /// them there. `size` and `position` are as in Settings.
    static func clear(of picture: Picture, size: UInt32, position: UInt32) -> CGFloat {
        let raised = CGFloat(100 - min(position, 100)) / 100 * picture.height
        // mpv counts in a picture 720 high, and leaves 34 under the text.
        let bottom = picture.bottom + raised + 34 / 720 * picture.whole
        guard bottom < low + button else { return low }
        // Styled subtitles and pictures have a size of their own, which is
        // seldom under the usual one.
        let lines = 2 * CGFloat(max(size, 55)) / 720 * picture.whole * picture.scale
        return min(max(bottom + lines + 2, low), overTimeline)
    }

    /// A button's height.
    private static let button: CGFloat = 44
}
