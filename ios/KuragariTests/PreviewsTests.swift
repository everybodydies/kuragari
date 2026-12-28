import CoreGraphics
import KuragariKit
@testable import KuragariiOS
import Testing

/// The pictures over the timeline while a finger moves along it.
@Suite(.timeLimit(.minutes(1)))
struct PreviewsTests {
    private func previews(_ pictures: Pictures) -> Previews {
        let previews = Previews()
        previews.of(FakePlayback(.init(previews: pictures)))
        return previews
    }

    @Test func madeHereTheyComeOneByOneAndOnlyForWhereTheFingerIs() async throws {
        let pictures = Pictures(madeHere: true)
        let previews = previews(pictures)
        #expect(previews.size(width: 192) == CGSize(width: 192, height: 96))
        previews.show(1)
        try await eventually("the first is asked for") { pictures.asked == [1] }
        previews.show(2)
        previews.show(3)
        #expect(previews.isLate)
        pictures.arrives(1)
        try await eventually("the second is passed over") { pictures.asked == [1, 3] }
        pictures.arrives(3)
        try await eventually("it shows") { previews.picture != nil && !previews.isLate }
        previews.show(1)
        #expect(!previews.isLate, "it is kept")
        #expect(pictures.asked == [1, 3])
    }

    @Test func theServersComeBesideEachOther() async throws {
        let pictures = Pictures(madeHere: false)
        let previews = previews(pictures)
        previews.show(1)
        previews.show(2)
        try await eventually("both are asked for") { pictures.asked.sorted() == [1, 2] }
        pictures.arrives(2)
        try await eventually("the one wanted shows") { !previews.isLate }
        pictures.arrives(1)
    }

    @Test func withoutAnyTheTimelineHasNoPictureUntilOneComes() async throws {
        let pictures = Pictures(madeHere: true, lost: [1])
        let previews = previews(pictures)
        pictures.arrives(1)
        pictures.arrives(2)
        previews.show(1)
        try await eventually("there is none") { previews.size(width: 192) == nil }
        #expect(pictures.asked == [1], "it isn't tried again and again")
        previews.show(2)
        try await eventually("the next one is there") { previews.size(width: 192) != nil && previews.picture != nil }
    }
}
