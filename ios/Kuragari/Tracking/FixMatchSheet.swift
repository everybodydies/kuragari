import KuragariKit
import SwiftUI

/// The title whose match is looked at.
struct MatchPick: Identifiable {
    let id: String
    let title: String
    /// The season that is picked on its page.
    let season: String?
}

/// What a title goes by on Simkl or AniList, and a search for the right one.
struct FixMatchSheet: View {
    let pick: MatchPick

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var service: TrackingService
    @State private var match: FixMatch?
    @State private var now: MatchNow?
    @State private var nowProblem: String?
    @State private var text: String
    /// Searched already for this match: from then on, each waits for a pause.
    @State private var typed = false
    @State private var found: (words: String, results: [MatchResult])?
    @State private var problem: String?
    @State private var saveProblem: String?
    /// Counts the presses of Try again.
    @State private var tries = 0

    private let services: [TrackingService]

    init(pick: MatchPick, services: [TrackingService]) {
        self.pick = pick
        self.services = services
        _service = State(initialValue: services.first ?? .simkl)
        _text = State(initialValue: pick.title)
    }

    private struct Wanted: Equatable {
        var match: ObjectIdentifier?
        var words: String
        var tries: Int
    }

    private struct Opened: Equatable {
        var service: TrackingService
        var tries: Int
    }

    private var words: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        NavigationStack {
            List {
                current
                results
            }
            .goesBehindKeyboard()
            .navigationTitle("Fix Match")
            .navigationBarTitleDisplayMode(.inline)
            .searchInBar($text, prompt: "Search \(service.name)")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { CancelButton { dismiss() } }
            }
            .navigationDestination(for: MatchResult.self) { result in
                if let match { MatchResultPage(match: match, result: result, service: service) { finish($0) } }
            }
        }
        .tint(Theme.accent)
        .task(id: Opened(service: service, tries: tries)) { await open() }
        .task(id: Wanted(match: match.map(ObjectIdentifier.init), words: words, tries: tries)) { await search() }
    }

    // MARK: What it goes by

    @ViewBuilder private var current: some View {
        if services.count > 1 {
            Section {
                Picker("Service", selection: $service) {
                    ForEach(services, id: \.self) { Text($0.name).tag($0) }
                }
                .pickerStyle(.segmented)
                .listRowInsets(EdgeInsets())
                .listRowBackground(Color.clear)
            }
        }
        Section {
            if let nowProblem {
                SheetFailure(message: nowProblem) { tries += 1 }
            } else if let now {
                VStack(alignment: .leading, spacing: 2) {
                    Text(name(of: now)).font(.body.weight(.semibold)).foregroundStyle(Theme.text)
                    Text(note(of: now)).font(.subheadline).foregroundStyle(Theme.secondary)
                }
                .accessibilityElement(children: .combine)
                switch now {
                case .fixed, .skipped: Button("Match Automatically") { change { try $0.reset() } }
                case .automatic, .unknown: EmptyView()
                }
                if now != .skipped {
                    Button(role: .destructive) { change { try $0.skip() } } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Don't Track on \(service.name)").foregroundStyle(Theme.danger)
                            // On Simkl that can be more than the season.
                            if let match { Text(match.skipTip()).font(.footnote).foregroundStyle(Theme.secondary) }
                        }
                    }
                }
            } else {
                HStack(spacing: 10) {
                    ProgressView()
                    Text("Looking up the match").foregroundStyle(Theme.secondary)
                }
            }
            if let saveProblem {
                Label(saveProblem, systemImage: "exclamationmark.circle.fill").font(.footnote.weight(.medium)).foregroundStyle(Theme.danger)
            }
        } header: {
            Text("Current Match")
        } footer: {
            if let match, !match.scope().isEmpty { Text(match.scope()) }
        }
    }

    private func name(of now: MatchNow) -> String {
        switch now {
        case let .fixed(title, _), let .automatic(title, _): title
        case .skipped: "Not tracked on \(service.name)"
        case .unknown: "No match on \(service.name)"
        }
    }

    private func note(of now: MatchNow) -> String {
        switch now {
        case let .fixed(_, note): ["Picked by you", note].filter { !$0.isEmpty }.joined(separator: " · ")
        case let .automatic(_, note): ["Matched automatically", note].filter { !$0.isEmpty }.joined(separator: " · ")
        case .skipped: "You turned it off here."
        case .unknown: "Search for the right title below."
        }
    }

    // MARK: The search

    @ViewBuilder private var results: some View {
        Section {
            if words.isEmpty {
                Text("Type a title to search for.").foregroundStyle(Theme.secondary)
            } else if let problem {
                SheetFailure(message: problem) { tries += 1 }
            } else if let found {
                if found.results.isEmpty, found.words == words {
                    Text(match?.nothingFound(text: found.words) ?? "").foregroundStyle(Theme.secondary)
                }
                ForEach(found.results, id: \.id) { result in
                    NavigationLink(value: result) { ResultRow(result: result) }
                }
                // The old answer stays, dimmed, until the new one is in.
                .opacity(found.words == words ? 1 : 0.5)
                .disabled(found.words != words)
            } else if nowProblem == nil {
                HStack(spacing: 10) {
                    ProgressView()
                    Text("Searching \(service.name)").foregroundStyle(Theme.secondary)
                }
            }
        } header: {
            Text("Pick the Right Title")
        }
    }

    // MARK: Work

    private func open() async {
        guard let rust = app.rust else { return }
        let session = app.session
        (match, now, nowProblem, found, problem, saveProblem) = (nil, nil, nil, nil, nil, nil)
        typed = false
        do {
            let new = try await rust.fixMatch(id: pick.id, season: pick.season, service: service)
            guard !Task.isCancelled else { return }
            match = new
            let answer = try await new.now()
            guard !Task.isCancelled else { return }
            withAnimation(Theme.appear) { now = answer }
        } catch {
            guard !Task.isCancelled else { return }
            nowProblem = app.failure(error, asked: session)
        }
    }

    private func search() async {
        let words = words
        problem = nil
        guard let match else { return }
        guard !words.isEmpty else {
            found = nil
            typed = true
            return
        }
        // Back to the words whose titles show.
        guard found?.words != words else { return }
        // Wait for a pause in the typing.
        if typed { try? await Task.sleep(for: .milliseconds(600)) }
        typed = true
        guard !Task.isCancelled else { return }
        do {
            let results = try await match.search(text: words)
            guard !Task.isCancelled else { return }
            withAnimation(Theme.appear) { found = (words, results) }
        } catch {
            guard !Task.isCancelled else { return }
            found = nil
            problem = AppModel.message(of: error)
        }
    }

    private func change(_ change: (FixMatch) throws -> String) {
        guard let match else { return }
        do {
            finish(try change(match))
        } catch {
            let message = AppModel.message(of: error)
            saveProblem = message
            UIAccessibility.say(message)
        }
    }

    private func finish(_ message: String) {
        dismiss()
        app.toasts.say(message, error: false, group: .lists)
    }
}

private struct ResultRow: View {
    let result: MatchResult

    var body: some View {
        HStack(spacing: 12) {
            MatchPoster(address: result.posterUrl, width: 40)
            VStack(alignment: .leading, spacing: 2) {
                // Seasons of one show differ at the end.
                Text(result.title).font(.body.weight(.medium)).foregroundStyle(Theme.text).lineLimit(4)
                Text(result.note).font(.subheadline).foregroundStyle(Theme.secondary)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

private struct MatchPoster: View {
    let address: String?
    let width: CGFloat

    var body: some View {
        Artwork(address: address, side: width * 1.5, symbol: "film")
            .frame(width: width, height: width * 1.5)
            .clipShape(.rect(cornerRadius: 4))
            .accessibilityHidden(true)
    }
}

/// One title that was found, and where the season starts in it.
private struct MatchResultPage: View {
    let match: FixMatch
    let result: MatchResult
    let service: TrackingService
    let used: (String) -> Void

    @Environment(\.dynamicTypeSize) private var textSize

    @State private var start: MatchStart?
    @State private var episode = ""
    @State private var problem: String?
    @FocusState private var typing: Bool

    var body: some View {
        List {
            Section {
                HStack(spacing: 16) {
                    MatchPoster(address: result.posterUrl, width: 72)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(result.title).font(.headline).foregroundStyle(Theme.text)
                        Text(result.note).font(.subheadline).foregroundStyle(Theme.secondary)
                    }
                }
                .accessibilityElement(children: .combine)
            } footer: {
                if start == nil, let problem { Text(problem).foregroundStyle(Theme.danger) } else { Text(match.scope()) }
            }
            if let start {
                Section {
                    // A `LabeledContent` stays one line high here.
                    let row = textSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout())
                    row {
                        Text("\(start.first) is episode").fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading)
                        TextField("1", text: $episode)
                            .keyboardType(.numberPad)
                            .multilineTextAlignment(.trailing)
                            .focused($typing)
                            .accessibilityLabel("Episode of this title")
                            .frame(maxWidth: textSize.isAccessibilitySize ? .infinity : 72)
                    }
                } footer: {
                    if let problem { Text(problem).foregroundStyle(Theme.danger) } else { Text(start.short.isEmpty ? "The number this title on \(service.name) gives that episode." : start.short) }
                }
            }
        }
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle("Match")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { SaveButton(title: "Use This Title", action: use) }
            // A number pad has no key to put it away.
            ToolbarItemGroup(placement: .keyboard) {
                Spacer()
                Button("Done") { typing = false }
            }
        }
        .onAppear {
            guard start == nil else { return }
            start = match.startIn(id: result.id)
            episode = start.map { "\($0.episode)" } ?? ""
        }
        .onChange(of: episode) { problem = nil }
    }

    private func use() {
        do {
            used(try match.useTitle(id: result.id, start: UInt32(episode.trimmingCharacters(in: .whitespaces))))
        } catch {
            let message = AppModel.message(of: error)
            problem = message
            UIAccessibility.say(message)
        }
    }
}
