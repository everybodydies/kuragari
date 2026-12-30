import KuragariKit
import SwiftUI

/// The libraries, to give one languages of its own.
struct LibraryLanguagesView: View {
    @Environment(AppModel.self) private var app
    @State private var libraries: [Library]?

    var body: some View {
        List {
            if let libraries, !libraries.isEmpty {
                Section {
                    ForEach(libraries, id: \.id) { library in
                        NavigationLink { LibraryLanguagePage(library: library) } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(library.name)
                                Text(summary(of: library)).font(.subheadline).foregroundStyle(Theme.secondary)
                            }
                        }
                    }
                } footer: {
                    Text("Audio and subtitles for one library, like Japanese audio for anime." + (app.playerSettings.rememberTracks ? " What you pick while watching still comes first." : ""))
                }
            }
        }
        .settingsList()
        .navigationTitle("Languages per Library")
        .navigationBarTitleDisplayMode(.inline)
        .loadsLibraries($libraries)
    }

    /// "Japanese audio · English subtitles"
    private func summary(of library: Library) -> String {
        let settings = app.playerSettings
        guard let own = settings.libraryLanguages[library.id] else { return "Use General Setting" }
        let audio = own.audio ?? settings.audioLanguages
        let subtitles = own.subtitles ?? settings.subtitleLanguages
        let named = subtitles.isEmpty ? "the video's own subtitles" : "\(LanguagePicker.words(subtitles, none: "")) subtitles"
        let shown = switch own.shown ?? settings.subtitlesShown {
        case .always: named
        case .otherLanguage: "\(named) for other languages"
        case .never: "no subtitles"
        }
        return "\(audio.isEmpty ? "The video's own" : LanguagePicker.words(audio, none: "")) audio · \(shown)"
    }
}

private struct LibraryLanguagePage: View {
    let library: Library

    @Environment(AppModel.self) private var app

    private static let own = "The video's own"
    private static let shown: [(value: SubtitlesShown?, name: String)] =
        [(nil, "Use General Setting")] + LanguageSettingsView.shown.map { ($0.value, $0.name) }

    private var settings: PlayerSettings { app.playerSettings }

    var body: some View {
        List {
            Section {
                languages("Audio", \.audio, usual: settings.audioLanguages)
                languages("Subtitles", \.subtitles, usual: settings.subtitleLanguages)
                ListedChoice(name: "Show Subtitles", all: Self.shown, picked: value(\.shown))
            } footer: {
                Text("Counts from the next video on.")
            }
        }
        .settingsList()
        .navigationTitle(library.name)
        .navigationBarTitleDisplayMode(.inline)
    }

    private func languages(_ title: String, _ list: WritableKeyPath<LibraryLanguages, [String]?>, usual: [String]) -> some View {
        let picked = value(list)
        return NavigationLink {
            LanguagePicker(
                title: title, none: Self.own,
                picked: Binding(get: { picked.wrappedValue ?? [] }, set: { picked.wrappedValue = $0 }),
                usual: .init(
                    words: LanguagePicker.words(usual, none: Self.own),
                    follows: Binding(get: { picked.wrappedValue == nil }, set: { picked.wrappedValue = $0 ? nil : [] })
                )
            )
        } label: {
            LabeledContent(title) {
                Text(picked.wrappedValue.map { LanguagePicker.words($0, none: Self.own) } ?? "Use General Setting")
            }
        }
    }

    /// One of the library's own settings. `nil`: as for all the others.
    private func value<Value>(_ part: WritableKeyPath<LibraryLanguages, Value?>) -> Binding<Value?> {
        Binding(get: { app.playerSettings.libraryLanguages[library.id]?[keyPath: part] }, set: { new in
            app.setPlayer {
                var own = $0.libraryLanguages[library.id] ?? LibraryLanguages(audio: nil, subtitles: nil, shown: nil)
                own[keyPath: part] = new
                $0.libraryLanguages[library.id] = own
            }
        })
    }
}

extension View {
    /// Loads the libraries for a page of Settings that lists them, and says so
    /// over it while there are none.
    func loadsLibraries(_ libraries: Binding<[Library]?>) -> some View {
        modifier(LoadsLibraries(libraries: libraries))
    }
}

private struct LoadsLibraries: ViewModifier {
    @Binding var libraries: [Library]?

    @Environment(AppModel.self) private var app
    @State private var loading = Loading()

    func body(content: Content) -> some View {
        content
            .overlay {
                if let problem = loading.problem {
                    LoadFailure(title: "Couldn't Load Your Libraries", message: problem, retry: load)
                } else if libraries == nil {
                    ProgressView()
                } else if libraries?.isEmpty == true {
                    ContentUnavailableView("No Libraries", systemImage: "square.grid.2x2")
                }
            }
            .task { if libraries == nil { await load() } }
            .keepsTrying(loading.missed) { await load() }
    }

    private func load() async {
        // A collection plays what is in the other libraries.
        await loading.load(app, animation: nil, pictures: false) { try await $0.libraries().filter { $0.kind != "boxsets" } } show: { libraries = $0 }
    }
}
