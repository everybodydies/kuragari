import KuragariKit
import MPVUI
import SwiftUI

/// What takes the controls' place.
enum PlayerPanel { case sync, following, parts, marking, info, songs }

/// The name of an episode that follows another, which starts without the
/// controls. It stands where they have it.
enum StartName {
    /// The video doesn't play yet.
    case due
    case shown
    /// It was there for long enough.
    case gone
    /// The controls have been up, and have the name from now on.
    case over
}

/// The controls over the video. All of them are there from the start, dimmed
/// until the video is, so none comes in later.
struct PlayerControls: View {
    let model: PlayerModel
    /// They are only faded, as a menu closes when its button goes away.
    let shown: Bool
    let name: StartName
    /// What a title leaves free for a button that counts down and its Cancel.
    let countdownRoom: CGFloat
    /// They came up a moment ago, and a second tap that skips may follow.
    let settles: Bool
    /// A part is being marked: only playing and seeking are left.
    let marks: Bool
    /// The video loads for longer than a moment.
    let lags: Bool
    /// The name of a song has the title's place.
    let songIsOpen: Bool
    @Binding var scrubbing: Double?
    @Binding var menuOpen: Bool
    /// The finger is on the volume.
    @Binding var volumeHeld: Bool
    @Binding var panel: PlayerPanel?
    /// Counts what was touched, so the controls stay a while longer.
    @Binding var touches: Int
    let close: () -> Void

    @Environment(\.dynamicTypeSize) private var textSize
    @Environment(AppModel.self) private var app
    @Environment(\.verticalSizeClass) private var height
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// There is room to keep the top bar off the screen's edge on a phone on
    /// its side, where nothing else does.
    @State private var isRoomy = false

    private var player: MPVPlayer { model.player }

    var body: some View {
        // Not in a GlassEffectContainer: the glass in one doesn't take on its opacity
        // and would stay on the screen.
        VStack(spacing: 0) {
            topBar.padding(.top, height == .compact && isRoomy ? 10 : 0)
            Spacer(minLength: 0)
            bottomBar
        }
        .overlay { transport }
        .environment(\.controlsShown, shown)
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .background { shade }
        .onGeometryChange(for: Bool.self) { $0.size.height >= 360 } action: { isRoomy = $0 }
        .allowsHitTesting(shown && !settles)
        .accessibilityHidden(!shown)
    }

    /// Keeps the title and the glass clear of a bright picture.
    private var shade: some View {
        LinearGradient(
            stops: [
                .init(color: .black.opacity(0.6), location: 0),
                .init(color: .black.opacity(0.3), location: 0.35),
                .init(color: .black.opacity(0.35), location: 0.5),
                .init(color: .black.opacity(0.55), location: 0.65),
                .init(color: .black.opacity(0.75), location: 1),
            ],
            startPoint: .top, endPoint: .bottom
        )
        .ignoresSafeArea()
        .opacity(shown ? 1 : 0)
        .allowsHitTesting(false)
    }

    // MARK: Top

    /// As in Apple's player: Close and what the picture does at the left, the
    /// volume at the right.
    private var topBar: some View {
        HStack(spacing: 10) {
            Button(action: close) { symbol("xmark") }
                .buttonStyle(PlayerSymbolStyle())
                .controlGlass(in: .circle)
                .accessibilityLabel("Close")
            HStack(spacing: 4) {
                fillButton
                groupButton
            }
            .padding(.horizontal, 6)
            .controlGlass()
            Spacer(minLength: 0)
            HStack(spacing: 8) {
                // Gone with the controls: while it's there, iOS doesn't show
                // what the buttons at the side do.
                Group { if shown, !marks { VolumeSlider(isHeld: $volumeHeld) } else { Color.clear } }
                    .frame(width: 124, height: 34)
                VolumeSymbol()
            }
            .padding(.horizontal, 16)
            .frame(height: 44)
            .controlGlass()
        }
        .environment(\.controlsShown, shown && !marks)
        .allowsHitTesting(!marks)
        // Each part says it anew: one that is told `false` here is read out
        // although what holds it is hidden.
        .accessibilityHidden(marks || !shown)
    }

    private var fillButton: some View {
        let fills = model.sitting.fills
        return button(fills ? "Show the whole picture" : "Fill the screen", fills ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right") { model.sitting.fills.toggle() }
    }

    // MARK: Bottom

    /// "S1 · E4 · The Long Tide", on one line, so a long name loses its end and
    /// never the numbers.
    private var episode: String { app.look.hideSpoilers ? model.safeSubtitle : model.subtitle }

    /// What plays, then the timeline, and under it what else there is to watch
    /// and the menus for how, all in the thumbs' reach.
    private var bottomBar: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !marks {
                VStack(alignment: .leading, spacing: 0) {
                    if !episode.isEmpty { Text(episode).font(.subheadline.weight(.medium)) }
                    Text(model.title).font(.title2.bold())
                }
                .foregroundStyle(.white)
                // The shade is only there with the controls.
                .shadow(color: .black.opacity(name == .over ? 0 : 0.6), radius: 3, y: 1)
                .lineLimit(1)
                // On a phone on its side, larger ones run under the play button,
                // on the lowest ones already the next size.
                .dynamicTypeSize(height == .compact ? ...(isRoomy ? DynamicTypeSize.xLarge : .large) : ...DynamicTypeSize.accessibility5)
                // What is offered over the video stands at the other end. Three
                // offers at once need all the room.
                .padding(.trailing, nameRoom)
                // At once, or a long name's end would move as it fades.
                .animation(nil, value: nameRoom)
                .opacity(!songIsOpen && (name == .shown || shown && scrubbing == nil && model.skipsIn == nil) ? 1 : 0)
                .animation(Theme.appear, value: name)
                .animation(Theme.appear, value: model.title)
                .animation(Theme.appear, value: songIsOpen)
                .animation(Theme.appear, value: model.skipsIn == nil)
                .allowsHitTesting(false)
                .accessibilityElement(children: .combine)
                .transition(.opacity)
            }
            PlayerTimeline(model: model, scrubbing: $scrubbing)
            if !marks {
                HStack(spacing: 8) {
                    more
                    Spacer(minLength: 0)
                    HStack(spacing: 4) {
                        speedMenu
                        tracksMenu
                        settingsMenu
                    }
                    .disabled(model.phase != .open)
                    .padding(.horizontal, 6)
                    // The menus grow out of it, and glass that swells under the
                    // finger at the same time gets in their way.
                    .controlGlass(interactive: false)
                }
                .frame(minHeight: 44)
                .environment(\.controlsShown, shown && scrubbing == nil)
                .transition(.opacity)
            }
        }
        .animation(PlayerLook.controls, value: scrubbing == nil)
        .accessibilityHidden(!shown)
        .animation(reduceMotion ? Theme.appear : Theme.move, value: model.mayFollow)
    }

    @ViewBuilder private var more: some View {
        if model.mayFollow {
            capsule("Up Next") { panel = .following }.disabled(model.following.isEmpty)
        }
        if model.chapters.count > 1 {
            MenuButton(label: "Chapters", title: "Chapters", isOpen: $menuOpen) {
                let chapters = model.chapters.enumerated().map { ("\($1.name)", $0) }
                let current = model.chapters.lastIndex { $0.start <= model.position } ?? -1
                return [UIMenu.choice("", of: chapters, chosen: current) { model.seek(to: model.chapters[$0].start) }]
            }
            .disabled(model.phase != .open)
            .controlGlass(interactive: false)
        }
        if model.parts != nil {
            capsule("Skip Parts") { open(.parts) }.disabled(model.phase != .open)
        }
    }

    private func capsule(_ name: String, action: @escaping () -> Void) -> some View {
        Button {
            touches += 1
            action()
        } label: {
            Text(name)
                .font(.subheadline.weight(.semibold))
                .lineLimit(1)
                .minimumScaleFactor(0.8)
                .padding(.horizontal, 16)
                .frame(minHeight: 44)
                .contentShape(.capsule)
        }
        .buttonStyle(PlayerSymbolStyle())
        .controlGlass()
    }

    private func button(_ label: String, _ name: String, action: @escaping () -> Void) -> some View {
        Button {
            touches += 1
            action()
        } label: {
            symbol(name)
        }
        .buttonStyle(PlayerSymbolStyle())
        .accessibilityLabel(label)
    }

    private func symbol(_ name: String) -> some View {
        Image(systemName: name)
            .font(.system(size: 18, weight: .semibold))
            .frame(width: 44, height: 44)
            .contentShape(.rect)
    }

    /// With how many watch, once this iPhone is in a group.
    private var groupButton: some View {
        Button {
            touches += 1
            app.together.shows = true
        } label: {
            if let group = app.together.group {
                Label("\(group.members.count)", systemImage: "person.2.fill")
                    .font(.subheadline.weight(.semibold).monospacedDigit())
                    .padding(.horizontal, 8)
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(.rect)
            } else {
                symbol("person.2")
            }
        }
        .buttonStyle(PlayerSymbolStyle())
        .accessibilityLabel("Watch Together")
        .accessibilityValue(app.together.group.map { "In \($0.name), \($0.members.count) watching, \($0.status)" } ?? "")
    }

    // MARK: Middle

    /// Out from under the next episode's card, or the question about a part, on
    /// a phone on its side.
    private var shift: CGFloat { height == .compact && hasCard ? -158 : 0 }

    /// What the name leaves free. One that goes, by itself or as the controls
    /// come, keeps its place beside the countdown until it is gone.
    private var nameRoom: CGFloat {
        if hasCard { return PlayerLook.cardRoom + PlayerLook.noteRoom(for: model) }
        if model.skipsIn != nil { return countdownRoom }
        return PlayerLook.room(for: model, in: textSize)
    }

    private var hasCard: Bool { model.showsNext || model.doubt != nil && model.skipsIn == nil }

    private var transport: some View {
        // Closer together beside a card, or it covers one on the smallest iPhone.
        HStack(spacing: shift == 0 ? 56 : 40) {
            SkipButton(forward: false, seconds: model.settings.skipLength) { skip(forward: false) }.disabled(!model.canSeek)
            playButton
            SkipButton(forward: true, seconds: model.settings.skipLength) { skip(forward: true) }.disabled(!model.canSeek)
        }
        // Out of the way of the picture over the timeline.
        .environment(\.controlsShown, shown && scrubbing == nil && model.phase != .ended)
        .disabled(model.phase != .open)
        .allowsHitTesting(model.phase != .ended)
        .accessibilityHidden(model.phase == .ended || !shown)
        .animation(PlayerLook.controls, value: scrubbing == nil)
        .offset(x: shift)
        .animation(reduceMotion ? nil : Theme.move, value: shift)
    }

    private func skip(forward: Bool) {
        touches += 1
        let step = Double(model.settings.skipLength)
        model.seek(to: model.position + (forward ? step : -step))
    }

    private var playButton: some View {
        // Before the video is there it is about to play.
        let paused = model.phase == .open && player.isPaused
        return Button {
            touches += 1
            model.togglePlayback()
        } label: {
            ZStack {
                mark("pause.fill", up: !paused)
                mark("play.fill", up: paused)
            }
            .animation(Theme.press, value: paused)
            .frame(width: 84, height: 84)
            .contentShape(.circle)
        }
        .buttonStyle(PlayerSymbolStyle())
        .controlGlass(in: .circle)
        // Stays usable while it buffers, so it can be paused then too.
        .overlay { if lags, shown, scrubbing == nil { BufferRing().transition(.opacity) } }
        .animation(Theme.appear, value: lags)
        .accessibilityLabel(paused ? "Play" : "Pause")
    }

    private func mark(_ name: String, up: Bool) -> some View {
        Image(systemName: name)
            .font(.system(size: 40, weight: .semibold))
            .scaleEffect(up || reduceMotion ? 1 : 0.6)
            .opacity(up ? 1 : 0)
    }

    // MARK: Menus

    private var tracksMenu: some View {
        // The symbols say what is on without opening them.
        let chosen = model.subtitleChoices.first { $0.id == model.subtitles }?.title
        return MenuButton(
            label: "Audio and subtitles", symbol: chosen == nil ? "captions.bubble" : "captions.bubble.fill",
            value: chosen.map { "\($0) subtitles" } ?? "Subtitles off", isOpen: $menuOpen
        ) {
            var sections: [UIMenu] = []
            let audio = model.audioChoices
            let others = model.audioToAskFor
            if !others.isEmpty {
                sections.append(.choice("Audio", of: others.enumerated().map { number, track in
                    (track.title.isEmpty ? "Track \(number + 1)" : track.title, Optional(track.index))
                }, chosen: model.convertedAudio) { if let index = $0 { app.switchAudio(to: index) } })
            } else if audio.count > 1 {
                sections.append(.choice("Audio", of: audio.map { ($0.title, Optional($0.id)) }, chosen: model.audio) { model.audio = $0 })
            }
            let subtitles = model.subtitleChoices
            if subtitles.isEmpty {
                sections.append(.none("Subtitles", model.subtitlesMissing))
            } else {
                let all = [("Off", nil)] + subtitles.map { ($0.title, Optional($0.id)) }
                sections.append(.choice("Subtitles", of: all, chosen: model.subtitles) { model.subtitles = $0 })
                if model.subtitles != nil {
                    sections.append(UIMenu(title: "", options: .displayInline, children: [
                        look("Size", LanguageSettingsView.sizes, model.subtitleSize) { model.subtitleSize = $0 },
                        look("Position", LanguageSettingsView.places, model.subtitlePosition) { model.subtitlePosition = $0 },
                    ]))
                }
            }
            return sections
        }
    }

    private func look(
        _ name: String, _ all: [(value: UInt32, name: String)], _ now: UInt32, pick: @escaping (UInt32) -> Void
    ) -> UIMenu {
        // One set on the desktop may lie in between.
        let shown = all.first { $0.value == now }?.name ?? ""
        return .submenu(name, now: shown, [.choice("", of: all.map { ($0.name, $0.value) }, chosen: now, pick: pick)])
    }

    private var speedMenu: some View {
        MenuButton(
            label: "Speed", symbol: "gauge.with.dots.needle.50percent", title: model.rate == 1 ? "" : Self.name(ofRate: model.rate),
            margin: 8, value: Self.name(ofRate: model.rate), isOpen: $menuOpen
        ) {
            guard !model.inGroup else { return [UIMenu.none("Speed", "Stays normal while watching together")] }
            let rates = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2].map { (rate: Double) in (Self.name(ofRate: rate), rate) }
            // Without a heading: all of them just fit.
            return [UIMenu.choice("", of: rates, chosen: model.rate) { model.rate = $0 }]
        }
    }

    private var settingsMenu: some View {
        let sitting = model.sitting
        let sleeps = sitting.sleep != .off
        return MenuButton(
            label: "More", symbol: "ellipsis", value: sleeps ? "Sleep timer on" : "", isOpen: $menuOpen, goesBack: { panel == nil }
        ) {
            var rows: [UIMenuElement] = [
                UIMenu.submenu("Sleep Timer", now: sitting.sleepLabel, symbol: "moon", [
                    .choice("", of: Self.sleeps, chosen: sitting.sleep) { sitting.sleep($0) },
                ]),
                UIAction(title: "Sound and Subtitle Sync", image: UIImage(systemName: "slider.horizontal.3")) { _ in open(.sync) },
            ]
            if model.player.pictureInPicture.isSupported { rows.append(smallWindow) }
            rows.append(UIAction(title: "File Info", image: UIImage(systemName: "info.circle")) { _ in open(.info) })
            if model.songs != nil {
                rows.append(UIAction(title: "Songs", image: UIImage(systemName: SongsPick.symbol)) { _ in open(.songs) })
            }
            if let previous = model.previous {
                let action = UIAction(title: "Previous Episode", image: UIImage(systemName: "backward.end")) { _ in model.goOn(previous) }
                action.subtitle = app.hides(previous) ? previous.safeSubtitle : previous.subtitle
                rows.insert(action, at: 0)
            }
            return rows
        }
        .overlay(alignment: .topTrailing) {
            if sleeps {
                Image(systemName: "moon.fill")
                    .font(.system(size: 10))
                    .foregroundStyle(.white)
                    .padding(6)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
                    .transition(.opacity)
            }
        }
        .animation(Theme.appear, value: sleeps)
    }

    private var smallWindow: UIAction {
        let window = model.player.pictureInPicture
        let isOpen = window.isActive
        let action = UIAction(
            title: isOpen ? "Close Picture in Picture" : "Picture in Picture", image: UIImage(systemName: isOpen ? "pip.exit" : "pip.enter"),
            attributes: isOpen || model.mayFloat && window.isPossible ? [] : .disabled
        ) { _ in
            if isOpen { model.closeWindow() } else { model.openWindow() }
        }
        if model.inGroup { action.subtitle = "Not while watching together" }
        return action
    }

    /// Not over a video that ended while the menu was open.
    private func open(_ new: PlayerPanel) {
        if model.phase == .open { panel = new }
    }

    private static let sleeps: [(String, Sitting.Sleep)] = [
        ("Off", .off), ("When this ends", .atEnd), ("15 min", .after(minutes: 15)), ("30 min", .after(minutes: 30)),
        ("45 min", .after(minutes: 45)), ("1 hour", .after(minutes: 60)), ("1 hour 30 min", .after(minutes: 90)),
    ]

    private static func name(ofRate rate: Double) -> String { rate == 1 ? "Normal" : "\(rate.formatted(.number.locale(.words)))×" }
}

/// Some seconds on or back, as Settings says. The arrow goes round with each tap, and the number
/// stands still.
private struct SkipButton: View {
    let forward: Bool
    let seconds: UInt32
    let action: () -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var turns = 0.0

    var body: some View {
        Button {
            action()
            if !reduceMotion { turns += forward ? 1 : -1 }
        } label: {
            ZStack {
                SkipArrow(forward: forward, size: 32, drop: 1.9, turns: turns)
                Text("\(seconds)").font(.system(size: seconds < 100 ? 13 : 10, weight: .bold)).offset(y: 1)
            }
            .frame(width: 60, height: 60)
            .contentShape(.circle)
        }
        .buttonStyle(PlayerSymbolStyle())
        .controlGlass(in: .circle)
        .accessibilityLabel("\(forward ? "Forward" : "Back") \(seconds) \(seconds == 1 ? "second" : "seconds")")
    }
}

/// The round arrow of a skip, which goes round `turns` times, back if they are negative.
private struct SkipArrow: View {
    let forward: Bool
    /// Of the symbol, as a font's.
    let size: CGFloat
    /// How far the middle of the ring is below the symbol's, as the arrowhead stands
    /// out above it. Measured, as it doesn't grow evenly with the size.
    let drop: CGFloat
    let turns: Double

    var body: some View {
        let room = size * 2
        Image(systemName: forward ? "goforward" : "gobackward")
            .font(.system(size: size, weight: .medium))
            .frame(width: room, height: room)
            .rotationEffect(.degrees(turns * 360), anchor: UnitPoint(x: 0.5, y: 0.5 + drop / room))
            .animation(PlayerLook.turn, value: turns)
    }
}

/// Said for a moment after a double tap: the arrow of the skip buttons, larger, goes round
/// with every tap, and the seconds add up in it.
struct JumpSign: View {
    let forward: Bool
    let seconds: Int
    /// Another one with every tap.
    let number: Int

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The tap the arrow has gone round for.
    @State private var turned: Int

    init(forward: Bool, seconds: Int, number: Int) {
        self.forward = forward
        self.seconds = seconds
        self.number = number
        // It also goes round for the tap that brings it.
        _turned = State(initialValue: number - 1)
    }

    var body: some View {
        ZStack {
            SkipArrow(forward: forward, size: 60, drop: 3.1, turns: reduceMotion ? 0 : Double(forward ? turned : -turned))
            Text(words)
                .font(.system(size: wordsSize, weight: .bold).monospacedDigit())
                .contentTransition(reduceMotion ? .identity : .numericText(value: Double(seconds)))
                .offset(y: 3)
        }
        .foregroundStyle(.white)
        .frame(width: 108, height: 108)
        .signGlass(in: .circle)
        .onAppear { turned = number }
        .onChange(of: number) { turned = number }
        .accessibilityElement()
        .accessibilityLabel("\(seconds) \(seconds == 1 ? "second" : "seconds") \(forward ? "forward" : "back")")
    }

    /// Clear of the arrowhead as it passes.
    private var wordsSize: CGFloat { words.count < 3 ? 25 : words.count > 3 ? 12 : words.hasSuffix("m") ? 15 : 19 }

    /// Minutes from ten on, as the ring has no room for more digits.
    private var words: String {
        if seconds < 600 { return "\(seconds)" }
        return seconds % 60 == 0 ? "\(seconds / 60)m" : clock(Double(seconds))
    }
}

/// By itself, as it follows the position: what is around it doesn't have to be
/// drawn again each time.
private struct PlayerTimeline: View {
    let model: PlayerModel
    @Binding var scrubbing: Double?

    var body: some View {
        Timeline(position: model.shownPosition, length: model.length, chapters: model.chapters, songs: model.songParts, previews: model.previews, scrubbing: $scrubbing) {
            model.seek(to: $0)
        } pull: {
            model.pull(from: $0, to: $1)
        }
        .disabled(!model.canSeek)
    }
}

/// Turns around the pause button while the video loads.
private struct BufferRing: View {
    var body: some View {
        TimelineView(.animation) { now in
            Circle()
                .trim(from: 0, to: 0.25)
                .stroke(.white, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                .rotationEffect(.degrees(now.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1) * 360))
        }
        .frame(width: 94, height: 94)
        .allowsHitTesting(false)
        .accessibilityLabel("Loading")
    }
}
