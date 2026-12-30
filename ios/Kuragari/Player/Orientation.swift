import UIKit

/// Which ways the app may be held: on an iPhone the pages only upright and
/// videos only on the side, but a trailer on the web both; on an iPad any.
///
/// Opening and closing the player turns the screen as part of its animation,
/// to what is allowed at that moment. Asking for the turn besides would make
/// it turn twice.
final class Orientation: NSObject, UIApplicationDelegate {
    private static var allowed = UIInterfaceOrientationMask.portrait
    /// A trailer on the web is open and doesn't close yet.
    private static var hasTrailer = false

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
        guard plays else {
            allowed = .portrait
            return
        }
        // From an upright page iOS opens it on the same side each time, which
        // is upside down if the iPhone is held on the other.
        allowed = switch UIDevice.current.orientation {
        // The screen turns against the iPhone.
        case .landscapeLeft: .landscapeRight
        case .landscapeRight: .landscapeLeft
        default: .landscape
        }
    }

    /// Call it as the player appears: once it's open, it may be turned over.
    static func opened() {
        onceStill {
            guard allowed != .portrait else { return }
            allowed = .landscape
            tell()
        }
    }

    /// Call it as a trailer on the web appears.
    static func trailer(isOpen: @escaping () -> Bool) {
        hasTrailer = true
        onceStill {
            guard hasTrailer, isOpen() else { return }
            allowed = .allButUpsideDown
            tell()
        }
    }

    /// Call it as a trailer on the web starts to close.
    static func trailerCloses() { (hasTrailer, allowed) = (false, .portrait) }

    /// Call it once the player or a trailer is gone.
    static func pages() {
        allowed = .portrait
        UIView.performWithoutAnimation { tell() }
    }

    /// iOS asks again what is allowed, and turns the screen if it has to.
    private static func tell() {
        for controller in controllers { controller.setNeedsUpdateOfSupportedInterfaceOrientations() }
    }

    /// Once nothing opens or closes any more.
    private static func onceStill(_ act: @escaping () -> Void) {
        guard let moves = controllers.lazy.compactMap(\.transitionCoordinator).first else { return act() }
        moves.animate(alongsideTransition: nil) { _ in act() }
    }

    /// The window's, and those shown over it.
    private static var controllers: [UIViewController] {
        guard let root = scene?.keyWindow?.rootViewController else { return [] }
        return Array(sequence(first: root) { $0.presentedViewController })
    }

    private static var scene: UIWindowScene? {
        UIApplication.shared.connectedScenes.lazy.compactMap { $0 as? UIWindowScene }.first
    }
}
