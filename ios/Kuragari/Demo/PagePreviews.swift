#if DEBUG
import SwiftUI

/// The app with the demo's data, for a picture of one screen without starting
/// it. How to take one is in docs/DEVELOPMENT.md. Point a preview at the screen
/// you need; that change isn't for a commit.
private struct Previewed<Content: View>: View {
    var tab = AppModel.Place.home
    @ViewBuilder let content: () -> Content

    @State private var app = AppModel.shared

    var body: some View {
        ZStack {
            Theme.background.ignoresSafeArea()
            if case .signedIn = app.stage { content() }
        }
        .environment(app)
        .preferredColorScheme(.dark)
        .task {
            if app.stage == .starting { await app.start() }
            app.tab = tab
        }
    }
}

/// A page as if its card had been tapped, without the tab bar. It takes what
/// `opensTitles` does: a `Route`, `SeerrPick`, `FoundPick` and so on.
private struct PreviewedPage<Pick: Hashable>: View {
    @State private var path: NavigationPath
    @Namespace private var zoom

    init(_ pick: Pick) { _path = State(initialValue: NavigationPath([pick])) }

    var body: some View {
        NavigationStack(path: $path) { Color.clear.opensTitles(zoom: zoom) }
    }
}

// Partly in the library, so it can be requested and opened.
#Preview("Page") {
    Previewed { PreviewedPage(SeerrPick(id: "tv:4", title: "Low Water")) }
}

#Preview("Tab") {
    Previewed(tab: .home) { RootView() }
}
#endif
