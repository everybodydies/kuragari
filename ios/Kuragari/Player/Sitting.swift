import Foundation
import Observation

/// What was set up while watching, which holds for the next episodes too.
@Observable
final class Sitting {
    enum Sleep: Hashable {
        case off
        /// When what plays now ends.
        case atEnd
        case after(minutes: Int)
    }

    var rate = 1.0
    /// The picture fills the screen, and its edges are cut off.
    var fills = false
    /// How much later the subtitles come, in milliseconds.
    var subtitleSync = 0
    private(set) var sleep = Sleep.off
    private(set) var sleepsAt: Date?
    /// The time ran out while iOS had stopped the app.
    @ObservationIgnored private var ranOutUnheard = false
    /// Tells the video that plays that it's time.
    @ObservationIgnored var ring: () -> Void = {}
    @ObservationIgnored private var timer: Task<Void, Never>?

    func sleep(_ new: Sleep) {
        timer?.cancel()
        timer = nil
        sleep = new
        sleepsAt = nil
        ranOutUnheard = false
        guard case let .after(minutes) = new else { return }
        let time = Duration.seconds(minutes * 60)
        sleepsAt = .now + time.seconds
        timer = Task { [weak self] in
            // Goes on while the phone is locked.
            try? await Task.sleep(for: time, clock: .continuous)
            guard !Task.isCancelled, let self else { return }
            // This late, iOS had stopped the app, so nothing played that would
            // have to stop. What plays now was just started.
            let late = sleepsAt.map { $0 < .now - 5 } ?? false
            sleep(.off)
            if late { ranOutUnheard = true } else { ring() }
        }
    }

    /// Whether it ran out, and nothing was played by hand since.
    var hasRunOut: Bool { ranOutUnheard || sleepsAt.map { $0 <= .now } ?? false }

    /// iOS stops an app that is paused in the background, and the timer with
    /// it. One that ran out meanwhile would only ring once the app goes on.
    func forgetRunOut() {
        if hasRunOut { sleep(.off) }
    }

    /// Nothing plays any more.
    func over() {
        sleep(.off)
        ring = {}
    }

    /// "24 min left"
    var sleepLabel: String {
        switch sleep {
        case .off: return "Off"
        case .atEnd: return "When this ends"
        case .after:
            let left = max(sleepsAt?.timeIntervalSinceNow ?? 0, 0)
            return left <= 60 ? "\(Int(left.rounded(.up))) s left" : "\(Int((left / 60).rounded(.up))) min left"
        }
    }
}
