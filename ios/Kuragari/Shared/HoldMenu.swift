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
