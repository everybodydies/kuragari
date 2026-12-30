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

    @Test func theOthersArriveFromTheTopLeftCornerOn() {
        // The first glides. The second was too far away, the third and fourth are new.
        let places = filtered(["film 1", "film 11", "new 1", "new 2"])
        #expect(places.step(of: "film 1") == nil)
        #expect(places.step(of: places.id(of: "film 11")) == 1)
        #expect(places.step(of: places.id(of: "new 1")) == 2)
        #expect(places.step(of: places.id(of: "new 2")) == 1)
        // Not beyond the eight rows that are there from the start.
        let many = filtered((0 ..< 60).map { "new \($0)" })
        #expect(many.step(of: many.id(of: "new 23")) == 6)
        #expect(many.step(of: many.id(of: "new 24")) == nil)
    }

    @Test func eachArrivesOnce() {
        let places = filtered(["new"])
        places.arrived(places.id(of: "new"))
        places.settle(["new"], filters: "unwatched", columns: 3, stays: false)
        #expect(places.step(of: places.id(of: "new")) == nil)
    }

    @Test func theFirstOnesArriveOnlyInPlaceOfAnotherWall() {
        let first = PosterPlaces(), next = PosterPlaces(isNext: true)
        for places in [first, next] { places.settle(before, filters: "", columns: 3, stays: false) }
        #expect(first.step(of: "film 0") == nil)
        #expect(next.step(of: "film 0") == 0)
    }

    @Test func theyArriveAlsoAfterFiltersThatLeftNone() {
        let places = filtered([])
        places.settle(before, filters: "", columns: 3, stays: false)
        #expect(places.step(of: places.id(of: "film 0")) == 0)
    }

    @Test func aGridThatWasGoneArrives() {
        let places = filtered(["film 1"])
        places.empty(filters: "missing")
        places.settle(["film 1"], filters: "unwatched", columns: 3, stays: false)
        #expect(places.step(of: places.id(of: "film 1")) == 0)
    }

    @Test func aGridUnderAnotherThatWasGoneArrives() {
        // As many above it as before, so it keeps its own places.
        let places = PosterPlaces()
        _ = places.section("missing", after: 2, filters: "all")
        places.below.settle(["film 1"], filters: "all", columns: 3, stays: false)
        places.below.empty(filters: "owned")
        _ = places.section("missing", after: 2, filters: "not owned")
        places.below.settle(["film 1"], filters: "not owned", columns: 3, stays: false)
        #expect(places.below.step(of: places.below.id(of: "film 1")) == 0)
    }

    @Test func oneThatIsBackSoonArrivesAnew() {
        // It may still be fading, and then would be there at once.
        let places = filtered(["new"])
        let id = places.id(of: "new")
        places.settle(before, filters: "", columns: 3, stays: false)
        places.settle(["new"], filters: "unwatched", columns: 3, stays: false)
        #expect(places.id(of: "new") != id)
        #expect(places.step(of: places.id(of: "new")) == 0)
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
        #expect(places.step(of: places.id(of: "film 2")) == nil)
    }
}
