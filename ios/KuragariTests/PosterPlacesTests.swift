@testable import KuragariiOS
import Testing

/// Which posters glide when the filters change, and which are made anew.
struct PosterPlacesTests {
    private let before = (0 ..< 12).map { "film \($0)" }

    private func filtered(stays: Bool = false, _ after: [String], filters: String = "unwatched") -> PosterPlaces {
        let places = PosterPlaces()
        places.settle(before, filters: "", columns: 3, stays: stays)
        places.settle(after, filters: filters, columns: 3, stays: stays)
        return places
    }

    @Test func onlyThoseWhosePlaceIsNearGlide() {
        // One to the left, one up, and one that stays where it is.
        let places = filtered(["film 1", "film 4", "film 2"])
        #expect(places.id(of: "film 1") == "film 1")
        #expect(places.id(of: "film 4") == "film 4")
        #expect(places.id(of: "film 2") == "film 2")
        // From the start of a row to the end of the one above.
        #expect(filtered(["film 1", "film 2", "film 3"]).id(of: "film 3") != "film 3")
        // Across a row, and up by two.
        #expect(filtered(["film 2"]).id(of: "film 2") != "film 2")
        #expect(filtered(["film 6"]).id(of: "film 6") != "film 6")
    }

    @Test func drawingTheSameAgainChangesNothing() {
        let after = ["film 10"]
        let places = filtered(after)
        let id = places.id(of: "film 10")
        places.settle(after, filters: "unwatched", columns: 3, stays: false)
        #expect(places.id(of: "film 10") == id)
    }

    @Test func aReloadOrATurnedScreenMovesNone() {
        #expect(filtered(["film 10"], filters: "").id(of: "film 10") == "film 10")
        let places = filtered(before, filters: "")
        places.settle(before, filters: "", columns: 6, stays: false)
        #expect(places.id(of: "film 10") == "film 10")
    }

    @Test func aGridUnderAnotherFadesOnlyWithTheFilters() {
        let places = PosterPlaces()
        #expect(places.section("films", after: 30, filters: "") == "films")
        // One above it was deleted.
        #expect(places.section("films", after: 29, filters: "") == "films")
        let below = places.section("films", after: 3, filters: "unwatched")
        #expect(below != "films")
        #expect(places.section("films", after: 3, filters: "watched") == below)
    }

    @Test func noneGlidesWithReduceMotion() {
        let places = filtered(stays: true, ["film 0", "film 2"])
        #expect(places.id(of: "film 0") == "film 0")
        #expect(places.id(of: "film 2") != "film 2")
    }
}
