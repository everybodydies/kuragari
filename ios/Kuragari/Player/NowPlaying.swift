import MediaPlayer
import UIKit

/// What plays, on the lock screen and in Control Center, with the buttons
/// there and on headphones.
final class NowPlaying {
    struct Actions {
        var play: () -> Void
        var pause: () -> Void
        var toggle: () -> Void
        /// By so many seconds.
        var jump: (Double) -> Void
        var seek: (Double) -> Void
        var next: () -> Void
        var previous: () -> Void
    }

    private var info: [String: Any] = [:]
    private var targets: [(command: MPRemoteCommand, target: Any)] = []
    private var picture: Task<Void, Never>?

    /// There is a next episode, and it may be gone to.
    var hasNext = false {
        didSet {
            if !targets.isEmpty { MPRemoteCommandCenter.shared().nextTrackCommand.isEnabled = hasNext }
        }
    }

    /// The same for the one before.
    var hasPrevious = false {
        didSet {
            if !targets.isEmpty { MPRemoteCommandCenter.shared().previousTrackCommand.isEnabled = hasPrevious }
        }
    }

    /// `step`: the seconds that its buttons skip.
    func start(title: String, subtitle: String, image: String?, step: Double, actions: Actions) {
        end()
        info = [
            MPMediaItemPropertyTitle: title,
            MPMediaItemPropertyArtist: subtitle,
            MPNowPlayingInfoPropertyMediaType: MPNowPlayingInfoMediaType.video.rawValue,
        ]
        let center = MPRemoteCommandCenter.shared()
        center.skipForwardCommand.preferredIntervals = [NSNumber(value: step)]
        center.skipBackwardCommand.preferredIntervals = [NSNumber(value: step)]
        on(center.playCommand) { _ in actions.play() }
        on(center.pauseCommand) { _ in actions.pause() }
        on(center.togglePlayPauseCommand) { _ in actions.toggle() }
        on(center.skipForwardCommand) { _ in actions.jump(step) }
        on(center.skipBackwardCommand) { _ in actions.jump(-step) }
        on(center.changePlaybackPositionCommand) { to in
            if let to { actions.seek(to) }
        }
        on(center.nextTrackCommand) { _ in actions.next() }
        center.nextTrackCommand.isEnabled = hasNext
        on(center.previousTrackCommand) { _ in actions.previous() }
        center.previousTrackCommand.isEnabled = hasPrevious
        guard let image else { return }
        picture = Task { [weak self] in
            guard let loaded = await ArtworkLoader.shared.image(image, pixels: 800), !Task.isCancelled, let self else { return }
            info[MPMediaItemPropertyArtwork] = Self.artwork(loaded)
            publish()
        }
    }

    /// `rate`: 0 while it's paused.
    func show(position: Double, length: Double, rate: Double) {
        guard !targets.isEmpty else { return }
        info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = position
        info[MPMediaItemPropertyPlaybackDuration] = length
        info[MPNowPlayingInfoPropertyPlaybackRate] = rate
        publish()
    }

    func end() {
        picture?.cancel()
        picture = nil
        guard !targets.isEmpty else { return }
        for (command, target) in targets { command.removeTarget(target) }
        targets = []
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
    }

    private func publish() { MPNowPlayingInfoCenter.default().nowPlayingInfo = info }

    /// iOS doesn't say on which thread it calls these.
    private func on(_ command: MPRemoteCommand, _ action: @escaping @MainActor @Sendable (Double?) -> Void) {
        let target = command.addTarget { @Sendable event in
            let position = (event as? MPChangePlaybackPositionCommandEvent)?.positionTime
            Task { @MainActor in action(position) }
            return .success
        }
        targets.append((command, target))
    }

    /// Asked for on any thread.
    private nonisolated static func artwork(_ image: UIImage) -> MPMediaItemArtwork {
        MPMediaItemArtwork(boundsSize: image.size) { _ in image }
    }
}
