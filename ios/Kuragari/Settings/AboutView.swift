import KuragariKit
import SwiftUI
import UniformTypeIdentifiers

/// The version, where to read on or report a problem, and whose work is in
/// here.
struct AboutView: View {
    @State private var page: WebPage?
    @ScaledMetric private var logoSize = 34.0

    private static let home = "https://github.com/everybodydies/kuragari"

    var body: some View {
        List {
            Section {
                LabeledContent("Version", value: AppModel.version)
                link("What Kuragari Can Do", "\(Self.home)/blob/main/docs/FEATURES.md")
                link("Report a Problem", "\(Self.home)/issues")
            } footer: {
                Text("A native Jellyfin client with Seerr requests and Simkl, AniList and MyAnimeList tracking. Free software under the GNU GPL, version 3 or later.")
            }
            Section {
                ShareLink(item: LogExport(), preview: SharePreview("Kuragari log")) { Text("Share Log") }.id("Share Log")
            } footer: {
                Text("What went wrong lately, to send with a problem you report. It can name your server and what you watched, but holds no passwords or sign-ins.")
            }
            Section {
                credit("mpv", "Plays the video, with FFmpeg.", "https://mpv.io")
                // TMDB asks for its logo, unchanged, and this exact sentence.
                credit("TMDB", "Posters and details of titles from Seerr. This product uses the TMDB API but is not endorsed or certified by TMDB.", "https://www.themoviedb.org", logo: "TMDB")
                credit("JustWatch", "Where titles from Seerr stream, by way of TMDB.", "https://www.justwatch.com")
                credit("Simkl", "Movie, TV and anime data from Simkl.", "https://simkl.com")
                credit("AniList and More", "AniList has the anime data, and the lists of Fribb and Anime-Lists match your library to it.", "\(Self.home)#credits")
                credit("FillerLists", "Which anime episodes are filler, from FillerLists and its sources, shortened to the episode numbers. Under CC BY-SA 4.0.", "https://fillerlists.com/data")
                link("Licences", "\(Self.home)/blob/main/THIRD-PARTY-LICENSES.txt")
            } header: {
                Text("Credits")
            }
        }
        .settingsList()
        .navigationTitle("Help and About")
        .navigationBarTitleDisplayMode(.inline)
        .showsPage($page)
    }

    private func link(_ title: String, _ address: String) -> some View {
        Button { page = WebPage(address) } label: {
            HStack {
                Text(title).foregroundStyle(Theme.text)
                Spacer(minLength: 8)
                arrow
            }
            .contentShape(.rect)
        }
        .id(title)
    }

    private func credit(_ name: String, _ part: String, _ address: String, logo: String? = nil) -> some View {
        Button { page = WebPage(address) } label: {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 8) {
                        if let logo {
                            Image(logo).resizable().scaledToFit().frame(width: logoSize, height: logoSize)
                                .accessibilityHidden(true)
                        }
                        Text(name)
                    }
                    .foregroundStyle(Theme.text)
                    Text(part).font(.footnote).foregroundStyle(Theme.secondary)
                }
                .multilineTextAlignment(.leading)
                Spacer(minLength: 0)
                arrow
            }
            .contentShape(.rect)
        }
    }

    private var arrow: some View {
        Image(systemName: "arrow.up.right").font(.footnote.weight(.semibold)).foregroundStyle(Theme.secondary)
    }
}

/// Read when it is shared, with all up to that moment.
private nonisolated struct LogExport: Transferable {
    static var transferRepresentation: some TransferRepresentation {
        DataRepresentation(exportedContentType: .plainText) { _ in Data(sharedLog().text.utf8) }
            .suggestedFileName { _ in sharedLog().name }
    }
}
