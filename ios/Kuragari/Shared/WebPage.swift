import SafariServices
import SwiftUI

/// A page on the web to show inside the app.
struct WebPage: Identifiable, Equatable {
    let url: URL
    /// It plays a video, so it may be watched on the side.
    let isTrailer: Bool
    var id: URL { url }

    /// `nil` for anything the page view can't show.
    init?(_ address: String, isTrailer: Bool = false) {
        guard let url = URL(string: address), url.scheme == "https" || url.scheme == "http" else { return nil }
        (self.url, self.isTrailer) = (url, isTrailer)
    }
}

/// A row in a settings list that opens a web page.
struct PageRow: View {
    let title: String
    let address: String
    @Binding var page: WebPage?

    var body: some View {
        Button { page = WebPage(address) } label: {
            HStack {
                Text(title).foregroundStyle(Theme.text)
                Spacer(minLength: 8)
                PageArrow()
            }
            .contentShape(.rect)
        }
    }
}

/// Says that a row leads to a web page.
struct PageArrow: View {
    var body: some View {
        Image(systemName: "arrow.up.right").font(.footnote.weight(.semibold)).foregroundStyle(Theme.secondary)
    }
}

/// The last row where a service is connected: there people decide what it gets.
struct PrivacySection: View {
    @Binding var page: WebPage?

    var body: some View {
        Section {
            PageRow(title: "Privacy Policy", address: "https://github.com/everybodydies/kuragari/blob/main/docs/PRIVACY.md", page: $page)
        }
    }
}

/// Safari inside the app. The app keeps running under it, which signing in to
/// AniList needs: its page answers to the app.
struct WebView: UIViewControllerRepresentable {
    let page: WebPage

    func makeUIViewController(context: Context) -> SFSafariViewController {
        let safari = page.isTrailer ? TrailerView(url: page.url) : SFSafariViewController(url: page.url)
        safari.preferredControlTintColor = UIColor(Theme.accent)
        safari.dismissButtonStyle = .close
        return safari
    }

    func updateUIViewController(_: SFSafariViewController, context: Context) {}
}

/// SwiftUI only hears of its button once the page is gone, too late to turn the
/// screen with it.
private final class TrailerView: SFSafariViewController {
    override func dismiss(animated: Bool, completion: (() -> Void)? = nil) {
        // Asked to close only what it shows itself, it stays.
        if presentedViewController == nil, AppModel.shared.playing == nil { Orientation.trailerCloses() }
        super.dismiss(animated: animated, completion: completion)
    }
}

extension View {
    func showsPage(_ page: Binding<WebPage?>) -> some View { modifier(ShowsPage(page: page)) }
}

private struct ShowsPage: ViewModifier {
    @Binding var page: WebPage?

    @Environment(AppModel.self) private var app

    func body(content: Content) -> some View {
        // Closed, it may have changed where titles stand.
        content
            .sheet(item: only(trailer: false)) { app.tracking.resume() } content: { shown in
                WebView(page: shown).ignoresSafeArea()
            }
            // Under a sheet the page would lie on its side until the sheet is gone.
            .fullScreenCover(item: only(trailer: true)) { app.tracking.resume() } content: { shown in
                WebView(page: shown).ignoresSafeArea()
                    // A video may have been started over it.
                    .onAppear { Orientation.trailer { page == shown && app.playing == nil } }
                    // Also when the page under it went with it.
                    .onDisappear { if app.playing == nil { Orientation.pages() } }
            }
            .onChange(of: page) { old, new in
                if old?.isTrailer == true, new?.isTrailer != true, app.playing == nil { Orientation.trailerCloses() }
            }
    }

    private func only(trailer: Bool) -> Binding<WebPage?> {
        Binding { page?.isTrailer == trailer ? page : nil } set: {
            // One that closes mustn't take the other along.
            if $0 != nil || page?.isTrailer == trailer { page = $0 }
        }
    }
}
