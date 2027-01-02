import Foundation
import KuragariKit

/// Gets the videos through iOS, which goes on while the app is closed.
///
/// What starts in the background waits until iOS finds the time for it, unless
/// the app does it itself. It may do so while `WaitingDownloads` keeps it
/// awake; when that ends, iOS gets those transfers.
///
/// Of each kind, one session has the rule "not over cellular" and one hasn't:
/// what iOS keeps of a stopped transfer holds that transfer's own settings, but
/// not its session's. Everything here runs on `queue`, one thing at a time.
nonisolated final class BackgroundTransfers: NSObject, Transfers, @unchecked Sendable {
    /// Where the downloads are. iOS moves it, so tasks keep paths inside it.
    private let folder: URL
    /// What a session of this name starts from.
    private let settings: @Sendable (String) -> URLSessionConfiguration
    private let queue = OperationQueue()
    /// iOS's two, then the app's own two. The first of each isn't for cellular.
    private var sessions: [URLSession] = []
    private var rust: Kuragari?
    /// When Rust last heard how far a task is.
    private var told: [Running: ContinuousClock.Instant] = [:]
    /// Those that got something new since they began.
    private var moved: Set<String> = []
    /// Asked to stop, and it isn't known yet what's needed to go on.
    private var stopping: Set<String> = []
    /// Rust asked these to stop since they began.
    private var unwanted: Set<String> = []
    /// What the app's own sessions got, so that iOS can take it over.
    private var own: [String: Transfer] = [:]
    /// On their way from the app to iOS.
    private var moving: Set<String> = []
    private var isInFront = false
    /// The app stays awake, also when it is left.
    private var staysAwake = false
    /// Tells iOS that the app is done with what it was woken for.
    private var handlers: [String: @MainActor () -> Void] = [:]
    /// Sessions that had said everything before their handler came.
    private var finished: Set<String> = []

    /// A task, as its number is only its session's.
    private struct Running: Hashable {
        let session: ObjectIdentifier
        let task: Int

        init(_ session: URLSession, _ task: URLSessionTask) { (self.session, self.task) = (ObjectIdentifier(session), task.taskIdentifier) }
    }

    private static let wifiOnly = "dev.kuragari.downloads.wifi"
    private static let anywhere = "dev.kuragari.downloads.any"
    private static let ownWifiOnly = "own.wifi"
    private static let ownAnywhere = "own.any"
    private static let tellEvery = Duration.milliseconds(500)
    private static let patience: TimeInterval = 10 * 60
    private static let moveWait = Duration.seconds(5)

    /// `settings`: the tests have sessions that go on only while they run.
    init(
        folder: URL,
        settings: @escaping @Sendable (String) -> URLSessionConfiguration = { $0.hasPrefix("own.") ? .default : .background(withIdentifier: $0) }
    ) {
        self.folder = folder
        self.settings = settings
        queue.maxConcurrentOperationCount = 1
        super.init()
    }

    /// Takes up what went on without the app and tells `rust` of it.
    func start(_ rust: Kuragari) {
        queue.addOperation { [self] in
            guard sessions.isEmpty else { return }
            self.rust = rust
            sessions = [Self.wifiOnly, Self.anywhere, Self.ownWifiOnly, Self.ownAnywhere].map(session)
            let (first, second) = (sessions[0], sessions[1])
            Task {
                let tasks = await first.allTasks + second.allTasks
                queue.addOperation {
                    // Those that ended and said so here have no note any more.
                    rust.transfersFound(ids: tasks.compactMap { Note($0)?.id })
                }
            }
        }
    }

    private func session(_ name: String) -> URLSession {
        let settings = settings(name)
        let cellular = name == Self.anywhere || name == Self.ownAnywhere
        settings.allowsCellularAccess = cellular
        // Another phone's hotspot is cellular too.
        settings.allowsExpensiveNetworkAccess = cellular
        // iOS's own wait and try again by themselves. A server can take a while
        // to convert.
        settings.waitsForConnectivity = true
        if name == Self.ownWifiOnly || name == Self.ownAnywhere { settings.timeoutIntervalForRequest = Self.patience }
        settings.sessionSendsLaunchEvents = true
        settings.isDiscretionary = false
        // Rust hands over no more than Settings says, 4 at most.
        settings.httpMaximumConnectionsPerHost = 4
        settings.urlCache = nil
        settings.httpCookieStorage = nil
        return URLSession(configuration: settings, delegate: self, delegateQueue: queue)
    }

    /// iOS woke the app for the session `name`. `done` is called once all it
    /// has to say is dealt with.
    func woken(for name: String, done: @escaping @MainActor () -> Void) {
        queue.addOperation { [self] in
            handlers[name] = done
            if finished.remove(name) != nil { answer(name) }
        }
    }

    /// The app is on screen: a session that ended before that has nobody
    /// waiting for it.
    func opened() {
        queue.addOperation { (self.finished, self.isInFront) = ([], true) }
        // iOS begins at once what it gets now, and goes on if the app is closed
        // by hand or ends.
        Task { await moveOwn { Self.losesNothing($0) } }
    }

    func left() {
        queue.addOperation { self.isInFront = false }
    }

    /// What starts from now on connects anew: the user no longer trusts a server.
    /// Rust stops what is running.
    func connectAnew() {
        queue.addOperation { for session in self.sessions { session.flush {} } }
    }

    /// The app stays awake: until `handOver`, it does itself what starts in the
    /// background.
    func stayAwake() {
        queue.addOperation { self.staysAwake = true }
    }

    /// The app may be put to sleep: iOS goes on with what the app was doing.
    /// Returns once iOS has it.
    func handOver() async {
        await queued { self.staysAwake = false }
        await moveOwn { _ in true }
        // Those that `opened` moves may still be on their way.
        let end = ContinuousClock.now + Self.moveWait
        while await queued({ !self.moving.isEmpty }), ContinuousClock.now < end { try? await Task.sleep(for: .milliseconds(50)) }
    }

    /// Gives iOS those of the app's own transfers that `picked` says yes to.
    private func moveOwn(_ picked: @escaping @Sendable (URLSessionDownloadTask) -> Bool) async {
        var tasks: [URLSessionDownloadTask] = []
        for session in await queued({ self.sessions.dropFirst(2) }) {
            tasks += await session.allTasks.compactMap { $0 as? URLSessionDownloadTask }
        }
        let going = await queued { [self, tasks] in tasks.filter { picked($0) && mayMove($0) } }
        await withTaskGroup(of: Void.self) { group in
            for task in going {
                group.addTask { [self] in
                    let kept = await task.cancelByProducingResumeData()
                    await queued { self.move(task, kept) }
                }
            }
        }
    }

    /// It can go on where it is: the server sends parts of the file, and said
    /// how to tell that it is still the same.
    private static func losesNothing(_ task: URLSessionDownloadTask) -> Bool {
        guard Note(task)?.resumable == true, let response = task.response as? HTTPURLResponse else { return false }
        let sendsParts = response.statusCode == 206 || response.value(forHTTPHeaderField: "Accept-Ranges")?.lowercased() == "bytes"
        let tag = response.value(forHTTPHeaderField: "ETag").map { !$0.hasPrefix("W/") } ?? false
        return sendsParts && (tag || response.value(forHTTPHeaderField: "Last-Modified") != nil)
    }

    private func mayMove(_ task: URLSessionDownloadTask) -> Bool {
        guard let id = Note(task)?.id, own[id] != nil, !unwanted.contains(id), !moving.contains(id) else { return false }
        moving.insert(id)
        return true
    }

    private func move(_ task: URLSessionDownloadTask, _ kept: Data?) {
        // Not if it ended just then.
        guard let note = Note(task), moving.remove(note.id) != nil else { return }
        task.taskDescription = nil
        keep(kept, for: note)
        let transfer = own.removeValue(forKey: note.id)
        if stopping.remove(note.id) == nil, let transfer { begin(transfer) } else {
            _ = rust?.transferEnded(id: note.id, end: .stopped)
        }
    }

    // MARK: Transfers

    func start(transfer: Transfer) {
        queue.addOperation { self.begin(transfer) }
    }

    private func begin(_ transfer: Transfer) {
        guard let url = URL(string: transfer.url), sessions.count == 4 else {
            _ = rust?.transferEnded(id: transfer.id, end: .lost)
            return
        }
        unwanted.remove(transfer.id)
        let isOwn = staysAwake && !isInFront
        own[transfer.id] = isOwn ? transfer : nil
        let session = sessions[(isOwn ? 2 : 0) + (transfer.notOnCellular ? 0 : 1)]
        let part = URL(filePath: transfer.part)
        let task: URLSessionDownloadTask
        let kept = transfer.resumable ? Kept.at(part).flatMap { $0.server == Self.server(url) ? $0.data : nil } : nil
        if let kept {
            task = session.downloadTask(withResumeData: kept)
        } else {
            var request = URLRequest(url: url)
            request.setValue(transfer.authorization, forHTTPHeaderField: "Authorization")
            task = session.downloadTask(with: request)
            if let size = transfer.estimate { task.countOfBytesClientExpectsToReceive = Int64(clamping: size) }
        }
        task.taskDescription = Note(
            id: transfer.id, part: inside(part), resumable: transfer.resumable, resumed: kept != nil, server: Self.server(url)
        ).text
        task.resume()
    }

    func freeSpace() -> UInt64? {
        Self.freeSpace(in: folder)
    }

    /// With what iOS clears by itself when a download needs it.
    static func freeSpace(in folder: URL) -> UInt64? {
        var folder = folder
        // What it said before stays with the URL.
        folder.removeAllCachedResourceValues()
        let values = try? folder.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
        return values?.volumeAvailableCapacityForImportantUsage.map { UInt64(max($0, 0)) }
    }

    func stop(id: String) {
        queue.addOperation { [self] in
            // `move` answers.
            if moving.contains(id) {
                stopping.insert(id)
                return
            }
            unwanted.insert(id)
            let sessions = sessions
            Task {
                var found = false
                for session in sessions {
                    for case let task as URLSessionDownloadTask in await session.allTasks where Note(task)?.id == id && task.state != .completed {
                        found = true
                        halt(task, id: id)
                    }
                }
                if !found { queue.addOperation { _ = self.rust?.transferEnded(id: id, end: .stopped) } }
            }
        }
    }

    private func halt(_ task: URLSessionDownloadTask, id: String) {
        queue.addOperation { [self] in
            // It may have ended just now.
            guard Note(task) != nil else { return }
            stopping.insert(id)
            task.cancel(byProducingResumeData: { [self] kept in
                queue.addOperation { [self] in
                    // Not if it arrived just then.
                    guard stopping.remove(id) != nil, let note = Note(task) else { return }
                    // iOS also says that it ended, before this or after.
                    task.taskDescription = nil
                    keep(kept, for: note)
                    _ = rust?.transferEnded(id: id, end: .stopped)
                }
            })
        }
    }

    /// Puts what's needed to go on at the transfer's part, or clears that. A
    /// transfer that got nothing new, as it waited for Wi-Fi, leaves what it
    /// began with.
    private func keep(_ data: Data?, for note: Note) {
        let part = folder.appending(path: note.part)
        if note.resumable, let data {
            // Without its folder it was deleted, and nobody would clear this up.
            try? PropertyListEncoder().encode(Kept(server: note.server, data: data)).write(to: part, options: .atomic)
        } else if !note.resumable || moved.contains(note.id) {
            try? FileManager.default.removeItem(at: part)
        }
        moved.remove(note.id)
    }

    /// Returns once iOS has all that was started so far.
    func settled() async { await queued {} }

    private func queued<T: Sendable>(_ read: @escaping @Sendable () -> T) async -> T {
        await withCheckedContinuation { answer in queue.addOperation { answer.resume(returning: read()) } }
    }

    private func inside(_ file: URL) -> String {
        let (path, root) = (file.path(percentEncoded: false), folder.path(percentEncoded: false))
        let base = root.hasSuffix("/") ? root : root + "/"
        return path.hasPrefix(base) ? String(path.dropFirst(base.count)) : path
    }

    private static func server(_ url: URL) -> String {
        [url.scheme, url.host(), url.port.map(String.init)].compactMap(\.self).joined(separator: " ")
    }

    /// What's needed to go on with a stopped transfer. iOS asks the address it
    /// began with, so after signing in at another one it's of no use.
    private struct Kept: Codable {
        let server: String
        let data: Data

        static func at(_ part: URL) -> Kept? {
            (try? Data(contentsOf: part)).flatMap { try? PropertyListDecoder().decode(Kept.self, from: $0) }
        }
    }

    /// What a task is about, as iOS keeps it with the task.
    private struct Note: Codable {
        let id: String
        let part: String
        let resumable: Bool
        /// It goes on with one that was stopped.
        let resumed: Bool
        let server: String

        init(id: String, part: String, resumable: Bool, resumed: Bool, server: String) {
            (self.id, self.part, self.resumable, self.resumed, self.server) = (id, part, resumable, resumed, server)
        }

        init?(_ task: URLSessionTask) {
            guard let text = task.taskDescription,
                  let note = try? JSONDecoder().decode(Note.self, from: Data(text.utf8)) else { return nil }
            self = note
        }

        var text: String? { (try? JSONEncoder().encode(self)).map { String(decoding: $0, as: UTF8.self) } }
    }
}

extension BackgroundTransfers: URLSessionDownloadDelegate {
    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didWriteData _: Int64, totalBytesWritten written: Int64, totalBytesExpectedToWrite total: Int64) {
        // Before its note, as this comes many times a second.
        let (now, running) = (ContinuousClock.now, Running(session, downloadTask))
        if let last = told[running], now - last < Self.tellEvery { return }
        guard let note = Note(downloadTask) else { return }
        moved.insert(note.id)
        told[running] = now
        rust?.transferProgress(id: note.id, bytes: UInt64(max(written, 0)), total: total > 0 ? UInt64(total) : nil)
    }

    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didFinishDownloadingTo file: URL) {
        if let name = session.configuration.identifier { finished.remove(name) }
        guard let note = Note(downloadTask) else { return }
        // It's over: a stop that comes now has nothing to do.
        downloadTask.taskDescription = nil
        moved.remove(note.id)
        stopping.remove(note.id)
        moving.remove(note.id)
        own[note.id] = nil
        // An error page is "downloaded" like a video.
        if let status = (downloadTask.response as? HTTPURLResponse)?.statusCode, !(200 ..< 300).contains(status) {
            _ = rust?.transferEnded(id: note.id, end: .refused(status: UInt16(clamping: status)))
            return
        }
        // iOS deletes it as soon as this returns.
        let part = folder.appending(path: note.part)
        do {
            try FileManager.default.createDirectory(at: part.deletingLastPathComponent(), withIntermediateDirectories: true)
            try? FileManager.default.removeItem(at: part)
            try FileManager.default.moveItem(at: file, to: part)
            dropOthers(of: note.id)
            // Deleted before iOS heard of it: nothing else would remove it.
            if rust?.transferEnded(id: note.id, end: .arrived) == false { try? FileManager.default.removeItem(at: part) }
        } catch {
            _ = rust?.transferEnded(id: note.id, end: Self.end(error as NSError))
        }
    }

    /// One that ended without the app may only say so once it was begun again.
    private func dropOthers(of id: String) {
        for session in sessions {
            session.getAllTasks { tasks in
                self.queue.addOperation {
                    for task in tasks where Note(task)?.id == id {
                        task.taskDescription = nil
                        task.cancel()
                    }
                }
            }
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?) {
        if let name = session.configuration.identifier { finished.remove(name) }
        // This comes last for every task, also one that arrived or was stopped.
        told[Running(session, task)] = nil
        // Who asked it to stop hears of that on its own.
        guard let error = error as NSError?, let note = Note(task), !stopping.contains(note.id) else { return }
        // Who moves it, too. But it may have broken off before that.
        if moving.contains(note.id), error.code == NSURLErrorCancelled { return }
        moving.remove(note.id)
        let transfer = own.removeValue(forKey: note.id)
        task.taskDescription = nil
        let kept = error.userInfo[NSURLSessionDownloadTaskResumeData] as? Data
        // iOS lost the file that what was kept belongs to. Rust knows this
        // answer: once more from the start.
        let lost = note.resumed && kept == nil && !moved.contains(note.id) && Self.isMissingFile(error)
        let gotMore = moved.contains(note.id)
        keep(kept, for: note)
        let end = lost ? .refused(status: 416) : Self.end(error)
        // iOS's own go on by themselves once there is a connection. So do
        // these, as long as each try gets further. Rust sees to the others.
        if let transfer, end == .lost, gotMore, note.resumable, kept != nil, !unwanted.contains(note.id) {
            return begin(transfer)
        }
        _ = rust?.transferEnded(id: note.id, end: end)
    }

    private static func isMissingFile(_ error: NSError) -> Bool {
        switch error.domain {
        case NSURLErrorDomain:
            [NSURLErrorCannotOpenFile, NSURLErrorCannotCreateFile, NSURLErrorFileDoesNotExist].contains(error.code)
        case NSPOSIXErrorDomain: error.code == Int(ENOENT)
        default: false
        }
    }

    /// Also when that is only why another error came.
    private static func isFull(_ error: NSError) -> Bool {
        ([error] + error.underlyingErrors.map { $0 as NSError }).contains {
            $0.domain == NSPOSIXErrorDomain && $0.code == Int(ENOSPC) || $0.domain == NSCocoaErrorDomain && $0.code == NSFileWriteOutOfSpaceError
        }
    }

    private static func end(_ error: NSError) -> TransferEnd {
        // A dropped connection can come as any other domain's error too.
        if isFull(error) { return .full }
        let storage = [EDQUOT, EACCES, EPERM, EROFS].map(Int.init)
        if error.domain == NSCocoaErrorDomain || error.domain == NSPOSIXErrorDomain && storage.contains(error.code) {
            return .notSaved(reason: error.localizedDescription)
        }
        guard error.domain == NSURLErrorDomain else { return .lost }
        switch error.code {
        case NSURLErrorCancelled: return .stopped
        case NSURLErrorCannotCreateFile, NSURLErrorCannotWriteToFile, NSURLErrorCannotMoveFile, NSURLErrorCannotCloseFile:
            return .notSaved(reason: error.localizedDescription)
        default: return .lost
        }
    }

    /// iOS asks for its own transfers too, and starts the app for it if need be.
    func urlSession(_: URLSession, didReceive challenge: URLAuthenticationChallenge, completionHandler: @escaping @Sendable (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        let (answer, credential) = TrustedByUser.answer(challenge)
        completionHandler(answer, credential)
    }

    func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
        guard let name = session.configuration.identifier else { return }
        if handlers[name] == nil { finished.insert(name) } else { answer(name) }
    }

    private func answer(_ name: String) {
        guard let done = handlers.removeValue(forKey: name) else { return }
        let rust = rust
        Task { @MainActor in
            // The next ones start before iOS puts the app to sleep again.
            await DownloadsModel.leave(rust)
            done()
        }
    }
}
