import KuragariKit
import SwiftUI

/// A title to show what Seerr knows of, with what is known already.
struct SeerrPick: Identifiable, Hashable {
    /// "movie:550"
    let id: String
    let title: String
    /// The card's, already loaded, to show until the page has its own.
    var picture: Route.Picture?
    /// Which card was tapped, for the page to grow out of.
    var source = ""
    /// The entry on a list that it is for, whose season is ticked.
    var entry: String?
    /// The card's, or "" where it may not be the show's.
    var year = ""
    /// The address of the card's, for the request sheet. An entry's own isn't
    /// Seerr's, which would show a wrong match.
    var cover: String?
    /// It is in the library: a film's sheet is only about its requests then.
    var isInLibrary = false

    var isFilm: Bool { id.hasPrefix("movie:") }
}

extension SeerrPick {
    /// `size`: the card's picture's.
    init(_ card: Card, size: CGSize? = nil, source: String = "", entry: String? = nil) {
        // "Movie · 2025" or "2025 · Movie". An entry on a list can be a later season.
        let year = card.subtitle.components(separatedBy: " · ").first { $0.count == 4 && $0.allSatisfy { $0.isASCII && $0.isNumber } }
        self.init(
            id: card.id, title: card.title,
            picture: size.flatMap { size in card.imageUrl.map { Route.Picture(address: $0, side: max(size.width, size.height)) } }, source: source, entry: entry,
            year: entry == nil ? year ?? "" : "", cover: entry == nil ? card.imageUrl : nil
        )
    }
}

/// A title on Seerr: which seasons of a show to request, or a film, in what
/// quality, and the requests there are, for those who may answer or delete them.
struct RequestSheet: View {
    let pick: SeerrPick
    /// The season that was tapped, `nil` for those Settings says.
    let only: UInt32?
    /// Opened from the title's own page, which says which one it is. From
    /// elsewhere the sheet shows its cover and year, as two titles can share a name.
    let isOnPage: Bool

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
    /// What the bar, the list and the button need together, once that is known.
    @State private var height: CGFloat?
    /// What the sheet can have: that one, and while it changes the one before.
    @State private var heights: Set<CGFloat?> = [nil]
    /// The same as it is measured. While the rows come in there are heights
    /// between, which the sheet would jump to.
    @State private var measured: CGFloat?
    /// It opened without its title, so it already stands there as that comes.
    @State private var waited: Bool
    /// It has the height of what it shows.
    @State private var isSettled = false
    /// The home indicator's, which a sheet's height doesn't count.
    @State private var edge: CGFloat = 0

    /// `title`: as the page has it, to show meanwhile.
    init(pick: SeerrPick, title: SeerrTitle? = nil, only: UInt32? = nil, isOnPage: Bool = false) {
        (self.pick, self.only, self.isOnPage) = (pick, only, isOnPage)
        let isSeason = pick.entry != nil && !pick.isFilm
        _isTall = State(initialValue: isSeason || (title?.seasons.filter(\.canRequest).count ?? 0) > 4)
        _title = State(initialValue: title)
        _waited = State(initialValue: title == nil)
        _ticked = State(initialValue: title.map { Self.ticked($0, only) } ?? [])
        _quality = State(initialValue: title?.qualities.first)
    }

    private static func ticked(_ title: SeerrTitle, _ only: UInt32?) -> Set<UInt32> {
        only.map { [$0] } ?? Set(title.seasons.filter(\.ticked).map(\.number))
    }

    /// With what was requested here since it was loaded.
    private var stand: Stand { title.map { app.seerr.stand($0.stand, of: $0.id) } ?? .missing }
    /// A film that was just requested can't be again. Its button stays as the
    /// sheet leaves.
    private var isDone: Bool { pick.isFilm && stand.isAsked && !leaving }
    private var canRequest: Bool { title?.canRequest == true && !(pick.isFilm && pick.isInLibrary) && !isDone }
    private var open: [UInt32] { title?.rows.compactMap(\.season) ?? [] }

    /// Half the screen until the height is known. One higher than the screen is
    /// as `.large`, and scrolls.
    private func detent(_ height: CGFloat?) -> PresentationDetent {
        if isTall || height ?? 0 > room { return .large }
        return height.map { PresentationDetent.height($0 - edge) } ?? .medium
    }

    /// What `.large` covers. As a higher `.height` the sheet arrives in the shape
    /// of a lower one, and then jumps to that of `.large`.
    private var room: CGFloat {
        let window = UIApplication.shared.connectedScenes.lazy.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
        return window.map { $0.bounds.height - $0.safeAreaInsets.top } ?? .infinity
    }

    /// A sheet only glides between heights that it has at the same time, so it has
    /// the old one and the new one for that long.
    private func settle(_ new: CGFloat) async {
        guard new != height else { return heights = [new] }
        heights = [height, new]
        guard (try? await Task.sleep(for: .milliseconds(20))) != nil else { return }
        height = new
        guard (try? await Task.sleep(for: .milliseconds(500))) != nil else { return }
        heights = [new]
    }

    var body: some View {
        NavigationStack {
            ScrollViewReader { list in
                content
                    // The button says how many are ticked, so one has to be in view.
                    // A sheet that opened without its title shows the cover first
                    // and glides there once it has its height.
                    .onChange(of: title != nil && (!waited || isSettled), initial: true) { _, isReady in
                        // The button, which comes with them, hides a tall row at the edge.
                        guard isReady, let first = ticked.min() else { return }
                        withAnimation(waited && !UIAccessibility.isReduceMotionEnabled ? Theme.move : nil) {
                            list.scrollTo(UInt64(first), anchor: textSize.isAccessibilitySize ? .center : nil)
                        }
                    }
            }
            .navigationTitle(isOnPage ? name : "Request")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { CloseButton { dismiss() } }
            }
            .barAtBottom { if canRequest { request } }
        }
        .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.bottom } action: { edge = $0 }
        .tint(Theme.accent)
        // The last request may still offer its Undo.
        .showsToasts(leaving: leaving)
        .presentationDetents(Set(heights.map(detent)), selection: Binding { detent(height) } set: { _ in })
        // It would show for as long as there are two.
        .presentationDragIndicator(.hidden)
        .sensoryFeedback(.success, trigger: requests)
        .task(id: tries) { await load() }
        .keepsTrying(title == nil ? loading.missed : nil) { await load() }
        // Seerr has taken a film's request, which can be deleted from now on. A
        // show's is sent before its window loads.
        .onChange(of: app.seerr.state?.sent) {
            guard pick.isFilm, !leaving else { return }
            isFresh = false
            tries += 1
        }
    }

    private var name: String { title?.title ?? pick.title }
    /// Seerr's own, once that is known.
    private var year: String { title?.year ?? pick.year }

    /// From a cover: that one, the whole name and the year, so nobody requests
    /// another title of the same name.
    private var hero: some View {
        let stands = textSize.isAccessibilitySize
        let lines = stands ? AnyLayout(VStackLayout(alignment: .leading, spacing: 12)) : AnyLayout(HStackLayout(spacing: 14))
        return lines {
            Artwork(address: pick.cover ?? title?.posterUrl, side: 90, symbol: pick.isFilm ? "film" : "tv")
                .frame(width: 60, height: 90)
                .clipShape(.rect(cornerRadius: Theme.artRadius))
                .overlay { RoundedRectangle(cornerRadius: Theme.artRadius).strokeBorder(Theme.edge) }
            VStack(alignment: .leading, spacing: 3) {
                Text(name).font(.title3.weight(.semibold)).lineLimit(stands ? nil : 3)
                // It keeps its line until Seerr says it.
                Text(year.isEmpty ? " " : year).font(.subheadline).foregroundStyle(Theme.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }

    private var content: some View {
        List {
            if !isOnPage {
                // As a header: a row's own round corners would cut the cover's.
                Section {} header: { hero.foregroundStyle(Color.primary).textCase(nil) }
                    .listRowInsets(EdgeInsets(top: 0, leading: 4, bottom: 0, trailing: 4))
            }
            if let title {
                if !title.note.isEmpty { Section {} footer: { Text(title.note) } }
                if pick.isFilm { film(title) } else if !title.rows.isEmpty { seasons(title) }
                if canRequest { qualities(title) }
            } else if let problem = loading.problem {
                SheetFailure(message: problem) {
                    loading.clear()
                    tries += 1
                }
            } else if !isOnPage {
                Section { ProgressView().accessibilityLabel("Loading").frame(maxWidth: .infinity) }
                    .listRowBackground(Color.clear)
            }
        }
        // A list fades new rows in by itself, and counts them in its height only
        // once they are there. A new one has them, and that height, at once.
        .id(title == nil)
        .contentMargins(.top, 8, for: .scrollContent)
        .listSectionSpacing(20)
        .onScrollGeometryChange(for: CGFloat?.self) { list in
            title == nil || list.contentSize.height == 0 ? nil : (list.contentSize.height + list.contentInsets.top + list.contentInsets.bottom).rounded(.up)
        } action: { _, new in
            guard let new, !leaving else { return }
            if height == nil, !waited { (height, heights) = (new, [new]) }
            measured = new
        }
        .task(id: measured) {
            guard let measured, (try? await Task.sleep(for: .milliseconds(60))) != nil, !leaving else { return }
            await settle(measured)
            if !Task.isCancelled { isSettled = true }
        }
        // Rows that move in only count in the list's height once they are there,
        // half a second later. So they are there at once, and without a cover
        // above them they fade in together.
        .transaction(value: title == nil) { $0.animation = nil }
        .opacity(isOnPage && title == nil && loading.problem == nil ? 0 : 1)
        .overlay {
            if isOnPage, title == nil, loading.problem == nil { ProgressView().accessibilityLabel("Loading") }
        }
    }

    // MARK: What to request

    @ViewBuilder private func film(_ title: SeerrTitle) -> some View {
        if !title.rows.isEmpty {
            Section("Requests") { rows(title) }
        } else if !canRequest {
            Section { Label(stand == .missing ? "Can't Be Requested" : stand.label.titleCased, systemImage: stand.symbol) }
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
        } else if let only = title.qualities.first {
            Section {
                LabeledContent("Video Quality", value: only.label)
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
        .disabled(ticked.isEmpty && !pick.isFilm || app.lacksSeerr)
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

    var hasAbout: Bool { !status.isEmpty || !detail.isEmpty }

    /// "In library · by Sam", in grey, but red for what failed.
    var about: some View {
        // With the sign it has on the season's poster.
        let stands = (failed ? Text("\(Image(systemName: "exclamationmark.triangle.fill")) \(status)") : Text(status)).foregroundStyle(failed ? Theme.danger : Theme.secondary)
        let rest = Text(detail)
        let dot = status.isEmpty || detail.isEmpty ? "" : " · "
        return (request == nil ? Text("\(rest)\(dot)\(stands)") : Text("\(stands)\(dot)\(rest)"))
            .font(.subheadline)
            .foregroundStyle(Theme.secondary)
    }
}

/// A request that this account may answer, send again or delete.
private struct RequestedRow: View {
    let row: SeerrWindowRow
    let request: SeerrWindowRequest
    let busy: Bool
    let change: (RequestChange) -> Void

    @Environment(AppModel.self) private var app
    @State private var question: RequestChange?

    var body: some View {
        HStack(spacing: 16) {
            words.fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: 8) { answers }.buttonBorderShape(.circle).disabled(app.lacksSeerr)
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
            if row.hasAbout { row.about }
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private var answers: some View {
        if request.canAnswer {
            button("Decline", "xmark") { question = .decline }.buttonStyle(.bordered).tint(.primary)
            button("Approve", "checkmark") { change(.approve) }.buttonStyle(.borderedProminent).tint(Theme.brand)
        } else {
            if request.canRetry { button("Try Again", "arrow.clockwise") { change(.retry) }.buttonStyle(.bordered).tint(.primary) }
            if request.canDelete { button("Delete Request", "trash") { question = .delete }.buttonStyle(.bordered).tint(Theme.danger) }
        }
    }

    /// An icon, so that the words of the row have room beside it. VoiceOver reads the
    /// word, and with large text holding the button shows it large.
    private func button(_ word: String, _ symbol: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label(word, systemImage: symbol)
                .labelStyle(.iconOnly)
                .font(.body.weight(.semibold))
                .dynamicTypeSize(...DynamicTypeSize.accessibility1)
                // 44 points with what the style adds.
                .frame(minWidth: 30, minHeight: 30)
        }
        .accessibilityShowsLargeContentViewer { Label(word, systemImage: symbol) }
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
                    if row.hasAbout { row.about }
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
