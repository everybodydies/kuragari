import KuragariKit
import SwiftUI

/// How videos play.
struct PlayerSettingsView: View {
    @Environment(AppModel.self) private var app

    private static let countdowns: [(value: UInt32, name: String)] =
        [(0, "Don't show it")] + [3, 5, 10, 15, 30].map { ($0, "\($0) seconds") }
    private static let waits: [(value: UInt32, name: String)] = [(0, "Don't wait")] + [3, 5, 10].map { ($0, "\($0) seconds") }
    private static let hides: [(value: UInt32, name: String)] = [(0, "Never")] + [5, 10, 15].map { ($0, "\($0) seconds") }
    private static let rewinds: [(value: UInt32, name: String)] = [(0, "Off")] + [3, 5, 10, 15, 30].map { ($0, "\($0) seconds") }
    private static let lengths: [(value: UInt32, name: String)] = [5, 10, 15, 20, 30].map { ($0, "\($0) seconds") }
    private static let rates: [(value: UInt32, name: String)] =
        [(0, "Original")] + [60, 40, 20, 10, 8, 4, 2, 1].map { ($0, "\($0) Mbit/s") }
    private static let watched: [(value: UInt32, name: String)] =
        [75, 80, 85, 90, 95].map { ($0, "\($0) %") } + [(100, "The very end")]
    private static let channels: [(value: SoundChannels, name: String)] = [(.original, "Original"), (.surround, "Up to 5.1"), (.stereo, "Stereo")]
    private static let skips = SkipMode.all.map { (value: $0, name: $0.name) }

    private static let songPicks = SongPick.all.map { (value: $0, name: $0.name) }

    private var settings: PlayerSettings { app.playerSettings }

    var body: some View {
        List {
            Section {
                Toggle("Play the Next Episode Automatically", isOn: app.player(\.autoplayNext)).id("Play the Next Episode Automatically").tint(Theme.brand)
                if settings.autoplayNext {
                    ListedChoice(name: "Countdown", all: Self.countdowns, unit: "seconds", picked: app.player(\.countdown), range: 1 ... 120)
                    if settings.countdown > 0 {
                        Toggle("No Countdown After the End", isOn: app.player(\.countdownOnlyWhilePlaying)).id("No Countdown After the End").tint(Theme.brand)
                    }
                }
            } header: {
                Text("Next Episode")
            } footer: {
                if settings.autoplayNext, settings.countdown > 0 {
                    Text(
                        settings.countdownOnlyWhilePlaying
                            ? "The countdown runs over the credits or the last seconds. Once the episode is over, the next one starts at once, also after a skip."
                            : "Without marked credits, the countdown starts once the episode is over."
                    )
                }
            }
            Section {
                skip("Intros", \.skipIntro)
                skip("Recaps", \.skipRecap)
                skip("Credits", \.skipCredits)
                skip("Previews", \.skipPreview)
                ListedChoice(name: "Wait Before Skipping", all: Self.waits, unit: "seconds", picked: app.player(\.skipDelay), range: 1 ... 60)
                Toggle("Skip Connected Parts Together", isOn: app.player(\.skipJoined)).id("Skip Connected Parts Together").tint(Theme.brand)
                ListedChoice(name: "Hide Skip Button After", all: Self.hides, unit: "seconds", picked: app.player(\.hideSkipAfter), range: 1 ... 60)
                Toggle("Use Chapter Names", isOn: app.player(\.skipByChapters)).id("Use Chapter Names").tint(Theme.brand)
            } header: {
                Text("Skipping")
            } footer: {
                Text("Where your server marks these parts, or a chapter is named for them. A series can have its own choice, on its page. The wait is for what is skipped automatically. When such parts follow straight on each other, like a preview and the intro, they can go together, with one wait and one jump. A skip button that has left comes back with the controls.")
            }
            Section {
                Toggle("Show Songs While Playing", isOn: app.player(\.showSongs)).id("Show Songs While Playing").tint(Theme.brand)
                ListedChoice(name: "Picking a Song", all: Self.songPicks, picked: app.player(\.songPick))
            } header: {
                Text("Songs")
            } footer: {
                Text("A note beside the skip button when Kuragari knows the anime's opening or ending. Asks AnimeThemes while you watch and download.")
            }
            Section {
                ListedChoice(name: "Count as Watched At", all: Self.watched, unit: "%", picked: app.player(\.watchedPercent), range: 50 ... 100)
                Toggle("Count as Watched When the Credits Start", isOn: app.player(\.watchedAtCredits)).id("Count as Watched When the Credits Start")
                    .tint(Theme.brand)
                    .disabled(settings.watchedPercent >= 100)
            } header: {
                Text("Watched")
            } footer: {
                Text(
                    settings.watchedPercent >= 100
                        ? "Counts on Jellyfin and your tracking services, and for deleting downloads after watching."
                        : "The credits count where your server or a chapter name marks them, everything else at \(settings.watchedPercent) %. This is for Jellyfin and your tracking services, and for deleting downloads after watching."
                )
            }
            Section {
                ListedChoice(name: "Skip Length", all: Self.lengths, unit: "seconds", picked: app.player(\.skipLength), range: 1 ... 600)
            } footer: {
                Text("For the skip buttons in the player, a double tap on its left or right half, and the lock screen.")
            }
            Section {
                Toggle("Keep the Playback Speed", isOn: app.player(\.keepSpeed)).id("Keep the Playback Speed").tint(Theme.brand)
            } footer: {
                Text("The speed you pick in the player is for the next videos too. Off: every video you start plays at normal speed. Holding a finger on the picture plays at 2× for that long.")
            }
            Section {
                Toggle("Open Picture in Picture by Itself", isOn: app.player(\.smallWindow)).id("Open Picture in Picture by Itself").tint(Theme.brand)
            } footer: {
                Text("When you leave the app, the video goes on in a small window. Off: it pauses, unless you opened the window from the … menu in the player. There is no window while you watch together.")
            }
            Section {
                ListedChoice(name: "Rewind When Resuming", all: Self.rewinds, unit: "seconds", picked: app.player(\.rewindOnResume), range: 1 ... 300)
            } footer: {
                Text("Go back a little when you continue a video or play on after a pause.")
            }
            Section {
                Toggle("Show Chapters on the Timeline", isOn: app.player(\.showChapters)).id("Show Chapters on the Timeline").tint(Theme.brand)
            }
            Section {
                ListedChoice(name: "Audio Channels", all: Self.channels, picked: app.player(\.channels))
                Toggle("Normalise Volume When Downmixing", isOn: app.player(\.normalizeDownmix)).id("Normalise Volume When Downmixing").tint(Theme.brand)
            } header: {
                Text("Sound")
            } footer: {
                Text("Stereo mixes surround sound down, which can make voices clearer on headphones. Evening out the volume keeps loud scenes from distorting. Both count from the next video on.")
            }
            Section {
                quality("On Wi-Fi", \.maxMbit)
                quality("Over Cellular", \.maxMbitCellular)
            } header: {
                Text("Streaming Quality")
            } footer: {
                Text("Your server converts videos that are above the limit. Hotspots count as cellular. Downloads play as they are.")
            }
        }
        .settingsList()
        .navigationTitle("Playback")
        .navigationBarTitleDisplayMode(.inline)
        .animation(Theme.appear, value: settings.autoplayNext)
        .animation(Theme.appear, value: settings.countdown > 0)
    }

    private func skip(_ title: String, _ part: WritableKeyPath<PlayerSettings, SkipMode>) -> some View {
        ListedChoice(name: title, all: Self.skips, picked: app.player(part))
    }

    private func quality(_ title: String, _ limit: WritableKeyPath<PlayerSettings, UInt32>) -> some View {
        ListedChoice(name: title, all: Self.rates, unit: "Mbit/s", picked: app.player(limit), range: 1 ... 200)
    }
}

extension SkipMode {
    static let all: [SkipMode] = [.never, .button, .automatic]

    var name: String {
        switch self {
        case .never: "Never skip"
        case .button: "Show a skip button"
        case .automatic: "Skip automatically"
        }
    }

    /// Where there is little room.
    var short: String {
        switch self {
        case .never: "Off"
        case .button: "Button"
        case .automatic: "Automatic"
        }
    }
}

extension AppModel {
    /// One of the player's settings, for a control that changes it.
    func player<Value>(_ setting: WritableKeyPath<PlayerSettings, Value>) -> Binding<Value> {
        Binding(get: { self.playerSettings[keyPath: setting] }, set: { new in self.setPlayer { $0[keyPath: setting] = new } })
    }
}
