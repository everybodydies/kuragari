import SwiftUI
import UIKit

/// A menu that says when it is open. SwiftUI's own doesn't say when it closes
/// without a choice, so the controls would never leave again.
struct MenuButton: UIViewRepresentable {
    let label: String
    var symbol = ""
    /// Words in place of a symbol.
    var title = ""
    /// At both ends of the words.
    var margin: CGFloat = 16
    /// What is chosen, for VoiceOver.
    var value = ""
    @Binding var isOpen: Bool
    /// The menu goes back into the button as it closes, unless what was picked
    /// covers the button.
    var goesBack: () -> Bool = { true }
    /// Asked each time it opens.
    let sections: () -> [UIMenuElement]

    func makeUIView(context _: Context) -> Button {
        let button = Button(type: .system)
        button.tintColor = .white
        button.setPreferredSymbolConfiguration(.init(pointSize: 18, weight: .semibold), forImageIn: .normal)
        button.showsMenuAsPrimaryAction = true
        button.preferredMenuElementOrder = .fixed
        return button
    }

    /// Made anew with each change, as the text size may be what changed.
    private func words(in size: DynamicTypeSize) -> UIButton.Configuration {
        var look = UIButton.Configuration.plain()
        look.title = title
        look.contentInsets = .init(top: 0, leading: margin, bottom: 0, trailing: margin)
        // The player's own largest size, which UIKit doesn't know of.
        let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(size))
        let font = UIFont.preferredFont(forTextStyle: .subheadline, compatibleWith: traits).withWeight(.semibold)
        look.titleTextAttributesTransformer = .init { old in
            var new = old
            new.uiKit.font = font
            return new
        }
        look.titleLineBreakMode = .byClipping
        return look
    }

    func updateUIView(_ button: Button, context: Context) {
        // The video ended under an open menu, and nothing in it counts any more.
        let ends = button.isEnabled && !context.environment.isEnabled
        button.isEnabled = context.environment.isEnabled
        if ends { button.contextMenuInteraction?.dismissMenu() }
        button.alpha = button.isEnabled ? 1 : 0.4
        // One can turn into the other, and an image set for a state would stay
        // beside the words.
        button.configuration = title.isEmpty ? nil : words(in: context.environment.dynamicTypeSize)
        button.setImage(title.isEmpty ? UIImage(systemName: symbol) : nil, for: .normal)
        button.accessibilityLabel = label
        button.accessibilityValue = value.isEmpty ? nil : value
        button.opened = { isOpen = $0 }
        button.sections = sections
        button.goesBack = goesBack
        if button.menu == nil {
            button.menu = UIMenu(children: [UIDeferredMenuElement.uncached { [weak button] show in
                show(button?.sections() ?? [])
            }])
        }
    }

    func sizeThatFits(_: ProposedViewSize, uiView button: Button, context _: Context) -> CGSize? {
        title.isEmpty ? CGSize(width: 44, height: 44) : CGSize(width: max(button.intrinsicContentSize.width, 44), height: 44)
    }

    final class Button: UIButton {
        var opened: (Bool) -> Void = { _ in }
        var sections: () -> [UIMenuElement] = { [] }
        var goesBack: () -> Bool = { true }

        override func contextMenuInteraction(
            _ interaction: UIContextMenuInteraction, willDisplayMenuFor configuration: UIContextMenuConfiguration,
            animator: (any UIContextMenuInteractionAnimating)?
        ) {
            super.contextMenuInteraction(interaction, willDisplayMenuFor: configuration, animator: animator)
            opened(true)
        }

        override func contextMenuInteraction(
            _ interaction: UIContextMenuInteraction, willEndFor configuration: UIContextMenuConfiguration,
            animator: (any UIContextMenuInteractionAnimating)?
        ) {
            super.contextMenuInteraction(interaction, willEndFor: configuration, animator: animator)
            opened(false)
        }

        /// Going back, iOS keeps the button and its glass above everything else
        /// for 1.5 s, also above a panel picked in the menu: then the menu fades
        /// where it is, and also once the button is gone. UIButton has no such
        /// method of its own, so there is no `super` to call.
        override func contextMenuInteraction(
            _: UIContextMenuInteraction, configuration _: UIContextMenuConfiguration,
            dismissalPreviewForItemWithIdentifier _: any NSCopying
        ) -> UITargetedPreview? { isEnabled && window != nil && goesBack() ? UITargetedPreview(view: self) : nil }
    }
}

private extension UIFont {
    func withWeight(_ weight: Weight) -> UIFont {
        UIFont(descriptor: fontDescriptor.addingAttributes([.traits: [UIFontDescriptor.TraitKey.weight: weight]]), size: pointSize)
    }
}

extension UIMenu {
    /// A titled list with a tick at what's chosen.
    static func choice<Value: Equatable>(
        _ title: String, of values: [(title: String, value: Value)], chosen: Value, pick: @escaping (Value) -> Void
    ) -> UIMenu {
        UIMenu(title: title, options: [.displayInline, .singleSelection], children: values.map { item in
            UIAction(title: item.title, state: item.value == chosen ? .on : .off) { _ in pick(item.value) }
        })
    }

    /// A row that opens more, with what is chosen there under its name.
    /// `symbol`: not beside rows with ticks, where it puts the words out of line.
    static func submenu(_ title: String, now: String, symbol: String? = nil, _ children: [UIMenu]) -> UIMenu {
        let menu = UIMenu(title: title, image: symbol.flatMap { UIImage(systemName: $0) }, children: children)
        menu.subtitle = now
        return menu
    }

    /// A titled list with nothing to choose, which says so.
    static func none(_ title: String, _ message: String) -> UIMenu {
        UIMenu(title: title, options: .displayInline, children: [UIAction(title: message, attributes: .disabled) { _ in }])
    }
}
