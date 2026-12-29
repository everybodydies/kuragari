import Foundation
@testable import KuragariiOS
import Testing

/// The pictures kept on the iPhone.
struct ArtworkTests {
    @Test(arguments: [(149, false), (151, true), (-400, false)])
    func theyAreForgottenAfter150Days(days: Int, tooOld: Bool) {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let since = now.addingTimeInterval(TimeInterval(-days * 24 * 60 * 60))
        #expect(ArtworkLoader.isTooOld(since, now: now) == tooOld)
    }

    /// One that can't be loaded isn't waited for either.
    @Test func gatheredOnesAreThere() async {
        let began = ContinuousClock.now
        await ArtworkLoader.shared.gather(["demo:71", "file:///nowhere.png", "demo:72"], pixels: 71, most: .seconds(20))
        #expect(ArtworkLoader.shared.ready("demo:71", pixels: 71) != nil)
        #expect(ArtworkLoader.shared.ready("demo:72", pixels: 71) != nil)
        #expect(ContinuousClock.now - began < .seconds(15))
    }
}
