import Foundation
import KuragariKit
@testable import KuragariiOS
import Synchronization
import Testing

/// Answers in place of a server. What it does is the end of the address:
/// "video", "missing", "endless", or an error as "<domain>/<code>".
private nonisolated class Wire: URLProtocol {
    /// The addresses each of the two sessions asked for.
    static let asked = Mutex<[String: [URL]]>([:])
    class var session: String { "" }

    override class func canInit(with _: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        guard let url = request.url else { return }
        Self.asked.withLock { $0[Self.session, default: []].append(url) }
        switch url.lastPathComponent {
        case "video": answer(200, "the video", at: url)
        case "missing": answer(404, "<h1>Not found</h1>", at: url)
        case "endless": break
        default:
            let domain = url.deletingLastPathComponent().lastPathComponent
            client?.urlProtocol(self, didFailWithError: NSError(domain: domain, code: Int(url.lastPathComponent) ?? 0))
        }
    }

    private func answer(_ status: Int, _ body: String, at url: URL) {
        guard let response = HTTPURLResponse(url: url, statusCode: status, httpVersion: nil, headerFields: nil) else { return }
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: Data(body.utf8))
        client?.urlProtocolDidFinishLoading(self)
    }

    override func stopLoading() {}
}

private nonisolated final class WifiWire: Wire {
    override class var session: String { "wifi" }
}

private nonisolated final class AnyWire: Wire {
    override class var session: String { "any" }
}

struct TransferTests {
    private let server = FakeServer()
    private let transfers: BackgroundTransfers
    private let folder = URL.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory)
    private let made = Made()

    /// The settings the two sessions got.
    private nonisolated final class Made: Sendable {
        let settings = Mutex<[String: URLSessionConfiguration]>([:])
    }

    init() {
        transfers = BackgroundTransfers(folder: folder) { [made] name in
            let settings = URLSessionConfiguration.ephemeral
            let wifi = name.hasSuffix("wifi")
            settings.protocolClasses = [wifi ? WifiWire.self : AnyWire.self]
            made.settings.withLock { $0[wifi ? "wifi" : "any"] = settings }
            return settings
        }
        transfers.start(server)
    }

    private var part: URL { folder.appending(path: "films/m1.part") }

    private func begin(_ what: String, notOnCellular: Bool = true) throws -> URL {
        let address = "http://server.test/\(UUID().uuidString)/\(what)"
        transfers.start(transfer: Transfer(
            id: "m1", url: address, authorization: "", part: part.path(percentEncoded: false),
            resumable: true, estimate: nil, notOnCellular: notOnCellular
        ))
        return try #require(URL(string: address))
    }

    private var ends: [TransferEnd] { server.told.ends.map(\.end) }

    @Test func aVideoThatArrivedIsPutInItsPlace() async throws {
        _ = try begin("video")
        try await eventually("it ends") { !ends.isEmpty }
        #expect(ends == [.arrived])
        #expect(try String(contentsOf: part, encoding: .utf8) == "the video")
    }

    @Test func anErrorPageIsNotKeptAsAVideo() async throws {
        _ = try begin("missing")
        try await eventually("it ends") { !ends.isEmpty }
        #expect(ends == [.refused(status: 404)])
        #expect(!FileManager.default.fileExists(atPath: part.path(percentEncoded: false)))
    }

    @Test func aVideoDeletedMeanwhileLeavesNoFile() async throws {
        server.answer { $0.wantsFile = false }
        _ = try begin("video")
        try await eventually("it ends") { !ends.isEmpty }
        try await eventually("its file goes") { !FileManager.default.fileExists(atPath: part.path(percentEncoded: false)) }
    }

    @Test(arguments: [
        (NSURLErrorDomain, NSURLErrorNetworkConnectionLost),
        (NSURLErrorDomain, NSURLErrorTimedOut),
        (NSURLErrorDomain, NSURLErrorNotConnectedToInternet),
        (NSPOSIXErrorDomain, Int(ECONNRESET)),
    ])
    func aBrokenConnectionIsTriedAgainLater(domain: String, code: Int) async throws {
        _ = try begin("\(domain)/\(code)")
        try await eventually("it ends") { !ends.isEmpty }
        #expect(ends == [.lost])
    }

    @Test(arguments: [
        (NSPOSIXErrorDomain, Int(ENOSPC)),
        (NSCocoaErrorDomain, NSFileWriteOutOfSpaceError),
    ])
    func aFullIPhoneIsSaid(domain: String, code: Int) async throws {
        _ = try begin("\(domain)/\(code)")
        try await eventually("it ends") { !ends.isEmpty }
        #expect(ends == [.full])
    }

    @Test(arguments: [
        (NSPOSIXErrorDomain, Int(EACCES)),
        (NSCocoaErrorDomain, NSFileWriteNoPermissionError),
        (NSURLErrorDomain, NSURLErrorCannotWriteToFile),
    ])
    func aFileThatCantBeWrittenIsNotTakenForABrokenConnection(domain: String, code: Int) async throws {
        _ = try begin("\(domain)/\(code)")
        try await eventually("it ends") { !ends.isEmpty }
        #expect(ends.count == 1)
        guard case .notSaved = ends.first else {
            Issue.record("said \(ends)")
            return
        }
    }

    @Test func aStopIsAnsweredOnce() async throws {
        let url = try begin("endless")
        try await eventually("it runs") { Wire.asked.withLock { $0["wifi"]?.contains(url) == true } }
        transfers.stop(id: "m1")
        try await eventually("it stops") { !ends.isEmpty }
        // iOS says that it ended, too.
        try await always("nothing more is said", for: .milliseconds(500)) { ends == [.stopped] }
    }

    @Test func aStopIsAnsweredThoughNothingRuns() async throws {
        await transfers.settled()
        transfers.stop(id: "m1")
        try await eventually("it is answered") { ends == [.stopped] }
    }

    @Test(arguments: [true, false])
    func notOnCellularIsKeptTo(notOnCellular: Bool) async throws {
        let url = try begin("video", notOnCellular: notOnCellular)
        try await eventually("it ends") { !ends.isEmpty }
        let name = notOnCellular ? "wifi" : "any"
        #expect(Wire.asked.withLock { $0[name]?.contains(url) == true })
        let settings = try #require(made.settings.withLock { $0[name] })
        #expect(settings.allowsCellularAccess == !notOnCellular)
        // Another phone's hotspot.
        #expect(settings.allowsExpensiveNetworkAccess == !notOnCellular)
    }
}
