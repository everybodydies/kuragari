import KuragariKit
@testable import KuragariiOS
import SwiftUI
import Testing

/// The words in iOS's search field, which are readable on every page.
@MainActor
struct SearchFieldTests {
    private struct Languages: View {
        @State private var picked: [String] = []
        var body: some View { NavigationStack { LanguagePicker(title: "Audio", none: "Any", picked: $picked) } }
    }

    private static var done: [UIWindow] = []

    /// The font of the search field on `page`, at the text size `size`.
    private func font(on page: some View, _ app: AppModel, size: UIContentSizeCategory) async throws -> UIFont {
        let scene = try #require(UIApplication.shared.connectedScenes.lazy.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.traitOverrides.preferredContentSizeCategory = size
        window.rootViewController = UIHostingController(rootView: page.environment(app))
        window.isHidden = false
        defer {
            window.isHidden = true
            // iOS 27 can crash taking a search tab apart.
            Self.done.append(window)
        }
        try await eventually("the page has a search field") { field(in: window) != nil }
        // iOS sets the field up as it slides in.
        try await Task.sleep(for: .seconds(1))
        return try #require(field(in: window)?.font)
    }

    private func field(in view: UIView) -> UISearchTextField? {
        if let found = view as? UISearchTextField { return found }
        return view.subviews.lazy.compactMap { field(in: $0) }.first
    }

    /// Not smaller than iOS's own size, which the field in Settings never is.
    /// With larger text they grow, Settings' only up to a point.
    @Test(arguments: [UIContentSizeCategory.extraSmall, .small, .large, .extraExtraLarge, .accessibilityExtraExtraExtraLarge])
    func itsWordsAreNeverSmallerThanInSettings(size: UIContentSizeCategory) async throws {
        let account = Account(serverUrl: "", serverName: "Home", userId: "u", userName: "Kim", serverId: "s")
        let app = AppModel(rust: Demo(.usual))
        app.tab = .search
        let usual = UIFont.preferredFont(forTextStyle: .body, compatibleWith: UITraitCollection(preferredContentSizeCategory: size)).pointSize
        let settings = try await font(on: SettingsView(account: account), app, size: size)
        let search = try await font(on: MainView(account: account), app, size: size)
        let languages = try await font(on: Languages(), app, size: size)
        #expect(settings.pointSize >= 17)
        #expect(search.pointSize == max(usual, 17), "Search \(search)")
        #expect(languages.pointSize == max(usual, 17), "Languages \(languages)")
        #expect(search.fontName == settings.fontName)
        #expect(languages.fontName == settings.fontName)
    }
}
