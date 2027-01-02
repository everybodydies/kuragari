import KuragariKit
import SwiftUI

/// The accent colour, the size of the covers and what they give away.
struct AppearanceView: View {
    @Environment(AppModel.self) private var app

    private static let sizes: [(value: CardSize, name: String)] = [(.small, "Small"), (.medium, "Medium"), (.large, "Large")]

    private static let cards: [(value: Bool, name: String)] = [(false, "Open Page"), (true, "Play")]
    private static let episodes: [(value: Bool, name: String)] = [(false, "Play"), (true, "Open Details")]

    var body: some View {
        List {
            Section {
                AccentPicker(picked: app.look(\.accent))
                    .listRowInsets(EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12))
            } header: {
                Text("Accent Colour")
            }
            Section {
                ListedChoice(name: "Card Size", all: Self.sizes, picked: app.look(\.cardSize))
            } footer: {
                Text("How big posters are on Home and in the library. Smaller fits more on a row.")
            }
            Section {
                Toggle("Hide Spoilers", isOn: app.look(\.hideSpoilers)).id("Hide Spoilers").tint(Theme.brand)
            } footer: {
                Text("Blurs the picture and hides the title and summary of episodes you haven't started.")
            }
            Section {
                ListedChoice(name: "Tap on Continue Watching", all: Self.cards, picked: app.look(\.continuePlays))
                ListedChoice(name: "Tap on an Episode", all: Self.episodes, picked: app.look(\.episodeOpens))
            } header: {
                Text("Tapping")
            } footer: {
                Text("The first is also for Next Up. With Play, the first tap on a series' page picks the episode and the next one plays it. In a list of downloads, a tap always plays. Hold a card for everything else it can do.")
            }
        }
        .settingsList()
        .navigationTitle("Appearance")
        .navigationBarTitleDisplayMode(.inline)
    }
}

nonisolated extension LookSettings {
    /// What it is at first.
    static let first = LookSettings(accent: 0, cardSize: .medium, hideSpoilers: false, continuePlays: false, episodeOpens: false)
}

extension AppModel {
    /// One of the settings for the look, for a control that changes it.
    func look<Value>(_ setting: WritableKeyPath<LookSettings, Value>) -> Binding<Value> {
        Binding(get: { self.look[keyPath: setting] }, set: { new in self.setLook { $0[keyPath: setting] = new } })
    }
}

/// The colours side by side, with the name of the picked one under them.
private struct AccentPicker: View {
    @Binding var picked: UInt8

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        VStack(spacing: 8) {
            HStack(spacing: 0) {
                ForEach(Array(Theme.accents.enumerated()), id: \.offset) { at, accent in
                    let isPicked = Int(picked) == at
                    Button { picked = UInt8(at) } label: {
                        Circle()
                            .fill(accent.color)
                            .frame(width: isPicked ? 24 : 30, height: isPicked ? 24 : 30)
                            .frame(width: 36, height: 36)
                            .overlay { Circle().strokeBorder(Theme.text, lineWidth: 2).opacity(isPicked ? 1 : 0) }
                            .frame(maxWidth: .infinity, minHeight: 44)
                            .contentShape(.rect)
                    }
                    .buttonStyle(CardButtonStyle())
                    .accessibilityLabel(accent.name)
                    .accessibilityAddTraits(isPicked ? .isSelected : [])
                }
            }
            Text(Theme.accents.indices.contains(Int(picked)) ? Theme.accents[Int(picked)].name : "")
                .font(.subheadline)
                .foregroundStyle(Theme.secondary)
                // Said with the colour that is selected.
                .accessibilityHidden(true)
        }
        .animation(reduceMotion ? nil : Theme.move, value: picked)
        .sensoryFeedback(.selection, trigger: picked)
    }
}
