import Foundation
import KuragariKit
@testable import KuragariiOS
import Network
import Synchronization
import Testing

/// A server on this Mac that sends a video slowly, and from any place in it.
private nonisolated final class SlowServer: Sendable {
    static let video = Data((0 ..< 4_000_000).map { UInt8(truncatingIfNeeded: $0 &* 31 &+ $0 >> 9) })
    private static let piece = 50_000

    private let listener: NWListener
    /// Where in the video each request began, and how much was sent for all.
    private let seen = Mutex<(starts: [Int], sent: Int)>(([], 0))
    /// Without it, one that stopped can't go on.
    private let isKnown: Bool
    /// Where the first connection drops.
    private let drop: Int?

    init(isKnown: Bool = true, drop: Int? = nil) async throws {
        (self.isKnown, self.drop) = (isKnown, drop)
        listener = try NWListener(using: .tcp, on: .any)
        let ready = Gate()
        listener.stateUpdateHandler = { if case .ready = $0 { ready.open() } }
        listener.newConnectionHandler = { [weak self] connection in
            connection.start(queue: .global())
            self?.read(connection, Data())
        }
        listener.start(queue: .global())
        await ready.wait()
    }

    deinit { listener.cancel() }

    var url: String { "http://127.0.0.1:\(listener.port?.rawValue ?? 0)/video" }
    var starts: [Int] { seen.withLock { $0.starts } }
    var sent: Int { seen.withLock { $0.sent } }

    private func read(_ connection: NWConnection, _ before: Data) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { [weak self] data, _, isOver, error in
            guard let self, let data, error == nil else { return connection.cancel() }
            let request = before + data
            guard let text = String(data: request, encoding: .utf8), text.contains("\r\n\r\n") else {
                return isOver ? connection.cancel() : read(connection, request)
            }
            answer(connection, text)
        }
    }

    private func answer(_ connection: NWConnection, _ request: String) {
        let range = request.lowercased().split(separator: "\r\n").first { $0.hasPrefix("range: bytes=") }
        let start = range.flatMap { Int($0.dropFirst("range: bytes=".count).prefix { $0.isNumber }) } ?? 0
        seen.withLock { $0.starts.append(start) }
        let all = Self.video.count
        var head = ["HTTP/1.1 \(range == nil ? "200 OK" : "206 Partial Content")", "Content-Length: \(all - start)", "Connection: close"]
        if isKnown { head += ["Accept-Ranges: bytes", "ETag: \"video\"", "Last-Modified: Wed, 24 Dec 2026 12:00:00 GMT"] }
        if range != nil { head.append("Content-Range: bytes \(start)-\(all - 1)/\(all)") }
        connection.send(content: Data((head.joined(separator: "\r\n") + "\r\n\r\n").utf8), completion: .contentProcessed { [weak self] _ in
            self?.send(connection, from: start)
        })
    }

    private func send(_ connection: NWConnection, from start: Int) {
        guard start < Self.video.count else {
            return connection.send(content: nil, isComplete: true, completion: .contentProcessed { _ in connection.cancel() })
        }
        if let drop, start >= drop, starts.count == 1 { return connection.forceCancel() }
        let end = min(start + Self.piece, Self.video.count)
        connection.send(content: Self.video[start ..< end], completion: .contentProcessed { [weak self] error in
            guard error == nil else { return connection.cancel() }
            self?.seen.withLock { $0.sent += end - start }
            DispatchQueue.global().asyncAfter(deadline: .now() + .milliseconds(25)) { [weak self] in self?.send(connection, from: end) }
        })
    }
}

/// What the app does itself while it is kept awake, and iOS then goes on with.
struct HandOverTests {
    private let app = FakeServer()
    private let transfers: BackgroundTransfers
    private let folder = URL.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory)

    init() {
        // A real session of iOS's, for this test alone.
        let test = UUID().uuidString
        transfers = BackgroundTransfers(folder: folder) { name in
            name.hasPrefix("own.") ? .ephemeral : .background(withIdentifier: "\(test).\(name)")
        }
        // As Rust has it before it asks for a transfer.
        try? FileManager.default.createDirectory(at: folder.appending(path: "films"), withIntermediateDirectories: true)
        transfers.start(app)
        transfers.stayAwake()
        transfers.left()
    }

    private var part: URL { folder.appending(path: "films/m1.part") }
    private var ends: [TransferEnd] { app.told.ends.map(\.end) }

    private func begin(_ server: SlowServer, resumable: Bool = true) async throws {
        transfers.start(transfer: Transfer(
            id: "m1", url: server.url, authorization: "", part: part.path(percentEncoded: false),
            resumable: resumable, estimate: nil, notOnCellular: false
        ))
        try await eventually("some of it arrives") { server.sent > 500_000 }
    }

    private func arrives() async throws {
        // iOS decides when it begins. In a new simulator it first gets files of its own, and
        // ours waited over two minutes for that.
        try await eventually("it arrives", within: .seconds(300)) { !ends.isEmpty }
        #expect(ends == [.arrived])
        #expect(try Data(contentsOf: part) == SlowServer.video)
    }

    @Test func iOSGoesOnWhereTheAppWas() async throws {
        let server = try await SlowServer()
        try await begin(server)
        await transfers.handOver()
        try await arrives()
        #expect(server.starts.first == 0)
        // iOS may connect more than once, but never from the start.
        #expect(server.starts.count >= 2 && server.starts.dropFirst().allSatisfy { $0 > 0 })
    }

    @Test func openedAgainIOSGetsIt() async throws {
        let server = try await SlowServer()
        try await begin(server)
        transfers.opened()
        try await arrives()
        #expect(server.starts.last ?? 0 > 0)
    }

    @Test func whatWouldBeginAgainStaysWhenOpened() async throws {
        let server = try await SlowServer(isKnown: false)
        try await begin(server)
        transfers.opened()
        try await arrives()
        #expect(server.starts == [0])
    }

    @Test func aConversionBeginsAgain() async throws {
        let server = try await SlowServer(isKnown: false)
        try await begin(server, resumable: false)
        await transfers.handOver()
        try await arrives()
        #expect(server.starts.count >= 2 && server.starts.allSatisfy { $0 == 0 })
    }

    @Test func aDroppedConnectionIsTriedAgain() async throws {
        let server = try await SlowServer(drop: 1_000_000)
        try await begin(server)
        try await arrives()
        #expect(server.starts.last ?? 0 > 0)
    }

    @Test func aStopWhileItMovesIsKept() async throws {
        let server = try await SlowServer()
        try await begin(server)
        async let moved: Void = transfers.handOver()
        transfers.stop(id: "m1")
        await moved
        try await eventually("it stops") { !ends.isEmpty }
        try await always("nothing more is said", for: .seconds(1)) { ends == [.stopped] }
    }

    @Test func inFrontIOSDoesIt() async throws {
        let server = try await SlowServer()
        transfers.opened()
        try await begin(server)
        await transfers.handOver()
        try await arrives()
        #expect(server.starts == [0])
    }
}
