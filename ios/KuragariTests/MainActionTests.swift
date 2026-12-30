import KuragariKit
@testable import KuragariiOS
import Testing

/// What the white button of a title the library lacks says and does.
@MainActor
struct MainActionTests {
    private func season(_ number: UInt32, _ stand: Stand) -> SeerrSeason {
        SeerrSeason(number: number, name: "Season \(number)", detail: "", status: "", stand: stand, canRequest: stand == .missing, ticked: false)
    }

    private func title(_ stand: Stand, own: Stand? = nil, library: String? = nil, open: Bool, may: Bool = true, seasons: [Stand] = []) -> SeerrTitle {
        SeerrTitle(
            id: "tv:1", title: "Low Water", meta: "", overview: "", posterUrl: nil, stand: stand, ownStand: own, libraryId: library, canRequest: open && may,
            mayRequest: may, note: "", seasons: seasons.enumerated().map { season(UInt32($0 + 1), $1) }, qualities: [], qualityNote: ""
        )
    }

    /// `now`: when it changed since Seerr said it.
    private func action(_ title: SeerrTitle?, _ now: Stand?, isFilm: Bool) -> MainAction {
        .onSeerr(title, stand: now ?? title.map { $0.ownStand ?? $0.stand } ?? .missing, isFilm: isFilm)
    }

    private func film(_ title: SeerrTitle?, now: Stand? = nil) -> MainAction { action(title, now, isFilm: true) }
    private func show(_ title: SeerrTitle?, now: Stand? = nil) -> MainAction { action(title, now, isFilm: false) }

    @Test func aFilmIsRequestedOnce() {
        #expect(film(title(.missing, open: true)) == .request(.missing))
        #expect(film(title(.requested, open: false)) == .requested(.requested))
        #expect(film(title(.onItsWay, open: false)) == .requested(.onItsWay))
        #expect(film(title(.missing, open: true), now: .requested) == .requested(.requested), "it was just requested here")
        #expect(film(title(.inLibrary, library: "m1", open: false)) == .open("m1"))
        #expect(film(title(.missing, open: false)) == .request(.missing), "one that failed is sent again in the window")
    }

    @Test func aShowWithSeasonsLeftCanBeRequestedMore() {
        #expect(show(title(.requested, open: true, seasons: [.requested, .missing])) == .request(.requested))
        #expect(show(title(.partial, library: "s1", open: true, seasons: [.inLibrary, .missing])) == .request(.partial))
        #expect(show(title(.requested, open: false, seasons: [.requested])) == .requested(.requested))
        #expect(show(title(.partial, library: "s1", open: false, seasons: [.inLibrary, .requested])) == .requested(.requested), "the rest is on its way")
        #expect(show(title(.inLibrary, library: "s1", open: false, seasons: [.inLibrary])) == .open("s1"))
    }

    @Test func anAnimeGoesByItsOwnSeason() {
        let others = [Stand.requested, .missing]
        #expect(show(title(.requested, own: .missing, open: true, seasons: others)) == .request(.missing), "only another season is requested")
        #expect(show(title(.requested, own: .requested, open: true, seasons: others)) == .requested(.requested), "though another is left")
        #expect(show(title(.requested, own: .missing, open: false, seasons: [.requested])) == .request(.missing), "it isn't on Seerr yet")
        #expect(show(title(.partial, own: .missing, library: "s1", open: true), now: .requested) == .requested(.requested))
        #expect(show(title(.partial, own: .inLibrary, library: "s1", open: true)) == .open("s1"))
        #expect(show(title(.partial, own: .partial, library: "s1", open: true)) == .requested(.partial), "its part isn't there yet")
    }

    @Test func itSaysWhenNothingCanBeRequested() {
        #expect(film(title(.missing, open: true, may: false)) == .refused)
        #expect(show(title(.missing, own: .missing, open: true, may: false, seasons: [.missing])) == .refused)
        #expect(show(title(.missing, open: false)) == .refused, "Seerr has no seasons of it")
        #expect(show(title(.requested, open: true, may: false, seasons: [.requested, .missing])) == .requested(.requested), "still to look at")
    }

    @Test func withoutAnAnswerItCanStillBeTapped() {
        #expect(show(nil) == .request(.missing))
        #expect(show(nil, now: .requested) == .requested(.requested))
    }

    @Test func itSaysWhatItDoes() {
        #expect(MainAction.request(.missing).label == "Request")
        #expect(MainAction.request(.partial).label == "Request More")
        #expect(MainAction.requested(.onItsWay).label == "On Its Way")
        #expect(MainAction.plan.label == "Add to Planning")
    }
}
