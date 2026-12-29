import KuragariKit
import Observation
import SwiftUI
import UIKit

/// A film, show or episode to delete from the server.
struct ServerDeletePick: Identifiable, Hashable {
    let id: String
    /// Its name has to be typed.
    var isShow = false
}

extension EnvironmentValues {
    /// Where to put an episode of the page's show that is to be deleted from the
    /// server. `nil` where this account may not. Not a closure, which would
    /// draw every episode again with the page.
    @Entry var deletedEpisode: Binding<ServerDeletePick?>?
}

/// Deletes from the server, once the time for Undo is over.
@Observable
final class ServerDeletes {
    /// The items that were deleted here and didn't come back since.
    private(set) var gone: Set<String> = []
    @ObservationIgnored weak var app: AppModel?
    /// How many can be undone or are on their way.
    @ObservationIgnored private var going = 0
    private let toasts: Toasts

    init(toasts: Toasts) { self.toasts = toasts }

    /// It was confirmed. False when it can't be done now. Why is said.
    func start(_ choice: ServerDelete) -> Bool {
        guard let rust = app?.rust else { return false }
        let offer: ServerDeleteOffer
        do {
            offer = try rust.deleteFromServer(id: choice.id)
        } catch {
            toasts.say(SeerrModel.message(of: error), error: true)
            return false
        }
        let seconds = max(offer.seconds, Toasts.offerSeconds)
        let button = UInt64.random(in: 0 ... .max)
        toasts.say(offer.message, error: false, offer: Toasts.Offer(id: button, label: "Undo", seconds: seconds) { [weak self] in
            if !rust.undoServerDelete(id: offer.id) { self?.toasts.say("Too late to undo that", error: true) }
        })
        going += 1
        Task {
            let done = await rust.finishServerDelete(id: offer.id, undoSeconds: seconds)
            going -= 1
            toasts.end(offer: button)
            guard let done else { return }
            // It was sent as the app was left: said once somebody can read it.
            while UIApplication.shared.applicationState == .background { try? await Task.sleep(for: .seconds(1)) }
            toasts.say(done.message, error: done.error)
            guard !done.error else { return }
            if let item = done.gone { gone.insert(item) }
            app?.reload()
        }
        return true
    }

    /// It is on the server again, with the same id: its file was downloaded to
    /// the same place.
    func isBack(_ item: String) { gone.remove(item) }

    /// The app is about to be suspended: what was confirmed is still deleted.
    func leave() {
        guard let rust = app?.rust, going > 0 else { return }
        let app = UIApplication.shared
        var time = UIBackgroundTaskIdentifier.invalid
        time = app.beginBackgroundTask(withName: "Delete from the server") {
            app.endBackgroundTask(time)
            time = .invalid
        }
        Task {
            await rust.finishServerDeletes(seconds: 20)
            app.endBackgroundTask(time)
        }
    }
}

/// Asks before a film, a show, one of its seasons or an episode is deleted from
/// the server: what goes, for whom, and whether it comes back.
struct ServerDeleteSheet: View {
    let pick: ServerDeletePick

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize
    @Environment(\.dismiss) private var dismiss
    @State private var choices: [ServerDelete] = []
    @State private var picked: UInt64 = 0
    @State private var typed = ""
    @State private var loading = Loading()
    @State private var tries = 0
    @State private var leaving = false

    private var choice: ServerDelete? { choices.first { $0.id == picked } }

    var body: some View {
        NavigationStack {
            Form {
                if let choice {
                    asks(choice)
                } else if let problem = loading.problem {
                    SheetFailure(message: problem) {
                        loading.clear()
                        tries += 1
                    }
                } else {
                    ProgressView().frame(maxWidth: .infinity).accessibilityLabel("Loading")
                }
            }
            .navigationTitle("Delete from Server")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { CancelButton { dismiss() } } }
            .barAtBottom { if let choice { delete(choice) } }
        }
        .tint(Theme.accent)
        .showsToasts(leaving: leaving)
        // At half the height, the name to type was out of sight, and only the
        // button that is off showed. A season keeps the height.
        .presentationDetents(pick.isShow || textSize.isAccessibilitySize ? [.large] : [.medium, .large])
        .task(id: tries) { await load() }
    }

    @ViewBuilder private func asks(_ choice: ServerDelete) -> some View {
        if choices.count > 1 {
            Section {
                ChoiceRow(name: "What to Delete", value: choice.label, picked: $picked) {
                    ForEach(choices, id: \.id) { Text($0.label).tag($0.id) }
                }
            }
        }
        Section {
            VStack(alignment: .leading, spacing: 8) {
                Text(choice.question).font(.headline)
                Text(choice.text)
                Text("You can undo this for 10 seconds, then the files are gone.").foregroundStyle(Theme.secondary)
            }
            .padding(.vertical, 4)
        }
        if !choice.toType.isEmpty {
            Section {
                TextField("Name", text: $typed, prompt: Text(choice.toType))
                    .autocorrectionDisabled()
                    .submitLabel(.done)
            } header: {
                Text("Type its name to go on").textCase(nil)
            }
        }
    }

    private func delete(_ choice: ServerDelete) -> some View {
        Button(choice.button.titleCased, role: .destructive) {
            guard app.deletes.start(choice) else { return }
            leaving = true
            dismiss()
        }
        .buttonStyle(PrimaryButtonStyle(tint: Theme.danger))
        .disabled(!choice.toType.isEmpty && !isNameTyped(name: choice.toType, typed: typed))
        .frame(maxWidth: 480)
        .padding(.horizontal, 24)
        .padding(.vertical, 8)
    }

    private func load() async {
        guard choices.isEmpty else { return }
        await loading.load(app, ask: { try await $0.serverDeleteChoices(itemId: pick.id) }, show: { found in
            choices = found
            picked = found.first?.id ?? 0
        })
    }
}
