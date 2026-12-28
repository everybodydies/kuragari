import SafariServices
import SwiftUI

/// A page on the web to show inside the app.
struct WebPage: Identifiable, Equatable {
    let url: URL
    var id: URL { url }

    /// `nil` for anything the page view can't show.
    init?(_ address: String) {
        guard let url = URL(string: address), url.scheme == "https" || url.scheme == "http" else { return nil }
        self.url = url
    }
}

/// Safari in a sheet. The app keeps running under it, which signing in to
/// AniList needs: its page answers to the app.
struct WebView: UIViewControllerRepresentable {
    let page: WebPage

    func makeUIViewController(context: Context) -> SFSafariViewController {
        let safari = SFSafariViewController(url: page.url)
        safari.preferredControlTintColor = UIColor(Theme.accent)
        safari.dismissButtonStyle = .close
        return safari
    }

    func updateUIViewController(_: SFSafariViewController, context: Context) {}
}

extension View {
    func showsPage(_ page: Binding<WebPage?>) -> some View { modifier(ShowsPage(page: page)) }
}

private struct ShowsPage: ViewModifier {
    @Binding var page: WebPage?

    @Environment(AppModel.self) private var app

    func body(content: Content) -> some View {
        // Closed, it may have changed where titles stand.
        content.sheet(item: $page) { app.tracking.resume() } content: { WebView(page: $0).ignoresSafeArea() }
    }
}
