import KuragariKit
import SwiftUI

/// A Quick Connect code while someone enters it in another Jellyfin app.
struct QuickCode: Equatable {
    enum State { case waiting, approved, expired }

    let code: String
    let until: Date
    var state = State.waiting

    nonisolated enum Step: Sendable {
        case code(String, seconds: UInt32)
        case approved
    }

    /// `nil` when nothing was given that could be approved.
    init?(_ step: Step, after before: QuickCode?) {
        switch step {
        case let .code(code, seconds):
            self.code = code
            until = .now.addingTimeInterval(TimeInterval(seconds))
        case .approved:
            guard let before else { return nil }
            self = before
            state = .approved
        }
    }

    /// Hears the Rust side on its threads and passes it on in order.
    nonisolated final class Listener: QuickConnectListener {
        let steps: AsyncStream<Step>.Continuation

        init(steps: AsyncStream<Step>.Continuation) { self.steps = steps }

        func code(code: String, seconds: UInt32) { steps.yield(.code(code, seconds: seconds)) }
        func approved() { steps.yield(.approved) }
    }
}

struct QuickCodeView: View {
    let code: QuickCode
    /// A new one is asked for.
    let renews: Bool
    let renew: () -> Void
    let cancel: () -> Void

    private var expired: Bool { code.state == .expired }

    var body: some View {
        Section {
            ApprovalCode(code: code.code, until: code.until, expired: expired)
                .padding(.vertical, 8)
                .onChange(of: code.state) { AccessibilityNotification.Announcement(expired ? "Code expired" : next).post() }
                .sensoryFeedback(.success, trigger: code.state) { _, new in new == .approved }
        } header: {
            Text("Open Jellyfin where you're already signed in, choose Quick Connect in the user menu and enter this code.")
                .font(.body)
                .foregroundStyle(Theme.text)
                .textCase(nil)
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
                .padding(.bottom, 8)
        } footer: {
            Text(next)
                .foregroundStyle(code.state == .approved ? Color.green : Color.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
        }
        Section {
            VStack(spacing: 12) {
                if expired {
                    Button(action: renew) {
                        HStack(spacing: 10) {
                            if renews { ProgressView() }
                            Text("Get a New Code")
                        }
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(renews)
                }
                Button("Cancel", role: .cancel, action: cancel).buttonStyle(SecondaryButtonStyle())
            }
            .listRowInsets(EdgeInsets())
            .listRowBackground(Color.clear)
        }
    }

    private var next: String {
        switch code.state {
        case .waiting: "Kuragari signs in by itself once you approve it."
        case .approved: "Approved. Signing in…"
        case .expired: "Codes work for 10 minutes. Get a new one to try again."
        }
    }
}
