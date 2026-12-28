import SwiftUI
import UIKit

extension UIAccessibility {
    /// VoiceOver or Switch Control is on. Both go through the screen one by
    /// one, so a button that leaves by itself has to stay longer.
    static var takesTime: Bool { isVoiceOverRunning || isSwitchControlRunning }

    /// Has VoiceOver say it, not cut off by what moves on the screen meanwhile.
    static func say(_ words: String) {
        var said = AttributedString(words)
        said.accessibilitySpeechAnnouncementPriority = .high
        AccessibilityNotification.Announcement(said).post()
    }
}

extension View {
    /// Has VoiceOver say what comes up away from where it is, such as why
    /// saving failed. `nil` while there is nothing.
    func announces(_ words: String?) -> some View {
        onChange(of: words) { _, new in if let new { UIAccessibility.say(new) } }
    }
}
