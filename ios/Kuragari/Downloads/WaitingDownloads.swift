import BackgroundTasks
import KuragariKit
import UIKit

/// Keeps the app awake after it is left, for the downloads that wait for a free
/// place: iOS would hold back what it only gets then. iOS shows how far they
/// are, with a button to stop.
///
/// iOS wants this to begin with a tap, and may end it at any time, also when
/// nothing arrives for about half a minute. Then the downloads go on as on
/// iOS 18.
@available(iOS 26, *)
final class WaitingDownloads {
    static let shared = WaitingDownloads()

    /// As in Info.plist. iOS wants it to begin with the app's own identifier.
    private static let name = "io.github.everybodydies.kuragari.downloads"
    private static let wantedKey = "downloads.wanted"
    /// The steps iOS sees of each download.
    private static let steps = 1_000_000.0
    /// How far one can be by its size alone.
    private static let nearly = 0.99
    /// How much of the rest one gets further by that stands still.
    private static let creep = 0.002
    /// iOS begins within a moment, or has it in line.
    private static let patience = Duration.seconds(10)

    /// The user asked for some of those that are coming. Kept, as they are.
    private var isWanted = UserDefaults.standard.bool(forKey: wantedKey) {
        didSet { if isWanted != oldValue { UserDefaults.standard.set(isWanted, forKey: Self.wantedKey) } }
    }
    /// iOS said no, or ended it: not again before the app is opened or the user
    /// asks for more.
    private var isRefused = false
    private var isRegistered = false
    /// iOS was asked, and hasn't begun yet.
    private var isPending = false
    /// How often iOS was asked.
    private var asks = 0
    private var task: BGContinuedProcessingTask?
    private var downloads: DownloadsModel?
    /// How far each is, with those that finished since the first was asked for.
    private var parts: [String: Double] = [:]
    /// How much of each was there when last seen.
    private var sizes: [String: UInt64] = [:]

    private init() {}

    func asked() {
        isWanted = true
        opened()
    }

    /// iOS may have dropped what it was asked, without a word.
    func opened() { (isRefused, isPending) = (false, false) }

    /// The downloads are as `page` says.
    func see(_ page: DownloadsPage, _ downloads: DownloadsModel) {
        self.downloads = downloads
        var states: Set<String> = []
        for (id, mark) in page.marks {
            switch mark.state {
            // One that runs does so to its end, also when nobody is signed in.
            case "queued" where !mark.foreign, "downloading":
                states.insert(mark.state)
                parts[id] = part(id, mark)
            case "done" where parts[id] != nil: parts[id] = 1
            default: parts[id] = nil
            }
        }
        parts = parts.filter { page.marks[$0.key] != nil }
        if states.isEmpty {
            // Some go on once there is room, or their user is signed in.
            if !page.marks.values.contains(where: { ["queued", "downloading", "no-space"].contains($0.state) }) { isWanted = false }
            return finish()
        }
        if task != nil { return report() }
        // One that has a place already is iOS's.
        if states.count == 2, isWanted, !isRefused, !isPending, UIApplication.shared.applicationState == .active { ask() }
    }

    /// Below 1 until it is done, and never less than before. A conversion can
    /// get bigger than expected, start over, or nobody knows how big it gets: it
    /// then gets a little further with all that arrives, as iOS ends what
    /// stands still.
    private func part(_ id: String, _ mark: DownloadMark) -> Double {
        // One that was done is downloaded again.
        let before = parts[id].flatMap { $0 < 1 ? $0 : nil } ?? 0
        let now = min(Double(mark.progress), Self.nearly)
        let hasMoved = mark.bytes != sizes[id] ?? 0
        sizes[id] = mark.bytes
        return now > before ? now : hasMoved ? before + (1 - before) * Self.creep : before
    }

    private var counted: String {
        let done = parts.values.count { $0 == 1 }
        return "\(done) of \(parts.count) done"
    }

    private func ask() {
        // A second time ends the app.
        if !isRegistered {
            isRegistered = BGTaskScheduler.shared.register(forTaskWithIdentifier: Self.name, using: .main) { task in
                nonisolated(unsafe) let task = task
                MainActor.assumeIsolated { WaitingDownloads.shared.begin(task) }
            }
        }
        do {
            guard isRegistered else {
                isRefused = true
                downloads?.heldBack = "not in the app's list"
                return
            }
            BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: Self.name)
            try BGTaskScheduler.shared.submit(BGContinuedProcessingTaskRequest(identifier: Self.name, title: "Downloading", subtitle: counted))
            isPending = true
            asks += 1
            listen(for: asks)
        } catch {
            isRefused = true
            downloads?.heldBack = "error \((error as NSError).code)"
        }
    }

    /// iOS can take what it is asked and drop it without a word, such as when it
    /// still has the list of names from an older version of the app.
    private func listen(for ask: Int) {
        // Also if the app is left meanwhile, as one does.
        Task {
            await DownloadsModel.awake {
                try? await Task.sleep(for: Self.patience)
                guard isPending, asks == ask else { return }
                let name = Self.name
                let isInLine = await withCheckedContinuation { answer in
                    BGTaskScheduler.shared.getPendingTaskRequests { @Sendable requests in
                        answer.resume(returning: requests.contains { $0.identifier == name })
                    }
                }
                // It may have begun just now.
                if !isInLine, isPending, asks == ask { downloads?.heldBack = "no answer" }
            }
        }
    }

    private func begin(_ task: BGTask) {
        isPending = false
        downloads?.heldBack = nil
        guard let task = task as? BGContinuedProcessingTask, self.task == nil, let downloads, isWanted else { return task.setTaskCompleted(success: true) }
        self.task = task
        // iOS calls this on a thread of its own.
        task.expirationHandler = { @Sendable in
            Task { @MainActor in WaitingDownloads.shared.end(success: false) }
        }
        downloads.stayAwake()
        report()
    }

    private func report() {
        guard let task else { return }
        // Not with a `Progress` for each: iOS only looks at this number.
        task.progress.totalUnitCount = Int64(Double(parts.count) * Self.steps)
        task.progress.completedUnitCount = Int64(parts.values.reduce(0, +) * Self.steps)
        let counted = counted
        if task.subtitle != counted { task.updateTitle(task.title, subtitle: counted) }
    }

    /// None is coming any more.
    private func finish() {
        report()
        (parts, sizes) = ([:], [:])
        if isPending {
            isPending = false
            BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: Self.name)
        }
        end(success: true)
    }

    private func end(success: Bool) {
        guard let task else { return }
        self.task = nil
        isRefused = !success
        Task { await downloads?.sleep { task.setTaskCompleted(success: success) } }
    }
}
