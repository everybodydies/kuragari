import SwiftUI

extension View {
    /// iOS's search field under a page's title, always in sight. The bar stays
    /// as it is meanwhile: hidden and shown again, it pushes the page down as
    /// the search is closed, which then jumps back up.
    func searchInBar(_ text: Binding<String>, prompt: String) -> some View { modifier(SearchInBar(text: text, prompt: prompt)) }

    /// For a list in a page with `searchInBar`: it goes on behind the keyboard,
    /// or it would stay cut off there until the keyboard is all gone. What's
    /// behind it is a scroll away, which closes the keyboard. Also for a page
    /// that is as tall as its room, which the keyboard of a sheet over it takes from.
    func goesBehindKeyboard() -> some View { ignoresSafeArea(.keyboard, edges: .bottom) }
}

private struct SearchInBar: ViewModifier {
    @Binding var text: String
    let prompt: String

    @Environment(\.dynamicTypeSize) private var textSize

    func body(content: Content) -> some View {
        content
            .scrollDismissesKeyboard(.immediately)
            .dynamicTypeSize(textSize)
            .searchable(text: $text, placement: .navigationBarDrawer(displayMode: .always), prompt: prompt)
            .dynamicTypeSize(textSize.inField)
            .searchPresentationToolbarBehavior(.avoidHidingContent)
            .autocorrectionDisabled()
    }
}

extension DynamicTypeSize {
    /// Of the words in iOS's search field: 17 pt or more, as iOS itself keeps them
    /// in a toolbar. Set around `searchable`, and around the `NavigationStack` if
    /// that is inside it. The page in there gets its own size back.
    var inField: DynamicTypeSize { max(self, .large) }
}
