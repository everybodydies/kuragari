import KuragariKit
import SwiftUI

/// A title to show what Seerr knows of, with what is known already.
struct SeerrPick: Identifiable, Hashable {
    /// "movie:550"
    let id: String
    let title: String
    var subtitle = ""
    /// The card's, already loaded, to show until the page has its own.
    var picture: Route.Picture?
    /// Which card was tapped, for the page to grow out of.
    var source = ""
    /// It was requested already, so a film has nothing to pick.
    var isAsked = false
    /// The entry on a list that it is for, whose season is ticked.
    var entry: String?
    /// It is in the library: a film's sheet is only about its requests then.
    var isInLibrary = false

    var isFilm: Bool { id.hasPrefix("movie:") }
}

extension SeerrPick {
    /// `size`: the card's picture's.
    init(_ card: Card, size: CGSize? = nil, source: String = "", isAsked: Bool = false, entry: String? = nil) {
        self.init(
            id: card.id, title: card.title, subtitle: card.subtitle,
            picture: size.flatMap { size in card.imageUrl.map { Route.Picture(address: $0, side: max(size.width, size.height)) } }, source: source, isAsked: isAsked, entry: entry
        )
    }
}

/// A title on Seerr: which seasons of a show to request, or a film, in what
/// quality, and the requests there are, for those who may answer or delete them.
struct RequestSheet: View {
    let pick: SeerrPick
    /// The season that was tapped, `nil` for those Settings says.
    let only: UInt32?

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize
    @Environment(\.dismiss) private var dismiss
    @State private var title: SeerrTitle?
    /// `title` was loaded here. Which seasons are open may have changed since the
    /// page loaded.
    @State private var isFresh = false
    @State private var requests = 0
    @State private var loading = Loading()
    @State private var ticked: Set<UInt32>
    @State private var quality: SeerrQuality?
    @State private var tries = 0
    @State private var leaving = false
    /// The requests that are being changed.
    @State private var changing: Set<UInt64> = []
    /// Its many seasons were known as it opened, or it is about one of them,
    /// with a note above that says which. Decided only then: a sheet
    /// whose heights change with what loads jumps to another one.
    @State private var isTall: Bool

    /// `title`: as the page has it, to show meanwhile.
    init(pick: SeerrPick, title: SeerrTitle? = nil, only: UInt32? = nil) {
        (self.pick, self.only) = (pick, only)
        let isSeason = pick.entry != nil && !pick.isFilm
        _isTall = State(initialValue: isSeason || (title?.seasons.filter(\.canRequest).count ?? 0) > 4)
        _title = State(initialValue: title)
        _ticked = State(initialValue: title.map { Self.ticked($0, only) } ?? [])
        _quality = State(initialValue: title?.qualities.first)
    }

    private static func ticked(_ title: SeerrTitle, _ only: UInt32?) -> Set<UInt32> {
        only.map { [$0] } ?? Set(title.seasons.filter(\.ticked).map(\.number))
    }

    private var canRequest: Bool { title?.canRequest == true && !(pick.isFilm && pick.isInLibrary) }
    private var open: [UInt32] { title?.rows.compactMap(\.season) ?? [] }

    var body: some View {
        NavigationStack {
            ScrollViewReader { list in
                content
                    // The button says how many are ticked, so one has to be in view.
                    .onChange(of: title == nil, initial: true) { _, waits in
                        // The button, which comes with them, hides a tall row at the edge.
                        if !waits, let first = ticked.min() { list.scrollTo(UInt64(first), anchor: textSize.isAccessibilitySize ? .center : nil) }
                    }
            }
            .navigationTitle(title?.title ?? pick.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { CloseButton { dismiss() } } }
            .barAtBottom { if canRequest { request } }
        }
        .tint(Theme.accent)
        // The last request may still offer its Undo.
        .showsToasts(leaving: leaving)
        .presentationDetents(isTall || textSize.isAccessibilitySize ? [.large] : [.medium, .large])
        .sensoryFeedback(.success, trigger: requests)
        .task(id: tries) { await load() }
        .keepsTrying(title == nil ? loading.missed : nil) { await load() }
    }

    private var content: some View {
        List {
            if let title {
                if !title.note.isEmpty { Section {} footer: { Text(title.note) } }
                if pick.isFilm { film(title) } else if !title.rows.isEmpty { seasons(title) }
                if canRequest { qualities(title) }
            } else if let problem = loading.problem {
                SheetFailure(message: problem) {
                    loading.clear()
                    tries += 1
                }
            } else {
                ProgressView().frame(maxWidth: .infinity).accessibilityLabel("Loading")
            }
        }
    }

    // MARK: What to request

    /// Seerr's own words for it, so a wrong match shows.
    @ViewBuilder private func film(_ title: SeerrTitle) -> some View {
        // Without a row's ground, as there is nothing to tap.
        if !title.meta.isEmpty { Section { Text(title.meta).foregroundStyle(Theme.secondary).listRowBackground(Color.clear) } }
        if !title.rows.isEmpty {
            Section("Requests") { rows(title) }
        } else if !canRequest {
            Section { Label(title.stand == .missing ? "Can't Be Requested" : title.stand.label.titleCased, systemImage: title.stand.symbol) }
        }
    }

    private func seasons(_ title: SeerrTitle) -> some View {
        Section {
            rows(title)
        } header: {
            HStack(alignment: .firstTextBaseline) {
                Text("Seasons")
                Spacer(minLength: 8)
                if canRequest, open.count > 1 {
                    let all = ticked.count == open.count
                    Button(all ? "Deselect All" : "Select All") { ticked = all ? [] : Set(open) }
                        .font(.subheadline)
                        .textCase(nil)
                }
            }
        }
    }

    private func rows(_ title: SeerrTitle) -> some View {
        ForEach(title.rows, id: \.id) { row in
            if let request = row.request {
                RequestedRow(row: row, request: request, busy: changing.contains(request.id)) { change(title, request, $0) }
            } else {
                SeasonRow(row: row, ticked: row.season.map(ticked.contains) == true, enabled: canRequest && row.season != nil) {
                    guard let season = row.season else { return }
                    if ticked.remove(season) == nil { ticked.insert(season) }
                }
            }
        }
    }

    @ViewBuilder private func qualities(_ title: SeerrTitle) -> some View {
        if title.qualities.count > 1 {
            Section {
                ChoiceRow(name: "Video Quality", value: quality?.label ?? "", picked: $quality) {
                    ForEach(title.qualities, id: \.profile) { Text($0.label).tag(Optional($0)) }
                }
            } footer: {
                if !title.qualityNote.isEmpty { Text(title.qualityNote) }
            }
        }
    }

    // MARK: The requests there are

    private func change(_ title: SeerrTitle, _ request: SeerrWindowRequest, _ change: RequestChange) {
        guard changing.insert(request.id).inserted else { return }
        Task {
            await app.seerr.change(title, request, change)
            // Without an answer the rows stay, and say so when they are used.
            if let new = try? await app.rust?.seerrTitle(id: pick.id, entry: pick.entry) {
                // A film's last request is gone, and there is nothing else here.
                if pick.isFilm, new.rows.isEmpty, pick.isInLibrary { return dismiss() }
                withAnimation(Theme.move) { show(new) }
            }
            changing.remove(request.id)
        }
    }

    // MARK: Going on

    private var request: some View {
        Button(requestLabel) {
            guard let title, app.seerr.request(title, seasons: ticked.sorted(), quality: quality, entry: pick.entry) else { return }
            requests += 1
            leaving = true
            dismiss()
        }
        .buttonStyle(PrimaryButtonStyle())
        .disabled(ticked.isEmpty && !pick.isFilm)
        .frame(maxWidth: 480)
        .padding(.horizontal, 24)
        .padding(.vertical, 8)
    }

    private var requestLabel: String {
        if pick.isFilm { return "Request" }
        switch ticked.count {
        case 0: return "Select Seasons"
        case 1: return "Request 1 Season"
        default: return "Request \(ticked.count) Seasons"
        }
    }

    private func load() async {
        guard !isFresh else { return }
        // Loaded meanwhile by Try again or by itself: what was picked stays.
        await loading.load(app, animation: Theme.move, wants: { !isFresh }) { try await $0.seerrTitle(id: pick.id, entry: pick.entry) } show: { new in
            if title == nil { ticked = Self.ticked(new, only) }
            show(new)
        }
    }

    /// What was picked meanwhile stays, as far as it's still open.
    private func show(_ new: SeerrTitle) {
        ticked.formIntersection(new.rows.compactMap(\.season))
        if quality.map(new.qualities.contains) != true { quality = new.qualities.first }
        (title, isFresh) = (new, true)
    }
}

private extension SeerrWindowRow {
    /// Its request keeps its row while it is answered, and `ScrollViewReader`
    /// finds a season by its number.
    var id: UInt64 { season.map(UInt64.init) ?? request.map { $0.id + 1_000_000 } ?? UInt64(truncatingIfNeeded: name.hashValue) }

    /// "In library · by Sam"
    var about: String { [request == nil ? detail : status, request == nil ? status : detail].filter { !$0.isEmpty }.joined(separator: " · ") }
}

/// A request that this account may answer, send again or delete.
private struct RequestedRow: View {
    let row: SeerrWindowRow
    let request: SeerrWindowRequest
    let busy: Bool
    let change: (RequestChange) -> Void

    @State private var question: RequestChange?

    var body: some View {
        // The buttons go under the words where they don't fit beside them.
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                words.lineLimit(1)
                Spacer(minLength: 8)
                buttons
            }
            VStack(alignment: .leading, spacing: 10) {
                words.fixedSize(horizontal: false, vertical: true)
                ViewThatFits(in: .horizontal) {
                    buttons
                    // Under each other with very large text.
                    styled(VStack(alignment: .leading, spacing: 8) { answers })
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .opacity(busy ? 0.5 : 1)
        .allowsHitTesting(!busy)
        .animation(Theme.appear, value: busy)
        .confirmationDialog(
            row.name, isPresented: Binding(get: { question != nil }, set: { if !$0 { question = nil } }), titleVisibility: .visible, presenting: question
        ) { asked in
            Button(asked == .delete ? "Delete Request" : "Decline", role: .destructive) { change(asked) }
        } message: { asked in
            Text(asked == .delete ? request.deleteNote : "Decline this request? It can be requested again later.")
        }
    }

    private var words: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(row.name)
            if !row.about.isEmpty { Text(row.about).font(.subheadline).foregroundStyle(Theme.secondary) }
        }
        .accessibilityElement(children: .combine)
    }

    /// As wide as their words, so these don't break where they stand beside the row's.
    private var buttons: some View { styled(HStack(spacing: 8) { answers }).fixedSize() }

    private func styled(_ buttons: some View) -> some View {
        buttons.buttonBorderShape(.capsule).font(.subheadline.weight(.semibold))
    }

    @ViewBuilder private var answers: some View {
        if request.canAnswer {
            button("Decline") { question = .decline }.buttonStyle(.bordered).tint(.primary)
            button("Approve") { change(.approve) }.buttonStyle(.borderedProminent).tint(Theme.brand)
        } else {
            if request.canRetry { button("Try Again") { change(.retry) }.buttonStyle(.bordered).tint(.primary) }
            if request.canDelete { button("Delete Request") { question = .delete }.buttonStyle(.bordered).tint(Theme.danger) }
        }
    }

    /// 44 points high with what the style adds.
    private func button(_ word: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { Text(word).frame(minHeight: 30) }
    }
}

private struct SeasonRow: View {
    let row: SeerrWindowRow
    let ticked: Bool
    let enabled: Bool
    let toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    // Not `.primary`, which is the tint in a button.
                    Text(row.name).foregroundStyle(enabled ? Color.primary : Color.secondary)
                    if !row.about.isEmpty { Text(row.about).font(.subheadline).foregroundStyle(Color.secondary) }
                }
                Spacer(minLength: 8)
                if ticked, enabled { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Theme.accent) }
            }
            .contentShape(.rect)
        }
        .disabled(!enabled)
        .sensoryFeedback(.selection, trigger: ticked)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(ticked && enabled ? .isSelected : [])
    }
}
