@testable import KuragariiOS
import SwiftUI
import Testing

/// A page hears that it comes back as soon as the one over it closes.
/// These close it as the back button does. A finger that catches it while it opens
/// can only be tried by hand.
@MainActor
struct ComesIntoSightTests {
    @Observable final class Told {
        var path = NavigationPath()
        var sights: [Bool] = []
    }

    private struct Pages: View {
        @Bindable var told: Told
        @Namespace private var zoom

        var body: some View {
            NavigationStack(path: $told.path) {
                Text("Below")
                    .matchedTransitionSource(id: 1, in: zoom)
                    .onSight { told.sights.append($0) }
                    .navigationDestination(for: Int.self) { _ in Text("Over").navigationTransition(.zoom(sourceID: 1, in: zoom)) }
            }
        }
    }

    /// Closed once it is open, and while it still opens.
    @Test(arguments: [1500, 300])
    func itComesBackAsThePageOverItCloses(after wait: Int) async throws {
        let scene = try #require(UIApplication.shared.connectedScenes.lazy.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        let told = Told()
        window.rootViewController = UIHostingController(rootView: Pages(told: told))
        window.isHidden = false
        defer { window.isHidden = true }
        try await eventually("the page shows") { told.sights == [true] }
        try await Task.sleep(for: .milliseconds(500))

        told.path.append(1)
        try await eventually("the other one opens") { stack(in: window.rootViewController)?.viewControllers.count == 2 }
        try await Task.sleep(for: .milliseconds(wait))
        told.sights = []
        stack(in: window.rootViewController)?.popViewController(animated: true)
        try await Task.sleep(for: .milliseconds(100))
        // Long before the other one is gone.
        #expect(told.sights.last == true, "\(told.sights)")
    }

    private func stack(in controller: UIViewController?) -> UINavigationController? {
        guard let controller else { return nil }
        if let found = controller as? UINavigationController { return found }
        return controller.children.lazy.compactMap { stack(in: $0) }.first
    }
}
