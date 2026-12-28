import SwiftUI

extension View {
    /// A tap on the tab that already shows: back from the pages open in it, and
    /// `atRoot` when there are none.
    func onSecondTap(_ place: AppModel.Place, _ path: Binding<NavigationPath>, atRoot: @escaping () -> Void) -> some View {
        modifier(SecondTap(place: place, path: path, atRoot: atRoot))
    }
}

private struct SecondTap: ViewModifier {
    @Environment(AppModel.self) private var app
    let place: AppModel.Place
    @Binding var path: NavigationPath
    let atRoot: () -> Void
    @State private var wentBack = Date.distantPast

    func body(content: Content) -> some View {
        content
            // Before the tap is looked at: iOS may have gone back for it already,
            // and then that was all of it.
            .onChange(of: path.isEmpty) { if path.isEmpty { wentBack = .now } }
            .onChange(of: app.taps[place]) {
                if !path.isEmpty {
                    path = NavigationPath()
                } else if wentBack.timeIntervalSinceNow < -0.3 {
                    atRoot()
                }
            }
    }
}
