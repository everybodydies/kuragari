import KuragariKit
import SwiftUI

/// Moving the sound and the subtitles while the video goes on under it. At
/// the top, clear of the subtitles.
struct SyncPanel: View {
    let model: PlayerModel
    let close: () -> Void

    private static let step = 50

    var body: some View {
        VStack(spacing: 4) {
            HStack {
                Text("Sound and Subtitle Sync").font(.headline).accessibilityAddTraits(.isHeader)
                Spacer()
                PanelCloseButton(action: close)
            }
            row("Sound", \.audioSync)
            row("Subtitles", \.subtitleSync)
        }
        .foregroundStyle(.white)
        .padding(.leading, 18)
        .padding(.trailing, 8)
        .padding(.top, 4)
        .padding(.bottom, 10)
        .frame(maxWidth: 400)
        .cardGlass()
    }

    private func row(_ title: String, _ sync: ReferenceWritableKeyPath<PlayerModel, Int>) -> some View {
        let range = PlayerModel.syncRange
        let now = model[keyPath: sync]
        // A held button goes on with the action it began with, so this reads
        // the value anew each time.
        let move = { (by: Int) in
            model[keyPath: sync] = min(max(model[keyPath: sync] + by, range.lowerBound), range.upperBound)
        }
        return HStack(spacing: 4) {
            Text(title).font(.subheadline)
            Spacer(minLength: 8)
            Button { model[keyPath: sync] = 0 } label: {
                Text(Self.words(now))
                    .font(.subheadline.monospacedDigit().weight(.medium))
                    .foregroundStyle(now == 0 ? .white.opacity(0.75) : Theme.accent)
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                    .frame(width: 118)
                    .frame(minHeight: 44)
                    .contentShape(.rect)
            }
            .disabled(now == 0)
            Stepper(title) { move(Self.step) } onDecrement: { move(-Self.step) }.labelsHidden()
        }
        .accessibilityElement()
        .accessibilityLabel(title)
        .accessibilityValue(Self.words(now))
        .accessibilityAdjustableAction { way in
            move(way == .increment ? Self.step : -Self.step)
        }
        .accessibilityAction(named: "On time") { model[keyPath: sync] = 0 }
        .sensoryFeedback(.selection, trigger: now)
    }

    /// "0.15 s later"
    static func words(_ milliseconds: Int) -> String {
        guard milliseconds != 0 else { return "On time" }
        let seconds = (Double(abs(milliseconds)) / 1000).formatted(.number.precision(.fractionLength(2)).locale(.words))
        return "\(seconds) s \(milliseconds > 0 ? "later" : "earlier")"
    }
}

/// The episodes that follow, beside the video.
struct FollowingPanel: View {
    let episodes: [NextEpisode]
    let play: (NextEpisode) -> Void
    let close: () -> Void

    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(spacing: 0) {
            PanelHeader(title: "Up Next", close: close)
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(episodes, id: \.id) { episode in
                        Button { play(episode) } label: { row(episode) }
                            .buttonStyle(CardButtonStyle())
                    }
                }
                .padding(.bottom, 16)
            }
        }
        .foregroundStyle(.white)
        .sidePanel()
    }

    private func row(_ episode: NextEpisode) -> some View {
        HStack(spacing: 12) {
            Artwork(address: episode.imageUrl, side: 112, symbol: "tv", blurs: app.hides(episode))
                .frame(width: 112, height: 63)
                .overlay(alignment: .bottom) {
                    if episode.progress > 0 { ProgressLine(value: episode.progress) }
                }
                .clipShape(.rect(cornerRadius: Theme.artRadius))
            VStack(alignment: .leading, spacing: 4) {
                Text(app.hides(episode) ? episode.safeSubtitle : episode.subtitle).font(.subheadline).lineLimit(3)
                if episode.played {
                    Label("Watched", systemImage: "checkmark").font(.caption).foregroundStyle(.white.opacity(0.75))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

/// The file that plays, beside the video.
struct InfoPanel: View {
    let facts: [Fact]
    let close: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            PanelHeader(title: "File Info", close: close)
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    ForEach(facts, id: \.label) { fact in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(fact.label).font(.footnote).foregroundStyle(PlayerLook.quiet)
                            Text(fact.value.breakable).font(.subheadline).accessibilityLabel(fact.value)
                        }
                        .accessibilityElement(children: .combine)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 20)
                .padding(.top, 4)
                .padding(.bottom, 20)
            }
        }
        .foregroundStyle(.white)
        .sidePanel()
    }
}

/// The top of a panel at the side: a way back, if it was opened from another
/// page, its name and Close.
struct PanelHeader: View {
    let title: String
    var back: (() -> Void)?
    let close: () -> Void

    var body: some View {
        HStack(spacing: 0) {
            if let back {
                Button(action: back) {
                    Image(systemName: "chevron.backward")
                        .font(.body.weight(.semibold))
                        .frame(width: 44, height: 44)
                        .contentShape(.rect)
                }
                .accessibilityLabel("Back")
            }
            Text(title).font(.headline).lineLimit(1).accessibilityAddTraits(.isHeader)
            Spacer(minLength: 8)
            PanelCloseButton(action: close)
        }
        .foregroundStyle(.white)
        .padding(.leading, back == nil ? 20 : 8)
        .padding([.top, .trailing], 8)
    }
}

struct PanelCloseButton: View {
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: "xmark")
                .font(.footnote.weight(.bold))
                .foregroundStyle(.white.opacity(0.85))
                .frame(width: 30, height: 30)
                .background(Theme.field, in: .circle)
                .frame(width: 44, height: 44)
                .contentShape(.rect)
        }
        .accessibilityLabel("Close")
    }
}
