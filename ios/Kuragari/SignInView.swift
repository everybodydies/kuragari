import KuragariKit
import SwiftUI

/// Server address, username and password, or a Quick Connect code. An error
/// shows at the field it is about and puts the keyboard there; editing puts it
/// away.
struct SignInView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var textSize
    @FocusState private var focus: SignInField?

    @State private var address: String
    @State private var username: String
    @State private var password = ""
    @State private var showsPassword = false
    @State private var problem: Problem?
    /// Whether to trust the server, and what to say if the user doesn't.
    @State private var asked: TrustQuestion?
    @State private var declined: Problem?
    /// The sign-in under way.
    @State private var attempt: UUID?
    /// The one under way is with Quick Connect.
    @State private var asksForCode = false
    @State private var code: QuickCode?
    /// The server is taking its time: say who is being asked.
    @State private var slow = false
    @ScaledMetric(relativeTo: .body) private var labels = 92.0

    private struct Problem: Equatable {
        var message: String
        var field: SignInField?
    }

    /// `server`, `user`: the ones to offer. `notice`: why this screen shows, if nobody
    /// asked for it.
    init(server: String?, user: String?, notice: String?) {
        _address = State(initialValue: server ?? "")
        _username = State(initialValue: user ?? "")
        _problem = State(initialValue: notice.map { Problem(message: $0, field: nil) })
    }

    private var busy: Bool { attempt != nil }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    VStack(spacing: 12) {
                        Image("Logo")
                            .resizable()
                            .scaledToFit()
                            .frame(height: textSize.isAccessibilitySize ? 56 : 88)
                            .accessibilityLabel("Kuragari")
                        Text("Sign In to Jellyfin")
                            .font(.title2.bold())
                            .multilineTextAlignment(.center)
                            .accessibilityAddTraits(.isHeader)
                    }
                    .frame(maxWidth: .infinity)
                    .listRowBackground(Color.clear)
                }
                if let code {
                    QuickCodeView(code: code, renews: busy, renew: quickConnect, cancel: cancel)
                } else {
                    fields
                    actions
                }
            }
            .scrollContentBackground(.hidden)
            .background(Theme.background)
            .scrollDismissesKeyboard(.interactively)
            .frame(maxWidth: 560)
            .frame(maxWidth: .infinity)
            .background(Theme.background)
            .toolbarVisibility(.hidden, for: .navigationBar)
        }
        .tint(Theme.accent)
        .animation(reduceMotion ? Theme.appear : Theme.move, value: problem)
        .animation(reduceMotion ? Theme.appear : Theme.move, value: busy)
        .animation(reduceMotion ? Theme.appear : Theme.move, value: code)
        .animation(Theme.appear, value: slow)
        .sensoryFeedback(.error, trigger: problem) { _, new in new != nil }
        .announces(problem?.message)
        .onChange(of: busy) {
            // Not before: a disabled field can't take the keyboard.
            if !busy, let field = problem?.field { focus = field }
        }
        .sheet(item: $asked, onDismiss: answered) { question in
            TrustSheet(question: question) {
                app.trust.trust(question)
                declined = nil
            }
        }
        .onChange(of: address) { edited() }
        .onChange(of: username) { edited() }
        .onChange(of: password) { edited() }
    }

    // MARK: Parts

    private var fields: some View {
        Section {
            field("Server", .address) {
                TextField("Server", text: $address, prompt: Text("192.168.1.5:8096"))
                    .textContentType(.URL)
                    .keyboardType(.URL)
                    .submitLabel(.next)
                    .onSubmit { focus = .username }
            }
            field("Username", .username) {
                TextField("Username", text: $username, prompt: Text("Your username"))
                    .textContentType(.username)
                    .submitLabel(.next)
                    .onSubmit { focus = .password }
            }
            field("Password", .password) {
                HStack(spacing: 8) {
                    Group {
                        if showsPassword {
                            TextField("Password", text: $password, prompt: Text("Your password"))
                        } else {
                            SecureField("Password", text: $password, prompt: Text("Your password"))
                        }
                    }
                    .textContentType(.password)
                    .submitLabel(.go)
                    .onSubmit(signIn)
                    Button(showsPassword ? "Hide Password" : "Show Password", systemImage: showsPassword ? "eye.slash" : "eye") {
                        showsPassword.toggle()
                        focus = .password
                    }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    .tint(.secondary)
                }
            }
        } footer: {
            if let problem {
                Label(problem.message, systemImage: "exclamationmark.circle.fill").foregroundStyle(Theme.danger)
            } else {
                Text("The address you open Jellyfin at, and the account you use there.")
            }
        }
        .autocorrectionDisabled()
        .textInputAutocapitalization(.never)
        .disabled(busy)
    }

    private func field(_ label: String, _ id: SignInField, @ViewBuilder input: () -> some View) -> some View {
        let layout = textSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(HStackLayout(spacing: 12))
        return layout {
            Text(label)
                .foregroundStyle(problem?.field == id ? Theme.danger : Color.primary)
                .frame(width: textSize.isAccessibilitySize ? nil : labels, alignment: .leading)
                .accessibilityHidden(true)
            input().focused($focus, equals: id)
        }
        .contentShape(.rect)
        .onTapGesture { focus = id }
    }

    private var actions: some View {
        Section {
            VStack(spacing: 12) {
                Button(action: signIn) { WaitingLabel(title: "Sign In", meanwhile: "Signing In…", waits: busy && !asksForCode) }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(busy && asksForCode)
                Button { quickConnect() } label: { WaitingLabel(title: "Use Quick Connect", meanwhile: "Asking for a Code…", waits: busy && asksForCode) }
                    .buttonStyle(SecondaryButtonStyle())
                    .disabled(busy && !asksForCode)
                if busy {
                    Button("Cancel", action: cancel).buttonStyle(.borderless).frame(minHeight: 44)
                }
            }
            .listRowInsets(EdgeInsets())
            .listRowBackground(Color.clear)
        } footer: {
            Group {
                if busy {
                    Text("Contacting \(address.trimmingCharacters(in: .whitespaces))…")
                        .lineLimit(2)
                        .opacity(slow ? 1 : 0)
                        .accessibilityHidden(!slow)
                } else {
                    Text("Quick Connect signs you in without a password, with a code you approve in Jellyfin.")
                }
            }
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity)
        }
    }

    // MARK: Signing in

    private func edited() {
        if problem != nil, !busy { problem = nil }
    }

    private func signIn() {
        asksForCode = false
        run { try await $0.signIn(address: address, username: username, password: password) }
    }

    /// Needs only the address. Also asks for a new code once one has expired.
    private func quickConnect() {
        asksForCode = true
        run { rust in
            let (steps, listener) = AsyncStream.makeStream(of: QuickCode.Step.self)
            let id = attempt
            let hearing = Task {
                for await step in steps where attempt == id { code = QuickCode(step, after: code) }
            }
            defer { hearing.cancel() }
            return try await rust.quickConnect(address: address, listener: QuickCode.Listener(steps: listener))
        }
    }

    private func run(_ work: @escaping (Kuragari) async throws -> SignedIn) {
        guard !busy, let rust = app.rust else { return }
        problem = nil
        slow = false
        focus = nil
        let id = UUID()
        attempt = id
        Task {
            try? await Task.sleep(for: .milliseconds(600))
            if attempt == id { slow = true }
        }
        Task {
            do {
                app.signedIn(try await work(rust))
            } catch {
                // A cancelled one can take a while to end: leave the next alone.
                guard attempt == id else { return }
                attempt = nil
                if case KuragariError.CodeExpired = error, code != nil {
                    code?.state = .expired
                } else {
                    code = nil
                    show(error)
                }
            }
        }
    }

    /// The sheet about its certificate is gone: signs in once more, or says why not.
    private func answered() {
        if let declined { problem = declined } else if asksForCode { quickConnect() } else { signIn() }
        declined = nil
    }

    private func show(_ error: any Error) {
        if case let KuragariError.Untrusted(message, question) = error {
            (declined, asked) = (Problem(message: message, field: .address), question)
        } else if case let KuragariError.SignIn(message, field) = error {
            problem = Problem(message: message, field: field)
        } else {
            problem = Problem(message: app.failure(error, asked: app.session) ?? "Couldn't sign in. Check the address and try again.", field: nil)
        }
    }

    /// If it's too late, the account is signed in and Home is about to open.
    private func cancel() {
        // An expired code has nothing under way.
        if !busy || app.rust?.cancelSignIn() == true { (attempt, code) = (nil, nil) }
    }
}
