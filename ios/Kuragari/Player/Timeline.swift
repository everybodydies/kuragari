import KuragariKit
import SwiftUI

/// Where the video is, with a gap where each chapter starts and the times at
/// its ends, as in Apple's player.
///
/// A drag anywhere on it moves on from the place it was at, so a touch alone
/// changes nothing. With the finger further away from it, it moves less.
struct Timeline: View {
    let position: Double
    let length: Double
    let chapters: [Chapter]
    let songs: [SongPart]
    let previews: Previews
    /// Where it is held, while it is.
    @Binding var scrubbing: Double?
    let seek: (Double) -> Void
    /// Let go after a drag: where that began, and where it ended.
    let pull: (_ start: Double, _ end: Double) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.controlsShown) private var shows
    /// Where the drag began and has come to, also past the ends, and how far
    /// the finger had moved then.
    @State private var held: (start: Double, place: Double, moved: CGFloat)?
    @GestureState private var touched = false
    /// Where the bar is between the times, for what floats over it.
    @State private var bar = CGRect.zero

    static let height: CGFloat = 44

    private var shown: Double { min(scrubbing ?? position, length) }
    private var song: SongPart? { songs.first { $0.start <= shown && shown < $0.end } }
    private var chapter: Int? { chapters.lastIndex { $0.start <= shown } }

    var body: some View {
        HStack(spacing: 14) {
            time(clock(shown), widest: clock(length), .leading)
            track
            time("−" + clock(max(length - shown, 0)), widest: "−" + clock(length), .trailing)
        }
        .frame(height: Self.height)
        .opacity(shows ? isEnabled ? 1 : 0.5 : 0)
        .contentShape(.rect)
        .gesture(drag, isEnabled: isEnabled)
        .overlay(alignment: .topLeading) {
            if scrubbing != nil { bubble.transition(.opacity) }
        }
        .coordinateSpace(.named(Self.space))
        .animation(Theme.press, value: scrubbing == nil)
        .animation(Theme.appear, value: isEnabled)
        .onChange(of: touched) { _, touched in
            // Also when iOS took the touch away, as for going to the Home Screen.
            if !touched {
                scrubbing = nil
                held = nil
            }
        }
        .accessibilityElement()
        .accessibilityLabel("Position")
        .accessibilityValue(spoken)
        .accessibilityAdjustableAction { way in
            let step = max(length / 20, 10)
            seek(position + (way == .increment ? step : -step))
        }
        // A tick at each chapter it's pulled past.
        .sensoryFeedback(.selection, trigger: scrubbing == nil ? nil : chapter) { old, new in old != nil && new != nil }
    }

    private nonisolated static let space = "timeline"

    /// As wide as it can get: the bar beside it mustn't change its width under
    /// the finger that is dragging on it.
    private func time(_ words: String, widest: String, _ side: Alignment) -> some View {
        Text(widest)
            .hidden()
            .overlay(alignment: side) { Text(words) }
            .font(.footnote.weight(.medium).monospacedDigit())
            .foregroundStyle(.white)
            .lineLimit(1)
            .fixedSize()
            // Nothing to say before the video is there.
            .opacity(length > 0 ? 1 : 0)
    }

    private var track: some View {
        GeometryReader { space in
            ZStack(alignment: .leading) {
                Color.white.opacity(0.3)
                Color.white.frame(width: length > 0 ? space.size.width * shown / length : 0)
            }
            .mask { Bars(starts: length > 0 ? chapters.map { $0.start / length } : []) }
            .clipShape(.capsule)
            .frame(height: touched ? 14 : 8)
            .frame(maxHeight: .infinity)
            .animation(reduceMotion ? nil : Theme.move, value: touched)
        }
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(Self.space)) } action: { bar = $0 }
    }

    /// The picture, time and chapter or song of the place it is held at, over the bar.
    private var bubble: some View {
        let size = previews.size(width: 192)
        let wide = max(size?.width ?? 0, 200)
        let x = bar.minX + (length > 0 ? bar.width * shown / length : 0)
        return VStack(spacing: 4) {
            if let size {
                ZStack {
                    Theme.raised
                    if let picture = previews.picture { Image(decorative: picture, scale: 1).resizable().opacity(previews.isLate ? 0.35 : 1) }
                }
                .frame(width: size.width, height: size.height)
                .clipShape(.rect(cornerRadius: Theme.artRadius))
            }
            VStack(spacing: 0) {
                Text(clock(shown)).font(.headline.monospacedDigit())
                // One place for both names. It stays without one, or the picture
                // would jump where a song starts or ends.
                if !songs.isEmpty || !chapters.isEmpty {
                    ZStack {
                        Text(" ")
                        if let song {
                            HStack(spacing: 5) {
                                Image(systemName: SongsPick.symbol)
                                Text(song.name)
                            }
                        } else if let chapter {
                            Text(chapters[chapter].name)
                        }
                    }
                    .font(.caption)
                    .lineLimit(1)
                    .frame(maxWidth: size?.width)
                }
            }
            .foregroundStyle(.white)
            // The controls darken the picture under it.
            .shadow(color: .black.opacity(0.7), radius: 2)
        }
        .frame(width: wide)
        // Clear of the finger, on top of the bar.
        .frame(height: 0, alignment: .bottom)
        .offset(x: min(max(x - wide / 2, 0), max(bar.maxX - wide + 40, 0)), y: -8)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .onChange(of: Int(shown), initial: true) { previews.show(shown) }
    }

    private var drag: some Gesture {
        DragGesture(minimumDistance: 0)
            .updating($touched) { _, touched, _ in touched = true }
            .onChanged { drag in
                guard bar.width > 0, length > 0 else { return }
                let last = held ?? (position, position, 0)
                held = last
                let moved = drag.translation.width
                guard scrubbing != nil || abs(moved) > 3 else { return }
                let pace = self.pace(at: drag.translation.height)
                // Slower, the way back from past an end would take for ever.
                let from = pace == 1 ? last.place : min(max(last.place, 0), length)
                let place = from + (moved - last.moved) / bar.width * length * pace
                held = (last.start, place, moved)
                scrubbing = min(max(place, 0), length)
            }
            .onEnded { _ in
                if let held, let scrubbing { pull(held.start, scrubbing) }
            }
    }

    /// How much of its way the finger moves the place by.
    private func pace(at distance: CGFloat) -> Double {
        switch abs(distance) {
        case ..<50: 1
        case ..<100: 0.5
        default: 0.25
        }
    }

    private var spoken: String {
        let place = "\(clock(shown)) of \(clock(length))"
        if let song { return "\(place), song: \(song.name)" }
        return chapter.map { "\(place), \(chapters[$0].name)" } ?? place
    }

    private func clock(_ seconds: Double) -> String {
        let pattern: Duration.TimeFormatStyle.Pattern = length >= 3600 ? .hourMinuteSecond : .minuteSecond
        return Duration.seconds(seconds.rounded(.down)).formatted(.time(pattern: pattern))
    }
}

/// The timeline in pieces, one for each chapter.
private nonisolated struct Bars: Shape {
    /// From 0 to 1.
    let starts: [Double]

    func path(in rect: CGRect) -> Path {
        let gap = 2.0
        var path = Path()
        var left = rect.minX
        for start in starts.sorted() {
            let x = rect.minX + rect.width * start
            // One too short to see joins the next.
            guard x - left >= 6, rect.maxX - x >= 6 else { continue }
            path.addRect(CGRect(x: left, y: rect.minY, width: x - gap / 2 - left, height: rect.height))
            left = x + gap / 2
        }
        path.addRect(CGRect(x: left, y: rect.minY, width: rect.maxX - left, height: rect.height))
        return path
    }
}
