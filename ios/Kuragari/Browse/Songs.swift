import KuragariKit
import SwiftUI
import UIKit

/// Whose openings and endings to show.
struct SongsPick: Identifiable {
    let of: SongsOf
    let title: String
    let id = UUID()

    static let symbol = "music.note"
}

struct SongsButton: View {
    let action: () -> Void

    var body: some View { Button("Songs", systemImage: SongsPick.symbol, action: action) }
}

/// The openings and endings of an anime, to copy or to search for on Spotify
/// and YouTube.
struct SongsSheet: View {
    let pick: SongsPick

    @Environment(\.dismiss) private var dismiss
    @State private var found: [SongSection]?
    @State private var loading = Loading()
    @State private var tries = 0

    var body: some View {
        NavigationStack {
            List {
                if let found, !found.isEmpty {
                    ForEach(Array(found.enumerated()), id: \.offset) { at, section in
                        Section {
                            ForEach(Array(section.songs.enumerated()), id: \.offset) { SongRow(song: $1) }
                        } header: {
                            if !section.heading.isEmpty { Text(section.heading).textCase(nil) }
                        } footer: {
                            if at == found.count - 1 { Text(SongRow.source) }
                        }
                    }
                    Section { ShowsSongsToggle() }
                } else if found == nil, let problem = loading.problem {
                    SheetFailure(message: problem) {
                        loading.clear()
                        tries += 1
                    }
                } else if found == nil {
                    ProgressView().frame(maxWidth: .infinity).accessibilityLabel("Loading")
                }
            }
            .overlay {
                if found?.isEmpty == true {
                    ContentUnavailableView("No Songs Known", systemImage: SongsPick.symbol, description: Text(SongRow.none))
                }
            }
            .navigationTitle("Songs")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { CloseButton { dismiss() } } }
        }
        .tint(Theme.accent)
        .presentationDetents([.medium, .large])
        .loadsSongs(of: pick.of, into: $found, loading: loading, tries: tries)
    }
}

/// The same beside the video.
struct SongsPanel: View {
    let of: SongsOf
    /// Another app opens.
    let leaves: () -> Void
    let close: () -> Void

    @State private var found: [SongSection]?
    @State private var loading = Loading()
    @State private var tries = 0

    var body: some View {
        VStack(spacing: 0) {
            PanelHeader(title: "Songs", close: close)
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let found, !found.isEmpty {
                        ForEach(Array(found.enumerated()), id: \.offset) { _, section in
                            if !section.heading.isEmpty {
                                Text(section.heading).font(.subheadline.weight(.semibold)).accessibilityAddTraits(.isHeader)
                            }
                            ForEach(Array(section.songs.enumerated()), id: \.offset) { SongRow(song: $1, quiet: PlayerLook.quiet, leaves: leaves) }
                        }
                        Text(SongRow.source).font(.footnote).foregroundStyle(PlayerLook.quiet)
                        ShowsSongsToggle().font(.subheadline)
                    } else if found != nil {
                        Text(SongRow.none).font(.subheadline).foregroundStyle(PlayerLook.quiet)
                    } else if let problem = loading.problem {
                        Text(problem).font(.subheadline)
                        Button("Try Again") {
                            loading.clear()
                            tries += 1
                        }
                        .buttonStyle(.bordered)
                    } else {
                        ProgressView().tint(.white).frame(maxWidth: .infinity).padding(.top, 24).accessibilityLabel("Loading")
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
        .loadsSongs(of: of, into: $found, loading: loading, tries: tries)
    }
}

/// The switch of the player's settings, where its songs are seen.
private struct ShowsSongsToggle: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        Toggle("Show Songs While Playing", isOn: app.player(\.showSongs)).tint(Theme.brand)
    }
}

/// Looks for a song, or copies its name.
@MainActor
struct SongFinder {
    let open: OpenURLAction
    /// Before another app opens.
    let leaves: () -> Void

    /// In the service's app, if it is there.
    func pick(_ song: Song, _ what: SongPick) {
        switch what {
        case .spotify: go(to: song.spotify)
        case .youTube: go(to: song.youtube)
        case .copy:
            UIPasteboard.general.string = song.copy
            AccessibilityNotification.Announcement("Copied").post()
        }
    }

    private func go(to address: String) {
        guard let url = URL(string: address) else { return }
        leaves()
        open(url)
    }
}

extension SongPick {
    static let all: [SongPick] = [.spotify, .youTube, .copy]

    /// In Settings.
    var name: String { self == .copy ? "Copy the Name" : "Find It on \(service)" }
    /// For one song.
    var action: String { self == .copy ? "Copy the Name" : "Find on \(service)" }

    private var service: String { self == .youTube ? "YouTube" : "Spotify" }

    @ViewBuilder func icon(size: CGFloat = 21) -> some View {
        switch self {
        case .spotify, .youTube: Image(service).resizable().scaledToFit().frame(width: size, height: size)
        case .copy: Image(systemName: "doc.on.doc")
        }
    }
}

private extension AppModel {
    /// What a tap on a song does. No search loads without internet.
    var songPick: SongPick { reach.online ? playerSettings.songPick : .copy }
}

private struct SongPickLabel: View {
    let pick: SongPick

    var body: some View { Label { Text(pick.action) } icon: { pick.icon() } }
}

/// Kuragari knows the song of the opening or ending that plays. The first tap says
/// which it is, the second looks for it.
struct SongNote: View {
    let song: Song
    @Binding var isOpen: Bool
    /// Another app opens.
    let leaves: () -> Void

    @Environment(AppModel.self) private var app
    @Environment(\.openURL) private var openURL
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// How long the name stays for the second tap.
    private static let opensFor = Duration.seconds(5)

    var body: some View {
        Button {
            // VoiceOver has said the name already.
            guard isOpen || voiceOver else { return isOpen = true }
            isOpen = false
            pick(app.songPick)
        } label: {
            HStack(spacing: isOpen ? 10 : 0) {
                // Always there, and cut off at the note, or it would run over the
                // note and out of the glass as that grows and shrinks.
                Text(song.name)
                    .fontWeight(.semibold)
                    // A long name gets more room as what's beside it goes: its
                    // dots would fly there without it.
                    .contentTransition(.identity)
                    .fixedSize(horizontal: !isOpen, vertical: false)
                    .frame(maxWidth: isOpen ? nil : 0, alignment: .leading)
                    .clipped()
                    .opacity(isOpen ? 1 : 0)
                Image(systemName: SongsPick.symbol).fontWeight(.semibold)
            }
            .font(.subheadline)
            .lineLimit(1)
            .padding(.horizontal, isOpen ? 18 : 0)
            .frame(minWidth: 44, minHeight: 44)
            .contentShape(.capsule)
            .animation(reduceMotion ? Theme.appear : Theme.move, value: isOpen)
        }
        .buttonStyle(PlayerSymbolStyle())
        .glass(interactive: false)
        .animation(reduceMotion ? Theme.appear : Theme.move, value: isOpen)
        .accessibilityLabel("\(song.name), \(app.songPick.action)")
        .holdMenu {
            ForEach(SongPick.all.filter { $0 != app.songPick }, id: \.self) { other in
                Button { pick(other) } label: { SongPickLabel(pick: other) }
            }
        }
        .task(id: isOpen) {
            guard isOpen, (try? await Task.sleep(for: Self.opensFor)) != nil else { return }
            isOpen = false
        }
        .onDisappear { isOpen = false }
    }

    private func pick(_ what: SongPick) {
        SongFinder(open: openURL, leaves: leaves).pick(song, what)
        if what == .copy { app.toasts.say("Copied the song's name", error: false, info: true) }
    }
}

/// One song: a tap looks for it, the rest is behind "…".
private struct SongRow: View {
    let song: Song
    var quiet: Color = Theme.secondary
    var leaves: () -> Void = {}

    @Environment(AppModel.self) private var app
    @Environment(\.openURL) private var openURL
    @State private var copies = 0
    @State private var copied = false
    @ScaledMetric(relativeTo: .body) private var iconSize = 21.0

    static let source = "Names from AnimeThemes."
    static let none = "AnimeThemes has no opening or ending for this anime yet."

    private var picks: SongPick { app.songPick }
    /// An Arabic name would turn the order of the rest around.
    private var artist: String { song.artist.isEmpty ? "" : "\u{2068}\(song.artist)\u{2069}" }
    private var detail: String { [artist, song.label, song.episodes].filter { !$0.isEmpty }.joined(separator: " · ") }

    var body: some View {
        HStack(spacing: 12) {
            Button { pick(picks) } label: {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(song.title).font(.body.weight(.semibold))
                        Text(detail).font(.footnote).foregroundStyle(quiet)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    if copied { Image(systemName: "checkmark") } else { picks.icon(size: iconSize) }
                }
                .contentShape(.rect)
            }
            .accessibilityHint(picks.action)
            Menu {
                ForEach(SongPick.all.filter { $0 != picks }, id: \.self) { other in
                    Button { pick(other) } label: { SongPickLabel(pick: other) }
                }
            } label: {
                Image(systemName: "ellipsis")
                    .foregroundStyle(quiet)
                    // Larger, it would outgrow its frame.
                    .dynamicTypeSize(...DynamicTypeSize.accessibility1)
                    .frame(width: 44, height: 44)
                    .contentShape(.rect)
            }
            .tint(.primary)
            .accessibilityLabel("More")
        }
        // In a list, a tap would press all buttons that have no style.
        .buttonStyle(.plain)
        .sensoryFeedback(.success, trigger: copies)
        .task(id: copies) {
            guard copied, (try? await Task.sleep(for: .seconds(2))) != nil else { return }
            copied = false
        }
    }

    private func pick(_ what: SongPick) {
        SongFinder(open: openURL, leaves: leaves).pick(song, what)
        guard what == .copy else { return }
        copied = true
        copies += 1
    }
}

private struct LoadsSongs: ViewModifier {
    let of: SongsOf
    @Binding var found: [SongSection]?
    let loading: Loading
    let tries: Int

    @Environment(AppModel.self) private var app

    func body(content: Content) -> some View {
        content.task(id: tries) {
            guard found == nil else { return }
            await loading.load(app, pictures: false, ask: { try await $0.songs(of: of) }, show: { found = $0 })
        }
    }
}

private extension View {
    func loadsSongs(of: SongsOf, into found: Binding<[SongSection]?>, loading: Loading, tries: Int) -> some View {
        modifier(LoadsSongs(of: of, found: found, loading: loading, tries: tries))
    }
}
