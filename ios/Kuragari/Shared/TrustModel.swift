import KuragariKit
import Observation
import SwiftUI

/// Servers whose certificate only the user trusts. What is asked and saved is on
/// the Rust side; here is what shows of it, and iOS's own connections.
@Observable
final class TrustModel {
    private(set) var jellyfin: ServerTrust?
    private(set) var seerr: ServerTrust?
    /// A server in use has another certificate than the user trusts.
    var asked: TrustQuestion?
    /// Both servers can have a new one, and none comes while something is open over the pages.
    @ObservationIgnored private var waiting: [TrustQuestion] = []
    @ObservationIgnored private var asking: Task<Void, Never>?

    private let toasts: Toasts
    @ObservationIgnored private var rust: Kuragari?
    private var listening: Task<Void, Never>?
    /// The app has answers again that it couldn't get before, or none any more.
    @ObservationIgnored var moved: () -> Void = {}

    init(toasts: Toasts) { self.toasts = toasts }

    /// Only the first call does anything.
    func start(_ rust: Kuragari) {
        guard listening == nil else { return }
        self.rust = rust
        let (heard, listener) = AsyncStream.makeStream(of: TrustQuestion?.self)
        listening = Task { [weak self] in
            for await question in heard { self?.hear(question) }
        }
        rust.watchTrust(listener: Listener(heard: listener))
        read()
    }

    private func hear(_ question: TrustQuestion?) {
        read()
        // Those of servers that have a certificate again that is trusted.
        waiting.removeAll { !isRefused($0) }
        if let open = asked, !isRefused(open) { asked = nil }
        guard let question, question.id != asked?.id, !waiting.contains(where: { $0.id == question.id }) else { return }
        waiting.append(question)
        ask()
    }

    /// A sheet isn't closed for a question, as something may be half typed there,
    /// and the player isn't either: it waits until they are gone.
    private func ask() {
        guard asking == nil else { return }
        asking = Task { [weak self] in
            // Between a menu and the sheet it opens nothing is open for a moment.
            var wasFree = false
            while let self, !waiting.isEmpty {
                let isFree = asked == nil && AppModel.overPages == nil
                if isFree, wasFree {
                    // One may have been answered or left behind meanwhile.
                    waiting.removeAll { !isRefused($0) }
                    if !waiting.isEmpty { asked = waiting.removeFirst() }
                }
                wasFree = isFree
                try? await Task.sleep(for: .milliseconds(200))
            }
            self?.asking = nil
        }
    }

    private func isRefused(_ question: TrustQuestion) -> Bool {
        [false, true].contains { rust?.trustQuestion(seerr: $0)?.id == question.id }
    }

    /// What was asked was about a server that is no longer used.
    func signedOut() {
        (waiting, asked) = ([], nil)
    }

    /// Also after signing in or out, and when Seerr was connected or disconnected.
    func read() {
        guard let rust else { return }
        let new = (rust.serverTrust(seerr: false), rust.serverTrust(seerr: true))
        withAnimation(Theme.appear) { (jellyfin, seerr) = new }
    }

    func of(seerr isSeerr: Bool) -> ServerTrust? { isSeerr ? seerr : jellyfin }

    /// What to ask about a server in use, because the user wants to see it. So it
    /// doesn't come by itself as well.
    func review(seerr: Bool) -> TrustQuestion? {
        let question = rust?.trustQuestion(seerr: seerr)
        waiting.removeAll { $0.id == question?.id }
        return question
    }

    func trust(_ question: TrustQuestion) {
        guard let rust else { return }
        if !rust.trust(question: question) {
            toasts.say("Couldn't save that you trust this server, so Kuragari will ask again the next time it starts.", error: true)
        }
        asked = nil
        read()
        moved()
    }

    func stop(seerr: Bool) {
        if rust?.stopTrusting(seerr: seerr) == false {
            toasts.say("Couldn't save that you stopped trusting this server, so Kuragari will trust it again the next time it starts.", error: true)
        }
        ArtworkLoader.shared.connectAnew()
        read()
        moved()
    }

    private nonisolated final class Listener: TrustListener {
        let heard: AsyncStream<TrustQuestion?>.Continuation

        init(heard: AsyncStream<TrustQuestion?>.Continuation) { self.heard = heard }

        func changed(question: TrustQuestion?) { heard.yield(question) }
    }
}

extension TrustQuestion: @retroactive Identifiable {
    public var id: String { "\(host) \(port) \(fingerprint)" }
}

/// For connections that iOS makes itself: a certificate that the user trusts for
/// that server will do. All others are iOS's to judge.
nonisolated enum TrustedByUser {
    static func answer(_ challenge: URLAuthenticationChallenge) -> (URLSession.AuthChallengeDisposition, URLCredential?) {
        let space = challenge.protectionSpace
        guard space.authenticationMethod == NSURLAuthenticationMethodServerTrust, let trust = space.serverTrust,
              let chain = SecTrustCopyCertificateChain(trust) as? [SecCertificate], let own = chain.first,
              let port = UInt16(exactly: space.port),
              isTrustedCertificate(host: space.host, port: port, certificate: SecCertificateCopyData(own) as Data)
        else { return (.performDefaultHandling, nil) }
        return (.useCredential, URLCredential(trust: trust))
    }

    /// For a `URLSession` without a delegate of its own.
    final class Delegate: NSObject, URLSessionDelegate {
        func urlSession(_: URLSession, didReceive challenge: URLAuthenticationChallenge, completionHandler: @escaping @Sendable (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
            let (answer, credential) = TrustedByUser.answer(challenge)
            completionHandler(answer, credential)
        }
    }
}
