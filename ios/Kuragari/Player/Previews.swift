import KuragariKit
import UIKit

/// The small pictures of a video for the timeline. The server's come many to an
/// image, also those saved with a download; those made on the iPhone are images
/// of their own.
@Observable final class Previews {
    /// The one to show. The last stays until the next is there.
    private(set) var picture: CGImage?

    /// That one is still on its way.
    private(set) var isLate = false

    @ObservationIgnored private var playback: Playback?
    /// The newest last.
    @ObservationIgnored private var images: [(number: UInt32, image: CGImage)] = []
    @ObservationIgnored private var loading: Set<UInt32> = []
    @ObservationIgnored private var wanted: PreviewFrame?
    /// None could be had, as when the server doesn't answer.
    private var missing = false

    /// How many images are kept. One of the server's is about 23 MB once
    /// decoded, one made here 0.2 MB.
    private static func kept(_ frame: PreviewFrame) -> Int { frame.madeHere ? 100 : 3 }

    func of(_ playback: Playback) { self.playback = playback }

    /// How large to show them, `nil` if there are none.
    func size(width: CGFloat) -> CGSize? {
        guard !missing, let frame = playback?.previewFrame(seconds: 0), frame.width > 0 else { return nil }
        return CGSize(width: width, height: width * CGFloat(frame.height) / CGFloat(frame.width))
    }

    func show(_ seconds: Double) {
        guard let playback, let frame = playback.previewFrame(seconds: seconds), frame != wanted else { return }
        wanted = frame
        isLate = !cut(frame)
        if isLate { load(frame, of: playback) }
    }

    private func load(_ frame: PreviewFrame, of playback: Playback) {
        // Made here they come one after the other, and the finger passes many
        // that nobody waits for any more.
        if frame.madeHere, !loading.isEmpty { return }
        guard loading.insert(frame.image).inserted else { return }
        // By itself: the finger moves on before it is there.
        Task {
            let data = await playback.previewImage(image: frame.image)
            var image: CGImage?
            if let data { image = await UIImage(data: data)?.byPreparingForDisplay()?.cgImage }
            loading.remove(frame.image)
            if let image {
                images.append((frame.image, image))
                if images.count > Self.kept(frame) { images.removeFirst() }
            }
            missing = images.isEmpty
            guard let wanted else { return }
            isLate = !cut(wanted)
            // Where the finger is by now. One that failed isn't tried at once again.
            if isLate, wanted.image != frame.image { load(wanted, of: playback) }
        }
    }

    private func cut(_ frame: PreviewFrame) -> Bool {
        guard let at = images.firstIndex(where: { $0.number == frame.image }) else { return false }
        let used = images.remove(at: at)
        images.append(used)
        let place = CGRect(x: Int(frame.x), y: Int(frame.y), width: Int(frame.width), height: Int(frame.height))
        if let part = used.image.cropping(to: place) { picture = part }
        return true
    }
}
