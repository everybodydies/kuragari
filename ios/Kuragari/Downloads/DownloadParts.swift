import KuragariKit
import SwiftUI

extension DownloadMark {
    var isComing: Bool { state == "queued" || state == "downloading" }
    var canPause: Bool { isComing || state == "no-space" }
    nonisolated var isDone: Bool { state == "done" }
    /// Something of it plays: the file, or the older one until the newer is there.
    nonisolated var isHere: Bool { isDone || oldPlays }
    var canResume: Bool { state == "paused" || state == "failed" }

    /// The word for it on a button.
    var word: String {
        switch state {
        case "downloading": "Downloading, \(Int(progress * 100))%"
        case "done": "Downloaded"
        case "paused": "Paused"
        case "failed": "Download failed"
        case "no-space": "Waiting for space"
        default: "Waiting"
        }
    }
}

extension String {
    /// Breaks lines after a "·" between its parts, not in "Requested 3 days ago" or
    /// "10 MB/s". The largest text needs every space, or it would break inside words.
    func brokenBetweenParts(at size: DynamicTypeSize) -> String {
        guard !size.isAccessibilitySize else { return self }
        return components(separatedBy: " · ")
            .map { $0.count > 22 ? $0 : $0.replacingOccurrences(of: " ", with: "\u{a0}").replacingOccurrences(of: "/", with: "\u{2060}/\u{2060}") }
            .joined(separator: "\u{a0}· ")
    }
}

/// What was watched of a download still has to sync.
enum Unsynced {
    static let words = "Progress waiting to sync"
    static let symbol = "icloud.and.arrow.up"
}

extension Text {
    /// With the icon for that at the end of the line, which it stays a part of.
    func markedUnsynced(_ isUnsynced: Bool) -> Text {
        isUnsynced ? Text("\(self)\u{a0}\u{a0}\(Image(systemName: Unsynced.symbol))") : self
    }
}

/// How far a download is: a ring while it comes, a mark otherwise.
struct DownloadGlyph: View {
    let state: String
    let progress: Float
    @ScaledMetric private var size: CGFloat
    /// Its arrow still falls, whatever `state` says already.
    @State private var falls: Bool
    /// It was on its way while this stood here, so its arrow lands.
    @State private var wasComing: Bool

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// `size` is at the usual text size, and grows with the text. `starts`: it
    /// comes in for the arrow that was just tapped.
    init(state: String, progress: Float, size: CGFloat = 24, relativeTo style: Font.TextStyle = .body, starts: Bool = false) {
        self.state = state
        self.progress = progress
        _falls = State(initialValue: starts && !UIAccessibility.isReduceMotionEnabled)
        _wasComing = State(initialValue: Self.isComing(state))
        _size = ScaledMetric(wrappedValue: size, relativeTo: style)
    }

    private static func isComing(_ state: String) -> Bool { state == "queued" || state == "downloading" }

    var body: some View {
        let shown = falls ? "falls" : state
        ZStack {
            switch shown {
            case "falls": FallingArrow().fontWeight(.semibold).foregroundStyle(Theme.text).transition(.opacity)
            // Inside is what comes next: the arrow goes on with one that is paused.
            case "downloading": ring("pause.fill", size * 0.36, .regular, Theme.accent)
            case "paused": ring("arrow.down", size * 0.46, .bold, Theme.text)
            // What a tap does, where the words beside it say how it stands.
            case "pauses": symbol("pause.circle", Theme.text)
            case "retries": symbol("arrow.clockwise.circle", Theme.danger)
            case "queued", "no-space": symbol("clock", Theme.secondary)
            case "failed": symbol("exclamationmark.circle", Theme.danger)
            case "done": symbol("arrow.down.circle.fill", Theme.accent, comes: wasComing ? .landed : .opacity)
            default: symbol("arrow.down.circle", Theme.text)
            }
        }
        .frame(width: size, height: size)
        // Whoever changes it, the signs fade: one that goes on would else be cut.
        .animation(Theme.appear, value: shown)
        .onChange(of: state) { old, new in
            if old.isEmpty, Self.isComing(new), !reduceMotion { falls = true }
            if new != "done" { wasComing = Self.isComing(new) }
        }
        .task(id: falls) {
            guard falls else { return }
            // As long as the fall, and a moment to see that it is an arrow again.
            try? await Task.sleep(for: .seconds(0.6))
            falls = false
        }
        // Where the words beside it move it, the ring goes along whole.
        .geometryGroup()
        .accessibilityHidden(true)
    }

    /// As far round as the download is.
    @ViewBuilder private func ring(_ name: String, _ inside: CGFloat, _ weight: Font.Weight, _ colour: Color) -> some View {
        Circle().stroke(Theme.hairline, lineWidth: 2.5)
        Circle()
            .trim(from: 0, to: max(CGFloat(progress), 0.02))
            .stroke(colour, style: StrokeStyle(lineWidth: 2.5, lineCap: .round))
            .rotationEffect(.degrees(-90))
            .animation(.linear(duration: 0.5), value: progress)
        Image(systemName: name)
            .font(.system(size: inside, weight: weight))
            .foregroundStyle(colour)
    }

    private func symbol(_ name: String, _ colour: Color, comes: AnyTransition = .opacity) -> some View {
        Image(systemName: name)
            .resizable()
            .scaledToFit()
            .foregroundStyle(colour)
            .transition(comes)
    }
}

/// The button under Play that downloads a film, or shows what a show has
/// to download. Once there is something, it opens what can be done with it.
struct DownloadButton: View {
    let title: Details

    @Environment(AppModel.self) private var app
    /// `nil` until they are loaded.
    @State private var options: [DownloadOption]?
    @State private var failed = false
    @State private var tries = 0
    @State private var isSetting = false
    /// A moment ago: the menu that takes this button's place goes on from its arrow.
    @State private var isTapped = false

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private struct Wanted: Equatable {
        var changes: Int
        var tries: Int
    }

    private var isShow: Bool { title.kind == "series" }
    // What the menus depend on, which would close with each step of a download.
    private var mark: DownloadMark? { app.downloads.page?.marks[title.id] }

    var body: some View {
        let card = isShow ? app.downloads.show(title.id)?.card : nil
        Group {
            if isShow {
                Menu {
                    Section { seasons }
                    Section {
                        AutoDownloadPicker(key: title.id, title: title.title, inMenu: true)
                        Button("Download Settings", systemImage: "slider.horizontal.3") { isSetting = true }
                    }
                    if let card { DownloadedShowActions(card: card) }
                } label: { DownloadLabel(id: title.id, isShow: true) }
                    // Without the server there is only what is here to go on with.
                    .disabled(app.isCutOff && card == nil)
                    .task(id: Wanted(changes: app.changes, tries: tries)) {
                        failed = false
                        let new = await app.downloads.options(of: title.id)
                        guard !Task.isCancelled else { return }
                        if let new { options = new } else { failed = true }
                    }
                    .onChange(of: app.downloads.changes) {
                        if let new = app.downloads.optionsNow(of: title.id) { options = new }
                    }
            } else if let mark {
                Menu {
                    // How far it is would be old here.
                    Section(mark.state == "downloading" ? "Downloading" : mark.unsynced ? "\(mark.status) · \(Unsynced.words)" : mark.status) { DownloadActions(id: title.id, mark: mark) }
                } label: { DownloadLabel(id: title.id, isShow: false, starts: isTapped) }
                    .transition(isTapped ? .identity : .opacity)
            } else {
                Button {
                    // With Reduce Motion no arrow falls, and the menu fades in.
                    isTapped = !reduceMotion
                    app.downloads.download(title.id)
                } label: { DownloadLabel(id: title.id, isShow: false) }
                    .disabled(app.isCutOff)
                    // The same arrow is in the menu, so a fade would only dim it.
                    .transition(isTapped ? .identity : .opacity)
            }
        }
        .task(id: isTapped) {
            guard isTapped else { return }
            try? await Task.sleep(for: .seconds(1))
            isTapped = false
        }
        .sheet(isPresented: $isSetting) { ShowDownloadsSheet(key: title.id, title: title.title) }
    }

    @ViewBuilder private var seasons: some View {
        if let options {
            if options.isEmpty { Text("There is nothing to download.") }
        } else if failed {
            Section("Couldn't Load the Episodes") {
                Button("Try Again", systemImage: "arrow.clockwise") { tries += 1 }
            }
        } else {
            Text("Loading episodes")
        }
        // Not for a show of one episode, whose season says the same.
        if let next = title.nextEpisode, let options, options.count > 1 || options.contains(where: { $0.ids != [next] }) {
            // Not its steps, which would close the menu.
            let mark = app.downloads.page?.marks[next]
            let state = mark.map { $0.state == "done" ? "Downloaded" : "In Downloads" }
            Button { app.downloads.download(next) } label: {
                Text(title.opened == nil ? "Next Episode" : "This Episode")
                Text([title.nextCode, state ?? ""].filter { !$0.isEmpty }.joined(separator: " · "))
            }
            .disabled(mark != nil || app.isCutOff)
        }
        ForEach(options ?? [], id: \.name) { option in
            Button { app.downloads.download(option) } label: {
                Text(option.name)
                Text(option.note)
            }
            .disabled(option.left == 0 || app.isCutOff)
        }
    }
}

/// How far a film or show is, on its Download button, or that a show
/// auto-downloads while nothing is on its way. By itself, so only this is
/// drawn again with each step.
private struct DownloadLabel: View {
    let id: String
    let isShow: Bool
    /// See `DownloadGlyph`.
    var starts = false

    @Environment(AppModel.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// Auto-download's arrows, in degrees: they look the same after each half turn.
    @State private var turned = 0.0

    var body: some View {
        if isShow {
            // Not a card of the page, which can leave it out.
            let _ = app.downloads.steps
            let card = app.downloads.show(id)?.card
            // Its card has no state once all that was asked for is here.
            let isAuto = app.downloads.isAuto(id)
            face(
                card.map { $0.state.isEmpty ? "done" : $0.state } ?? "", card?.progress ?? 0, isAuto: isAuto,
                spoken: (card.map { "Downloads: \($0.subtitle)" } ?? "Download") + (isAuto ? ", Auto-download is on" : "")
            )
        } else {
            let mark = app.downloads.mark(id)
            face(mark?.state ?? "", mark?.progress ?? 0, isAuto: false, spoken: mark?.word)
        }
    }

    private func face(_ state: String, _ progress: Float, isAuto: Bool, spoken: String?) -> some View {
        let hasArrows = isAuto && (state.isEmpty || state == "done")
        return ZStack {
            if hasArrows {
                Image(systemName: "arrow.triangle.2.circlepath").fontWeight(.semibold).foregroundStyle(Theme.accent)
                    .rotationEffect(.degrees(turned)).transition(.opacity)
            } else {
                // As strong as the icons beside it while nothing is downloaded.
                DownloadGlyph(state: state, progress: progress, size: 22, starts: starts).fontWeight(state.isEmpty ? .semibold : nil)
            }
        }
        .animation(Theme.move, value: hasArrows)
        // Only as it is switched on, not each time its downloads are done.
        .onChange(of: isAuto) {
            if isAuto, !reduceMotion { withAnimation(Theme.move) { turned += 180 } }
        }
        .frame(maxWidth: .infinity, minHeight: 30)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(spoken ?? "Download")
    }
}

/// The same with all of a show, for a poster's menu.
struct WholeShowActions: View {
    let id: String

    @Environment(AppModel.self) private var app

    var body: some View {
        Button("Download All Episodes", systemImage: "arrow.down.circle") { app.downloads.download(id) }
            .offInMenu(app.isCutOff)
        // Its own section, as there it says how much of it is here. Last, as it
        // ends with Delete.
        if let card = app.downloads.show(id)?.card { DownloadedShowActions(card: card) }
    }
}

/// What can be done with the downloads of a show, for a menu.
private struct DownloadedShowActions: View {
    let card: DownloadCard

    @Environment(AppModel.self) private var app

    var body: some View {
        Section(card.subtitle) {
            CardDownloadSwitch(card: card)
            if !card.newer.isEmpty { AgainButton(ids: card.ids, isShow: true) }
            DeleteButton("Delete Downloads") { app.downloads.delete(card.ids, shows: true) }
        }
    }
}

/// Pauses what is coming of a film or show, and goes on with the rest, in a
/// menu. Not only "Resume", which plays elsewhere.
struct CardDownloadSwitch: View {
    let card: DownloadCard

    @Environment(AppModel.self) private var app

    var body: some View {
        let what = card.series ? "Downloads" : "Download"
        if card.canPause { Button("Pause \(what)", systemImage: "pause") { app.downloads.pause(card.ids) } }
        if card.canResume {
            let failed = card.state == "failed"
            Button(failed ? "Try Again" : "Resume \(what)", systemImage: failed ? "arrow.clockwise" : "arrow.down") { app.downloads.resume(card.ids) }
                .offInMenu(app.isCutOff)
        }
    }
}

/// The server has a newer file than this download.
struct NewerLine: View {
    let text: String
    /// It downloads by itself: the icon says so, and the words in the menu.
    let comes: Bool

    var body: some View {
        if !text.isEmpty {
            Label(comes ? "Newer file" : text, systemImage: comes ? "arrow.triangle.2.circlepath" : "arrow.clockwise")
                .labelStyle(CloseLabelStyle())
                .font(.caption)
                .foregroundStyle(Theme.accent)
                .multilineTextAlignment(.leading)
        }
    }
}

/// The same on a page, where it opens what can be done about it.
struct NewerMenu: View {
    let text: String
    let ids: [String]

    var body: some View {
        Menu { AgainButton(ids: ids) } label: { MenuLine(text: text) }
            .buttonStyle(CardButtonStyle())
            .accessibilityLabel(text)
    }
}

/// Gets the newer files of downloads, for a menu.
struct AgainButton: View {
    let ids: [String]
    var isShow = false
    /// It would download by itself too.
    var comes = false

    @Environment(AppModel.self) private var app

    var body: some View {
        Button { app.downloads.downloadAgain(ids) } label: {
            Text(isShow ? "Download Newer Files" : "Download Again")
            Text(comes ? "Comes by itself. Your copy stays if there's room" : "Your copy stays if there's room")
            Image(systemName: "arrow.clockwise")
        }
        .offInMenu(app.isCutOff)
    }
}

/// What can be done with one download, for a menu.
struct DownloadActions: View {
    let id: String
    /// `nil`: it isn't downloaded.
    let mark: DownloadMark?

    @Environment(AppModel.self) private var app

    var body: some View {
        if let mark {
            if mark.canPause {
                Button("Pause Download", systemImage: "pause") { app.downloads.pause([id]) }
            } else if mark.canResume {
                Button(mark.state == "failed" ? "Try Again" : "Resume Download", systemImage: mark.state == "failed" ? "arrow.clockwise" : "arrow.down") { app.downloads.resume([id]) }
                    .offInMenu(app.isCutOff)
            }
            if !mark.newer.isEmpty { AgainButton(ids: [id], comes: mark.newerComes) }
            DeleteButton("Delete Download") { app.downloads.delete([id]) }
        } else {
            Button("Download", systemImage: "arrow.down.circle") { app.downloads.download(id) }
                .offInMenu(app.isCutOff)
        }
    }
}
