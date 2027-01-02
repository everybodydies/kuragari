import KuragariKit
import SwiftUI

/// "Trust This Server?": what the iPhone found wrong with a server's certificate,
/// and the certificate's fingerprint to compare. Trusting it is red if there was another
/// one before, as that can be somebody else's server.
struct TrustSheet: View {
    let question: TrustQuestion
    let trust: () -> Void

    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var textSize
    @State private var isScrolled = false

    /// The two to compare are what counts once it changed.
    private var facts: [TrustFact] {
        question.isChanged ? question.facts.filter { $0.isPrint || $0.name == "Server" } : question.facts
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    VStack(spacing: 8) {
                        Text(question.title)
                            .font(.title2.bold())
                            .accessibilityAddTraits(.isHeader)
                        // An address must not get a hyphen that isn't its own.
                        Text(question.text.breakable).accessibilityLabel(question.text)
                    }
                    .foregroundStyle(Theme.text)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: .infinity)
                    .listRowInsets(EdgeInsets(top: 0, leading: 8, bottom: 0, trailing: 8))
                    .listRowBackground(Color.clear)
                }
                Section {
                    ForEach(facts, id: \.name) { fact in
                        if fact.isPrint {
                            FingerprintRow(fact.name.titleCased, print: fact.value, stands: question.isChanged && !fact.isOld)
                        } else {
                            FactRow(fact.name.titleCased, value: fact.value)
                        }
                    }
                } footer: {
                    Text(question.note)
                }
            }
            .listStyle(.insetGrouped)
            .scrollContentBackground(.hidden)
            .background(Theme.background)
            .contentMargins(.top, 0, for: .scrollContent)
            .onScrollGeometryChange(for: Bool.self) { $0.contentOffset.y + $0.contentInsets.top > 1 } action: { isScrolled = $1 }
            .barGround(stays: isScrolled)
            .safeAreaInset(edge: .bottom) {
                answer
                    .padding(.horizontal, 20)
                    .padding(.vertical, 12)
                    .frame(maxWidth: 560)
                    .frame(maxWidth: .infinity)
                    .background(Theme.background)
            }
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { CloseButton { dismiss() } }
            }
            .dynamicTypeSize(textSize)
        }
        .presentationBackground(Theme.background)
        .tint(Theme.accent)
    }

    @ViewBuilder private var answer: some View {
        if question.isChanged {
            Button(question.yes.titleCased, role: .destructive, action: accept).buttonStyle(SecondaryButtonStyle())
        } else {
            Button(question.yes.titleCased, action: accept).buttonStyle(PrimaryButtonStyle())
        }
    }

    private func accept() {
        trust()
        dismiss()
    }
}

/// A name with its value beside it, or under it if that is long.
struct FactRow: View {
    private let name: String
    private let value: String

    init(_ name: String, value: String) { (self.name, self.value) = (name, value) }

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) {
                Text(name).foregroundStyle(Theme.text)
                Spacer(minLength: 0)
                Text(value).foregroundStyle(Theme.secondary)
            }
            .lineLimit(1)
            VStack(alignment: .leading, spacing: 2) {
                Text(name).foregroundStyle(Theme.text)
                Text(value.breakable).foregroundStyle(Theme.secondary)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(name)
        .accessibilityValue(value)
    }
}

/// A certificate's fingerprint in four lines, to compare with another one.
struct FingerprintRow: View {
    private let name: String
    private let print: String
    private let stands: Bool

    /// `stands`: brighter than the one it is compared with.
    init(_ name: String, print: String, stands: Bool = false) { (self.name, self.print, self.stands) = (name, print, stands) }

    private var lines: String {
        let pairs = print.split(separator: ":")
        return stride(from: 0, to: pairs.count, by: 8).map { pairs[$0 ..< min($0 + 8, pairs.count)].joined(separator: ":") }.joined(separator: "\n")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            // Without this the fingerprint, which can shrink, leaves it one line.
            Text(name).foregroundStyle(Theme.text)
                .fixedSize(horizontal: false, vertical: true)
            Text(lines)
                .font(.subheadline.monospaced())
                .lineSpacing(3)
                // Eight pairs have to stay in one line, also in large text.
                .lineLimit(4)
                .minimumScaleFactor(0.4)
                .foregroundStyle(stands ? Theme.text : Theme.secondary)
                .textSelection(.enabled)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(name)
        .accessibilityValue(Text(print).speechSpellsOutCharacters())
    }
}

/// In Settings, under a server: the certificate that only the user trusts, and the
/// way to take that back. Or that the one it has now isn't trusted.
struct TrustSection: View {
    let seerr: Bool
    /// As the words call it.
    let server: String

    @Environment(AppModel.self) private var app
    @State private var asked: TrustQuestion?
    @State private var asksToStop = false

    var body: some View {
        if let trust = app.trust.of(seerr: seerr), trust.isRefused || !trust.since.isEmpty {
            if trust.isRefused {
                Section {
                    Label {
                        Text(trust.since.isEmpty ? "The certificate isn't trusted" : "The certificate has changed").foregroundStyle(Theme.text)
                    } icon: {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Theme.warning)
                    }
                    Button("Review") { asked = app.trust.review(seerr: seerr) }
                        .sheet(item: $asked) { question in
                            TrustSheet(question: question) { app.trust.trust(question) }
                                // The server has a certificate again that is trusted.
                                .onChange(of: app.trust.of(seerr: seerr)?.isRefused) { _, isRefused in
                                    if isRefused != true { asked = nil }
                                }
                        }
                } footer: {
                    Text("Kuragari doesn't connect to \(server) until you trust the one it has now.")
                }
            } else {
                Section {
                    FactRow("Trusted Certificate", value: trust.since)
                    FingerprintRow("Fingerprint (SHA-256)", print: trust.fingerprint)
                    Button("Stop Trusting", role: .destructive) { asksToStop = true }
                        .foregroundStyle(Theme.danger)
                        .confirmationDialog("Stop trusting this certificate?", isPresented: $asksToStop, titleVisibility: .visible) {
                            Button("Stop Trusting", role: .destructive) { app.trust.stop(seerr: seerr) }
                        }
                } footer: {
                    Text("You trusted this server's own certificate. If you stop, Kuragari can't connect to \(server) until you trust it again. You stay signed in.")
                }
            }
        }
    }
}
