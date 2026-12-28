import KuragariKit
import SwiftUI

/// Search's sections, on their own.
struct SearchSettingsView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        List { SearchSectionChoices() }
            .settingsList()
            .animation(Theme.appear, value: app.searchSettings.custom)
            .navigationTitle("Search Results")
            .navigationBarTitleDisplayMode(.inline)
    }
}

/// Nothing while Search has only the library.
struct SearchSectionChoices: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        let settings = app.searchSettings
        if settings.sections.count > 1 {
            RowChoices(
                title: "Search Results",
                rows: settings.sections.map { RowChoice(id: $0.key, title: $0.title.titleCased, note: $0.source) },
                custom: settings.custom, show: nil
            ) { key, target in
                app.changeSearch { try $0.moveSearchSection(key: key, target: target) }
            } reset: {
                app.changeSearch { try $0.resetSearchSections() }
            } lead: {
                if let split = settings.split {
                    Toggle(isOn: Binding { split } set: { new in app.changeSearch { try $0.setSearchSplit(split: new) } }) {
                        Text("Separate AniList and Simkl")
                        Text("Each has a section of its own. Off, they share one, where an anime on both shows once.")
                    }
                    .tint(Theme.brand)
                    .id("Separate AniList and Simkl")
                }
            }
        }
    }
}
