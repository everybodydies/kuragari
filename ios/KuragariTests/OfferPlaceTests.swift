import CoreGraphics
@testable import KuragariiOS
import Testing

/// Where the skip button goes while subtitles are on.
struct OfferPlaceTests {
    /// The spot from the bottom of the screen on an iPhone 17 on its side, 402
    /// points high, with a 16:9 picture shown whole.
    private func place(size: UInt32 = 55, position: UInt32 = 100, height: CGFloat = 402, whole: CGFloat = 402, scale: CGFloat = 1) -> CGFloat {
        let under = (402 - height) / 2
        return OfferPlace.clear(of: .init(bottom: under - 29, height: height, whole: whole, scale: scale), size: size, position: position)
    }

    @Test func itSitsJustAboveTwoLines() {
        // Two lines end 78 points up, 49 over the lowest spot.
        let place = place()
        #expect(place > 49 && place < 60)
        // Small text in Settings doesn't make styled subtitles smaller.
        #expect(self.place(size: 30) == place)
    }

    @Test func largeTextTakesItNoHigherThanTheControls() {
        #expect(place(size: 80) > place())
        #expect(place(size: 200) == OfferPlace.overTimeline)
    }

    @Test func itStaysLowUnderSubtitlesThatAreFurtherUp() {
        #expect(place(position: 75) == OfferPlace.low)
        #expect(place(position: 0) == OfferPlace.low)
        #expect(place(position: 95) > place())
    }

    @Test func aFilledScreenKeepsTheTextAsLarge() {
        // Cut off at the top and bottom, a picture 492 high shows 402 of it.
        let filled = place(height: 402, whole: 492, scale: 402 / 492)
        #expect(abs(filled - place()) < 5)
    }
}
