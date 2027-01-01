import KuragariKit
import SwiftUI

/// Opens the list of requests.
struct RequestsRoute: Hashable {}

/// Everything asked for on Seerr, newest first, and what the user may do
/// with it.
struct RequestsView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.scenePhase) private var phase
    @State private var loading = Loading()
    /// The next page.
    @State private var loadingMore = Loading()
    @State private var question: Question?
    @State private var pick: SeerrPick?
    @State private var page: Route?
    /// The request that was tapped, while its page is looked for.
    @State private var opening: UInt64?
    /// What the switch is at. The list follows once Seerr has answered.
    @State private var onlyMine: Bool?
    @State private var saysStale = false

    private struct Question {
        let request: SeerrRequest
        let change: RequestChange
    }

    private struct Follows: Equatable {
        var phase: ScenePhase
        var playing: Bool
    }

    private var requests: SeerrRequests? { app.seerr.requests }
    private var loaded: Bool { requests?.loaded == true }
    private var isWrong: Bool { loaded && loading.problem != nil }

    var body: some View {
        List {
            if let requests, loaded {
                if saysStale, let problem = loading.problem { StaleStrip(message: problem) { await load(byHand: true) }.padding(.horizontal, -Theme.margin).plainRow() }
                ForEach(requests.rows, id: \.id) { request in
                    RequestRow(request: request, opening: opening == request.id, open: { open(request) }) { ask(request, $0) }
                        .confirmationDialog(
                            request.title,
                            isPresented: Binding(get: { question?.request.id == request.id }, set: { if !$0 { question = nil } }),
                            titleVisibility: .visible, presenting: question
                        ) { asked in
                            Button(asked.change == .delete ? "Delete Request" : "Decline", role: .destructive) {
                                app.seerr.change(asked.request, asked.change)
                            }
                        } message: { asked in
                            Text(asked.change == .delete ? asked.request.deleteNote : "Decline this request? It can be requested again later.")
                        }
                        .plainRow()
                }
                if requests.hasMore {
                    Group {
                        if loadingMore.problem != nil {
                            StaleStrip(title: "Couldn't load more") { loadingMore.clear() }
                                .padding(.horizontal, -Theme.margin)
                        } else {
                            ProgressView()
                                .frame(maxWidth: .infinity)
                                .task(id: requests.rows.count) { await more(than: requests.rows.count) }
                        }
                    }
                    .frame(minHeight: 44)
                    .plainRow()
                }
            } else if loading.problem == nil {
                ForEach(0 ..< 5, id: \.self) { _ in
                    HStack(spacing: 14) {
                        Skeleton().frame(width: 60, height: 90)
                        VStack(alignment: .leading, spacing: 8) {
                            Skeleton().frame(width: 180, height: 16)
                            Skeleton().frame(width: 130, height: 13)
                        }
                    }
                    .plainRow()
                }
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .background(Theme.background)
        .overlay { placeholder }
        .clearsFinishedCard()
        .toolbar {
            // Also while the other choice loads.
            if let requests, requests.hasOthers || requests.onlyMine {
                let mine = onlyMine ?? requests.onlyMine
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        Picker("Whose requests", selection: Binding { mine } set: { show(onlyMine: $0) }) {
                            Label("Everyone's Requests", systemImage: "person.2").tag(false)
                            Label("My Requests", systemImage: "person").tag(true)
                        }
                        .pickerStyle(.inline)
                    } label: {
                        FilterGlyph(isOn: mine)
                    }
                    .tint(.primary)
                    .accessibilityLabel("Whose requests")
                    .accessibilityValue(mine ? "Mine" : "Everyone's")
                }
            }
        }
        .navigationTitle("Requests")
        .navigationBarTitleDisplayMode(.inline)
        .pullsToRefresh {
            await load(byHand: true)
            withAnimation(Theme.appear) { saysStale = isWrong }
        }
        // What downloads moves on, and others ask for something.
        .task(id: Follows(phase: phase, playing: app.playing != nil)) {
            // Not behind the player, which can go on for hours.
            while phase == .active, app.playing == nil, !Task.isCancelled {
                if question == nil { await load() }
                try? await Task.sleep(for: .seconds(30))
            }
        }
        // Without a problem, some titles may still be missing.
        .keepsTrying(loading.problem == nil ? requests?.again : loading.missed) { await load() }
        .keepsTrying(loadingMore.missed) { await loadMore() }
        .saysLate(isWrong, $saysStale)
        .onChange(of: requests?.rows.map(\.id)) { _, ids in
            // The question goes with its row.
            if let asked = question, ids?.contains(asked.request.id) != true { question = nil }
        }
        .opens($pick)
        .opens($page)
    }

    @ViewBuilder private var placeholder: some View {
        if !app.seerr.connected {
            ContentUnavailableView("Seerr Isn't Connected", systemImage: "tray", description: Text("Connect it in Settings to see your requests."))
                .background(Theme.background)
        } else if !loaded, let problem = loading.problem {
            LoadFailure(title: "Couldn't Load the Requests", message: problem, offersDownloads: app.isCutOff) {
                loading.clear()
                await load()
            }
        } else if let requests, loaded, requests.rows.isEmpty, loading.problem == nil {
            ContentUnavailableView {
                Label(requests.onlyMine ? "You Haven't Requested Anything" : "No Requests Yet", systemImage: "tray")
            } description: {
                Text("Find a movie or series in Search and request it. It shows up here.")
            } actions: {
                Button("Open Search") { app.tab = .search }
                    .buttonStyle(PrimaryButtonStyle(fills: false))
            }
        }
    }

    /// `byHand`: the user asked for it, and not the clock.
    private func load(byHand: Bool = false) async {
        guard app.seerr.connected else { return }
        await loading.load(app, pictures: byHand) { _ in try await app.seerr.loadRequests() } show: { loadingMore.clear() }
    }

    /// Loads the next page. While the list is being read again nothing comes
    /// of that, so it tries until there are more rows.
    private func more(than count: Int) async {
        while !Task.isCancelled, app.seerr.requests?.rows.count == count {
            await loadMore()
            guard loadingMore.problem == nil else { return }
            try? await Task.sleep(for: .milliseconds(500))
        }
    }

    /// Until it is there, the row says that it couldn't be loaded.
    private func loadMore() async {
        await loadingMore.load(app, pictures: false) { _ in try await app.seerr.loadRequests(more: true) } show: {}
    }

    private func show(onlyMine: Bool) {
        self.onlyMine = onlyMine
        loading.clear()
        app.seerr.showRequests(onlyMine: onlyMine)
        Task {
            await load()
            withAnimation(Theme.appear) { saysStale = isWrong }
        }
    }

    /// Asks before what can't be taken back.
    private func ask(_ request: SeerrRequest, _ change: RequestChange) {
        switch change {
        case .approve, .retry: app.seerr.change(request, change)
        case .decline, .delete: question = Question(request: request, change: change)
        }
    }

    /// Its page in the library, or else what Seerr knows of it.
    private func open(_ request: SeerrRequest) {
        guard opening == nil, let rust = app.rust else { return }
        opening = request.id
        Task {
            let item = await rust.requestedItem(id: request.id)
            defer { opening = nil }
            // Something else was opened meanwhile.
            guard pick == nil, page == nil, question == nil else { return }
            if let item {
                page = Route(id: item, source: "request \(request.id)", title: request.title)
            } else {
                pick = SeerrPick(id: request.titleId, title: request.title, picture: request.posterUrl.map { Route.Picture(address: $0, side: 90) })
            }
        }
    }
}

private struct RequestRow: View {
    let request: SeerrRequest
    let opening: Bool
    let open: () -> Void
    let change: (RequestChange) -> Void

    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Button(action: open) {
                let layout = textSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 10)) : AnyLayout(HStackLayout(alignment: .top, spacing: 14))
                layout {
                    Artwork(address: request.posterUrl, side: 90, symbol: request.kind == "movie" ? "film" : "tv")
                        .frame(width: 60, height: 90)
                        .overlay { if opening { ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity).background(.black.opacity(0.5)) } }
                        .clipShape(.rect(cornerRadius: Theme.artRadius))
                        .overlay { RoundedRectangle(cornerRadius: Theme.artRadius).strokeBorder(Theme.edge) }
                    VStack(alignment: .leading, spacing: 4) {
                        if request.title.isEmpty {
                            Skeleton().frame(width: 160, height: 16)
                        } else {
                            Text(request.title)
                                .font(.headline)
                                .lineLimit(textSize.isAccessibilitySize ? 4 : 2)
                        }
                        Text(request.meta.brokenBetweenParts(at: textSize))
                            .font(.subheadline)
                            .foregroundStyle(Theme.secondary)
                            .lineLimit(textSize.isAccessibilitySize ? 6 : 2)
                            // The list would cut it to one line.
                            .fixedSize(horizontal: false, vertical: true)
                        // Not a Label, which a list spreads out.
                        HStack(alignment: .firstTextBaseline, spacing: 6) {
                            Image(systemName: symbol)
                            Text(request.statusText).fixedSize(horizontal: false, vertical: true)
                        }
                        .font(.subheadline)
                        .foregroundStyle(tint)
                        if let progress = request.progress {
                            ProgressLine(value: progress).clipShape(.capsule).frame(maxWidth: 220).padding(.top, 2)
                        }
                    }
                    .multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel([request.title, request.statusText, request.meta].filter { !$0.isEmpty }.joined(separator: ", "))
            .accessibilityAddTraits(.isButton)
            if request.canAnswer || request.canRetry {
                HStack(spacing: 10) {
                    if request.canAnswer {
                        answer("Decline") { change(.decline) }.tint(.primary)
                        answer("Approve") { change(.approve) }
                    } else {
                        answer("Try Again") { change(.retry) }
                    }
                }
                .buttonStyle(.bordered)
                .buttonBorderShape(.capsule)
                .fontWeight(.semibold)
                .disabled(app.lacksSeerr)
                // Under the words of the row, not under its picture.
                .padding(.leading, textSize.isAccessibilitySize ? 0 : 74)
            }
        }
        .padding(.vertical, 2)
        .opacity(request.busy ? 0.5 : 1)
        .allowsHitTesting(!request.busy)
        .animation(Theme.appear, value: request.busy)
        .holdMenu { if request.canDelete { DeleteButton("Delete Request") { change(.delete) }.disabled(app.lacksSeerr) } }
        .swipeActions(edge: .leading) {
            if request.canAnswer, !request.busy { Button("Approve", systemImage: "checkmark") { change(.approve) }.tint(app.lacksSeerr ? Theme.swipeOff : Theme.brand).disabled(app.lacksSeerr) }
        }
        .swipeActions(edge: .trailing, allowsFullSwipe: false) { if request.canDelete, !request.busy { delete.tint(app.lacksSeerr ? Theme.swipeOff : Theme.danger).disabled(app.lacksSeerr) } }
    }

    /// 44 points high with what the style adds.
    private func answer(_ word: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { Text(word).frame(minHeight: 30) }
    }

    // Not a destructive role: the row would slide away before the answer.
    private var delete: some View {
        Button("Delete Request", systemImage: "trash") { change(.delete) }
    }

    private var symbol: String {
        switch request.status {
        case "waiting": "clock"
        case "downloading": "arrow.down.circle"
        case "partial": Stand.partial.symbol
        case "available": "books.vertical"
        case "declined": "xmark"
        case "failed": "exclamationmark.triangle.fill"
        case "gone": "info.circle"
        default: "checkmark.circle"
        }
    }

    private var tint: Color {
        switch request.status {
        case "failed": Theme.danger
        case "approved", "downloading": Theme.accent
        case "waiting": Theme.warning
        case "available": Theme.success
        default: Theme.text
        }
    }
}
