import KuragariKit
import SwiftUI

/// Signing in to Simkl, AniList or MyAnimeList, and what is sent there.
struct ServiceView: View {
    let service: TrackingService

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize
    @State private var clientID = ""
    /// The user would rather use an app registration of their own.
    @State private var prefersOwn = false
    @State private var asksToDisconnect = false
    @State private var webPage: WebPage?
    @State private var copied: String?
    @FocusState private var typing: Bool

    private var state: ServiceState? { app.tracking.state(of: service) }
    private var name: String { service.name }
    private var code: SignInCode? { service == .simkl ? app.tracking.state?.code : nil }
    private var usesOwn: Bool { prefersOwn || state.map { !$0.hasApp || !$0.clientId.isEmpty } ?? false }
    /// AniList's are plain numbers, so anything else is likely the secret.
    private var looksWrong: Bool {
        let id = clientID.trimmingCharacters(in: .whitespacesAndNewlines)
        return service == .aniList && !id.allSatisfy(\.isNumber)
    }

    var body: some View {
        @Bindable var tracking = app.tracking
        ScrollViewReader { list in
            page.onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardDidShowNotification)) { _ in
                // The keyboard covers half of the field otherwise.
                if typing { withAnimation(Theme.move) { list.scrollTo(Self.field, anchor: .center) } }
            }
        }
        .navigationTitle(name)
        .navigationBarTitleDisplayMode(.inline)
        .showsPage($tracking.signInPages[service])
        .showsPage($webPage)
        .onAppear { if clientID.isEmpty { clientID = state?.clientId ?? "" } }
        .task(id: copied) {
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled { copied = nil }
        }
        .confirmationDialog("Disconnect \(name)?", isPresented: $asksToDisconnect, titleVisibility: .visible) {
            Button("Disconnect", role: .destructive) { app.tracking.disconnect(service) }
        } message: {
            Text(app.tracking.state?.waiting.isEmpty == false
                ? "Some updates haven't been sent yet. Disconnecting drops the ones waiting for \(name)."
                : "Kuragari no longer tells \(name) what you watch. Your lists there stay as they are.")
        }
        .sensoryFeedback(.success, trigger: state?.connected) { old, new in old == false && new == true }
    }

    private static let field = "Client ID"

    private var page: some View {
        List {
            if let state {
                if state.connected {
                    connected(state)
                } else if let code {
                    waiting(for: code)
                } else {
                    status(state)
                    if usesOwn { ownApp(state) } else { connect(state) }
                    // Else what is watched would wait for ever.
                    if state.expired, !state.busy { disconnects }
                }
                if !state.connected { PrivacySection(page: $webPage) }
            }
        }
        .settingsList()
    }

    // MARK: Signed in

    @ViewBuilder private func connected(_ state: ServiceState) -> some View {
        Section {
            ConnectionLabel(party: service.party, text: state.label, busy: state.busy)
        }
        Section {
            Toggle("Update Automatically", isOn: Binding(get: { state.updates }, set: { app.tracking.setUpdates(service, $0) })).id("Update Automatically")
                .tint(Theme.brand)
        } footer: {
            Text("Off keeps you signed in but sends nothing you watch. Ratings are still sent.")
        }
        if service == .simkl {
            Section {
                Toggle("Keep Rewatches on Simkl", isOn: Binding(get: { app.tracking.state?.simklRewatches == true }, set: { app.tracking.setRewatches($0) })).id("Keep Rewatches on Simkl")
                    .tint(Theme.brand)
            } footer: {
                Text("What you start again with Rewatch gets its own dates and progress there. Needs Simkl PRO or VIP.")
            }
        }
        disconnects
    }

    private var disconnects: some View {
        Section {
            Button("Disconnect", role: .destructive) { asksToDisconnect = true }
                .foregroundStyle(Theme.danger)
        }
    }

    // MARK: Signing in

    /// What went wrong, or what it is waiting for.
    @ViewBuilder private func status(_ state: ServiceState) -> some View {
        Section {
            if state.busy {
                HStack(spacing: 10) {
                    ProgressView()
                    Text(state.label)
                }
                Button("Cancel") { app.tracking.cancel(service) }
            } else {
                Text(state.label).foregroundStyle(Theme.secondary)
            }
        } footer: {
            Text(about)
        }
    }

    private var about: String {
        switch (service, usesOwn) {
        case (.simkl, false): "Marks episodes and movies as watched on Simkl when you finish them. Simkl's page opens here for you to approve it."
        case (.simkl, true): "Marks episodes and movies as watched on Simkl when you finish them. It needs a free app on your Simkl account, which you create once. The client ID from Kuragari on your computer works too."
        case (.aniList, false): "Updates your anime list when you finish an episode. AniList's page opens here to sign in."
        case (.aniList, true): "Updates your anime list when you finish an episode. It needs a free API client on your AniList account, which you create once. The client ID from Kuragari on your computer works too."
        case (.myAnimeList, _): "Updates your anime list when you finish an episode. MyAnimeList needs a free app on your account, which you create once. The client ID from Kuragari on your computer works too."
        }
    }

    @ViewBuilder private func connect(_ state: ServiceState) -> some View {
        if !state.busy {
            Section {
                Button("Connect \(name)") { app.tracking.connect(service) }
                    .fontWeight(.semibold)
            }
            Section {
                Button("Use Your Own \(name) App") { withAnimation(Theme.appear) { prefersOwn = true } }
            } header: {
                Text("Advanced")
            } footer: {
                Text("Only if Kuragari's doesn't work for you.")
            }
        }
    }

    @ViewBuilder private func ownApp(_ state: ServiceState) -> some View {
        Section {
            Button("Open \(service == .myAnimeList ? "API Settings" : "Developer Settings")") { webPage = WebPage(developerSettings) }
            if let redirectURL { copyRow(redirectURL) }
        } header: {
            Text("1. Create an App on \(name)")
        } footer: {
            Text(howToCreate)
        }
        Section {
            HStack(spacing: 0) {
                TextField("Client ID", text: $clientID, prompt: Text("Client ID").foregroundStyle(Theme.secondary))
                    .focused($typing)
                    .keyboardType(service == .aniList ? .numbersAndPunctuation : .asciiCapable)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
                    .submitLabel(.go)
                    .onSubmit(connectOwn)
                if !clientID.isEmpty {
                    Button("Clear", systemImage: "xmark.circle.fill") {
                        clientID = ""
                        typing = true
                    }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    .foregroundStyle(Theme.tertiary)
                    // At the edge of the row, and no taller than the text makes it.
                    .frame(width: 44, height: 44)
                    .contentShape(.rect)
                    .padding(.vertical, -12)
                    .padding(.trailing, -12)
                }
            }
            .id(Self.field)
            .disabled(state.busy)
            Button("Connect \(name)", action: connectOwn)
                .fontWeight(.semibold)
                .disabled(state.busy || clientID.trimmingCharacters(in: .whitespaces).isEmpty)
        } header: {
            Text("2. Paste Its Client ID")
        } footer: {
            if looksWrong {
                Text("That doesn't look like a client ID, which is only digits. Check that you didn't copy the secret.")
                    .foregroundStyle(Theme.danger)
            } else {
                Text(whereItIs)
            }
        }
        if state.hasApp {
            Section {
                Button("Connect with Kuragari's App") {
                    prefersOwn = false
                    clientID = ""
                    app.tracking.connect(service)
                }
                .disabled(state.busy)
            }
        }
    }

    private var developerSettings: String {
        switch service {
        case .simkl: "https://simkl.com/settings/developer/"
        case .aniList: "https://anilist.co/settings/developer"
        case .myAnimeList: "https://myanimelist.net/apiconfig/create"
        }
    }

    /// Where the service sends the user back to, to fill in there.
    private var redirectURL: String? {
        switch service {
        case .simkl: nil
        case .aniList: anilistRedirectUrl()
        case .myAnimeList: malRedirectUrl()
        }
    }

    private var howToCreate: String {
        switch service {
        case .simkl: "Any name works. For the type, pick “TV, devices & command line”. It can't be changed later."
        case .aniList: "Any name works. Paste the address above as the redirect URL, exactly as it is. If AniList shows its home page, log in there and open the settings again."
        case .myAnimeList: "Log in there if it asks you to. For App Type, pick “other”. Paste the address above as the App Redirect URL, exactly as it is. Any name, description and homepage work."
        }
    }

    private var whereItIs: String {
        switch service {
        case .simkl: "Simkl shows it once the app is created. You don't need the client secret."
        case .aniList: "AniList lists it as ID, a short number. You don't need the client secret."
        case .myAnimeList: "Open your new app there with Edit. The client ID is at the top."
        }
    }

    private func connectOwn() {
        let id = clientID.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !id.isEmpty else { return }
        typing = false
        app.tracking.connect(service, clientID: id)
    }

    private func waiting(for code: SignInCode) -> some View {
        Section {
            VStack(spacing: 6) {
                ApprovalCode(code: code.code)
                Text("Waiting for you to approve Kuragari")
                    .font(.subheadline)
                    .foregroundStyle(Theme.secondary)
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 12)
            Button("Open Simkl Again") { app.tracking.signInPages[.simkl] = WebPage(code.link) }
            Button("Cancel") { app.tracking.cancel(service) }
        } footer: {
            Text("On another device, enter this code at \(code.url.replacing("https://", with: "")).")
        }
    }

    private func copyRow(_ text: String) -> some View {
        // Beside it the button would leave "localhost" no room at a large size.
        let isLarge = textSize.isAccessibilitySize
        let layout = isLarge ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout())
        return layout {
            // Not to select: what it's broken with would be copied too.
            Text(text.breakable)
                .font(.callout.monospaced())
                .minimumScaleFactor(0.7)
                .accessibilityLabel(text)
            if !isLarge { Spacer() }
            Button(copied == text ? "Copied" : "Copy", systemImage: copied == text ? "checkmark" : "doc.on.doc") {
                UIPasteboard.general.string = text
                copied = text
            }
            .labelStyle(.iconOnly)
            .contentTransition(Theme.symbolChange)
            .frame(minWidth: 44, minHeight: 44)
            .buttonStyle(.borderless)
            .accessibilityLabel(copied == text ? "Copied" : "Copy redirect URL")
        }
    }
}
