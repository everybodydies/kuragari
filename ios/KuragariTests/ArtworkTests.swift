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
}
