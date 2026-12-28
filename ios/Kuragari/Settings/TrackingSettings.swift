import KuragariKit
import SwiftUI

/// What goes to the services besides what is played here, and when a
/// rating is asked for.
struct TrackingSettingsSection: View {
    @Environment(AppModel.self) private var app

    private var state: Tracking? { app.tracking.state }
    private var services: [TrackingService] { app.tracking.connectedServices }

    /// "All", or how many a connected service doesn't hear about.
    private var libraries: String {
        let off = Set(services.flatMap { app.tracking.state(of: $0)?.untracked ?? [] })
        return off.isEmpty ? "All" : "\(off.count) off"
    }

    private var scale: String {
        let rounded = services.filter { $0 != .aniList }.map(\.name)
        let exact = services.contains(.aniList) ? "AniList keeps it exactly" : ""
        let others = rounded.isEmpty ? "" : "\(rounded.listed) \(rounded.count > 1 ? "get" : "gets") it rounded to 1 to 10 (83 is 8)"
        let all = [exact, others].filter { !$0.isEmpty }.joined(separator: ", ")
        return services.count > 1 ? "One score goes to \(services.count > 2 ? "all" : "both"): \(all)." : "\(all)."
    }

    var body: some View {
        Section {
            NavigationLink { TrackedLibrariesView() } label: {
                LabeledContent("Libraries") { Text(libraries) }
            }
            .id("Libraries")
        } footer: {
            Text("Which libraries \(services.map(\.name).listed) \(services.count > 1 ? "hear" : "hears") about.")
        }
        Section {
            Toggle("Sync What You Watched Elsewhere", isOn: Binding { state?.elsewhere ?? true } set: { app.tracking.setElsewhere($0) }).id("Sync What You Watched Elsewhere")
                .tint(Theme.brand)
        } footer: {
            Text("Episodes and movies you mark as watched, or watch in another Jellyfin app, also go to \(services.map(\.name).listed). Kuragari looks for them when you open it.")
        }
        Section {
            Toggle("Ask for a Rating When You Finish", isOn: Binding { state?.askRating ?? true } set: { app.tracking.setAsksRating($0) }).id("Ask for a Rating When You Finish")
                .tint(Theme.brand)
        } footer: {
            Text("After a movie or the last episode of a season, if you haven't rated it yet.")
        }
        Section {
            ListedChoice(name: "Rate on a Scale Of", all: [(false, "1 to 10"), (true, "1 to 100")], picked: Binding { state?.ratesOutOfHundred ?? false } set: { app.tracking.setRatesOutOfHundred($0) })
        } footer: {
            Text(scale)
        }
    }
}

/// The libraries, to switch off those a service shouldn't hear about: with
/// several services, each library has a switch for each.
struct TrackedLibrariesView: View {
    @Environment(AppModel.self) private var app
    @State private var libraries: [Library]?

    private var services: [TrackingService] { app.tracking.connectedServices }

    var body: some View {
        List {
            if let libraries, !libraries.isEmpty {
                if services.count > 1 {
                    ForEach(libraries, id: \.id) { library in
                        Section(library.name) {
                            ForEach(services, id: \.self) { service in
                                toggle(service.name, library, on: service)
                                    .accessibilityLabel("\(library.name), \(service.name)")
                            }
                        }
                    }
                } else if let service = services.first {
                    Section {
                        ForEach(libraries, id: \.id) { toggle($0.name, $0, on: service) }
                    } footer: {
                        Text("Watching something in a library that is switched off doesn't update \(service.name).")
                    }
                }
            }
        }
        .settingsList()
        .navigationTitle("Libraries")
        .navigationBarTitleDisplayMode(.inline)
        .loadsLibraries($libraries)
    }

    private func toggle(_ title: String, _ library: Library, on service: TrackingService) -> some View {
        Toggle(title, isOn: Binding { app.tracking.state(of: service)?.untracked.contains(library.id) != true } set: {
            app.tracking.setLibrary(library.id, tracked: $0, on: service)
        })
        .tint(Theme.brand)
    }
}
