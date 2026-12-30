import KuragariKit
import SwiftUI

/// An entry to open in the list editor.
struct EntryPick: Identifiable, Equatable {
    /// "al:7" or "sk:tv:5"
    let id: String
    /// Shown until its service has said its own.
    let title: String
}

extension View {
    /// Shows the picked entry in the list editor.
    func editsEntry(_ pick: Binding<EntryPick?>) -> some View {
        sheet(item: pick) { EntrySheet(pick: $0) }
    }
}

/// The list editor: everything AniList or Simkl keeps about one title on the
/// user's lists. Simkl has no rewatches or first day.
private struct EntrySheet: View {
    let pick: EntryPick

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var textSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var model = EntryModel()
    @State private var tries = 0
    @State private var web: WebPage?
    @State private var asksToRemove = false
    @State private var asksToDrop = false
    @FocusState private var typing: Typing?

    var body: some View {
        NavigationStack {
            Form {
                if let page = model.page {
                    Group { fields(page) }.disabled(model.isSending)
                } else if let problem = model.problem {
                    SheetFailure(message: problem) {
                        model.clear()
                        tries += 1
                    }
                }
            }
            .overlay { if model.page == nil, model.problem == nil { ProgressView().accessibilityLabel("Reading your list") } }
            .announces(model.page == nil ? model.problem : nil)
            // In sight wherever the form was scrolled to.
            .alert("Couldn't Save", isPresented: Binding { model.page != nil && model.problem != nil } set: { if !$0 { model.clear() } }) {
                Button("OK") {}
            } message: {
                Text(model.problem ?? "")
            }
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    CancelButton(asksToDrop: $asksToDrop) { if model.isChanged, !model.isSending { asksToDrop = true } else { dismiss() } }
                }
                if let page = model.page {
                    ToolbarItem(placement: .confirmationAction) {
                        SaveButton(title: page.listed ? "Save" : "Add to List", isWorking: model.isSending) { model.save(app) }
                            .disabled(!model.canSave)
                    }
                }
                // The number pad has no key to put it away.
                ToolbarItemGroup(placement: .keyboard) {
                    Spacer()
                    Button("Done") { typing = nil }.fontWeight(.semibold)
                }
            }
        }
        .tint(Theme.accent)
        .showsPage($web)
        .interactiveDismissDisabled(model.isChanged)
        .task(id: tries) { await model.load(pick, app) }
        .keepsTrying(model.missed) { await model.load(pick, app) }
        .onChange(of: model.isDone) { if model.isDone { dismiss() } }
        .onDisappear { model.close() }
        .sensoryFeedback(.success, trigger: model.isDone)
    }

    private var title: String { model.page.map(\.title).flatMap { $0.isEmpty ? nil : $0 } ?? pick.title }

    /// "Your AniList · TV · 12 episodes"
    private static func about(_ page: EntryPage) -> String {
        let place = "Your \(page.services)"
        return page.facts.isEmpty ? place : "\(place) · \(page.facts)"
    }

    @ViewBuilder private func fields(_ page: EntryPage) -> some View {
        @Bindable var model = model
        if !page.stands.isEmpty { stands(page.stands) }
        Section {
            if textSize.isAccessibilitySize {
                // A picker keeps one line, which would cut a longer name short.
                let chosen = page.statuses.first { $0.key == model.form.status }?.name ?? "None"
                Menu {
                    lists(page).pickerStyle(.inline).labelsHidden()
                } label: {
                    LabeledContent("List") {
                        HStack(spacing: 8) {
                            Text(chosen).multilineTextAlignment(.leading)
                            Image(systemName: "chevron.up.chevron.down").imageScale(.small)
                        }
                        .foregroundStyle(Theme.accent)
                    }
                    .foregroundStyle(Theme.text)
                }
                .accessibilityLabel("List")
                .accessibilityValue(chosen)
            } else {
                LabeledContent("List") {
                    lists(page)
                        .labelsHidden()
                        // While its room grows, a longer name would be cut short.
                        .fixedSize(horizontal: true, vertical: false)
                        // As high as the row is without it.
                        .padding(.vertical, -6)
                }
            }
            if !page.movie {
                CountRow(name: "Episodes Watched", detail: page.total > 0 ? "of \(page.total)" : "", count: $model.form.progress, most: page.total, field: .progress, typing: $typing)
            }
        } header: {
            Text(Self.about(page)).textCase(nil)
        } footer: {
            if !page.note.isEmpty { Text(page.note) }
        }
        Section("Your Score") {
            ScoreRows(score: Binding { Int(model.form.score) } set: { model.form.score = UInt8(clamping: $0) }, fine: page.service == "AniList")
        }
        dates(page)
        if !page.partial { notes(page) }
        if !model.line.isEmpty { beside(page) }
        Section {
            // The rows on top lead there otherwise.
            if page.stands.isEmpty {
                Button("Open in \(page.service)", systemImage: "arrow.up.right") { web = WebPage(page.url) }
            }
            if page.listed || page.goesAlong {
                Button("Remove from List", systemImage: "trash", role: .destructive) { asksToRemove = true }
                    .foregroundStyle(Theme.danger)
                    .confirmationDialog(page.removal, isPresented: $asksToRemove, titleVisibility: .visible) {
                        Button("Remove from List", role: .destructive) { model.remove(app) }
                    }
            }
        }
    }

    /// Named by its row, or VoiceOver would say that twice.
    private func lists(_ page: EntryPage) -> some View {
        Picker("", selection: Binding { model.form.status } set: { model.pick($0, moves: !reduceMotion) }) {
            // Not on one yet.
            if !page.statuses.contains(where: { $0.key == model.form.status }) { Text("None").tag(model.form.status) }
            ForEach(page.statuses, id: \.key) { Text($0.name).tag($0.key) }
        }
    }

    /// Where an anime stands on each service. Each leads to its page there.
    private func stands(_ stands: [Standing]) -> some View {
        Section {
            ForEach(stands, id: \.service) { one in
                Button { web = WebPage(one.url) } label: {
                    HStack(spacing: 12) {
                        Image(one.service).foregroundStyle(Theme.accent)
                        VStack(alignment: .leading, spacing: 2) {
                            // One word, which the largest text would break.
                            Text(one.service).foregroundStyle(Theme.text).lineLimit(1).minimumScaleFactor(0.6)
                            Text(one.label.titleCased).font(.subheadline).foregroundStyle(Theme.secondary)
                            // Beside them it would leave the words no room.
                            if textSize.isAccessibilitySize { score(of: one) }
                        }
                        Spacer(minLength: 8)
                        if !textSize.isAccessibilitySize { score(of: one) }
                        Image(systemName: "arrow.up.right").font(.footnote.weight(.semibold)).foregroundStyle(Theme.tertiary)
                    }
                    .contentShape(.rect)
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("\(one.service), \(one.label)\(one.score.isEmpty ? "" : ", your score \(one.score)")")
                .accessibilityHint("Opens its page on the web")
                .accessibilityAddTraits(.isLink)
            }
        } header: {
            Text("Where It Stands")
        }
    }

    @ViewBuilder private func score(of one: Standing) -> some View {
        if !one.score.isEmpty { Text("★ \(one.score)").font(.subheadline).monospacedDigit().foregroundStyle(Theme.secondary) }
    }

    @ViewBuilder private func dates(_ page: EntryPage) -> some View {
        @Bindable var model = model
        let ends = model.showsFinished && !page.partial
        let more = !page.partial && page.service != "Simkl" && (!page.movie || ends)
        if more || ends {
            Section {
                if more { DateRows(name: "Started", day: $model.form.started) }
                if ends { DateRows(name: "Finished", day: $model.form.finished) }
                if more {
                    CountRow(name: "Times Rewatched", detail: "", count: $model.form.repeat, most: 0, field: .rewatches, typing: $typing)
                }
            } footer: {
                if more, page.services.contains("Simkl") { Text("Simkl doesn't keep the day you started or how often you rewatched.") }
            }
        }
    }

    private func notes(_ page: EntryPage) -> some View {
        @Bindable var model = model
        let left = page.noteLimit.map { Int($0) - model.form.notes.unicodeScalars.count }
        return Section {
            TextField("Notes", text: $model.form.notes, prompt: Text("Add a note"), axis: .vertical)
                .lineLimit(3 ... 10)
                .focused($typing, equals: .notes)
        } header: {
            Text("Notes")
        } footer: {
            if let left, left < 40 {
                Text(left < 0 ? "\(-left) too many" : "\(left) left")
                    .monospacedDigit()
                    .foregroundStyle(left < 0 ? Theme.danger : Color.secondary)
            }
        }
    }

    /// What the other services have of an anime, and what a save changes there.
    private func beside(_ page: EntryPage) -> some View {
        Section {
            if !page.differing.isEmpty {
                Toggle(page.differingListed ? "Make \(page.differing) the Same" : "Add It to \(page.differing)", isOn: Binding { model.isSame } set: { model.setSame($0) })
                    .tint(Theme.brand)
            }
        } footer: {
            Text(model.line)
        }
    }
}

/// What has the keyboard.
private enum Typing { case progress, rewatches, notes }

/// A number to type, or to count up and down.
private struct CountRow: View {
    let name: String
    /// Under the name.
    let detail: String
    @Binding var count: UInt32
    /// 0: no end is known.
    let most: UInt32
    let field: Typing
    let typing: FocusState<Typing?>.Binding

    @Environment(\.dynamicTypeSize) private var textSize
    @State private var text = ""

    /// What was there may be more than there is now.
    private var end: UInt32 { most > 0 ? max(most, count) : 99999 }

    var body: some View {
        let layout = textSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8)) : AnyLayout(HStackLayout(spacing: 12))
        layout {
            VStack(alignment: .leading, spacing: 2) {
                Text(name)
                if !detail.isEmpty { Text(detail).font(.subheadline).foregroundStyle(.secondary) }
            }
            .accessibilityHidden(true)
            if !textSize.isAccessibilitySize { Spacer(minLength: 0) }
            HStack(spacing: 12) {
                TextField(name, text: $text, prompt: Text("0"))
                    .keyboardType(.numberPad)
                    .focused(typing, equals: field)
                    .multilineTextAlignment(textSize.isAccessibilitySize ? .leading : .trailing)
                    .monospacedDigit()
                    .frame(minWidth: 48, maxWidth: textSize.isAccessibilitySize ? .infinity : 64)
                    .accessibilityLabel(detail.isEmpty ? name : "\(name) \(detail)")
                Stepper(name, value: $count, in: 0 ... end)
                    .labelsHidden()
            }
        }
        .onAppear { text = "\(count)" }
        .onChange(of: text) {
            let digits = text.compactMap(\.wholeNumberValue).filter { $0 < 10 }.prefix(5).reduce(UInt32(0)) { $0 * 10 + UInt32($1) }
            let new = min(digits, end)
            if new != count { count = new }
            // Empty stays empty, to type another number.
            if !text.isEmpty, text != "\(new)" { text = "\(new)" }
        }
        .onChange(of: count) { if (UInt32(text) ?? 0) != count { text = "\(count)" } }
    }
}

/// A day that can be left out, as Reminders has it: a switch, and under it the
/// day once there is one.
private struct DateRows: View {
    let name: String
    /// "2026-10-03", or only "2026-10" or "2026", or "".
    @Binding var day: String

    /// Only the year is known, or the month.
    private var isRough: Bool { !day.isEmpty && ListDay.parts(day).count < 3 }

    var body: some View {
        Toggle(isOn: Binding { !day.isEmpty } set: { on in withAnimation(Theme.appear) { day = on ? ListDay.string(.now) : "" } }) {
            Text(name)
            if isRough { Text(ListDay.text(day)) }
        }
        .tint(Theme.brand)
        if !day.isEmpty {
            DatePicker(isRough ? "Exact Date" : "Date", selection: Binding { ListDay.date(day) ?? .now } set: { day = ListDay.string($0) }, displayedComponents: .date)
                // As the app writes its other days, in any region.
                .environment(\.locale, .words)
        }
    }
}

/// Days as the lists keep them. The year's part alone, or with the month, is
/// a day too: AniList has such dates.
private enum ListDay {
    /// Whatever calendar the phone is set to.
    private static var calendar: Calendar { Calendar(identifier: .gregorian) }

    static func parts(_ day: String) -> [Int] { day.split(separator: "-").compactMap { Int($0) } }

    static func date(_ day: String) -> Date? {
        let parts = parts(day)
        guard let year = parts.first else { return nil }
        return calendar.date(from: DateComponents(year: year, month: parts.count > 1 ? parts[1] : 1, day: parts.count > 2 ? parts[2] : 1))
    }

    static func string(_ date: Date) -> String {
        let parts = calendar.dateComponents([.year, .month, .day], from: date)
        return String(format: "%04d-%02d-%02d", parts.year ?? 0, parts.month ?? 0, parts.day ?? 0)
    }

    static func text(_ day: String) -> String {
        guard let date = date(day) else { return "Not set" }
        return switch parts(day).count {
        case 1: date.formatted(.dateTime.year().locale(.words))
        case 2: date.formatted(.dateTime.month(.abbreviated).year().locale(.words))
        default: date.formatted(.dateTime.day().month(.abbreviated).year().locale(.words))
        }
    }
}
