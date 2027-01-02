import KuragariKit
import SwiftUI

/// Where the season's recap, intro, credits and preview are, and parts of the
/// user's own, beside the video.
struct PartsPanel: View {
    let model: PlayerModel
    let close: () -> Void

    static let width: CGFloat = 340

    var body: some View {
        NavigationStack {
            List {
                if let parts = model.parts {
                    Section {
                        ForEach(parts.parts, id: \.kind) { part in
                            NavigationLink(value: part.kind) { row(part) }
                        }
                        if let next = parts.next {
                            NavigationLink(value: next) {
                                Label("Add a Part", systemImage: "plus").foregroundStyle(Theme.accent)
                            }
                        }
                    } footer: {
                        Text("What you set counts for every episode of \(parts.scope).")
                    }
                    .listRowBackground(Theme.field)
                }
            }
            .partsList { PanelHeader(title: "Parts to Skip", close: close) }
            .navigationTitle("Parts to Skip")
            .navigationDestination(for: PartKind.self) { PartView(model: model, kind: $0, close: close) }
        }
        .tint(Theme.accent)
        .sidePanel()
    }

    private func row(_ part: Part) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(alignment: .firstTextBaseline) {
                Text(part.title).foregroundStyle(Theme.text)
                Spacer(minLength: 8)
                Text(part.mode.short).font(.footnote).foregroundStyle(PlayerLook.quiet)
            }
            Text(part.note)
                .font(.footnote)
                .foregroundStyle(part.own ? Theme.accent : PlayerLook.quiet)
                .lineLimit(3)
        }
        .accessibilityElement(children: .combine)
    }
}

/// Which chapter one part is, or how else it is found.
private struct PartView: View {
    let model: PlayerModel
    let kind: PartKind
    let close: () -> Void

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    /// Of one of the user's own. Empty: it goes by its place.
    @State private var name = ""

    private var isOwn: Bool { if case .own = kind { true } else { false } }

    private static let modes: [(value: SkipMode?, name: String)] =
        [(nil, "As in Settings")] + SkipMode.all.map { ($0, $0.name) }

    var body: some View {
        if let page = model.page(of: kind) {
            List {
                if isOwn {
                    Section {
                        nameField(page)
                    }
                    .listRowBackground(Theme.field)
                }
                Section {
                    // Nobody else knows of one of the user's own.
                    if !isOwn {
                        choice("Find Automatically", page.looking ? "Looking…" : page.found ? "Found in this episode" : "Not found in this episode", picked: page.place == .automatic) {
                            try $0.findPart(kind: kind)
                        }
                    }
                    ForEach(page.edges, id: \.last) { edge in
                        choice(edge.label, edge.times, picked: page.place == (edge.last ? .lastChapter : .firstChapter)) {
                            try $0.useEdge(kind: kind, last: edge.last)
                        }
                    }
                    ForEach(Array(page.chapters.enumerated()), id: \.offset) { index, chapter in
                        choice(chapter.label, chapter.times, picked: page.place == .chapter(index: UInt32(index)), chapter: index, of: page.chapters) {
                            try $0.useChapter(kind: kind, index: UInt32(index))
                        }
                    }
                    Button { model.mark(kind, named: name) } label: {
                        ChoiceLine(title: "Mark it yourself", detail: page.place == .time ? page.time : "Set its start and end", picked: page.place == .time) {
                            Image(systemName: "chevron.forward").font(.footnote.weight(.semibold)).foregroundStyle(PlayerLook.quiet).accessibilityHidden(true)
                        }
                    }
                } header: {
                    Text(kind == .credits ? "Where They Are" : "Where It Is")
                } footer: {
                    Text(page.help)
                }
                .listRowBackground(Theme.field)
                // One without a place isn't there yet.
                if page.place != .nowhere {
                    Section {
                        ListedChoice(name: isOwn ? "What to do" : "In this series", all: isOwn ? Array(Self.modes.dropFirst()) : Self.modes, picked: Binding(get: { page.mode }, set: { mode in
                            change { try $0.setPartMode(kind: kind, mode: mode) }
                        }))
                        if isOwn {
                            Button("Remove This Part", systemImage: "trash", role: .destructive, action: remove).foregroundStyle(Theme.danger)
                        }
                    }
                    .listRowBackground(Theme.field)
                }
            }
            .partsList { PanelHeader(title: page.title, back: { dismiss() }, close: close) }
            .navigationTitle(page.title)
            .onAppear { name = page.place == .nowhere ? model.nameToBe : page.name }
        }
    }

    private func nameField(_ page: PartPage) -> some View {
        TextField("Name", text: $name, prompt: Text(page.place == .nowhere ? "Name, such as Sponsor" : page.title).foregroundStyle(PlayerLook.quiet))
            .submitLabel(.done)
            .onChange(of: name) {
                let longest = Int(longestPartName())
                if name.count > longest { name = String(name.prefix(longest)) }
                guard let page = model.page(of: kind) else { return }
                if page.place == .nowhere {
                    // There is nothing to name yet.
                    model.nameToBe = name
                } else if page.name != name {
                    change { try $0.renamePart(kind: kind, name: name) }
                }
            }
    }

    private func remove() {
        do {
            guard let removed = try model.remove(kind) else { return }
            app.toasts.say(removed.message, error: false, offer: .init(id: .random(in: .min ... .max), label: "Undo") {
                do { try removed.undo() } catch { app.toasts.say("Couldn't put it back.", error: true) }
            })
            dismiss()
        } catch {
            app.toasts.say(AppModel.message(of: error), error: true)
        }
    }

    private func choice(
        _ title: String, _ detail: String, picked: Bool, chapter: Int? = nil, of chapters: [PartChapter] = [], change make: @escaping (Playback) throws -> [Segment]
    ) -> some View {
        Button { change(make) } label: {
            ChoiceLine(title: title, detail: detail, picked: picked) {
                if let chapter { PlayingNow(model: model, chapter: chapter, chapters: chapters) }
            }
        }
    }

    private func change(_ make: (Playback) throws -> [Segment]) {
        do {
            try model.place(kind, named: name, make)
        } catch {
            app.toasts.say(AppModel.message(of: error), error: true)
        }
    }
}

/// One of several ways, with a tick on the one that counts.
private struct ChoiceLine<Extra: View>: View {
    let title: String
    let detail: String
    let picked: Bool
    @ViewBuilder let extra: Extra

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).foregroundStyle(Theme.text).lineLimit(3)
                Text(detail).font(.footnote.monospacedDigit()).foregroundStyle(PlayerLook.quiet)
            }
            Spacer(minLength: 0)
            extra
            if picked {
                Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Theme.accent).accessibilityHidden(true)
            }
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(picked ? .isSelected : [])
    }
}

/// On the chapter that plays. By itself, as it follows the position.
private struct PlayingNow: View {
    let model: PlayerModel
    let chapter: Int
    let chapters: [PartChapter]

    var body: some View {
        if chapters.lastIndex(where: { $0.start <= model.position }) == chapter {
            Text("Now").font(.footnote.weight(.semibold)).foregroundStyle(Theme.accent)
        }
    }
}

/// Sets the start and end of a part while the video stays in reach beside it.
struct MarkPanel: View {
    let model: PlayerModel
    let marking: PlayerModel.Marking
    let close: () -> Void

    @Environment(AppModel.self) private var app

    private var they: Bool { marking.kind == .credits }

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Mark \(marking.phrase)").font(.headline).accessibilityAddTraits(.isHeader)
                    MarkEnd(model: model, name: "Start", value: \.start)
                    MarkEnd(model: model, name: "End", value: \.end)
                    Text("In other episodes").font(.subheadline).foregroundStyle(PlayerLook.quiet).padding(.top, 4)
                    Picker("In other episodes", selection: Binding(get: { marking.moves }, set: { model.marking?.moves = $0 })) {
                        Text("Same place").tag(false)
                        Text(they ? "They move around" : "It moves around").tag(true)
                    }
                    .pickerStyle(.segmented)
                    Text(hint)
                        .font(.footnote)
                        .foregroundStyle(PlayerLook.quiet)
                        // Another choice mustn't move what is under it.
                        .frame(maxWidth: .infinity, minHeight: 34, alignment: .topLeading)
                }
                .padding(.top, 16)
            }
            .scrollBounceBehavior(.basedOnSize)
            HStack(spacing: 8) {
                Button("Cancel", action: close).buttonStyle(SecondaryButtonStyle(size: .regular))
                Button("Save", action: save)
                    .buttonStyle(PrimaryButtonStyle(size: .regular))
                    .disabled(!marking.isValid)
            }
            .padding(.vertical, 8)
        }
        .foregroundStyle(Theme.text)
        .padding(.horizontal, 16)
        .sidePanel()
    }

    private var hint: String {
        guard let start = marking.start, let end = marking.end else { return "Play or seek to the spot, then set it." }
        guard marking.isValid else { return "The end has to be at least \(Int(shortestPart())) seconds after the start." }
        if marking.moves {
            return "A button jumps \(clock(end - start)) ahead. Tap it when \(marking.phrase) \(they ? "start" : "starts")."
        }
        if marking.countsFromEnd(length: model.length) {
            return "Counted from the end, so longer and shorter episodes fit too."
        }
        return "Skips \(clock(start)) to \(clock(end)) in every episode of \(marking.scope)."
    }

    private func save() {
        do {
            let title = try model.saveMarking()
            app.toasts.say("\(title) saved for \(marking.scope)", error: false)
            close()
        } catch {
            app.toasts.say(AppModel.message(of: error), error: true)
        }
    }
}

/// The start or the end: its time, a second either way, and a button that
/// takes the spot that plays now.
private struct MarkEnd: View {
    let model: PlayerModel
    let name: String
    let value: WritableKeyPath<PlayerModel.Marking, Double?>

    private var time: Double? { model.marking?[keyPath: value] }

    var body: some View {
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 0) {
                Text(name).font(.caption).foregroundStyle(PlayerLook.quiet)
                Text(time.map(clock) ?? "Not set")
                    .font(.headline.monospacedDigit())
                    .foregroundStyle(time == nil ? PlayerLook.quiet : Theme.text)
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: 4)
            nudge("minus", "1 second earlier", by: -1)
            nudge("plus", "1 second later", by: 1)
            Button { model.marking?[keyPath: value] = model.position } label: {
                Text("Set \(clock(model.position))")
                    .font(.subheadline.weight(.semibold).monospacedDigit())
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                    // The time in it runs.
                    .frame(width: model.length >= 3600 ? 92 : 76, height: 30)
            }
            .buttonStyle(.bordered)
            .buttonBorderShape(.capsule)
            .tint(.white)
            .accessibilityLabel("\(name) here, at \(clock(model.position))")
            .accessibilityInputLabels(["Set \(name)", "Set"])
        }
        .padding(.leading, 12)
        .padding(.trailing, 8)
        .frame(minHeight: 56)
        .background(Theme.field, in: .rect(cornerRadius: Theme.radius))
    }

    /// Also shows the picture there.
    private func nudge(_ symbol: String, _ label: String, by seconds: Double) -> some View {
        Button {
            guard let time else { return }
            let new = min(max(time + seconds, 0), model.length)
            model.marking?[keyPath: value] = new
            // In a group the picture is everyone's: only the time changes.
            if !model.inGroup { model.seek(to: new) }
        } label: {
            Image(systemName: symbol).font(.body.weight(.semibold)).frame(width: 44, height: 44).contentShape(.rect)
        }
        .disabled(time == nil)
        .opacity(time == nil ? 0.45 : 1)
        .accessibilityLabel("\(name) \(label)")
    }
}

/// "Is the recap somewhere else?", after going back from its skip.
struct DoubtCard: View {
    let doubt: PlayerModel.Doubt
    let markAgain: () -> Void
    let moves: () -> Void
    let close: () -> Void
    /// Its time is up, without an answer.
    let expire: () -> Void

    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @Environment(\.accessibilitySwitchControlEnabled) private var switches
    @Environment(\.verticalSizeClass) private var height

    private var they: Bool { doubt.they }

    @ViewBuilder private var answers: some View {
        Button("Mark Again", action: markAgain).buttonStyle(SecondaryButtonStyle(size: .regular))
        Button(they ? "They Move Around" : "It Moves Around", action: moves).buttonStyle(SecondaryButtonStyle(size: .regular))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 0) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(doubt.question).font(.subheadline.weight(.semibold))
                    Text("You marked \(they ? "them" : "it") at \(doubt.times).").font(.caption).foregroundStyle(.white.opacity(0.75))
                }
                .padding(.top, 14)
                .accessibilityElement(children: .combine)
                Spacer(minLength: 0)
                PanelCloseButton(action: close)
            }
            .padding(.trailing, -8)
            ViewThatFits(in: .horizontal) {
                // Each as wide as its words, so that both are the same size.
                HStack(spacing: 8) { answers }.fixedSize()
                if height == .compact {
                    // One over the other, they'd reach the buttons at the top.
                    HStack(spacing: 8) { answers }.fixedSize().dynamicTypeSize(.large)
                } else {
                    VStack(spacing: 8) { answers }
                }
            }
            .lineLimit(1)
        }
        .foregroundStyle(.white)
        .padding([.horizontal, .bottom], 14)
        .frame(maxWidth: 320)
        .cardGlass()
        .task {
            // It isn't in the way for long, but may come again another time.
            guard !voiceOver, !switches else { return }
            try? await Task.sleep(for: .seconds(12))
            if !Task.isCancelled { expire() }
        }
    }
}

/// "1:28"
func clock(_ seconds: Double) -> String {
    let pattern: Duration.TimeFormatStyle.Pattern = seconds >= 3600 ? .hourMinuteSecond : .minuteSecond
    return Duration.seconds(seconds.rounded(.down)).formatted(.time(pattern: pattern))
}

extension View {
    /// With a header of its own: the system's bar is laid out wider than a panel
    /// at the side, and its button is cut off.
    fileprivate func partsList(@ViewBuilder header: () -> some View) -> some View {
        VStack(spacing: 0) {
            header()
            listStyle(.insetGrouped)
                .scrollContentBackground(.hidden)
                .contentMargins(.top, 8, for: .scrollContent)
        }
        .containerBackground(.clear, for: .navigation)
        .toolbar(.hidden, for: .navigationBar)
    }
}
