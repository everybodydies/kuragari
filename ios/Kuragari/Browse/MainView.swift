import KuragariKit
import SwiftUI

/// The app once someone is signed in: its tabs, and the player over them.
struct MainView: View {
    let account: Account

    @Environment(AppModel.self) private var app
    /// What the card above the tab bar covers of a page, which can scroll
    /// that much further.
    @State private var covered: CGFloat = 0
    /// And the notice over that.
    @State private var noticed: CGFloat = 0

    var body: some View {
        TabView(selection: Binding { app.tab } set: { app.tapped($0) }) {
            Tab("Home", systemImage: "house", value: .home) { HomeView(account: account) }
            Tab("Library", systemImage: "square.grid.2x2", value: .library) { LibraryView() }
            Tab("Calendar", systemImage: "calendar", value: .calendar) { CalendarView(account: account) }
            Tab("Downloads", systemImage: "arrow.down.circle", value: .downloads) { DownloadsView() }
            Tab(value: .search, role: .search) { SearchView() }
        }
        .setsSearchApart()
        .holdsSwitch(app.parts.show, folds: app.tab == .library && app.tracking.connected)
        .environment(\.coveredByCard, covered)
        .tint(Theme.accent)
        .overlay(alignment: .bottom) { FinishedCard(covered: $covered) }
        .overlay { AwayNotice(height: $noticed, covered: covered) }
        .onChange(of: app.playing != nil, initial: true) { app.reach.plays($1) }
        .fullScreenCover(
            isPresented: Binding(get: { app.playing != nil }, set: { if !$0 { app.playing = nil } }),
            onDismiss: {
                if app.playing == nil { Orientation.pages() }
                Task { await app.closedPlayer() }
            }
        ) {
            // The one that was closed stays while the cover slides away.
            if let model = app.playing ?? app.played {
                PlayerView(model: model).id(model.id)
                    .onAppear { Orientation.opened() }
            }
        }
        // Not in the player, which is a new one for each episode.
        .onChange(of: app.playing != nil) { _, plays in Orientation.video(plays) }
        // Not over the player: it can wait until the video is over.
        .sheet(item: Binding(get: { app.playing == nil ? app.trust.asked : nil }, set: { if $0 == nil, app.playing == nil { app.trust.asked = nil } })) { question in
            TrustSheet(question: question) { app.trust.trust(question) }
        }
        .confirmationDialog(
            app.question?.title ?? "",
            isPresented: Binding(get: { app.question != nil }, set: { if !$0 { app.question = nil } }),
            titleVisibility: .visible, presenting: app.question
        ) { question in
            Button(question.played ? "Mark Watched" : "Mark Unwatched") {
                Task { await app.setPlayed(question.id, question.played) }
            }
        } message: { question in
            Text(question.message)
        }
        .showsToasts(overTabBar: covered, notice: noticed)
    }
}

private extension View {
    /// On its own beside the other tabs, with its field at the bottom. From
    /// iOS 27 it only is if it opens with the keyboard.
    @ViewBuilder func setsSearchApart() -> some View {
        if #available(iOS 26, *) { tabViewSearchActivation(.searchTabSelection) } else { self }
    }

    /// Library's switch between its parts, in the tab bar. The tabs shrink on
    /// the way down a page, and both fit in one row. `folds`: they do so on the
    /// pages over it too, without the switch, or closing one would unfold them.
    @ViewBuilder func holdsSwitch(_ holds: Bool, folds: Bool) -> some View {
        if #available(iOS 26.1, *) {
            tabViewBottomAccessory(isEnabled: holds) { SwitchInTabBar() }
                .tabBarMinimizeBehavior(folds ? .onScrollDown : .never)
        } else {
            self
        }
    }
}

extension View {
    /// Opens a title's page out of the card that was tapped, and someone's out
    /// of their photo. Pulling such a page down closes it, which is iOS's own,
    /// so it has no `pullsToRefresh`: iOS would close it all the same.
    func opensTitles(zoom: Namespace.ID) -> some View { modifier(OpensTitles(zoom: zoom)) }
}

private struct OpensTitles: ViewModifier {
    let zoom: Namespace.ID

    /// The pages have that of the one they open from: Search's stack may have
    /// another, for its field.
    @Environment(\.dynamicTypeSize) private var textSize

    func body(content: Content) -> some View {
        content
            .endsCaughtOpening()
            .navigationDestination(for: Route.self) { route in
                DetailsView(route: route, zoom: zoom)
                    .skipsSecondTap()
                    .dynamicTypeSize(textSize)
                    .navigationTransition(.zoom(sourceID: route.source, in: zoom))
            }
            .navigationDestination(for: SeerrPick.self) { pick in
                MissingTitleView(pick: .seerr(pick), zoom: zoom)
                    .skipsSecondTap()
                    .dynamicTypeSize(textSize)
                    .navigationTransition(.zoom(sourceID: pick.source, in: zoom))
            }
            .navigationDestination(for: FoundPick.self) { pick in
                MissingTitleView(pick: .found(pick), zoom: zoom)
                    .skipsSecondTap()
                    .dynamicTypeSize(textSize)
                    .navigationTransition(.zoom(sourceID: pick.source, in: zoom))
            }
            .opensCatalogues(zoom: zoom, textSize: textSize)
            .navigationDestination(for: RequestsRoute.self) { _ in RequestsView().skipsSecondTap().dynamicTypeSize(textSize) }
            .navigationDestination(for: SeasonRoute.self) { SeasonView(route: $0).skipsSecondTap().dynamicTypeSize(textSize) }
            .navigationDestination(for: PersonRoute.self) { route in
                PersonView(route: route, zoom: zoom)
                    .skipsSecondTap()
                    .dynamicTypeSize(textSize)
                    .navigationTransition(.zoom(sourceID: route.source, in: zoom))
            }
    }
}
