import SwiftUI

extension View {
    /// iOS's search field under a page's title, always in sight. The bar stays
    /// as it is meanwhile: hidden and shown again, it pushes the page down as
    /// the search is closed, which then jumps back up.
    func searchInBar(_ text: Binding<String>, prompt: String) -> some View {
        scrollDismissesKeyboard(.immediately)
            .searchable(text: text, placement: .navigationBarDrawer(displayMode: .always), prompt: prompt)
            .searchPresentationToolbarBehavior(.avoidHidingContent)
            .autocorrectionDisabled()
    }

    /// For a list in a page with `searchInBar`: it goes on behind the keyboard,
    /// or it would stay cut off there until the keyboard is all gone. What's
    /// behind it is a scroll away, which closes the keyboard.
    func goesBehindKeyboard() -> some View { ignoresSafeArea(.keyboard, edges: .bottom) }
}
