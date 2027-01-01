import KuragariKit
import Observation
import SwiftUI

/// What the app has to say for a moment. The messages stack: the front one can
/// be read, up to two show behind it, and the rest wait. Those with a button
/// are in front, then the newest. A tap spreads them out.
///
/// The time of a message only runs while it is in front, so none is lost
/// behind another. That of a button runs in any case, since what it takes back
/// is carried out at its end.
@Observable
final class Toasts {
    struct Toast: Equatable, Identifiable {
        let id: Int
        var message: String
        var error: Bool
        /// It only tells something: nothing was done.
        var info = false
        var offer: Offer?
        var about: MessageAbout?
        /// `message` in parts, where it is about one title on the services.
        var told: ToldOf?
    }

    /// A button on a message.
    struct Offer: Equatable {
        /// Unlike any other's.
        let id: UInt64
        let label: String
        /// How long it stays, if not `offerSeconds`.
        var seconds: UInt32?
        let action: () -> Void

        static func == (a: Offer, b: Offer) -> Bool { a.id == b.id }
    }

    /// How many are in the stack. The others wait behind it.
    static let most = 3
    /// Less time than this isn't worth coming back for: such a message was
    /// read before another covered it.
    private static let glimpse = Duration.seconds(1.5)
    /// How long the stack stays spread out after a tap.
    private static let spreadTime = Duration.seconds(6)
    /// How long a button waits that took the place of another one: the second
    /// tap of two quick ones was not meant for it.
    static let settling = Duration.milliseconds(400)

    /// The front one first.
    private var all: [Toast] = []
    var shown: [Toast] { Array(all.prefix(Self.most)) }
    /// All can be read. Meanwhile the time of those without a button stands
    /// still.
    private(set) var isSpread = false
    /// How high a page's own switch over the tab bar is, which they stay clear
    /// of.
    var lift: CGFloat = 0
    /// Which messages the user wants. Changed with `AppModel.setMessages`.
    var settings = MessageSettings(sync: true, lists: true, requests: true, downloads: true)
    private var count = 0
    /// Where they can show, the one on top last. Only that one does, or a
    /// message would also be seen behind an open sheet.
    private var places: [UUID] = []

    /// What is left of the time of those without a button.
    @ObservationIgnored private var left: [Int: Duration] = [:]
    /// The one whose time runs.
    @ObservationIgnored private var running: (id: Int, since: ContinuousClock.Instant, clock: Task<Void, Never>)?
    @ObservationIgnored private var closing: Task<Void, Never>?
    /// Since when the front one is where another button was.
    @ObservationIgnored private var tookPlace: (id: Int, at: ContinuousClock.Instant)?

    func isOnTop(_ place: UUID) -> Bool { places.last == place }

    func open(_ place: UUID) { if !places.contains(place) { places.append(place) } }

    func close(_ place: UUID) { places.removeAll { $0 == place } }

    /// How long an offer stays.
    static var offerSeconds: UInt32 { UIAccessibility.takesTime ? 20 : 6 }

    /// `info`: it only tells something, so it has the sign for that instead of
    /// the tick for what was done.
    /// `group`: the switch in Settings that turns the message off. Errors and
    /// what has a button show either way.
    /// `about`: it takes the place of one about the same that still shows.
    /// `told`: shown in place of `message`, which VoiceOver still reads.
    func say(
        _ message: String, error: Bool, info: Bool = false, offer: Offer? = nil, group: MessageGroup? = nil, about: MessageAbout? = nil, told: ToldOf? = nil
    ) {
        if !error, offer == nil, let group, !settings.shows(group) { return }
        var (message, about, told) = (message, about, told)
        let old = offer == nil ? all.firstIndex { isSame($0, message, error, about) } : nil
        if let old, let was = all[old].about, let now = about {
            let joined = joinMessages(before: was, new: now)
            about = joined.about
            if let several = joined.message {
                // It counts titles now.
                (message, told) = (several, nil)
            }
        }
        UIAccessibility.say(offer.map { "\(message). There is a button to \($0.label.lowercased())." } ?? message)

        let at = offer == nil ? all.prefix { $0.offer != nil }.count : 0
        let front = all.first
        let id: Int
        if let old, old == at {
            // In front of the others already: its words just change.
            id = all[old].id
            (all[old].message, all[old].error, all[old].info, all[old].about, all[old].told) = (message, error, info, about, told)
        } else {
            if let old { remove(all[old].id) }
            count += 1
            id = count
            all.insert(Toast(id: id, message: message, error: error, info: info, offer: offer, about: about, told: told), at: at)
        }
        if offer == nil {
            // From the start again.
            if running?.id == id { stop() }
            left[id] = .seconds(error ? 6 : 3)
        } else {
            let seconds = offer?.seconds ?? Self.offerSeconds
            Task {
                try? await Task.sleep(for: .seconds(Int(seconds)))
                dismiss(id)
            }
        }
        noteChange(from: front)
        turn()
    }

    private func noteChange(from old: Toast?) {
        guard old?.offer != nil, let new = all.first, new.offer != nil, new.id != old?.id else { return }
        tookPlace = (new.id, .now)
    }

    private func isSame(_ toast: Toast, _ message: String, _ error: Bool, _ about: MessageAbout?) -> Bool {
        guard toast.offer == nil else { return false }
        if toast.about == nil, about == nil { return toast.error == error && toast.message == message }
        return toast.about?.what == about?.what
    }

    /// The offer no longer stands.
    func end(offer id: UInt64) {
        if let toast = all.first(where: { $0.offer?.id == id }) { dismiss(toast.id) }
    }

    func take(_ offer: Offer) {
        // A finger can still be on one whose time is up.
        guard all.contains(where: { $0.offer == offer }) else { return }
        if let tookPlace, tookPlace.at.duration(to: .now) < Self.settling, all.first(where: { $0.id == tookPlace.id })?.offer == offer { return }
        end(offer: offer.id)
        offer.action()
    }

    /// Its time is up, or it was swiped away. What its button would have taken
    /// back goes on as if it had not been tapped.
    func dismiss(_ id: Int) {
        let front = all.first
        remove(id)
        noteChange(from: front)
        turn()
    }

    func spread(_ on: Bool) {
        closing?.cancel()
        isSpread = on && all.count > 1
        if isSpread {
            closing = Task {
                try? await Task.sleep(for: Self.spreadTime)
                if !Task.isCancelled { spread(false) }
            }
        }
        turn()
    }

    private func remove(_ id: Int) {
        if running?.id == id { stop() }
        all.removeAll { $0.id == id }
        left[id] = nil
    }

    /// Stops the time that runs, and notes what is left of it.
    private func stop() {
        guard let running else { return }
        running.clock.cancel()
        left[running.id]? -= running.since.duration(to: .now)
        self.running = nil
    }

    /// Lets the time of the front one run, after any change.
    private func turn() {
        if all.count < 2, isSpread {
            closing?.cancel()
            isSpread = false
        }
        let front = all.first.flatMap { $0.offer == nil && !isSpread ? $0.id : nil }
        if front == nil || front != running?.id { stop() }
        if !isSpread {
            for toast in all.dropFirst() where (left[toast.id] ?? Self.glimpse) < Self.glimpse {
                if toast.error { left[toast.id] = Self.glimpse } else { remove(toast.id) }
            }
        }
        guard let front, running == nil else { return }
        let time = max(left[front] ?? .zero, .zero)
        running = (front, .now, Task {
            try? await Task.sleep(for: time)
            if !Task.isCancelled { dismiss(front) }
        })
    }
}

extension MessageAbout {
    /// The newest word on `what` replaces the one before, also an error.
    static func latest(_ what: String) -> MessageAbout { MessageAbout(what: what, items: [], several: "") }
}

private extension MessageSettings {
    func shows(_ group: MessageGroup) -> Bool {
        switch group {
        case .sync: sync
        case .lists: lists
        case .requests: requests
        case .downloads: downloads
        }
    }
}

extension View {
    /// Shows the messages at the top, under the bar with its buttons: most
    /// sheets have their main button at the bottom.
    /// `leaving`: this is about to close, and what is under it shows them.
    /// `beside`: how wide a panel at its right end is, which they stay clear of.
    func showsToasts(leaving: Bool = false, beside: CGFloat = 0) -> some View { modifier(ShowsToasts(leaving: leaving, beside: beside)) }

    /// Shows them in the thumb's reach, over the tab bar
    /// and the card that takes `covered`, and over the `notice`, which is above
    /// the keyboard too.
    func showsToasts(overTabBar covered: CGFloat, notice: CGFloat) -> some View { modifier(ShowsToasts(leaving: false, covered: covered, notice: notice)) }

    /// Shows them at the bottom of a sheet that has no button there.
    /// `foot`: how much of the bottom its page keeps clear, with a search field
    /// there and the keyboard. 0 for only what the iPhone itself takes.
    func showsToasts(overFoot foot: CGFloat) -> some View { modifier(ShowsToasts(leaving: false, foot: foot)) }
}

private struct ShowsToasts: ViewModifier {
    let leaving: Bool
    var beside: CGFloat = 0
    /// Over the tab bar and this much more.
    var covered: CGFloat?
    var notice: CGFloat = 0
    /// Over this much of a sheet's bottom.
    var foot: CGFloat?

    @Environment(AppModel.self) private var app
    @State private var place = UUID()
    /// What the iPhone itself takes at the bottom, or its keyboard.
    @State private var edge: CGFloat = 34

    /// From the edge, or from the keyboard and the search field on it.
    private var bottom: CGFloat {
        // Not the one less the other: the keyboard's changes before the field's.
        if let foot { return max(foot, edge) + 8 }
        guard let covered else { return 0 }
        return notice + (edge > 100 ? 80 : TabBar.height(over: edge) + covered + app.toasts.lift + 8)
    }
    private var isLow: Bool { covered != nil || foot != nil }

    func body(content: Content) -> some View {
        content.overlay(alignment: isLow ? .bottom : .top) {
            ToastStack(toasts: app.toasts, shown: app.toasts.isOnTop(place) ? app.toasts.shown : [], isLow: isLow, beside: beside)
                .padding(.top, isLow ? 0 : 56)
                .padding(.bottom, bottom)
                .padding(.trailing, beside)
                .frame(maxHeight: .infinity, alignment: isLow ? .bottom : .top)
                // `foot` is from the sheet's own edge.
                .ignoresSafeArea(edges: foot == nil ? [] : .bottom)
                .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.bottom } action: { edge = $0 }
                .animation(Theme.move, value: app.toasts.lift)
                .animation(Theme.move, value: notice)
                .animation(Theme.move, value: foot.map { max($0, edge) })
        }
        .onAppear { if !leaving { app.toasts.open(place) } }
        .onDisappear { app.toasts.close(place) }
        .onChange(of: leaving) { if leaving { app.toasts.close(place) } }
    }
}

/// The front one is at the edge, the others behind it further in.
private struct ToastStack: View {
    let toasts: Toasts
    let shown: [Toasts.Toast]
    let isLow: Bool
    let beside: CGFloat

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @Environment(\.accessibilitySwitchControlEnabled) private var switchControl
    /// How large each is by itself.
    @State private var sizes: [Int: CGSize] = [:]
    /// Those on their way out of the screen after a swipe. The others close up
    /// meanwhile, and these keep the place they had.
    @State private var flying: [Placed] = []

    /// A message and where it is: how many are in front of it, and how far in
    /// from the edge.
    private struct Placed: Identifiable {
        let toast: Toasts.Toast
        let depth: Int
        let way: CGFloat
        var flies = false
        var id: Int { toast.id }
    }

    private static let gap: CGFloat = 8

    /// With VoiceOver every button has to be in reach.
    private var isSpread: Bool { toasts.isSpread || voiceOver || switchControl }

    var body: some View {
        ZStack(alignment: isLow ? .bottom : .top) {
            // With Reduce Motion nothing travels: one fades into the other.
            if reduceMotion, isSpread { stack(isSpread: true) } else { stack(isSpread: isSpread) }
        }
        .animation(Theme.move, value: shown)
        .animation(Theme.move, value: isSpread)
        .onChange(of: shown.map(\.id)) { _, ids in sizes = sizes.filter { ids.contains($0.key) } }
    }

    private func stack(isSpread: Bool) -> some View {
        ZStack(alignment: isLow ? .bottom : .top) {
            ForEach(placed(isSpread: isSpread)) { one in
                let (toast, depth) = (one.toast, one.depth)
                ToastView(
                    toasts: toasts, toast: toast, beside: beside,
                    isCovered: depth > 0 && !isSpread && !one.flies, front: shown.first.flatMap { sizes[$0.id] },
                    flies: { fly(one, for: $0) }
                ) { sizes[toast.id] = $0 }
                    .scaleEffect(isSpread || one.flies ? 1 : 1 - 0.06 * CGFloat(depth), anchor: isLow ? .top : .bottom)
                    .offset(y: (isLow ? -1 : 1) * one.way)
                    .zIndex(one.flies ? 1 : Double(-depth))
                    .allowsHitTesting(!one.flies)
                    .transition(reduceMotion || depth > 0 ? .opacity : .asymmetric(insertion: .opacity.combined(with: .offset(y: isLow ? 12 : -12)), removal: .opacity))
            }
        }
    }

    private func placed(isSpread: Bool) -> [Placed] {
        shown.enumerated().map { Placed(toast: $1, depth: $0, way: way($0, isSpread: isSpread)) }
            .filter { one in !flying.contains { $0.id == one.id } } + flying
    }

    /// It is out of the stack at once, and seen until it is out of the screen.
    private func fly(_ one: Placed, for time: Double) {
        defer { toasts.dismiss(one.id) }
        // Its time was up while the finger held it, or newer ones pushed it out.
        guard shown.contains(where: { $0.id == one.id }) else { return }
        var placed = one
        placed.flies = true
        flying.append(placed)
        Task {
            try? await Task.sleep(for: .seconds(time + 0.05))
            flying.removeAll { $0.id == one.id }
        }
    }

    /// How far in from the edge.
    private func way(_ depth: Int, isSpread: Bool) -> CGFloat {
        guard isSpread else { return Self.gap * CGFloat(depth) }
        return shown.prefix(depth).reduce(0) { $0 + (sizes[$1.id]?.height ?? 44) + Self.gap }
    }
}

private struct ToastView: View {
    let toasts: Toasts
    let toast: Toasts.Toast
    /// How much of the right end is a panel's.
    let beside: CGFloat
    let isCovered: Bool
    /// The size of the front one, which those behind it take.
    let front: CGSize?
    /// A swipe sends it out of the screen, in this many seconds.
    let flies: (Double) -> Void
    let measured: (CGSize) -> Void

    @Environment(\.dynamicTypeSize) private var textSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// A finger is on it. Ends by itself, also when the system takes the finger away.
    @GestureState private var isHeld = false
    /// A finger is on its button.
    @GestureState private var isPressed = false
    /// That finger went too far for a tap, also if it came back.
    @State private var isPastTap = false
    /// How far aside it is, and how it gets there. One value for the finger, the
    /// way back and the flight: of two, SwiftUI would add up the movements.
    @State private var aside: (x: CGFloat, by: Animation?) = (0, nil)
    /// A swipe sent it away.
    @State private var isGone = false
    /// Its right edge at rest: as far as that is from the left one of the screen.
    @State private var end: CGFloat = 0

    var body: some View {
        Sized(size: isCovered ? front : nil) { words }
            // Not on the message as a whole: VoiceOver would take all of it for
            // one button called Undo.
            .background {
                ground
                    .contentShape(.rect(cornerRadius: 22))
                    .onTapGesture { toasts.spread(!toasts.isSpread) }
                    // Before the tap, which would hold it back for its first 45 points.
                    .highPriorityGesture(swipe)
                    .accessibilityHidden(true)
            }
            .offset(x: aside.x)
            // Nearer than the one of the stack, which is for the others.
            .animation(aside.by, value: aside.x)
            .onChange(of: isHeld) { if !isHeld, !isGone { comeBack() } }
            .frame(maxWidth: 480)
            .padding(.horizontal, Theme.margin)
            .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).maxX } action: { end = $0 }
            .dynamicTypeSize(...DynamicTypeSize.accessibility2)
    }

    @ViewBuilder private var words: some View {
        let layout = textSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(HStackLayout(spacing: 12))
        layout {
            Label {
                if let told = toast.told { ToldLines(of: told) } else { Text(toast.message).lineLimit(4) }
            } icon: {
                Image(systemName: toast.error ? "exclamationmark.circle.fill" : toast.info ? "info.circle.fill" : "checkmark.circle.fill")
                    .foregroundStyle(toast.error ? Theme.danger : toast.info ? Theme.secondary : Theme.accent)
            }
            .foregroundStyle(Theme.text)
            .padding(.vertical, 12)
            // VoiceOver has read it out.
            .accessibilityHidden(true)
            // The tap is for what is behind it.
            .allowsHitTesting(false)
            if let offer = toast.offer {
                // Not a `Button`: that keeps the finger for itself, and a swipe
                // that starts here would only show once it is lifted.
                Text(offer.label)
                    .fontWeight(.semibold)
                    .foregroundStyle(Theme.accent)
                    .lineLimit(1)
                    .fixedSize()
                    .padding(.horizontal, 8)
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(.rect)
                    .opacity(isPressed && !isPastTap ? 0.5 : 1)
                    .gesture(press(of: offer))
                    .accessibilityAddTraits(.isButton)
                    .accessibilityHint(toast.message)
                    .accessibilityAction { toasts.take(offer) }
                    .accessibilityAction(.escape) { toasts.dismiss(toast.id) }
            }
        }
        .font(.subheadline)
        .padding(.leading, 16)
        .padding(.trailing, toast.offer == nil ? 16 : 8)
        .onGeometryChange(for: CGSize.self) { $0.size } action: { measured($0) }
        .opacity(isCovered ? 0 : 1)
    }

    /// Glass only for those that can be read: it is never on other glass.
    @ViewBuilder private var ground: some View {
        let shape = RoundedRectangle(cornerRadius: 22)
        if isCovered {
            shape.fill(Theme.raised).strokeBorder(Theme.edge)
        } else {
            shape.fill(.black.opacity(0.35)).glass(in: .rect(cornerRadius: 22), interactive: false)
        }
    }

    /// To either side it goes.
    private var swipe: some Gesture {
        // Not by its own place, which moves with the finger.
        DragGesture(minimumDistance: 8, coordinateSpace: .global)
            .updating($isHeld) { _, isHeld, _ in isHeld = true }
            .onChanged { aside = ($0.translation.width, nil) }
            .onEnded { drag in
                if isThrown(drag, from: 8) { leave(drag) } else { comeBack() }
            }
    }

    /// This far aside, a finger on the button pulls the message and no longer taps.
    private static let pullFromButton: CGFloat = 24

    /// A tap on the button, or a swipe that starts there. A thumb that slips a
    /// little still takes back.
    private func press(of offer: Toasts.Offer) -> some Gesture {
        DragGesture(minimumDistance: 0, coordinateSpace: .global)
            .updating($isHeld) { _, isHeld, _ in isHeld = true }
            .updating($isPressed) { _, isPressed, _ in isPressed = true }
            .onChanged { drag in
                // From where it starts to move on, it stays under the finger.
                if aside.x != 0 || abs(drag.translation.width) >= 8 { aside = (drag.translation.width, nil) }
                let slip = hypot(drag.translation.width, drag.translation.height)
                if slip == 0 { isPastTap = false } else if slip >= 45 || abs(drag.translation.width) >= Self.pullFromButton { isPastTap = true }
            }
            .onEnded { drag in
                if isThrown(drag, from: Self.pullFromButton) {
                    leave(drag)
                } else {
                    comeBack()
                    if !isPastTap { toasts.take(offer) }
                }
                isPastTap = false
            }
    }

    /// Whether it was pulled far enough, or `from` this far on fast enough.
    private func isThrown(_ drag: DragGesture.Value, from least: CGFloat) -> Bool {
        let side: CGFloat = drag.translation.width < 0 ? -1 : 1
        let way = side * drag.translation.width
        // Up or down, also a little aslant, is no swipe aside. Pushed back as it
        // was let go, it stays.
        guard way > abs(drag.translation.height), side * drag.velocity.width > -200 else { return false }
        return way > 45 || (way >= least && side * drag.predictedEndTranslation.width > 90)
    }

    /// Also asked for by `isHeld`, for a finger that the system takes away. That
    /// alone would miss one that came and went between two frames.
    private func comeBack() { aside = (0, Theme.move) }

    /// Out of the screen on the side it was pulled to, as fast as the finger was.
    private func leave(_ drag: DragGesture.Value) {
        isGone = true
        let pulled = drag.translation.width
        // With Reduce Motion it fades where it is.
        if reduceMotion { return toasts.dismiss(toast.id) }
        let side: CGFloat = pulled < 0 ? -1 : 1
        // It is in the middle of what a panel leaves free, so both ways are as far.
        let out = side * (end + (side > 0 ? beside : 0))
        let rest = max(abs(out) - abs(pulled), 1)
        let speed = max(side * drag.velocity.width, 0)
        // A slow one gets faster on the way.
        let time = rest / max(speed, 1000)
        // The curve starts with the finger's speed.
        let start = min(speed * time / rest, 1)
        aside = (out, .timingCurve(1 / 3, start / 3, 2 / 3, 2 / 3, duration: time))
        flies(time)
    }
}

/// The title, and under it what the services were told, with their logos in
/// place of their names: beside each other, or below where that is too wide.
private struct ToldLines: View {
    let of: ToldOf

    @ScaledMetric(relativeTo: .subheadline) private var icon = 13

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            if !of.title.isEmpty { Text(of.title).lineLimit(2) }
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 16) { lines(wrap: false) }
                VStack(alignment: .leading, spacing: 2) { lines(wrap: true) }
            }
            .foregroundStyle(Theme.secondary)
        }
    }

    private func lines(wrap: Bool) -> some View {
        ForEach(Array(of.told.enumerated()), id: \.offset) { _, one in
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                HStack(spacing: 4) {
                    ForEach(one.services, id: \.self) { Image($0.name).resizable().scaledToFit().frame(width: icon, height: icon) }
                }
                // Their middle at the middle of the capitals.
                .alignmentGuide(.firstTextBaseline) { $0.height * 0.86 }
                Text(one.text).lineLimit(wrap ? 3 : 1)
            }
        }
    }
}

/// As large as another, while what is in it keeps the lines it has by itself:
/// its words don't wrap anew when it is uncovered.
private struct Sized: Layout {
    /// `nil` for its own.
    let size: CGSize?

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        size ?? subviews[0].sizeThatFits(proposal)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews[0].place(at: CGPoint(x: bounds.midX, y: bounds.midY), anchor: .center, proposal: proposal)
    }
}
