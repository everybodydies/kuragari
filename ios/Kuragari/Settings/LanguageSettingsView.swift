import KuragariKit
import SwiftUI

/// Which audio and subtitles play, and how subtitles look.
struct LanguageSettingsView: View {
    @Environment(AppModel.self) private var app

    static let sizes: [(value: UInt32, name: String)] = [(40, "Extra small"), (48, "Small"), (55, "Normal"), (64, "Large"), (76, "Extra large")]
    private static let borders: [(value: UInt32, name: String)] = [(0, "None"), (2, "Thin"), (3, "Normal"), (5, "Thick")]
    static let places: [(value: UInt32, name: String)] = [(100, "Bottom"), (95, "A little higher"), (90, "Higher"), (80, "Much higher")]
    private static let colors: [(value: UInt8, name: String)] = [(0, "White"), (1, "Yellow"), (2, "Light grey"), (3, "Cyan"), (4, "Green")]
    private static let borderColors: [(value: UInt8, name: String)] = [(0, "Black"), (1, "Dark grey"), (2, "White")]
    static let shown: [(value: SubtitlesShown, name: String)] =
        [(.always, "Always"), (.otherLanguage, "Only for other languages"), (.never, "Off")]
    private static let boxes: [(value: SubtitleBox, name: String)] =
        [(.none, "None"), (.translucent, "See-through box"), (.solid, "Solid box")]
    private static let styled: [(value: StyledSubtitles, name: String)] =
        [(.keep, "Keep their style"), (.resize, "Keep, scale with my size"), (.replace, "Use my style"), (.strip, "Remove all styling")]

    private static let fonts: [(value: String, name: String)] = [("", "Default")] + [
        "Arial", "Avenir Next", "Futura", "Georgia", "Gill Sans", "Helvetica Neue", "Optima", "Palatino", "Trebuchet MS", "Verdana",
    ].filter(UIFont.familyNames.contains).map { ($0, $0) }

    private var settings: PlayerSettings { app.playerSettings }

    var body: some View {
        List {
            Section {
                languages("Audio", \.audioLanguages, none: "The video's own")
                languages("Subtitles", \.subtitleLanguages, none: "The video's own")
                ListedChoice(name: "Show Subtitles", all: Self.shown, picked: app.player(\.subtitlesShown))
                Toggle("Remember What You Pick", isOn: app.player(\.rememberTracks)).id("Remember What You Pick").tint(Theme.brand)
                NavigationLink {
                    LibraryLanguagesView()
                } label: {
                    LabeledContent("Languages per Library") {
                        if !settings.libraryLanguages.isEmpty { Text("\(settings.libraryLanguages.count) changed") }
                    }
                }
                .id("Languages per Library")
            } header: {
                Text("Languages")
            } footer: {
                Text("Audio and subtitles you pick while watching are chosen again for that series or movie.")
            }
            Section {
                SubtitleSample(settings: settings)
                    .listRowInsets(EdgeInsets())
                ListedChoice(name: "Font", all: Self.fonts, picked: app.player(\.subtitleFont))
                ListedChoice(name: "Size", all: Self.sizes, unit: "", picked: app.player(\.subtitleSize), range: 10 ... 200)
                ListedChoice(name: "Colour", all: Self.colors, picked: app.player(\.subtitleColor))
                Toggle("Bold", isOn: app.player(\.subtitleBold)).id("Bold").tint(Theme.brand)
                Toggle("Italic", isOn: app.player(\.subtitleItalic)).id("Italic").tint(Theme.brand)
                ListedChoice(name: "Outline", all: Self.borders, unit: "", picked: app.player(\.subtitleBorder), range: 1 ... 20)
                ListedChoice(name: "Outline Colour", all: Self.borderColors, picked: app.player(\.subtitleBorderColor))
                    .disabled(settings.subtitleBorder == 0)
                ListedChoice(name: "Background", all: Self.boxes, picked: app.player(\.subtitleBox))
                ListedChoice(name: "Position", all: Self.places, unit: "%", picked: app.player(\.subtitlePosition), range: 0 ... 100)
            } header: {
                Text("Subtitle Style")
            }
            Section {
                ListedChoice(name: "Styled Subtitles", all: Self.styled, picked: app.player(\.subtitlesWithStyle))
            } footer: {
                Text("Subtitles in .ass files, common for anime, bring their own fonts and placement. Changes here count from the next video on. Size and position can also be changed while you watch.")
            }
        }
        .settingsList()
        .navigationTitle("Languages and Subtitles")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func languages(_ title: String, _ list: WritableKeyPath<PlayerSettings, [String]>, none: String) -> some View {
        NavigationLink {
            LanguagePicker(title: title, none: none, picked: app.player(list))
        } label: {
            LabeledContent(title) {
                Text(LanguagePicker.words(settings[keyPath: list], none: none))
            }
        }
        .id(title)
    }
}

/// Several languages, in the order they were tapped.
struct LanguagePicker: View {
    /// Following what is picked for all libraries instead.
    struct Usual {
        let words: String
        @Binding var follows: Bool
    }

    let title: String
    let none: String
    @Binding var picked: [String]
    var usual: Usual?

    @State private var search = ""

    /// As the desktop app names them.
    private static let codes = [
        "en", "ja", "de", "fr", "es", "it", "pt", "nl", "sv", "no", "da", "fi", "pl", "ru", "uk", "cs", "tr", "ar", "he", "hi", "zh", "ko", "th", "vi",
        "id", "el", "hu", "ro", "bg", "hr", "sr", "sk", "sl", "et", "lv", "lt", "is", "ca", "eu", "gl", "fa", "ur", "bn", "ta", "te", "ml", "ms", "tl",
    ]

    private func move(_ code: String, by steps: Int) {
        guard let at = picked.firstIndex(of: code), picked.indices.contains(at + steps) else { return }
        withAnimation(Theme.move) { picked.swapAt(at, at + steps) }
    }

    private func choice(_ title: String, _ detail: String?, on: Bool, pick: @escaping () -> Void) -> some View {
        Button { withAnimation(Theme.move, pick) } label: {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).foregroundStyle(Theme.text)
                    if let detail { Text(detail).font(.subheadline).foregroundStyle(Theme.secondary) }
                }
                Spacer()
                if on { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Theme.accent).accessibilityHidden(true) }
            }
            .contentShape(.rect)
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    /// "Japanese, then English"
    static func words(_ codes: [String], none: String) -> String {
        codes.isEmpty ? none : codes.map(name).joined(separator: ", then ")
    }

    static func name(_ code: String) -> String { Locale.current.localizedString(forLanguageCode: code) ?? code }

    private var shown: [String] {
        let all = Self.codes.sorted { Self.name($0).localizedStandardCompare(Self.name($1)) == .orderedAscending }
        return search.isEmpty ? all : all.filter { Self.name($0).localizedStandardContains(search) }
    }

    var body: some View {
        List {
            if search.isEmpty, let usual {
                Section {
                    choice("Use General Setting", usual.words, on: usual.follows) { usual.follows = true }
                    choice(none, nil, on: !usual.follows && picked.isEmpty) { picked = [] }
                } footer: {
                    if picked.isEmpty { Text("Or pick languages for this library below.") }
                }
            }
            if search.isEmpty, usual == nil || !picked.isEmpty {
                Section {
                    if picked.isEmpty {
                        Text(none).foregroundStyle(Theme.secondary)
                    }
                    ForEach(picked, id: \.self) { code in
                        HStack(spacing: 12) {
                            Text("\((picked.firstIndex(of: code) ?? 0) + 1)")
                                .foregroundStyle(Theme.accent)
                                .monospacedDigit()
                                .accessibilityHidden(true)
                            Text(Self.name(code))
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityActions {
                            if code != picked.first { Button("Move Up") { move(code, by: -1) } }
                            if code != picked.last { Button("Move Down") { move(code, by: 1) } }
                        }
                    }
                    .onMove { picked.move(fromOffsets: $0, toOffset: $1) }
                    .onDelete { picked.remove(atOffsets: $0) }
                } header: {
                    Text("In This Order")
                } footer: {
                    if picked.count > 1 { Text("Hold and drag to change the order.") }
                }
            }
            Section {
                ForEach(shown, id: \.self) { code in
                    let on = picked.contains(code)
                    Button {
                        withAnimation(Theme.move) {
                            if on { picked.removeAll { $0 == code } } else { picked.append(code) }
                        }
                    } label: {
                        HStack {
                            Text(Self.name(code)).foregroundStyle(Theme.text)
                            Spacer()
                            if on { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Theme.accent).accessibilityHidden(true) }
                        }
                        .contentShape(.rect)
                    }
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
            }
        }
        .settingsList()
        .goesBehindKeyboard()
        .searchInBar($search, prompt: "Find a language")
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
        .overlay {
            if !search.isEmpty, shown.isEmpty { ContentUnavailableView.search(text: search) }
        }
    }
}

/// A line of subtitles over a dark picture, about as the player draws it.
private struct SubtitleSample: View {
    let settings: PlayerSettings

    private static let height: CGFloat = 150

    var body: some View {
        // mpv counts in a picture 720 high; at that scale it would be too
        // small to judge here.
        let scale = Self.height / 720 * 1.6
        let border = CGFloat(settings.subtitleBorder) * scale
        let text = Text("The lights went out at nine.")
            .font(font(size: CGFloat(settings.subtitleSize) * scale).weight(settings.subtitleBold ? .bold : .regular))
            .italic(settings.subtitleItalic)
        ZStack(alignment: .bottom) {
            LinearGradient(colors: [Color(white: 0.34), Color(white: 0.12)], startPoint: .top, endPoint: .bottom)
            ZStack {
                if settings.subtitleBox == .none, border > 0 {
                    ForEach(0 ..< 12, id: \.self) { turn in
                        let angle = Double(turn) / 12 * 2 * .pi
                        text.foregroundStyle(Self.color(settings.subtitleBorderColor, of: subtitleBorderColors())).offset(x: cos(angle) * border, y: sin(angle) * border)
                    }
                }
                text.foregroundStyle(Self.color(settings.subtitleColor, of: subtitleColors()))
            }
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(.black.opacity(settings.subtitleBox == .none ? 0 : settings.subtitleBox == .solid ? 1 : 0.6))
            .padding(.bottom, 8 + Self.height * CGFloat(100 - min(settings.subtitlePosition, 100)) / 100)
        }
        .frame(height: Self.height)
        // It shows a size of its own.
        .dynamicTypeSize(.large)
        .animation(Theme.appear, value: settings)
        .accessibilityHidden(true)
    }

    private func font(size: CGFloat) -> Font {
        settings.subtitleFont.isEmpty ? .system(size: size) : .custom(settings.subtitleFont, fixedSize: size)
    }

    private static func color(_ picked: UInt8, of all: [String]) -> Color {
        let hex = all.indices.contains(Int(picked)) ? all[Int(picked)] : all[0]
        let value = UInt32(hex.dropFirst(), radix: 16) ?? 0xFFFFFF
        return Color(red: Double(value >> 16 & 255) / 255, green: Double(value >> 8 & 255) / 255, blue: Double(value & 255) / 255)
    }
}
