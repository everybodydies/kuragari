import SwiftUI

extension EnvironmentValues {
    /// The pages open in the tab.
    @Entry var openPages: Binding<NavigationPath>?
    /// The page just opened, and a tap is still about the card (`skipsSecondTap`).
    /// A menu doesn't wait for that gesture: what scrolls has to let it through.
    @Entry var isNewPage = false
}

extension View {
    /// Opens `page` like a tapped card would, where something else leads there.
    /// In the tab's own path, so a second tap on the tab knows of it. For what
    /// `opensTitles` has a page for.
    func opens<Page: Hashable>(_ page: Binding<Page?>) -> some View { modifier(OpensPage(page: page)) }
}

extension View {
    /// For a page that a tap on a card opens: the second of two quick taps is
    /// still about that card, and would press what comes in under the finger,
    /// such as Play. Scrolling and closing the page work from the start.
    func skipsSecondTap() -> some View { modifier(SkipsSecondTap()) }
}

private struct SkipsSecondTap: ViewModifier {
    @State private var isNew = true

    func body(content: Content) -> some View {
        content
            // Before the page's own buttons, which then don't hear of it.
            .highPriorityGesture(TapGesture(), isEnabled: isNew)
            .environment(\.isNewPage, isNew)
            .endsCaughtOpening()
            .task {
                // The page itself comes 0.2 to 0.35 s after the first tap in the
                // simulator, sooner on a fast iPhone. Much longer than this, and a
                // tap meant for Play would be lost, too.
                try? await Task.sleep(for: .milliseconds(400))
                isNew = false
            }
    }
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
