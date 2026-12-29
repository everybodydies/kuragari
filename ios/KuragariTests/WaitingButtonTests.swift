@testable import KuragariiOS
import SwiftUI
import Testing

/// A button that shows a spinner while it works.
@MainActor
struct WaitingButtonTests {
    private func height(_ waits: Bool, _ style: some PrimitiveButtonStyle, _ size: DynamicTypeSize) -> CGFloat {
        let button = Button {} label: { WaitingLabel(title: "Sign In", waits: waits) }
            .buttonStyle(style)
            .dynamicTypeSize(size)
        return UIHostingController(rootView: button).sizeThatFits(in: CGSize(width: 340, height: 1000)).height
    }

    @Test(arguments: [DynamicTypeSize.xSmall, .large, .accessibility5])
    func itStaysAsTall(size: DynamicTypeSize) {
        let (primary, secondary) = (height(false, PrimaryButtonStyle(), size), height(false, SecondaryButtonStyle(), size))
        #expect(primary > 0)
        #expect(height(true, PrimaryButtonStyle(), size) == primary)
        #expect(height(true, SecondaryButtonStyle(), size) == secondary)
    }
}
