import SwiftUI
import UIKit

/// Loads the server's pictures: once each, off the main thread, no larger
/// than they're shown, and kept in memory and on disk.
final class ArtworkLoader {
    static let shared = ArtworkLoader()

    private let memory = NSCache<NSString, UIImage>()
    private var loading: [String: Loading] = [:]
    private var count = 0

    private struct Loading {
        let number: Int
        let task: Task<UIImage?, Never>
        /// How many want it. Without any, as they were scrolled past, it ends
        /// and leaves the line to those on the screen.
        var waiting = 1
    }
    /// The last ones to leave the screen, for the page that is gone back to:
    /// iOS empties `memory` whenever it likes.
    private var left: [(key: String, image: UIImage)] = []
    private var session: URLSession
    private let saved = URLCache(memoryCapacity: 0, diskCapacity: 300 << 20)

    private init() {
        memory.totalCostLimit = 150 << 20
        session = Self.session(saved)
        forgetOld()
        Task { [weak self] in
            for await _ in NotificationCenter.default.notifications(named: UIApplication.didReceiveMemoryWarningNotification).map({ _ in }) {
                self?.left = []
            }
        }
    }

    private static func session(_ saved: URLCache) -> URLSession {
        let settings = URLSessionConfiguration.default
        settings.urlCache = saved
        // The address changes with the picture, so a saved one is never old.
        settings.requestCachePolicy = .returnCacheDataElseLoad
        return URLSession(configuration: settings, delegate: TrustedByUser.Delegate(), delegateQueue: nil)
    }

    /// Lets go of the connections it has: the user no longer trusts a server.
    func connectAnew() {
        session.invalidateAndCancel()
        session = Self.session(saved)
    }

    /// The bytes that the saved ones take on the iPhone.
    var size: Int { saved.currentDiskUsage }

    /// Forgets all of them. Those of downloads are files of their own, and stay.
    func clear() {
        saved.removeAllCachedResponses()
        UserDefaults.standard.set(Date.now, forKey: Self.sinceKey)
        memory.removeAllObjects()
        left = []
    }

    /// When the saved ones were last forgotten, so none is older.
    private static let sinceKey = "artwork.since"

    private func forgetOld() {
        // Without a date they are from an earlier version, however old.
        let since = UserDefaults.standard.object(forKey: Self.sinceKey) as? Date
        if since.map({ Self.isTooOld($0, now: .now) }) ?? true { clear() }
    }

    /// TMDB doesn't allow keeping its pictures for more than six months. Some
    /// room is left, as this is only checked at the start. `URLCache` doesn't
    /// say how old each one is, so they are all forgotten together.
    static func isTooOld(_ since: Date, now: Date) -> Bool {
        now.timeIntervalSince(since) > 150 * 24 * 60 * 60
    }

    /// The bytes it takes in memory.
    private static func cost(_ image: UIImage) -> Int {
        Int(image.size.width * image.scale * image.size.height * image.scale) * 4
    }

    private func key(_ address: String, _ pixels: Int) -> String { "\(pixels) \(address)" }

    /// One that's in memory already.
    func ready(_ address: String, pixels: Int) -> UIImage? {
        let key = key(address, pixels)
        return memory.object(forKey: key as NSString) ?? left.last { $0.key == key }?.image
    }

    /// `image` has left the screen.
    func leaves(_ image: UIImage, _ address: String, pixels: Int) {
        let key = key(address, pixels)
        left.removeAll { $0.key == key }
        left.append((key, image))
        // About what a page shows: 60 posters, or 7 large backdrops.
        var bytes = left.reduce(0) { $0 + Self.cost($1.image) }
        while bytes > 60 << 20 { bytes -= Self.cost(left.removeFirst().image) }
    }

    /// `pixels`: the longer side it's shown at.
    func image(_ address: String, pixels: Int) async -> UIImage? {
        if let image = ready(address, pixels: pixels) { return image }
        let key = key(address, pixels)
        if let one = loading[key] {
            loading[key]?.waiting += 1
            return await wait(for: one, key)
        }
        let task = Task { [session] () -> UIImage? in
            #if DEBUG
            if let drawn = Demo.picture(address, pixels: pixels) { return drawn }
            #endif
            guard let url = URL(string: address),
                  let (data, answer) = try? await session.data(from: url),
                  // A download's own picture comes from its file.
                  url.isFileURL || (answer as? HTTPURLResponse)?.statusCode == 200
            else { return nil }
            return await Self.decode(data, pixels: pixels)
        }
        count += 1
        let one = Loading(number: count, task: task)
        loading[key] = one
        let image = await wait(for: one, key)
        // Another may have begun since this one was given up.
        if loading[key]?.number == one.number { loading[key] = nil }
        if let image {
            memory.setObject(image, forKey: key as NSString, cost: Self.cost(image))
        }
        return image
    }

    /// Loads them all, and returns once they are there, or after `most`. What
    /// is on its way by then goes on for whoever shows it.
    func gather(_ addresses: [String], pixels: Int, most: Duration) async {
        let coming = Coming(left: addresses.count)
        let tasks = addresses.map { address in
            Task {
                _ = await image(address, pixels: pixels)
                coming.left -= 1
            }
        }
        let end = ContinuousClock.now + most
        while coming.left > 0, !Task.isCancelled, ContinuousClock.now < end { try? await Task.sleep(for: .milliseconds(20)) }
        guard coming.left > 0 else { return }
        let isWanted = !Task.isCancelled
        Task {
            // Those that show wait for theirs themselves by then. The others
            // leave the line to them.
            if isWanted { try? await Task.sleep(for: .milliseconds(500)) }
            tasks.forEach { $0.cancel() }
        }
    }

    private final class Coming {
        var left: Int
        init(left: Int) { self.left = left }
    }

    private func wait(for one: Loading, _ key: String) async -> UIImage? {
        await withTaskCancellationHandler {
            await one.task.value
        } onCancel: {
            Task { @MainActor in self.leave(one, key) }
        }
    }

    private func leave(_ one: Loading, _ key: String) {
        guard loading[key]?.number == one.number else { return }
        loading[key]?.waiting -= 1
        guard loading[key]?.waiting == 0 else { return }
        // At once, so whoever wants it from now on starts anew.
        loading[key] = nil
        one.task.cancel()
    }

    @concurrent private nonisolated static func decode(_ data: Data, pixels: Int) async -> UIImage? {
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: pixels,
        ]
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
        else { return nil }
        // As the screen wants it, or that is done as it first shows, on the main
        // thread, in the middle of a swipe.
        let picture = UIImage(cgImage: image)
        return await picture.byPreparingForDisplay() ?? picture
    }
}

/// A picture that fills whatever room it's given and fades in when it had to
/// be loaded. `symbol` stands in when there is none.
struct Artwork: View {
    let address: String?
    /// The longer side in points, to load it at the right size.
    let side: CGFloat
    var symbol = "film"
    /// Behind it until it's there.
    var ground = Theme.raised
    /// Too much to tell what it shows: Hide spoilers.
    var blurs = false

    @Environment(AppModel.self) private var app
    @Environment(\.displayScale) private var scale
    @State private var shown: Shown?
    @State private var missing = false
    @State private var tries = 0

    private struct Shown {
        let address: String
        let image: UIImage
    }

    private struct Wanted: Equatable {
        var address: String?
        var pixels: Int
        var tries: Int
    }

    private var pixels: Int { Int(side * scale) }

    private var image: UIImage? {
        guard let address else { return nil }
        if let shown, shown.address == address { return shown.image }
        // The one from before stays until the new one is there, or a downloaded
        // episode's picture would go dark as the server's takes its place.
        return ArtworkLoader.shared.ready(address, pixels: pixels) ?? shown?.image
    }

    var body: some View {
        Color.clear
            .overlay {
                ZStack {
                    ground
                    if let image {
                        let picture = Image(uiImage: image).resizable().scaledToFill()
                        // Only the blurred one fades, over the clear one: two that are
                        // both half there would let the dark ground through.
                        ZStack {
                            // Not with a radius of 0 on all the others.
                            if blurs {
                                picture.blur(radius: side * 0.09, opaque: true).transition(.opacity).zIndex(1)
                            } else {
                                picture.transition(StaysUnder())
                            }
                        }
                        // One of another shape is another view: as the same one it
                        // would grow out of the old shape, squeezed at first. The
                        // same picture from another address changes in place.
                        .id((image.size.width / image.size.height * 10).rounded())
                        .transition(.opacity)
                    } else if address == nil || missing {
                        Image(systemName: symbol)
                            .font(.title2)
                            // It stands in a frame that doesn't grow.
                            .dynamicTypeSize(...DynamicTypeSize.xxLarge)
                            .foregroundStyle(Theme.tertiary)
                    }
                }
            }
            .clipped()
            // What's cut off would still catch touches meant for its neighbours.
            .contentShape(.rect)
            .accessibilityHidden(true)
            .onChange(of: app.reloads) {
                // The page was loaded again: maybe the server has it now.
                if missing { tries += 1 }
            }
            // A long list keeps the state of what was scrolled past, and with it
            // would keep every picture it ever showed.
            .onDisappear {
                if let shown { ArtworkLoader.shared.leaves(shown.image, shown.address, pixels: pixels) }
                shown = nil
            }
            .task(id: Wanted(address: address, pixels: pixels, tries: tries)) {
                missing = false
                guard let address else { return }
                if let ready = ArtworkLoader.shared.ready(address, pixels: pixels) {
                    // Kept here too, as the memory it's from can be cleared.
                    shown = Shown(address: address, image: ready)
                    return
                }
                let loaded = await ArtworkLoader.shared.image(address, pixels: pixels)
                guard !Task.isCancelled else { return }
                withAnimation(.easeOut(duration: 0.24)) {
                    if let loaded {
                        shown = Shown(address: address, image: loaded)
                    } else if shown?.address != address {
                        shown = nil
                    }
                    // At a new size, the one from before still does.
                    missing = image == nil
                }
            }
    }
}

/// There from the start, and until what comes over it has faded in.
private struct StaysUnder: Transition {
    /// Or Reduce Motion would have it fade after all.
    static let properties = TransitionProperties(hasMotion: false)

    func body(content: Content, phase: TransitionPhase) -> some View {
        // Something has to change, or it would go at once.
        content.opacity(phase.isIdentity ? 1 : 0.99)
    }
}
