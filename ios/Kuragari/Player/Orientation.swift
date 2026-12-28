import UIKit

/// Which ways the app may be held: any, but on an iPhone videos only on the
/// side.
///
/// Opening and closing the player turns the screen as part of its animation,
/// to what is allowed at that moment. Asking for the turn besides would make
/// it turn twice.
final class Orientation: NSObject, UIApplicationDelegate {
    private static let any = UIInterfaceOrientationMask.allButUpsideDown
    private static var allowed = any
    /// The pages were upright when the video was opened.
    private static var wasUpright = true

    func application(_: UIApplication, supportedInterfaceOrientationsFor _: UIWindow?) -> UIInterfaceOrientationMask {
        UIDevice.current.userInterfaceIdiom == .phone ? Self.allowed : .all
    }

    /// iOS has moved downloads along and has something to say about them,
    /// perhaps to an app it started for that.
    func application(_: UIApplication, handleEventsForBackgroundURLSession session: String, completionHandler: @escaping () -> Void) {
        let app = AppModel.shared
        Task {
            if app.stage == .starting { await app.start() }
            app.downloads.woken(for: session, done: { completionHandler() })
        }
    }

    /// Call it as the player starts to open or to close.
    static func video(_ plays: Bool) {
        if plays {
            // A video opened while the last one closes finds them turning.
            if allowed == any { wasUpright = scene?.effectiveGeometry.interfaceOrientation.isPortrait ?? true }
            allowed = .landscape
        } else {
            // The way it's held now, or as before while it lies flat.
            let held = UIDevice.current.orientation
            allowed = held.isPortrait || !held.isLandscape && wasUpright ? .portrait : .landscape
        }
    }

    /// Call it once the player is gone.
    static func pages() {
        allowed = any
        var top = scene?.keyWindow?.rootViewController
        while let controller = top {
            UIView.performWithoutAnimation { controller.setNeedsUpdateOfSupportedInterfaceOrientations() }
            top = controller.presentedViewController
        }
    }

    private static var scene: UIWindowScene? {
        UIApplication.shared.connectedScenes.lazy.compactMap { $0 as? UIWindowScene }.first
    }
}
