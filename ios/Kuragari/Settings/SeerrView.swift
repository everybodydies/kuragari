import KuragariKit
import SwiftUI

/// Connecting to Seerr, and where it shows up.
struct SeerrView: View {
    @Environment(AppModel.self) private var app
    @State private var address = ""
    @State private var key = ""
    @State private var asksToDisconnect = false
    @State private var page: WebPage?
    /// Whether to trust the server that is being connected.
    @State private var asked: TrustQuestion?
    @State private var connectsAgain = false
    @FocusState private var typing: Field?

    private enum Field { case address, key }

    private var state: Seerr? { app.seerr.state }
    private var canConnect: Bool { state?.busy == false && !address.trimmed.isEmpty && !key.trimmed.isEmpty }

    var body: some View {
        List {
            if let state {
                if state.connected {
                    connected(state)
                } else {
                    status(state)
                    connection(state)
                    PrivacySection(page: $page)
                }
            }
        }
        .settingsList()
        .navigationTitle("Seerr")
        .navigationBarTitleDisplayMode(.inline)
        .showsPage($page)
        .onAppear { if address.isEmpty { address = state?.address ?? "" } }
        .onChange(of: state?.connected) { _, connected in
            if connected == true { key = "" }
        }
        .onChange(of: state?.asks) { _, asks in asked = asks }
        .sheet(item: $asked) {
            if connectsAgain { connect() }
            connectsAgain = false
        } content: { question in
            TrustSheet(question: question) {
                app.trust.trust(question)
                connectsAgain = true
            }
        }
        .confirmationDialog("Disconnect Seerr?", isPresented: $asksToDisconnect, titleVisibility: .visible) {
            Button("Disconnect", role: .destructive) { app.seerr.disconnect() }
        } message: {
            Text("To connect again, you need its API key.")
        }
        .sensoryFeedback(.success, trigger: state?.connected) { old, new in old == false && new == true }
    }

    // MARK: Connected

    @ViewBuilder private func connected(_ state: Seerr) -> some View {
        Section {
            ConnectionLabel(party: .seerr, text: state.label, busy: state.busy)
        }
        TrustSection(seerr: true, server: "Seerr")
        Section {
            NavigationLink("Rows on Home") { HomeSettingsView() }
            toggle("In Search", state.settings.inSearch) { $0.inSearch = $1 }
            toggle("Missing Seasons on a Series' Page", state.settings.inLibrary) { $0.inLibrary = $1 }
        } header: {
            Text("Show Seerr")
        } footer: {
            Text("What was requested is under the tray at the top of Home.")
        }
        Section {
            ListedChoice(name: "Seasons Ticked at First", all: Self.ticked, picked: Binding(get: { state.settings.seasons }, set: { new in app.seerr.set { $0.seasons = new } }))
        } header: {
            Text("When You Request a Series")
        } footer: {
            Text("You can change them before each request.")
        }
        Section {
            ListedChoice(name: "Request the Next Season", all: Self.nextSeason, picked: Binding(get: { state.settings.nextSeason }, set: { new in app.seerr.set { $0.nextSeason = new } }))
            if state.settings.nextSeason != 0 {
                ChoiceRow(
                    name: "When to Ask", value: Self.before(state.settings.nextSeasonBefore),
                    picked: Binding(get: { state.settings.nextSeasonBefore }, set: { new in app.seerr.set { $0.nextSeasonBefore = new } }),
                    custom: [CustomNumber(range: 0 ... 99, unit: "episodes before the last") { $0 }]
                ) {
                    ForEach([UInt32](0 ... 5).with(state.settings.nextSeasonBefore), id: \.self) { Text(Self.before($0)).tag($0) }
                }
            }
        } header: {
            Text("While You Watch")
        } footer: {
            Text("Once the episode is over, if the next season isn't on your server or requested yet. In a short season, after the first episode.")
        }
        Section {
            Button("Disconnect", role: .destructive) { asksToDisconnect = true }.foregroundStyle(Theme.danger)
        } footer: {
            Text("Posters and details of titles from Seerr come from TMDB. This product uses the TMDB API but is not endorsed or certified by TMDB.")
        }
    }

    private static let ticked: [(value: UInt8, name: String)] = [(0, "All"), (1, "First missing"), (2, "Newest"), (3, "None")]
    private static let nextSeason: [(value: UInt8, name: String)] = [(0, "Off"), (1, "Ask"), (2, "Automatic")]

    private static func before(_ count: UInt32) -> String { count == 0 ? "The Last Episode" : "\(count) Before the Last" }

    private func toggle(_ title: String, _ on: Bool, _ change: @escaping (inout SeerrSettings, Bool) -> Void) -> some View {
        Toggle(title, isOn: Binding(get: { on }, set: { new in app.seerr.set { change(&$0, new) } })).id(title)
            .tint(Theme.brand)
    }

    // MARK: Connecting

    @ViewBuilder private func status(_ state: Seerr) -> some View {
        Section {
            if state.busy {
                HStack(spacing: 10) {
                    ProgressView()
                    Text(state.label)
                }
                Button("Cancel") { app.seerr.disconnect() }
            } else {
                Text(state.label).foregroundStyle(Theme.secondary)
            }
        } footer: {
            Text("Request movies and series that aren't on your server yet. Seerr gets them there.")
        }
    }

    @ViewBuilder private func connection(_ state: Seerr) -> some View {
        Section {
            TextField("Server address", text: $address, prompt: prompt("https://requests.example.com"))
                .focused($typing, equals: .address)
                .keyboardType(.URL)
                .textContentType(.URL)
                .submitLabel(.next)
                .onSubmit { typing = .key }
        } header: {
            Text("Server Address")
        } footer: {
            // Verbatim, or the address would be a link.
            Text(verbatim: "At home it may be like http://192.168.1.10:5055, with http:// in front.")
        }
        .autocorrectionDisabled()
        .textInputAutocapitalization(.never)
        .disabled(state.busy)
        Section {
            SecureField("API key", text: $key, prompt: prompt("Paste your Seerr API key"))
                .focused($typing, equals: .key)
                .submitLabel(.go)
                .onSubmit(connect)
                .disabled(state.busy)
            Button("Connect Seerr", action: connect)
                .fontWeight(.semibold)
                .disabled(!canConnect)
        } header: {
            Text("API Key")
        } footer: {
            Text("In Seerr, it is under Settings, General. Only an administrator can see it.")
        }
    }

    private func prompt(_ text: String) -> Text { Text(text).foregroundStyle(Theme.secondary) }

    private func connect() {
        guard canConnect else { return }
        typing = nil
        app.seerr.connect(address: address.trimmed, key: key.trimmed)
    }
}

private extension String {
    var trimmed: String { trimmingCharacters(in: .whitespacesAndNewlines) }
}
