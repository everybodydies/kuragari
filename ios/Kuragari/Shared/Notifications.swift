import KuragariKit
import UserNotifications

/// Shows what there is to notify of, and opens what a tap is about.
final class Notifications: NSObject, UNUserNotificationCenterDelegate {
    private static let shared = Notifications()

    /// Before the app has started, or the tap that started it is missed.
    static func start() { UNUserNotificationCenter.current().delegate = shared }

    /// Asks for leave the first time. `false`: iOS shows none.
    @discardableResult static func ask() async -> Bool {
        (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])) ?? false
    }

    static func areRefused() async -> Bool {
        await UNUserNotificationCenter.current().notificationSettings().authorizationStatus == .denied
    }

    /// Returns once iOS has them.
    static func show(_ news: [News]) async {
        for one in news {
            let content = UNMutableNotificationContent()
            content.title = one.title
            content.body = one.body
            content.sound = .default
            content.userInfo = ["id": one.id ?? "", "downloads": one.downloads]
            try? await UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil))
        }
    }

    // While the app is open nothing shows, as without a delegate: the app
    // itself says it.

    // Not the async form: it answers iOS from another thread, and iOS closes
    // the app for that.
    nonisolated func userNotificationCenter(
        _: UNUserNotificationCenter, didReceive response: UNNotificationResponse, withCompletionHandler done: @escaping () -> Void
    ) {
        let content = response.notification.request.content
        let id = content.userInfo["id"] as? String ?? ""
        let downloads = content.userInfo["downloads"] as? Bool ?? false
        let title = content.title
        nonisolated(unsafe) let done = done
        DispatchQueue.main.async {
            AppModel.shared.open(id: id.isEmpty ? nil : id, title: title, downloads: downloads)
            done()
        }
    }
}
