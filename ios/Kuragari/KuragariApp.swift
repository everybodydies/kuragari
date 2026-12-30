import SwiftUI

@main
enum Start {
    static func main() {
        #if DEBUG
        // The tests run inside the app, which must not sign in or touch what is saved.
        if NSClassFromString("XCTestCase") != nil { return TestedApp.main() }
        #endif
        KuragariApp.main()
    }
}

#if DEBUG
/// Only a window for the tests' videos.
private struct TestedApp: App {
    var body: some Scene { WindowGroup { Color.black } }
}
#endif

struct KuragariApp: App {
    @UIApplicationDelegateAdaptor private var orientation: Orientation
    @State private var app = AppModel.shared
    @Environment(\.scenePhase) private var phase

    init() { Notifications.start() }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(app)
                .preferredColorScheme(.dark)
                .task { await app.start() }
                .onChange(of: phase) { _, phase in
                    switch phase {
                    case .active:
                        // Started while the iPhone was locked.
                        if app.stage == .starting { Task { await app.start() } }
                        // iOS may have started the app without a window.
                        app.tintAlerts()
                        app.tracking.resume()
                        app.seerr.resume()
                        app.together.resume()
                        app.downloads.opened()
                        app.seeNews()
                        app.sayDamage()
                    case .background:
                        app.seerr.leave()
                        app.deletes.leave()
                        app.downloads.leave()
                    default: break
                    }
                }
        }
        .backgroundTask(.appRefresh(BackgroundLook.task)) { await BackgroundLook.look() }
    }
}

struct RootView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        ZStack {
            Theme.background.ignoresSafeArea()
            switch app.stage {
            case .starting:
                // As the launch screen, until the saved account is read.
                Color.clear
            case let .signedOut(notice):
                SignInView(server: app.rust?.lastServer(), user: app.rust?.lastUser(), notice: notice)
                    // It reads the notice only when it is new.
                    .id(notice)
                    .transition(.opacity)
            case let .signedIn(account):
                MainView(account: account)
                    .transition(.opacity)
            case let .broken(message):
                ContentUnavailableView {
                    Label("Kuragari Can't Start", systemImage: "exclamationmark.triangle")
                } description: {
                    Text(message)
                } actions: {
                    Button("Try Again") { Task { await app.start() } }
                        .buttonStyle(PrimaryButtonStyle(fills: false))
                }
            }
        }
        .animation(Theme.appear, value: app.stage)
        // Signed out during a video, nothing else says that it's over. Not once
        // the pages are gone: the next one would come up on its side.
        .onChange(of: app.stage) { if app.playing == nil { Orientation.pages() } }
    }
}
