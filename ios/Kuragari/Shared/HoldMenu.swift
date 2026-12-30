import SwiftUI
import UIKit

extension View {
    /// What holding this offers. Its symbols are white, as in the menus of a
    /// button, and not in the accent of the page.
    func holdMenu(@ViewBuilder _ menu: () -> some View) -> some View {
        contextMenu { menu().tint(.primary) }
    }
}

/// Deletes something, in a menu.
struct DeleteButton: View {
    let title: String
    let symbol: String
    let action: () -> Void

    init(_ title: String, symbol: String = "trash", action: @escaping () -> Void) {
        (self.title, self.symbol, self.action) = (title, symbol, action)
    }

    var body: some View {
        Button(role: .destructive, action: action) {
            Label {
                Text(title)
            } icon: {
                // The menu's own tint would win over the role.
                if let red = UIImage(systemName: symbol)?.withTintColor(UIColor(Theme.danger), renderingMode: .alwaysOriginal) { Image(uiImage: red) }
            }
        }
    }
}

/// Adds something to the favourites or takes it out, in a menu.
struct FavouriteButton: View {
    let isFavourite: Bool
    let action: () -> Void

    var body: some View {
        Button(isFavourite ? "Remove from Favourites" : "Add to Favourites", systemImage: isFavourite ? "heart.slash" : "heart", action: action)
    }
}

/// A title's pages on the services that have it, in the "…" of its page. A single one
/// is named at once.
struct OpenInMenu: View {
    let pages: [(service: String, page: WebPage)]
    /// Whether the pages are those of the title that is shown.
    var fit = true
    let visit: (WebPage) -> Void
    /// `nil` when Seerr doesn't have it.
    let onSeerr: (() -> Void)?

    var body: some View {
        if pages.count + (onSeerr == nil ? 0 : 1) > 1 {
            Menu("Open in", systemImage: "arrow.up.right") {
                ForEach(pages, id: \.service) { one in
                    Button { visit(one.page) } label: { Label(one.service, image: one.service) }
                        .disabled(!fit)
                }
                if let onSeerr { Button(action: onSeerr) { Label("Seerr", image: "Seerr") } }
            }
            .menuOrder(.fixed)
        } else if let one = pages.first {
            Button("Open in \(one.service)", systemImage: "arrow.up.right") { visit(one.page) }.disabled(!fit)
        } else if let onSeerr {
            Button("Open in Seerr", systemImage: "arrow.up.right", action: onSeerr)
        }
    }
}
