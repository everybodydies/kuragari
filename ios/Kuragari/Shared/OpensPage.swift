import SwiftUI

extension EnvironmentValues {
    /// The pages open in the tab.
    @Entry var openPages: Binding<NavigationPath>?
}

extension View {
    /// Opens `page` like a tapped card would, where something else leads there.
    /// In the tab's own path, so a second tap on the tab knows of it. For what
    /// `opensTitles` has a page for.
    func opens<Page: Hashable>(_ page: Binding<Page?>) -> some View { modifier(OpensPage(page: page)) }
}

private struct OpensPage<Page: Hashable>: ViewModifier {
    @Binding var page: Page?
    @Environment(\.openPages) private var path

    func body(content: Content) -> some View {
        content.onChange(of: page) {
            guard let new = page else { return }
            path?.wrappedValue.append(new)
            page = nil
        }
    }
}
