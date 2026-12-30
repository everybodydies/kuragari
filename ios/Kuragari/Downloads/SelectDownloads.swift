import SwiftUI

/// Picking several rows of a list, to do something with all of them at once.
struct SelectDownloads: ViewModifier {
    @Binding var mode: EditMode
    @Binding var picked: Set<String>
    /// The rows on screen that can be picked, from top to bottom.
    let all: [String]
    let actions: Actions

    /// What the list offers for the rows picked.
    struct Actions {
        /// From left to right.
        var first: [Choice]
        /// Marks them watched or unwatched.
        var mark: Mark?
        /// `nil`: nothing of it is downloaded.
        var delete: (() -> Void)?
    }

    struct Choice {
        let name: String
        let symbol: String
        /// `nil`: not for these rows.
        let act: (() -> Void)?

        static func pause(_ act: (() -> Void)?) -> Self { .init(name: "Pause", symbol: "pause", act: act) }
        static func resume(_ act: (() -> Void)?) -> Self { .init(name: "Resume", symbol: "arrow.down", act: act) }
        static func download(_ act: (() -> Void)?) -> Self { .init(name: "Download", symbol: "arrow.down.circle", act: act) }
    }

    struct Mark {
        /// Some aren't watched yet, and some are.
        let canWatch, canUnwatch: Bool
        let act: (Bool) -> Void
    }

    @Environment(AppModel.self) private var app
    /// The bar goes a moment after the tabs are back. With neither, the page is
    /// shorter, and one scrolled to its end would jump.
    @State private var keepsBar = false

    private var isOn: Bool { mode == .active }

    func body(content: Content) -> some View {
        content
            // The white tick in a row's circle is hard to see on the accent.
            .tint(isOn ? Theme.brand : Theme.accent)
            .environment(\.editMode, $mode)
            .toolbar {
                if isOn {
                    ToolbarItem(placement: .topBarLeading) {
                        Button(picked.count == all.count ? "Deselect All" : "Select All") {
                            picked = picked.count == all.count ? [] : Set(all)
                        }
                        .tint(.primary)
                    }
                    ToolbarItem(placement: .confirmationAction) { Button("Done", action: leave).tint(Theme.accent) }
                }
                if isOn || keepsBar {
                    ToolbarItemGroup(placement: .bottomBar) {
                        ForEach(actions.first, id: \.name) { choice in
                            Button(choice.name, systemImage: choice.symbol) { act(choice.act) }
                                .tint(.primary)
                                .disabled(choice.act == nil)
                        }
                        if let mark = actions.mark {
                            Menu("Mark", systemImage: "checkmark.circle") {
                                Button("Mark Watched", systemImage: "checkmark.circle") { act { mark.act(true) } }.disabled(!mark.canWatch)
                                    // A checkmark says "selected" by itself.
                                    .accessibilityRemoveTraits(.isSelected)
                                Button("Mark Unwatched", systemImage: "circle") { act { mark.act(false) } }.disabled(!mark.canUnwatch)
                            }
                            .menuOrder(.fixed)
                            .tint(.primary)
                            .disabled(!mark.canWatch && !mark.canUnwatch)
                        }
                        Spacer()
                        Button("Delete", systemImage: "trash", role: .destructive) { act(actions.delete) }
                            .tint(Theme.danger)
                            .disabled(actions.delete == nil)
                    }
                }
            }
            .toolbarVisibility(isOn ? .hidden : .automatic, for: .tabBar)
            .navigationBarBackButtonHidden(isOn)
            // Some may have gone since, watched or deleted.
            .onChange(of: all) {
                picked.formIntersection(all)
                if all.isEmpty { leave() }
            }
            .onChange(of: isOn) {
                app.downloads.isSelecting = isOn
                if !isOn { picked = [] }
            }
            .task(id: isOn) {
                if !isOn { try? await Task.sleep(for: .milliseconds(50)) }
                if !Task.isCancelled { keepsBar = isOn }
            }
            .onDisappear { app.downloads.isSelecting = false }
    }

    private func act(_ work: (() -> Void)?) {
        work?()
        leave()
    }

    private func leave() { withAnimation(Theme.move) { mode = .inactive } }
}

extension SelectDownloads {
    /// "3 Selected", above the rows. Short enough for the largest text.
    static func title(_ count: Int) -> String { count == 0 ? "Select" : "\(count) Selected" }
}
