import AVFAudio
import MediaPlayer
import SwiftUI

/// The iPhone's volume, on the system's own slider.
struct VolumeSlider: View {
    /// While a finger is on it, it has to stay.
    @Binding var isHeld: Bool

    var body: some View {
        #if targetEnvironment(simulator)
            // The simulator has no volume, and the system's slider is empty there.
            Slider(value: .constant(0.4)).tint(.white).allowsHitTesting(false)
        #else
            SystemVolume { isHeld = $0 }.onDisappear { isHeld = false }
        #endif
    }
}

/// The speaker beside it, with as many waves as it is loud.
struct VolumeSymbol: View {
    @State private var volume = AVAudioSession.sharedInstance().outputVolume

    var body: some View {
        Image(systemName: volume > 0 ? "speaker.wave.3.fill" : "speaker.slash.fill", variableValue: Double(volume))
            .font(.system(size: 16, weight: .semibold))
            .foregroundStyle(.white)
            .contentTransition(.symbolEffect(.replace))
            .animation(Theme.appear, value: volume > 0)
            // The same for both, so nothing beside it moves.
            .frame(width: 26)
            .accessibilityHidden(true)
            .task {
                let (volumes, feed) = AsyncStream.makeStream(of: Float.self, bufferingPolicy: .bufferingNewest(1))
                let watch = AVAudioSession.sharedInstance().observe(\.outputVolume, options: [.initial, .new]) { session, _ in
                    feed.yield(session.outputVolume)
                }
                defer { watch.invalidate() }
                for await new in volumes { volume = new }
            }
    }
}

/// The system's puts its slider at its top edge, however high it is itself.
private final class CenteredVolume: MPVolumeView {
    override func volumeSliderRect(forBounds bounds: CGRect) -> CGRect {
        // A slider draws its bar in its middle.
        bounds
    }
}

/// While it's on the screen, iOS shows no volume of its own: take it away
/// with the controls.
private struct SystemVolume: UIViewRepresentable {
    let holds: (Bool) -> Void

    func makeUIView(context: Context) -> MPVolumeView {
        let view = CenteredVolume()
        view.tintColor = .white
        // As in Apple's player, a bar without a knob.
        view.setVolumeThumbImage(UIImage(), for: .normal)
        // It doesn't say when it is touched. This only watches.
        let watch = UILongPressGestureRecognizer(target: context.coordinator, action: #selector(Watcher.touched))
        watch.minimumPressDuration = 0
        watch.allowableMovement = .greatestFiniteMagnitude
        watch.cancelsTouchesInView = false
        watch.delegate = context.coordinator
        view.addGestureRecognizer(watch)
        return view
    }

    func updateUIView(_: MPVolumeView, context: Context) { context.coordinator.holds = holds }

    func makeCoordinator() -> Watcher { Watcher() }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView _: MPVolumeView, context _: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 120, height: 34)
    }

    final class Watcher: NSObject, UIGestureRecognizerDelegate {
        var holds: (Bool) -> Void = { _ in }

        @objc func touched(_ watch: UILongPressGestureRecognizer) {
            switch watch.state {
            case .began: holds(true)
            case .ended, .cancelled, .failed: holds(false)
            default: break
            }
        }

        func gestureRecognizer(_: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith _: UIGestureRecognizer) -> Bool { true }
    }
}
