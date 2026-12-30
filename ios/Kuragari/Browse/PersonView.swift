import KuragariKit
import SwiftUI

/// Whose page to open, and what is known of them already.
struct PersonRoute: Hashable {
    let id: String
    let source: String
    let name: String
    let initials: String
    /// The row's, already loaded.
    let photo: Route.Picture?
    /// Seerr's id of the title they were found on.
    let from: String?
}

/// Someone's photo with round corners, their initials without one.
struct Portrait: View {
    let initials: String
    let address: String?
    let side: CGFloat
    /// One that is loaded already, until `address` is.
    var early: Route.Picture?

    /// As a share of its side.
    static let corner = 0.2

    var body: some View {
        Text(initials)
            .font(.system(size: max(side * 0.3, 13), weight: .semibold))
            .foregroundStyle(Theme.secondary)
            .frame(width: side, height: side)
            .background(Theme.raised)
            .overlay { if let early { Artwork(address: early.address, side: early.side, symbol: "", ground: .clear) } }
            .overlay { if let address { Artwork(address: address, side: side * 1.5, symbol: "", ground: .clear) } }
            .clipShape(.rect(cornerRadius: side * Self.corner, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// Who made a title and who is in it.
struct CastRow: View {
    let cast: [Face]
    var title = "Cast and Crew"
    var crew = ""
    /// Seerr's id of the title.
    var from: String?
    let zoom: Namespace.ID

    @ScaledMetric(relativeTo: .subheadline) private var scaled = 88.0
    private var side: CGFloat { min(scaled, 128) }

    var body: some View {
        SideScroller(title: title, note: crew) {
            // Someone with two parts is there twice.
            ForEach(Array(cast.enumerated()), id: \.offset) { at, face in
                if face.id.isEmpty {
                    label(face).accessibilityElement(children: .combine)
                } else {
                    let source = "face \(at) \(face.id)"
                    NavigationLink(value: PersonRoute(id: face.id, source: source, name: face.name, initials: face.initials, photo: face.photoUrl.map { Route.Picture(address: $0, side: side * 1.5) }, from: from)) {
                        label(face, source: source)
                    }
                    .buttonStyle(CardButtonStyle())
                    .accessibilityElement(children: .combine)
                    .accessibilityAddTraits(.isButton)
                }
            }
        }
    }

    private func label(_ face: Face, source: String = "") -> some View {
        Captioned(name: face.name, line: face.role, side: side) {
            Portrait(initials: face.initials, address: face.photoUrl, side: side)
                .matchedTransitionSource(id: source, in: zoom) { $0.clipShape(.rect(cornerRadius: side * Portrait.corner)) }
        }
    }
}

extension CastRow {
    init(details: Details, zoom: Namespace.ID) {
        self.init(cast: details.cast, crew: Self.crew(details.directors, details.writers), from: details.seerrId, zoom: zoom)
    }

    /// Their names, without pages to open.
    init(kept: DownloadedTitle, zoom: Namespace.ID) {
        self.init(cast: kept.cast, crew: Self.crew(kept.directors, kept.writers), zoom: zoom)
    }

    private static func crew(_ directors: String, _ writers: String) -> String {
        [(directors, "Directed by"), (writers, "Written by")]
            .filter { !$0.0.isEmpty }.map { "\($0.1) \($0.0)" }.joined(separator: "\n")
    }
}

/// Who is followed on AniList and has the title on a list.
struct FriendsRow: View {
    let friends: Friends
    let open: (WebPage) -> Void

    @ScaledMetric(relativeTo: .subheadline) private var scaled = 88.0
    private var side: CGFloat { min(scaled, 128) }

    var body: some View {
        SideScroller(title: "People You Follow", note: friends.note) {
            ForEach(friends.people, id: \.name) { friend in
                Button { WebPage(friend.url).map(open) } label: { label(friend) }
                    .buttonStyle(CardButtonStyle())
                    .allowsHitTesting(!friend.url.isEmpty)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(spoken(friend))
                    .accessibilityAddTraits(friend.url.isEmpty ? .isStaticText : .isButton)
                    .accessibilityHint(friend.url.isEmpty ? "" : "Opens their page on AniList")
            }
        }
    }

    private func label(_ friend: Friend) -> some View {
        Captioned(name: friend.name, line: friend.standing, score: friend.score, side: side) {
            Portrait(initials: friend.initials, address: friend.photoUrl, side: side)
        }
    }

    private func spoken(_ friend: Friend) -> String {
        let standing = friend.standing.replacingOccurrences(of: "\n", with: ", ")
        return "\(friend.name), \(standing)\(friend.score.isEmpty ? "" : ", score \(friend.score) out of 100")"
    }
}

/// A photo with a name and a line about them under it.
private struct Captioned<Photo: View>: View {
    let name: String
    let line: String
    var score = ""
    let side: CGFloat
    @ViewBuilder let photo: Photo

    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        VStack(spacing: 8) {
            photo
            VStack(spacing: 2) {
                Text(name).font(.subheadline).foregroundStyle(Theme.text)
                if !line.isEmpty {
                    Text(line).font(.footnote).foregroundStyle(Theme.secondary).lineLimit(textSize.isAccessibilitySize ? 4 : 2)
                }
                if !score.isEmpty {
                    HStack(spacing: 2) {
                        Image(systemName: "star.fill").imageScale(.small)
                        Text(score)
                    }
                    .font(.footnote.monospacedDigit()).foregroundStyle(Theme.accent)
                }
            }
            .lineLimit(2)
            .multilineTextAlignment(.center)
        }
        .frame(width: side, alignment: .top)
        .contentShape(.rect)
    }
}

/// Someone from a cast: what the library has with them, and what Seerr can
/// get.
struct PersonView: View {
    let route: PersonRoute
    let zoom: Namespace.ID

    @Environment(AppModel.self) private var app
    @State private var person: Person?
    @State private var loading = Loading()
    @State private var titles: PersonTitles?
    @State private var loadingTitles = Loading()
    /// How often the library has answered: Seerr is asked after it.
    @State private var answers = 0
    @State private var nameGone = false
    @State private var saysStale = false

    /// What Seerr's answer depends on.
    private struct Asked: Equatable {
        var answers: Int
        var connected: Bool
        var wanted: Bool
        var changes: UInt32
    }

    /// As the library has them now, with the parts Seerr named.
    private var library: [Card] {
        guard let person else { return [] }
        guard let titles else { return person.library }
        let now = Dictionary(person.library.map { ($0.id, $0) }) { first, _ in first }
        return titles.library.map { named in
            guard var card = now[named.id] else { return named }
            card.subtitle = named.subtitle
            return card
        }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 28) {
                head
                if person != nil {
                    if saysStale, let problem = loading.problem { StaleStrip(message: problem, retry: load) }
                    owned
                    if app.seerr.connected { requests }
                } else if let problem = loading.problem {
                    LoadFailure(title: "Couldn't Load Their Titles", message: problem, offersDownloads: app.isCutOff || loading.isOffline) {
                        loading.clear()
                        await load()
                    }
                } else {
                    VStack(alignment: .leading, spacing: 12) {
                        SectionHeading(title: "In Your Library")
                        GridSkeleton()
                    }
                }
            }
            .padding(.top, 8)
            .padding(.bottom, Theme.pageEnd)
        }
        .onScrollGeometryChange(for: Bool.self) { $0.contentOffset.y + $0.contentInsets.top > 190 } action: { _, gone in nameGone = gone }
        .clearsFinishedCard()
        .keepsPlace()
        .background(Theme.background)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) {
                Text(route.name)
                    .font(.headline)
                    .lineLimit(1)
                    .opacity(nameGone ? 1 : 0)
                    .animation(Theme.appear, value: nameGone)
                    .accessibilityHidden(!nameGone)
            }
        }
        .task(id: app.changes) { await load() }
        .keepsTrying(loading.missed) { await load() }
        .task(id: Asked(answers: answers, connected: app.seerr.connected, wanted: app.seerr.state?.settings.inLibrary == true, changes: app.seerr.state?.changes ?? 0)) { await loadTitles() }
        .keepsTrying(loadingTitles.missed) { await loadTitles() }
        .saysLate(person != nil && (loading.problem != nil || loadingTitles.problem != nil), $saysStale)
    }

    private var loads: Bool { person == nil && loading.problem == nil }

    private var head: some View {
        VStack(spacing: 14) {
            Portrait(initials: route.initials, address: person?.photoUrl, side: 144, early: route.photo)
            VStack(spacing: 6) {
                Text(route.name)
                    .font(.largeTitle.bold())
                    .foregroundStyle(Theme.text)
                    .minimumScaleFactor(0.7)
                    .lineLimit(3)
                    .accessibilityAddTraits(.isHeader)
                if let life = person?.life, !life.isEmpty {
                    Text(life).font(.subheadline).foregroundStyle(Theme.secondary).transition(.opacity)
                } else if loads {
                    TextSkeleton(lines: 1).frame(width: 180)
                }
            }
            .multilineTextAlignment(.center)
            if let person, !person.overview.isEmpty {
                Overview(text: person.overview)
                    .frame(maxWidth: 640, alignment: .leading)
                    .transition(.opacity)
            } else if loads {
                TextSkeleton(lines: 3).frame(maxWidth: 640)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Theme.margin)
    }

    private var owned: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionHeading(title: "In Your Library")
            if library.isEmpty {
                Text("Nothing with \(route.name) here.")
                    .font(.subheadline)
                    .foregroundStyle(Theme.secondary)
                    .padding(.horizontal, Theme.margin)
            } else {
                PosterGrid(items: library, id: \.id) { card, size in
                    CardView(card: card, size: size, source: "\(route.id) \(card.id)", zoom: zoom, tall: true)
                }
            }
        }
        .transition(.opacity)
    }

    @ViewBuilder private var requests: some View {
        if let titles, !titles.missing.isEmpty {
            if saysStale, let titlesProblem = loadingTitles.problem { StaleStrip(message: titlesProblem, retry: loadTitles) }
            VStack(alignment: .leading, spacing: 12) {
                SectionHeading(title: "Not in Your Library", note: titles.capped ? "The \(titles.missing.count) best known. Request them from Seerr." : "Request them from Seerr.")
                PosterGrid(items: titles.missing, id: \.card.id) { card, size in
                    SeerrCardView(card: card, size: size, source: "\(route.id) \(card.card.id)", zoom: zoom, tall: true)
                }
            }
            .transition(.opacity)
        } else if let titlesProblem = loadingTitles.problem {
            StaleStrip(title: "Couldn't look on Seerr", message: titlesProblem) {
                loadingTitles.clear()
                await loadTitles()
            }
        } else if let titles {
            if !titles.note.isEmpty {
                Text(titles.note)
                    .font(.subheadline)
                    .foregroundStyle(Theme.secondary)
                    .padding(.horizontal, Theme.margin)
                    .transition(.opacity)
            }
        } else if app.seerr.state?.settings.inLibrary == true {
            VStack(alignment: .leading, spacing: 12) {
                SectionHeading(title: "Not in Your Library", note: "Request them from Seerr.")
                GridSkeleton()
            }
            .transition(.opacity)
        }
    }

    private func load() async {
        await loading.load(app, animation: Theme.move) { try await $0.person(id: route.id) } show: { answer in
            var new = answer
            // Only their titles came: the rest stays.
            if !new.known, let person {
                new.life = person.life
                new.overview = person.overview
                new.photoUrl = person.photoUrl
                new.tmdb = person.tmdb
            }
            person = new
            loading.misses(new.again)
            answers += 1
        }
    }

    private func loadTitles() async {
        guard answers > 0 else { return }
        guard app.seerr.connected else {
            loadingTitles.clear()
            withAnimation(Theme.move) { titles = nil }
            return
        }
        await loadingTitles.load(app, animation: Theme.move) {
            try await $0.personTitles(id: route.id, name: route.name, tmdb: person?.tmdb, from: route.from)
        } show: {
            titles = $0
        } failed: { _ in
            // What the library just said is newer.
            if let person { titles?.library = person.library }
        }
    }
}
