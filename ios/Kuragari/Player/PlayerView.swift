import KuragariKit
import MPVUI
import SwiftUI

/// The video edge to edge, with its controls over it.
struct PlayerView: View {
    let model: PlayerModel

    @Environment(AppModel.self) private var app
    @Environment(\.verticalSizeClass) private var height
    @Environment(\.dynamicTypeSize) private var textSize
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @Environment(\.accessibilitySwitchControlEnabled) private var switches
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var showsControls: Bool
    /// What a following episode shows in place of the controls.
    @State private var name: StartName
    /// A tap has just brought them up. A second one is still for the picture.
    @State private var settles = false
    /// Counts what was touched, so the controls stay a while longer.
    @State private var touches = 0
    /// Counts the taps with two fingers, which are felt, as no button shows that
    /// they were heard.
    @State private var bothTaps = 0
    /// Where the timeline is held, while it is.
    @State private var scrubbing: Double?
    @State private var menuOpen = false
    @State private var volumeHeld = false
    @State private var panel: PlayerPanel?
    /// It loads for longer than a moment.
    @State private var lags: Bool
    /// It has waited for so long that it may never go on.
    @State private var waitsInVain = false
    /// Said for a moment after a double tap.
    @State private var jump: Jump?
    /// The note beside the skip button says its song.
    @State private var songIsOpen = false
    @State private var openSong: Song?

    init(model: PlayerModel) {
        self.model = model
        // VoiceOver and Switch Control need something to go to.
        let isQuiet = model.wentOnTo != nil && !UIAccessibility.takesTime
        _showsControls = State(initialValue: !isQuiet)
        _name = State(initialValue: isQuiet ? .due : .over)
        _lags = State(initialValue: !isQuiet)
    }

    private struct Jump: Equatable {
        var forward: Bool
        var seconds: Int
        var number: Int
    }

    private var player: MPVPlayer { model.player }

    /// Beyond it the title is cut to a word and the picture is covered.
    private static let largestText = DynamicTypeSize.accessibility1

    /// They were told of once.
    @AppStorage("player.gestures") private var knowsGestures = false

    /// The panels leave this much free at the right edge of the screen.
    @State private var safeEdge: CGFloat = 0
    /// The same at the bottom, for what is offered.
    @State private var safeBottom: CGFloat = 0
    /// Between the safe areas at the sides.
    @State private var width: CGFloat = 0
    /// How the picture sits on the screen.
    @State private var shownFit = Fit()

    var body: some View {
        ZStack {
            Color.clear
                .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.trailing } action: { safeEdge = $0 }
                .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.bottom } action: { safeBottom = $0 }
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            Color.black.ignoresSafeArea()
            picture
            // Nothing to show or hide under the message. Hidden from VoiceOver,
            // it would still be found.
            if !hasFailed { touchArea }
            if case let .failed(message) = model.phase {
                ContentUnavailableView {
                    Label(model.hasOpened ? "Playback Stopped" : "Can't Play This", systemImage: "exclamationmark.triangle")
                } description: {
                    Text(model.canConvert ? "\(message) Your server may be able to convert it to one that plays." : message)
                } actions: {
                    // Beside each other where there is room.
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 12) { failureButtons }
                        VStack(spacing: 12) { failureButtons }
                    }
                }
                // Its buttons have to stay on the screen.
                .dynamicTypeSize(...Self.largestText)
                .background(.black)
            } else {
                PlayerControls(
                    model: model, shown: controlsUp, name: name, countdownRoom: countdownRoom, settles: settles, marks: marks, lags: lags, songIsOpen: songIsOpen, scrubbing: $scrubbing, menuOpen: $menuOpen, volumeHeld: $volumeHeld,
                    panel: $panel, touches: $touches
                ) { dismiss() }
                    .padding(.trailing, besidePanel)
                    .dynamicTypeSize(...Self.largestText)
                // The controls have their own, around the pause button.
                if lags, !controlsUp {
                    ProgressView().controlSize(.large).tint(.white).allowsHitTesting(false)
                        .padding(.trailing, besidePanel).transition(.opacity)
                }
                if let groupNote { note(groupNote).padding(.trailing, besidePanel).transition(.opacity) }
                // The finger can still be there when the video is over.
                if model.isHurried, model.phase == .open { hurryLabel.padding(.trailing, besidePanel).transition(.opacity) }
                if let jump { jumpLabel(jump).padding(.trailing, besidePanel).transition(jumpEntrance(jump)) }
                offers.dynamicTypeSize(...Self.largestText)
                // Above the video also while it goes.
                panels.dynamicTypeSize(...Self.largestText).zIndex(1)
            }
        }
        .showsToasts(beside: panel == nil || panel == .sync ? 0 : PartsPanel.width + 12)
        .animation(PlayerLook.controls, value: controlsUp)
        .animation(Theme.appear, value: lags)
        .animation(reduceMotion ? Theme.appear : PlayerLook.panel, value: panel)
        .animation(Theme.appear, value: jump)
        .animation(Theme.appear, value: model.isHurried)
        .animation(Theme.appear, value: groupNote)
        // Its buttons answer; there is no other way out of an alert.
        .alert(
            "Start a rewatch?", isPresented: Binding(get: { model.asks != nil }, set: { _ in }), presenting: model.asks
        ) { offer in
            ForEach(Array(offer.choices.enumerated()), id: \.offset) { row, choice in
                Button(offer.choices.count == 1 ? "Start Rewatch" : row == 0 ? "All Seasons" : "Only This Season") {
                    answer(offer, choice)
                }
            }
            Button("Just Play", role: .cancel) { answer(offer, nil) }
        } message: { offer in
            Text(offer.detail)
        }
        .sheet(isPresented: Binding(get: { app.together.shows }, set: { app.together.shows = $0 })) { TogetherSheet() }
        .statusBarHidden()
        .persistentSystemOverlays(showsControls ? .automatic : .hidden)
        .task {
            // Only the app: with the whole view it would hold on to the model, and
            // no closed video would ever be let go.
            model.goOn = { [app] in app.playNext($0) }
            await open()
        }
        // Also once a video is ready, or a group was left, under the sheet.
        .onChange(of: isCovered) { _, covered in if covered { model.pauseUnderSheet() } }
        .onChange(of: app.together.shows) { _, shows in
            if !shows { model.sheetClosed(goesOn: app.together.group == nil && !app.together.entered) }
        }
        .onChange(of: model.sleeps) {
            app.toasts.say(model.phase == .open ? "The sleep timer paused playback" : "The sleep timer stopped playback", error: false, info: true)
            showsControls = true
        }
        .onChange(of: model.pausedToCancel) {
            app.toasts.say("Paused to cancel the skip for everyone", error: false, info: true)
            showsControls = true
        }
        .task(id: Hiding(can: hidesControls, touches: touches)) {
            guard hidesControls else { return }
            try? await Task.sleep(for: .seconds(3))
            // Paused as the app was left, it may only wake up now.
            if !Task.isCancelled, player.state.isPlaying { showsControls = false }
        }
        // Once there is a picture. What it waits for later doesn't bring it back.
        .onChange(of: name == .due && player.state.isPlaying) { _, starts in if starts { name = .shown } }
        .task(id: name) {
            guard name == .shown else { return }
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled { name = .gone }
        }
        .onChange(of: showsControls) { _, shows in if shows { name = .over } }
        // Nothing else would say why the picture stands still.
        .onChange(of: (name == .due || name == .shown) && model.phase == .open && player.isPaused) { _, stands in
            if stands { showsControls = true }
        }
        // Tapped just as they were leaving.
        .onChange(of: menuOpen) { _, open in if open { showsControls = true } }
        // A short wait, as after most jumps, needs no sign of its own.
        .task(id: waits) {
            if waits, model.phase == .open || model.phase == .opening && name == .due { try? await Task.sleep(for: .milliseconds(350)) }
            if !Task.isCancelled { lags = waits }
        }
        .task(id: settles) {
            guard settles else { return }
            try? await Task.sleep(for: .milliseconds(300))
            settles = false
        }
        .task(id: jump) {
            try? await Task.sleep(for: .milliseconds(700))
            if !Task.isCancelled { jump = nil }
        }
        .onChange(of: scrubbing != nil) { _, scrubs in model.isScrubbing = scrubs }
        .onChange(of: model.phase) { _, phase in
            // Nothing on the screen tells of them.
            if phase == .open, !knowsGestures, !voiceOver {
                knowsGestures = true
                app.toasts.say("Double-tap a side to skip, hold for 2×, pinch to fill", error: false, info: true)
            }
            if phase == .finished { dismiss() }
            // It would cover why playback stopped.
            if case .failed = phase { panel = nil }
            // It has nothing left to move or mark, and hides the next episode.
            // The list of what follows may stay open, but nothing waits for it
            // when the next one starts at once.
            if phase == .ending || phase == .ended, panel != .following || phase == .ended && model.countdown == 0 { panel = nil }
        }
        // It would stand beside the empty place of the skip button.
        .onChange(of: showsControls) { _, shows in if !shows { songIsOpen = false } }
        .onChange(of: songIsOpen) { _, opens in openSong = opens ? model.songNow?.song : nil }
        .onChange(of: app.playerSettings.showSongs) { _, shows in if shows { model.findSongs() } else { model.hideSongs() } }
        .onChange(of: model.showsNext) { _, shows in if shows { model.offerNextSeason() } }
        // The question after going back leads there too.
        .onChange(of: model.marking != nil) { _, marks in
            if marks { panel = .marking } else if panel == .marking { panel = nil }
        }
        .announces(groupNote)
        .announces(failure)
        .announces(offered)
        .onChange(of: panel) { _, panel in
            // VoiceOver was on a button that has gone.
            AccessibilityNotification.ScreenChanged().post()
            model.setsParts = panel == .parts || panel == .marking
            if panel != .marking { model.marking = nil }
        }
        .onChange(of: panel != nil || app.together.shows, initial: true) { _, covers in model.offersCovered = covers }
        .onChange(of: model.floatsByItself, initial: true) { _, does in
            player.pictureInPicture.allowsAutomaticStartFromInline = does
        }
        .onChange(of: model.mayFloat) { _, may in
            // The video ended, or a group took it over.
            if !may { model.closeWindow() }
        }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { model.returned() }
            guard phase == .background else { return }
            model.left()
            // Back here, it says why the picture stands still.
            showsControls = true
        }
        // A lost server or someone missing in the group mustn't keep the screen
        // on all night.
        .task(id: waitsAwake) {
            waitsInVain = false
            guard waitsAwake else { return }
            try? await Task.sleep(for: .seconds(5 * 60))
            if !Task.isCancelled { waitsInVain = true }
        }
        .onChange(of: keepsAwake, initial: true) { _, awake in
            UIApplication.shared.isIdleTimerDisabled = awake
        }
        .onDisappear {
            model.close()
            // The next episode may be on already.
            if app.playing == nil {
                UIApplication.shared.isIdleTimerDisabled = false
                model.sitting.over()
            }
        }
    }

    @ViewBuilder private var failureButtons: some View {
        Group {
            // A group has gone on by itself.
            if app.together.group != nil {
                Button("Close") { dismiss() }
                    .buttonStyle(PrimaryButtonStyle(fills: false))
            } else {
                if model.canConvert {
                    Button("Convert on Server") { app.playAgain(converted: true) }
                        .buttonStyle(PrimaryButtonStyle(fills: false))
                    // It may only have been the connection.
                    Button("Try Again") { app.playAgain() }
                        .buttonStyle(SecondaryButtonStyle(fills: false))
                } else {
                    Button("Try Again") { app.playAgain() }
                        .buttonStyle(PrimaryButtonStyle(fills: false))
                }
                Button("Close") { dismiss() }
                    .buttonStyle(SecondaryButtonStyle(fills: false))
            }
        }
        .fixedSize()
    }

    /// The sheet to watch together lies over a video that plays for nobody else.
    private var isCovered: Bool {
        app.together.shows && app.together.group == nil && model.phase == .open && !model.inGroup
    }

    private struct Hiding: Equatable {
        var can: Bool
        var touches: Int
    }

    private var waits: Bool { model.phase == .opening && model.asks == nil || model.phase == .ending || model.phase == .open && player.state.isTransient }

    /// Someone in the group still loads.
    private var waitsForGroup: Bool {
        model.phase == .open && model.inGroup && !model.isApart && app.together.group?.state == .waiting
    }

    /// The screen is on only for what is still to come. Not while paused by
    /// hand, or Play would find the time used up.
    private var waitsAwake: Bool { model.keepsAwake && waits || waitsForGroup }

    /// Whether the screen stays on.
    private var keepsAwake: Bool { (model.keepsAwake || waitsForGroup) && !waitsInVain || countsDown }

    /// Why it stands still although nobody here paused it.
    private var groupNote: String? {
        if waitsForGroup { return "Waiting for the group…" }
        return model.phase == .open && model.isApart ? "The group goes on. Press Play to catch up." : nil
    }

    /// The next episode is about to start.
    private var countsDown: Bool {
        model.phase == .ended && model.countdown != nil && !model.waitsForTap && panel == nil && !app.together.shows && !voiceOver && !switches
    }

    private func open() async {
        let session = app.session
        await model.open { app.failure($0, asked: session) }
    }

    /// At once, or the alert would come up again.
    private func answer(_ offer: RewatchOffer, _ choice: RewatchChoice?) {
        guard let held = model.answered() else { return }
        guard let choice else { return model.justPlay(held) }
        let session = app.session
        Task {
            if await app.rewatch(offer, choice) {
                await model.playAgain { app.failure($0, asked: session) }
            } else {
                model.justPlay(held)
            }
        }
    }

    /// The controls leave by themselves while the video plays untouched.
    private var hidesControls: Bool {
        showsControls && !voiceOver && !switches && !menuOpen && !volumeHeld && !songIsOpen && !app.together.shows && panel == nil && scrubbing == nil && player.state.isPlaying
    }

    private var controlsUp: Bool { showsControls && panel == nil || marks }

    /// Playing and seeking go on beside the panel.
    private var marks: Bool { panel == .marking }

    /// What the marking panel takes from everything inside the safe area.
    private var besidePanel: CGFloat { marks ? PartsPanel.width + 12 : 0 }
    /// The same from the picture, which goes to the edge of the screen.
    private var besidePicture: CGFloat { marks ? PartsPanel.width + 12 + safeEdge : 0 }

    // MARK: Picture

    /// Shown whole, or so large that it fills the screen.
    private var picture: some View {
        GeometryReader { screen in
            let fit = fit(in: screen.size)
            MPVVideoPlayer(player: player)
                .scaleEffect(fit.scale)
                .animation(reduceMotion ? nil : Theme.move, value: fit.scale)
                .onChange(of: fit, initial: true) { _, fit in
                    shownFit = fit
                    model.placeSubtitles(within: fit.visible)
                }
        }
        // The spot to mark must be in sight.
        .padding(.trailing, besidePicture)
        .ignoresSafeArea()
    }

    private struct Fit: Equatable {
        var scale = 1.0
        /// The shares of its width and height that are on screen.
        var visible = CGSize(width: 1, height: 1)
        /// All of its height, and what the screen has under it.
        var height: CGFloat = 0
        var under: CGFloat = 0
        /// Only there once the video is known.
        var known = false
    }

    private func fit(in screen: CGSize) -> Fit {
        guard let shape = player.mediaInformation.presentationDimensions?.aspectRatio, screen.width > 0, screen.height > 0 else { return Fit() }
        let whole = screen.width / screen.height > shape
            ? CGSize(width: screen.height * shape, height: screen.height)
            : CGSize(width: screen.width, height: screen.width / shape)
        guard model.sitting.fills else { return Fit(height: whole.height, under: (screen.height - whole.height) / 2, known: true) }
        let scale = max(screen.width / whole.width, screen.height / whole.height)
        let visible = CGSize(
            width: min(screen.width / (whole.width * scale), 1),
            height: min(screen.height / (whole.height * scale), 1)
        )
        let height = whole.height * scale
        return Fit(scale: scale, visible: visible, height: height, under: max(screen.height - height, 0) / 2, known: true)
    }

    // MARK: Touch

    /// A tap shows or hides the controls at once; two on one half of the
    /// picture jump that way, and one that stays plays at double speed. Two
    /// fingers tap to pause or play, and pull it over the whole screen and back.
    private var touchArea: some View {
        TouchArea { tapped() } twice: { jump(forward: $0) } both: { tappedWithBoth() } pinched: { model.sitting.fills = $0 } held: { held($0) }
            // Its halves are the picture's.
            .padding(.trailing, besidePicture)
            .ignoresSafeArea()
            .accessibilityElement()
            .accessibilityLabel(panel != nil && !marks ? "Close panel" : showsControls ? "Hide controls" : "Show controls")
            .accessibilityAddTraits(.isButton)
            .accessibilityAction { tapped() }
            .sensoryFeedback(.selection, trigger: model.sitting.fills)
            .sensoryFeedback(.impact(weight: .light), trigger: bothTaps)
            .sensoryFeedback(.impact(weight: .light), trigger: model.isHurried) { _, on in on }
    }

    private var hasFailed: Bool { if case .failed = model.phase { true } else { false } }

    private func held(_ on: Bool) {
        guard panel == nil || !on else { return }
        model.hurry(on)
        // They would lie over what goes by.
        if model.isHurried { showsControls = false }
    }

    private func tapped() {
        switch panel {
        case nil:
            showsControls.toggle()
            settles = showsControls && !voiceOver
        // A stray tap mustn't lose what was marked.
        case .marking: break
        case .sync, .following, .parts, .info, .songs:
            panel = nil
            settles = showsControls && !voiceOver
        }
    }

    /// Leaves the picture as it is: the controls neither come nor go.
    private func tappedWithBoth() {
        guard model.phase == .open else { return }
        touches += 1
        bothTaps += 1
        // This pause needs no explanation.
        if name != .over { name = .gone }
        model.togglePlayback()
        settles = false
    }

    private func jump(forward: Bool) {
        guard model.canSeek else { return tapped() }
        // The first of the two taps may have brought them up.
        showsControls = false
        settles = false
        let step = Int(model.settings.skipLength)
        model.seek(to: model.position + Double(forward ? step : -step))
        let goesOn = jump?.forward == forward
        jump = Jump(forward: forward, seconds: (goesOn ? jump?.seconds ?? 0 : 0) + step, number: (jump?.number ?? 0) + 1)
    }

    /// At the top, clear of the finger and of the subtitles.
    private var hurryLabel: some View {
        Label("2×", systemImage: "forward.fill")
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.white)
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .background(.ultraThinMaterial, in: .capsule)
            .padding(.top, 16)
            .frame(maxHeight: .infinity, alignment: .top)
            .allowsHitTesting(false)
            .dynamicTypeSize(...Self.largestText)
            .accessibilityLabel("Double speed")
    }

    private func jumpLabel(_ jump: Jump) -> some View {
        Label {
            Text("\(jump.seconds) s").contentTransition(reduceMotion ? .identity : .numericText(value: Double(jump.seconds)))
        } icon: {
            Image(systemName: jump.forward ? "forward.fill" : "backward.fill")
        }
        .font(.title3.weight(.semibold).monospacedDigit())
        .foregroundStyle(.white)
        .padding(.horizontal, 20)
        .padding(.vertical, 12)
        .background(.ultraThinMaterial, in: .capsule)
        .frame(maxWidth: .infinity, alignment: jump.forward ? .trailing : .leading)
        .padding(.horizontal, 48)
        .allowsHitTesting(false)
        // The other way is another one.
        .id(jump.forward)
    }

    /// It comes in the way the video goes.
    private func jumpEntrance(_ jump: Jump) -> AnyTransition {
        reduceMotion ? .opacity : .opacity.combined(with: .offset(x: jump.forward ? -20 : 20))
    }

    /// Under the button in the middle.
    private func note(_ text: String) -> some View {
        Text(text)
            .font(.subheadline.weight(.medium))
            .foregroundStyle(.white)
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .background(.ultraThinMaterial, in: .capsule)
            .offset(y: 68)
            .allowsHitTesting(false)
            .dynamicTypeSize(...Self.largestText)
    }

    // MARK: Panels

    private var panels: some View {
        openPanel
            .accessibilityElement(children: .contain)
            // Playing and seeking go on beside the one that marks.
            .accessibilityAddTraits(panel == nil || marks ? [] : .isModal)
            .accessibilityAction(.escape) { panel = nil }
    }

    @ViewBuilder private var openPanel: some View {
        switch panel {
        case .sync:
            SyncPanel(model: model) { panel = nil }
                .padding(.top, 12)
                .frame(maxHeight: .infinity, alignment: .top)
                .transition(reduceMotion ? .opacity : .offset(y: -240))
        case .following:
            FollowingPanel(episodes: model.following) { app.playNext($0) } close: { panel = nil }
                .frame(maxWidth: .infinity, alignment: .trailing)
                .transition(fromTheRight)
        case .info:
            InfoPanel(facts: model.fileInfo) { panel = nil }
                .frame(maxWidth: .infinity, alignment: .trailing)
                .transition(fromTheRight)
        case .songs:
            if let of = model.songs {
                SongsPanel(of: of, leaves: model.pauseToLeave) { panel = nil }
                    .frame(maxWidth: .infinity, alignment: .trailing)
                    .transition(fromTheRight)
            }
        case .parts:
            PartsPanel(model: model) { panel = nil }
                .frame(maxWidth: .infinity, alignment: .trailing)
                .transition(fromTheRight)
        case .marking:
            if let marking = model.marking {
                MarkPanel(model: model, marking: marking) { panel = nil }
                    .frame(maxWidth: .infinity, alignment: .trailing)
                    .transition(fromTheRight)
            }
        case nil:
            EmptyView()
        }
    }

    /// All the way, as fading would flatten the glass.
    private var fromTheRight: AnyTransition { reduceMotion ? .opacity : .offset(x: PartsPanel.width + safeEdge + 24) }

    // MARK: Offers

    /// Skip intro at the right, over the timeline, or the next episode. One at a
    /// time, the first that has a say, and none beside a panel.
    private var offers: some View {
        let next = panel == nil && model.showsNext ? model.next : nil
        let doubt = panel == nil && next == nil ? shownDoubt : nil
        let hasCard = panel != nil || next != nil || doubt != nil
        // The picture of the spot under the finger is there then.
        let isBusy = hasCard || scrubbing != nil
        // Also over the next episode's card, as a pull can end in the credits.
        let pulledFrom = isBusy && next == nil || scrubbing != nil || model.phase != .open ? nil : model.pulledFrom
        let back = isBusy || model.skipsIn != nil || pulledFrom != nil ? nil : model.wayBack
        let ahead = isBusy || back != nil || pulledFrom != nil ? nil : shownAhead
        // Out of sight, its button has a place only while it is alone there.
        let givesWay = skipIsAway && pulledFrom != nil
        let part = isBusy || back != nil || ahead != nil || givesWay ? nil : model.skippable
        let counts = part != nil && model.skipsIn != nil
        // The part skipped just before this one.
        let earlier = counts && pulledFrom == nil ? model.wayBack : nil
        // While a skip counts down, its buttons need the room.
        let song = panel == nil && scrubbing == nil && doubt == nil && !counts ? shownSong : nil
        return ZStack(alignment: .bottomTrailing) {
            Color.clear.allowsHitTesting(false)
            if let next {
                // On a phone on its side there is room only beside the card: at its
                // top over the subtitles, or at its foot under the play button.
                let isBeside = height == .compact
                let layout = isBeside ? AnyLayout(HStackLayout(alignment: showsControls ? .bottom : .top, spacing: 8)) : AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
                layout {
                    if let song { SongNote(song: song, isOpen: $songIsOpen, leaves: model.pauseToLeave).transition(entrance) }
                    VStack(alignment: .trailing, spacing: 8) {
                        if let pulledFrom { pullButton(from: pulledFrom) }
                        NextCard(next: next, over: model.phase == .ended, skipped: skippedEnd, seconds: model.countdown, endsIn: model.endsIn, held: holdsCountdown) {
                            // The server may have named another since it began to count.
                            app.playNext(model.next ?? next)
                        } decline: {
                            if skippedEnd != nil {
                                app.watchSkippedEnd()
                            } else if model.phase == .ended {
                                dismiss()
                            } else if model.endsIn != nil {
                                model.stopAfterThis()
                                app.toasts.say("Stops when this ends", error: false, info: true)
                            } else {
                                model.watchCredits()
                            }
                        } close: { dismiss() } counting: {
                            if model.phase == .open, model.endsIn == nil { model.creditsLeft = $0 }
                        }
                            // On a phone on its side, a larger one would push the
                            // button over the volume.
                            .dynamicTypeSize(pulledFrom != nil && height == .compact ? ...DynamicTypeSize.large : ...DynamicTypeSize.accessibility5)
                    }
                }
                .padding(.bottom, overControls)
                .transition(entrance)
            }
            if let doubt {
                DoubtCard(doubt: doubt) {
                    model.mark(doubt.kind)
                } moves: {
                    moves(doubt)
                } close: {
                    close(doubt)
                } expire: {
                    model.doubt = nil
                }
                .id(doubt)
                .padding(.bottom, overControls)
                .transition(entrance)
            }
            // Not in one container of glass, in which it doesn't fade.
            HStack(spacing: 8) {
                if next == nil, let song { SongNote(song: song, isOpen: $songIsOpen, leaves: model.pauseToLeave).transition(entrance) }
                if let back {
                    Button { model.goBack() } label: {
                        HStack(spacing: 12) {
                            Text(back.label).foregroundStyle(.white.opacity(0.85)).lineLimit(1)
                            Text("Go Back").fontWeight(.semibold).fixedSize()
                        }
                        .offerLabel()
                    }
                    .offerButton(entrance)
                    .accessibilityLabel("\(back.label), go back")
                    .accessibilityInputLabels(["Go back"])
                }
                if next == nil, let pulledFrom { pullButton(from: pulledFrom) }
                if let ahead {
                    skipButton(ahead.titleCased) { model.jumpAhead() }
                }
                if let earlier {
                    Button { model.goBack() } label: {
                        Label("Go Back", systemImage: "arrow.uturn.backward").fixedSize().offerLabel()
                    }
                    .offerButton(entrance)
                    .accessibilityLabel("\(earlier.label), go back")
                    .accessibilityInputLabels(["Go back"])
                }
                if counts {
                    Button { model.cancelSkip() } label: { Text("Cancel").fixedSize().offerLabel() }
                        .offerButton(entrance)
                        .accessibilityLabel("Don't skip")
                        .accessibilityInputLabels(["Cancel", "Don't skip"])
                }
                if let part {
                    skipButton(model.skipsIn.map { "\(part.label.titleCased) in \($0) s" } ?? part.label.titleCased, isAway: skipIsAway) { model.skip() }
                }
            }
            // As much as the title leaves, unless that is hidden.
            .frame(maxWidth: offersWidth(counts: counts), alignment: .trailing)
            // They move up with the controls, and like them leave the second of
            // two taps to the picture.
            .allowsHitTesting(!settles)
            .padding(.bottom, showsControls ? OfferPlace.overTimeline : overSubtitles)
        }
        .padding(.horizontal, 16)
        .padding(.bottom, Self.underOffers)
        .animation(reduceMotion ? nil : PlayerLook.controls, value: overSubtitles)
        .animation(reduceMotion ? nil : PlayerLook.controls, value: showsControls)
        .animation(Theme.appear, value: scrubbing == nil)
        .animation(reduceMotion ? Theme.appear : Theme.move, value: model.showsNext)
        .animation(reduceMotion ? Theme.appear : Theme.move, value: model.skippable)
        .animation(reduceMotion ? Theme.appear : Theme.move, value: model.wayBack)
        .animation(reduceMotion ? Theme.appear : Theme.move, value: model.pulledFrom)
        .animation(reduceMotion ? Theme.appear : Theme.move, value: shownAhead)
        .animation(reduceMotion ? Theme.appear : Theme.move, value: shownDoubt)
        .animation(reduceMotion ? Theme.appear : Theme.move, value: song)
        .animation(reduceMotion ? Theme.appear : Theme.move, value: model.skipsIn == nil)
    }

    /// Beside a name at the start. On the narrowest iPhone the button's words
    /// give way, so the season and episode number stay.
    private var countdownRoom: CGFloat {
        min(PlayerLook.pairRoom(in: textSize), max(PlayerLook.cardRoom, width - 160))
    }

    private func offersWidth(counts: Bool) -> CGFloat {
        // The note says its song, and the title has made room.
        if songIsOpen { return .infinity }
        if name == .shown, counts { return countdownRoom - 16 }
        if name != .shown, counts || !showsControls { return .infinity }
        return max(PlayerLook.room(for: model, in: textSize), PlayerLook.offerRoom) - 16
    }

    /// What VoiceOver says when an offer comes up, as `offers` picks it.
    private var offered: String? {
        guard panel == nil else { return nil }
        if model.showsNext, let next = model.next {
            return "Up next: \(next.title), \(app.hides(next) ? next.safeSubtitle : next.subtitle)"
        }
        if let shownDoubt { return shownDoubt.question }
        if model.skipsIn != nil { return model.skippable.map { "\($0.label) in a moment. There is a button to cancel." } }
        if model.phase == .open, let from = model.pulledFrom { return "There is a button to go back to \(clock(from))." }
        if let back = model.wayBack { return "\(back.label). There is a button to go back." }
        return model.skippable?.label
    }

    private var failure: String? { if case let .failed(message) = model.phase { message } else { nil } }

    private func pullButton(from seconds: Double) -> some View {
        let label = "Back to \(clock(seconds))"
        return Button { model.undoPull() } label: {
            Label(label, systemImage: "arrow.uturn.backward").monospacedDigit().fixedSize().offerLabel()
        }
        .offerButton(entrance)
        .accessibilityInputLabels([label, "Go back"])
    }

    /// It was there for long enough. Without the controls it is out of sight.
    /// VoiceOver and Switch Control have all the time they need.
    private var skipIsAway: Bool { model.skipIsOld && !showsControls && !voiceOver && !switches }

    /// `isAway`: it stays in its place unseen, until the controls show.
    private func skipButton(_ label: String, isAway: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label(label, systemImage: "forward.end.fill")
                .fontWeight(.semibold)
                .monospacedDigit()
                // The name of a part can be long. The seconds after it stay.
                .truncationMode(.middle)
                .offerLabel()
        }
        .buttonStyle(PlayerSymbolStyle())
        .glass()
        // On the glass itself, which a faded parent would flatten.
        .animation(Theme.appear) { $0.opacity(isAway ? 0 : 1) }
        .allowsHitTesting(!isAway)
        .accessibilityHidden(isAway)
        .transition(entrance)
    }

    /// The one opened by a tap stays until it closes, also when its time is over.
    private var shownSong: Song? {
        if songIsOpen, let openSong { return openSong }
        return model.songNow.flatMap { $0.alone || showsControls ? $0.song : nil }
    }

    /// A countdown must be in sight, so the question waits for it.
    private var shownDoubt: PlayerModel.Doubt? { model.skipsIn == nil ? model.doubt : nil }

    /// For up to half the episode, so not over the bare picture.
    private var shownAhead: String? { showsControls && model.skippable == nil ? model.ahead : nil }

    /// Not in a group, which has gone on.
    private var skippedEnd: String? {
        model.phase == .ended && app.together.group == nil ? model.skippedEnd?.watch : nil
    }

    private func moves(_ doubt: PlayerModel.Doubt) {
        model.doubt = nil
        do {
            try model.changeParts { try $0.partMoves(kind: doubt.kind) }
            app.toasts.say("From now on you get a button instead", error: false, info: true)
        } catch {
            app.toasts.say(AppModel.message(of: error), error: true)
        }
    }

    private func close(_ doubt: PlayerModel.Doubt) {
        do {
            try model.closeQuestion(about: doubt)
        } catch {
            app.toasts.say(AppModel.message(of: error), error: true)
        }
    }

    /// What is offered goes down to the edge once there is room.
    private var overControls: CGFloat { showsControls ? OfferPlace.overTimeline : OfferPlace.low }

    /// The buttons don't go all the way down over subtitles.
    private var overSubtitles: CGFloat {
        guard shownFit.known, model.subtitles != nil else { return OfferPlace.low }
        let picture = OfferPlace.Picture(
            bottom: shownFit.under - safeBottom - Self.underOffers, height: shownFit.height * shownFit.visible.height,
            whole: shownFit.height, scale: min(shownFit.visible.width, shownFit.visible.height)
        )
        return OfferPlace.clear(of: picture, size: model.subtitleSize, position: model.subtitlePosition)
    }

    /// Between what is offered at its lowest and the safe area.
    private static let underOffers: CGFloat = 8

    /// Nobody is taken to the next episode while they're doing something.
    private var holdsCountdown: Bool {
        model.waitsForTap || app.together.shows || model.phase == .open && (showsControls || menuOpen || scrubbing != nil || !player.state.isPlaying)
    }

    private var entrance: AnyTransition {
        // What one takes the place of is gone first.
        .asymmetric(
            insertion: (reduceMotion ? AnyTransition.opacity : AnyTransition.opacity.combined(with: .offset(y: 12))).animation(Theme.move.delay(0.1)),
            removal: .opacity.animation(.easeOut(duration: 0.12))
        )
    }
}

private extension View {
    /// The words of what is offered over the video.
    func offerLabel() -> some View {
        font(.subheadline)
            .lineLimit(1)
            .padding(.horizontal, 18)
            .frame(minHeight: 44)
            .contentShape(.capsule)
    }

    /// Its glass, which is what comes and goes.
    func offerButton(_ entrance: AnyTransition) -> some View {
        buttonStyle(PlayerSymbolStyle()).glass().transition(entrance)
    }
}

/// The next episode, which starts by itself after a countdown if Settings
/// says so.
private struct NextCard: View {
    let next: NextEpisode
    /// The video is at its end, and not just in its credits.
    let over: Bool
    /// "Watch Credits", if the end was skipped by itself.
    let skipped: String?
    /// How long the countdown is, `nil` for none.
    let seconds: Int?
    /// Over the last seconds of the video, how many are left. They count for
    /// it, and its end starts the next one.
    let endsIn: Int?
    let held: Bool
    let play: () -> Void
    let decline: () -> Void
    let close: () -> Void
    /// Told what is left of the countdown.
    let counting: (Int) -> Void

    @Environment(AppModel.self) private var app
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @Environment(\.accessibilitySwitchControlEnabled) private var switches
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.verticalSizeClass) private var height
    @Environment(\.dynamicTypeSize) private var textSize
    @State private var counted = 0

    private var left: Int { max((seconds ?? 0) - counted, 0) }
    /// With VoiceOver or Switch Control there is all the time one needs.
    private var counts: Bool { seconds != nil && endsIn == nil && !held && !voiceOver && !switches && scenePhase == .active }
    private var announced: Int? { endsIn ?? (counts ? left : nil) }
    private var no: String { skipped ?? (over ? "Close" : endsIn != nil ? "Stop After This" : "Watch Credits") }

    @ViewBuilder private var answers: some View {
        Button(no, action: decline).buttonStyle(SecondaryButtonStyle(size: .regular))
        Button("Play Now", action: play).buttonStyle(PlayButtonStyle(size: .regular))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                Artwork(address: next.imageUrl, side: 112, symbol: "tv", blurs: app.hides(next))
                    // Another episode mustn't show the picture of the one before,
                    // not blurred any more, while its own loads.
                    .id(next.id)
                    .frame(width: 112, height: 63)
                    .clipShape(.rect(cornerRadius: Theme.artRadius))
                VStack(alignment: .leading, spacing: 2) {
                    Text(announced.map { "Up Next in \($0) s" } ?? "Up Next")
                        // Clear of the button that closes.
                        .padding(.trailing, skipped == nil ? 0 : 24)
                        .font(.caption.weight(.medium).monospacedDigit())
                        .foregroundStyle(Theme.accent)
                    Text(next.title).font(.subheadline.weight(.semibold)).lineLimit(1)
                    // On a phone on its side, a third line would push the card over the volume.
                    Text(app.hides(next) ? next.safeSubtitle : next.subtitle).font(.caption).foregroundStyle(.white.opacity(0.75)).lineLimit(textSize.isAccessibilitySize && height != .compact ? 3 : 2)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .accessibilityElement(children: .combine)
            // The button that closes otherwise leads back to what was skipped.
            .overlay(alignment: .topTrailing) {
                if skipped != nil { PanelCloseButton(action: close).padding(-10) }
            }
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) { answers }
                if height == .compact {
                    // One over the other, they'd reach the buttons at the top.
                    HStack(spacing: 8) { answers }.dynamicTypeSize(.large)
                } else {
                    VStack(spacing: 8) { answers }
                }
            }
            .lineLimit(1)
            .minimumScaleFactor(0.75)
        }
        .foregroundStyle(.white)
        .padding(14)
        .frame(maxWidth: 320)
        .cardGlass()
        .onChange(of: left, initial: true) { counting(left) }
        // Back in the credits, they have all of their countdown again.
        .onChange(of: endsIn == nil) { _, isGone in if isGone, !over { counted = 0 } }
        .task(id: counts) {
            while counts, left > 0 {
                try? await Task.sleep(for: .seconds(1))
                guard !Task.isCancelled else { return }
                counted += 1
            }
            if counts { play() }
        }
    }
}
