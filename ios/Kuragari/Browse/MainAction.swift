import KuragariKit
import SwiftUI

/// What the white button does on the page of a title the library lacks. With
/// Seerr it is only about getting the title, and without it only about the
/// user's list.
enum MainAction: Hashable {
    /// Opens the window that requests it. What is there of it already, or
    /// asked for: `.missing` for nothing.
    case request(Stand)
    /// Opens the same window: nothing is left to request, but the requests
    /// there are can be changed.
    case requested(Stand)
    /// The account can't request it.
    case refused
    /// Its page in the library, by its id.
    case open(String)
    case plan
    case edit

    /// With Seerr. `title`: what that said of it, `nil` without an answer, which
    /// the window then tells why. `stand`: where it stands by now, or the season
    /// alone whose page this is.
    static func onSeerr(_ title: SeerrTitle?, stand: Stand, isFilm: Bool) -> MainAction {
        guard let title else { return stand.isAsked ? .requested(stand) : .request(.missing) }
        if title.ownStand == nil, title.canRequest, !(isFilm && stand.isAsked) { return .request(stand) }
        if stand == .missing {
            let isEmpty = !isFilm && title.seasons.isEmpty
            return isEmpty || !title.mayRequest ? .refused : .request(.missing)
        }
        // The rest of a show that is partly there may be on its way.
        if title.ownStand == nil, stand == .partial, let rest = title.seasons.map(\.stand).first(where: \.isAsked) { return .requested(rest) }
        if !stand.isAsked, title.ownStand != .partial, let id = title.libraryId { return .open(id) }
        return .requested(stand)
    }

    var label: String {
        switch self {
        case let .request(stand): stand == .missing ? "Request" : "Request More"
        case let .requested(stand): stand.label.titleCased
        case .refused: "Can't Be Requested"
        case .open: "Open in Library"
        case .plan: "Add to Planning"
        case .edit: "Edit List Entry"
        }
    }

    var symbol: String {
        switch self {
        case .request, .plan: "plus"
        case let .requested(stand): stand.symbol
        case .refused: Stand.missing.symbol
        case .open: "books.vertical"
        case .edit: "pencil"
        }
    }

    /// Opens the window on Seerr.
    var asksSeerr: Bool {
        switch self {
        case .request, .requested: true
        default: false
        }
    }
}

/// The white button of such a page, in Play's place.
struct MainActionButton: View {
    /// `nil` until it is known: only its place.
    let action: MainAction?
    /// Something is asked before it can go on.
    var isBusy = false
    let act: (MainAction) -> Void

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        if action == .refused {
            // Not a disabled button, whose text the system makes too faint to read.
            button.hidden().overlay {
                words(.refused)
                    .fontWeight(.semibold)
                    .foregroundStyle(Theme.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Theme.field, in: .capsule)
            }
        } else {
            button.opacity(action == nil ? 0 : 1).allowsHitTesting(action != nil).accessibilityHidden(action == nil)
        }
    }

    private var button: some View {
        Button { if let action { act(action) } } label: {
            ZStack {
                let shown = action ?? .request(.missing)
                words(shown)
                    // Here, or those that go would be back for a moment.
                    .opacity(isBusy ? 0 : 1)
                    // The old ones are gone before the new ones come, or both could
                    // be read through each other.
                    .id(shown)
                    .transition(.asymmetric(insertion: .opacity.animation(Theme.appear.delay(0.1)), removal: .opacity.animation(.easeOut(duration: 0.1))))
            }
            .overlay { if isBusy { ProgressView() } }
        }
        .buttonStyle(PlayButtonStyle())
        .disabled(isBusy || action?.asksSeerr == true && app.lacksSeerr)
        // Its words are gone while it asks.
        .accessibilityLabel(action.map(spoken) ?? "")
        // Otherwise new words stand where the button is going, half out of it.
        .geometryGroup()
    }

    private func words(_ action: MainAction) -> some View {
        HStack(spacing: 10) {
            Image(systemName: action.symbol).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 0) {
                Text(action.label).lineLimit(textSize.isAccessibilitySize ? 2 : 1).minimumScaleFactor(0.6)
                if let stand = action.under { StandLine(stand: stand) }
            }
            .multilineTextAlignment(.leading)
            // Two lines fit in the button's own height, until the text is very large.
            .padding(.vertical, action.under == nil || textSize.isAccessibilitySize ? 0 : -7)
        }
    }

    private func spoken(_ action: MainAction) -> String {
        [action.label, action.under?.label ?? ""].filter { !$0.isEmpty }.joined(separator: ", ")
    }
}

private extension MainAction {
    /// What is there of it already goes under the words.
    var under: Stand? {
        if case let .request(stand) = self, stand != .missing { stand } else { nil }
    }
}
