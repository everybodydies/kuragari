import KuragariKit
import SwiftUI

/// One score for a title, from 1 to 10 or as Settings says to 100, sent to the services that are on under
/// it.
struct RateSheet: View {
    let title: String
    let rating: Rating
    let saved: () -> Void

    @Environment(\.dismiss) private var dismiss
    private let places: [RatingPlace]
    /// Out of 100, which only AniList keeps.
    private let fine: Bool
    /// Which of `places` get the score, by position.
    @State private var picked: Set<Int>
    /// 1 to 100, 0 while there is none.
    @State private var score: Int
    /// The user chose `score` here, rather than some time before.
    @State private var chosen = false
    @State private var problem: String?
    @State private var asksToClear = false

    /// `offered`: asked for after finishing it, so a score given before to one
    /// of the services isn't replaced unless that is turned on.
    init(title: String, rating: Rating, outOfHundred: Bool, offered: Bool = false, saved: @escaping () -> Void) {
        self.title = title
        self.rating = rating
        self.saved = saved
        let all = rating.places()
        places = all
        fine = outOfHundred && all.contains { $0.service == "AniList" }
        _picked = State(initialValue: Set(all.indices.filter { !offered || all[$0].unrated }))
        _score = State(initialValue: offered ? 0 : rating.start(fine: fine))
    }

    /// The score that shows may be one service's, for another that has none.
    private var canSave: Bool { score > 0 && !receiving.isEmpty }
    /// Where Save sends it. One that wasn't changed here is rounded, so it
    /// doesn't replace what a service already has.
    private var receiving: [Int] { picked.sorted().filter { chosen || places[$0].score == nil } }
    /// The places that are on and have a score to remove.
    private var clearable: [Int] { picked.sorted().filter { places[$0].score != nil } }
    /// "Simkl, AniList and MyAnimeList"
    private var clearableNames: String { clearable.map { places[$0].service }.listed }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    ScoreRows(score: Binding { score } set: { score = $0; chosen = true }, fine: fine)
                } header: {
                    Text(title)
                } footer: {
                    if let problem { Text(problem).foregroundStyle(.red) }
                }
                Section {
                    ForEach(places.indices, id: \.self) { index in
                        PlaceRow(place: places[index], on: places.count > 1 ? Binding { picked.contains(index) } set: { on in
                            if on { picked.insert(index) } else { picked.remove(index) }
                        } : nil)
                    }
                } footer: {
                    if picked.isEmpty { Text("Turn on at least one service to save.") }
                }
                if places.contains(where: { $0.score != nil }) {
                    Button("Remove Rating", role: .destructive) { asksToClear = true }
                        .disabled(clearable.isEmpty)
                        .confirmationDialog("Remove the rating from \(clearableNames)?", isPresented: $asksToClear, titleVisibility: .visible) {
                            Button("Remove Rating", role: .destructive) { send(nil, to: clearable) }
                        }
                }
            }
            .navigationTitle("Rate")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { CancelButton { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    SaveButton(title: "Save") { send(UInt8(clamping: score), to: receiving) }.disabled(!canSave)
                }
            }
        }
        .tint(Theme.accent)
        .presentationDetents([.fraction(0.7), .large])
    }

    private func send(_ score: UInt8?, to indices: [Int]) {
        do {
            try rating.rate(picked: indices.map(UInt32.init), score: score)
            saved()
            dismiss()
        } catch {
            let message = AppModel.message(of: error)
            problem = message
            UIAccessibility.say(message)
        }
    }
}

/// A service the score can go to. `on`: `nil` when it is the only one.
private struct PlaceRow: View {
    let place: RatingPlace
    let on: Binding<Bool>?

    var body: some View {
        if let on {
            Toggle(isOn: on) { words }.tint(Theme.brand)
        } else {
            words.accessibilityElement(children: .combine)
        }
    }

    @ViewBuilder private var words: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(place.service)
            Text([place.scope, now].filter { !$0.isEmpty }.joined(separator: " · "))
                .font(.subheadline)
                .foregroundStyle(.secondary)
        }
    }

    private var now: String {
        guard let score = place.score else { return "Not rated" }
        let text = place.service == "AniList" ? "\(score)/100" : "\(Rating.text(score))/10"
        return place.waiting ? "\(text), waiting to sync" : text
    }
}

extension Rating: @retroactive Identifiable {
    public nonisolated var id: ObjectIdentifier { ObjectIdentifier(self) }

    /// 85 is "8.5", 80 is "8".
    static func text(_ score: UInt8) -> String {
        score % 10 == 0 ? "\(score / 10)" : "\(score / 10).\(score % 10)"
    }

    /// The score its button shows: Simkl's, else AniList's. Out of 100
    /// AniList's first, as Simkl only keeps whole tens.
    private func shown(fine: Bool) -> UInt8? {
        let places = places()
        return places.first { $0.service == (fine ? "AniList" : "Simkl") }?.score ?? places.lazy.compactMap(\.score).first
    }

    func shownScore(outOfHundred: Bool) -> String? {
        shown(fine: outOfHundred).map { outOfHundred ? "\($0) out of 100" : Self.text($0) }
    }

    /// What the sheet starts at, 0 without a score.
    func start(fine: Bool) -> Int {
        shown(fine: fine).map { fine ? Int($0) : min(max(Int((Double($0) / 10).rounded()), 1), 10) * 10 } ?? 0
    }
}
