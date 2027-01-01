//! My list as the app gets it. Neither service is connected here; reading
//! and matching the lists is tested in `kuragari_core::lists`.

use kuragari_core::lists::{Request, Summary};
use trackers::simkl::Catalog;

use super::*;
use crate::tests::signed_in;

fn row(entry: EntryId, bucket: Bucket, title: &str) -> Row {
    let (kind, movie) = match entry {
        EntryId::Simkl(Catalog::Movie, _) => (Kind::Movie, true),
        EntryId::Simkl(Catalog::Tv, _) => (Kind::Show, false),
        _ => (Kind::Anime, false),
    };
    Row {
        entry,
        anilist: None,
        simkl: None,
        kind,
        bucket,
        rewatching: false,
        title: title.into(),
        also: Vec::new(),
        year: Some(2023),
        airing: None,
        movie,
        progress: 5,
        episodes: Some(20),
        score: Some(85),
        average: Some(84),
        updated_at: 0,
        season: None,
        cover: Some("https://covers/1.jpg".into()),
        hit: None,
        target: Target::Search,
        request: Request::Missing,
        unchecked: false,
    }
}

fn rows() -> Vec<Row> {
    let hit = LibHit { id: "lib1".into(), kind: "series", poster: Some("https://home/1.jpg".into()), favourite: true, read: Instant::now() };
    vec![
        Row { hit: Some(hit), ..row(EntryId::AniList(1), Bucket::Watching, "Frieren") },
        Row { target: Target::tv(1396, Of::Show), ..row(EntryId::Simkl(Catalog::Tv, 2), Bucket::Watching, "Breaking Bad") },
        row(EntryId::AniList(3), Bucket::Watching, "Mushishi"),
        row(EntryId::Simkl(Catalog::Movie, 4), Bucket::Completed, "Paprika"),
    ]
}

fn shown(open: Option<&str>, filters: ListFilters, seerr: bool) -> MyList {
    let list = OneList { rows: rows(), summary: Summary { of: vec![(Service::AniList, "mika".into())] }, note: String::new(), silent: Vec::new(), away: false };
    page(list, open, filters, true, seerr, |hit| hit.favourite)
}

fn titles(cards: &[ListCard]) -> Vec<&str> {
    cards.iter().map(|c| c.card.title.as_str()).collect()
}

#[test]
fn a_card_has_the_scores_of_the_service_it_names() {
    let card = |entry| list_card(&row(entry, Bucket::Watching, "Mushishi"), Look::default(), true, |_| false);
    let words = |c: ListCard| (c.service, c.average, c.score);
    assert_eq!(words(card(EntryId::AniList(1))), ("AniList".into(), "84".into(), "85".into()));
    // Only MyAnimeList has this one.
    assert_eq!(words(card(EntryId::AniList(1_000_000_001))), ("MyAnimeList".into(), "8.4".into(), "8.5".into()));
}

#[test]
fn a_title_the_library_was_not_asked_about_is_not_offered_for_a_request() {
    let known = Row { target: Target::tv(1396, Of::Show), ..row(EntryId::Simkl(Catalog::Tv, 2), Bucket::Watching, "Breaking Bad") };
    let card = |r: &Row| list_card(r, Look::default(), true, |_| false);
    assert_eq!((card(&known).card.kind.as_str(), card(&known).unchecked), ("request", false));
    let blind = card(&Row { unchecked: true, ..known });
    assert_eq!((blind.card.kind.as_str(), blind.unchecked), ("anime", true));
}

#[test]
fn a_list_has_what_the_library_has_and_what_it_lacks() {
    let p = shown(None, ListFilters::default(), true);
    assert_eq!(p.lists.iter().map(|l| (l.key.as_str(), l.count)).collect::<Vec<_>>(), [("watching", 3), ("completed", 1)]);
    assert_eq!((p.open.as_str(), p.total), ("watching", 3));
    assert_eq!(p.summary, "mika on AniList · 1 of 3 in your library");
    let have = &p.in_library[0];
    assert_eq!((have.card.id.as_str(), have.card.kind.as_str(), have.card.progress, have.card.favourite), ("lib1", "series", 0.25, true));
    assert_eq!((have.entry.as_str(), have.average.as_str(), have.score.as_str()), ("al:1", "84", "85"));
    assert_eq!(have.card.subtitle, "Anime · Ep 5 of 20", "the list has shows too");
    let [show, anime] = p.missing.as_slice() else { panic!("{:?}", p.missing) };
    assert_eq!((show.card.id.as_str(), show.card.kind.as_str(), show.score.as_str()), ("tv:1396", "request", "8.5"));
    assert_eq!((anime.card.id.as_str(), anime.card.kind.as_str(), anime.url.as_str()), ("al:3", "anime", "https://anilist.co/anime/3"));
    // Nothing to request without Seerr.
    assert!(shown(None, ListFilters::default(), false).missing.iter().all(|c| c.card.kind == "anime"));
}

#[test]
fn filters_and_order_apply() {
    let filtered = |f: ListFilters| shown(None, f, true);
    let p = filtered(ListFilters { sort: "title".into(), descending: false, ..ListFilters::default() });
    assert_eq!(titles(&p.missing), ["Breaking Bad", "Mushishi"]);
    let p = filtered(ListFilters { kind: "anime".into(), ..ListFilters::default() });
    assert_eq!((titles(&p.missing), p.total), (vec!["Mushishi"], 3));
    assert_eq!(p.in_library[0].card.subtitle, "Ep 5 of 20", "of one kind only");
    let p = filtered(ListFilters { show: "missing".into(), ..ListFilters::default() });
    assert_eq!((p.in_library.len(), p.missing.len()), (0, 2));
    assert_eq!(p.summary, "mika on AniList · 1 of 3 in your library");

    // One without titles doesn't show, and can't stay open.
    assert_eq!(shown(Some("completed"), ListFilters::default(), true).open, "completed");
    assert_eq!(shown(Some("paused"), ListFilters::default(), true).open, "watching");
}

#[tokio::test]
async fn nothing_shows_without_a_service() {
    let (_server, app) = signed_in().await;
    app.open_my_list(false).await.unwrap();
    assert_eq!(app.my_list(None), None);
    let place = app.list_place("al:21".into()).await.unwrap();
    assert_eq!(place, ListPlace { library: None, seerr: None, url: "https://anilist.co/anime/21".into() });
}

#[tokio::test]
async fn a_heart_pressed_later_wins_over_the_library() {
    let (_server, app) = signed_in().await;
    let hit = LibHit { id: "lib1".into(), kind: "series", poster: None, favourite: false, read: Instant::now() };
    app.inner.lists_favourite("lib1", true);
    assert!(app.inner.lists().is_favourite(&hit));
    let later = LibHit { read: Instant::now() + Duration::from_secs(1), ..hit };
    assert!(!app.inner.lists().is_favourite(&later), "read after it: what the server says");
}

#[test]
fn a_saved_change_shows_at_once() {
    let mut all = rows();
    let of = |entry, now, score| Shown { entry, now, score };
    show_change(&mut all, &of(EntryId::AniList(1), Some((Bucket::Watching, true, 7)), Some(None)));
    assert_eq!((all[0].rewatching, all[0].progress, all[0].score), (true, 7, None));
    // A status line calls it a show in another catalog. The score stays.
    show_change(&mut all, &of(EntryId::Simkl(Catalog::Anime, 2), Some((Bucket::Paused, false, 6)), None));
    assert_eq!((all[1].bucket, all[1].progress, all[1].score), (Bucket::Paused, 6, Some(85)));
    // A film has no episodes to count.
    show_change(&mut all, &of(EntryId::Simkl(Catalog::Movie, 4), Some((Bucket::Dropped, false, 0)), None));
    assert_eq!((all[3].bucket, all[3].progress), (Bucket::Dropped, 5));
    show_change(&mut all, &of(EntryId::AniList(3), None, Some(None)));
    assert_eq!(all.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Frieren", "Breaking Bad", "Paprika"]);
}

#[tokio::test]
async fn what_seerr_found_says_which_title_a_listed_one_is() {
    let (_server, app) = signed_in().await;
    let mut listed = rows();
    listed[2].movie = false;
    let loaded = Loaded { user: "mika".into(), rows: listed, note: String::new(), at: String::new(), asked: Some(Instant::now()), changes: 0 };
    app.inner.lists().shelves[0].loaded = Some(loaded);
    let result = |media_type, tmdb_id, title: &str| SearchRow {
        tmdb_id,
        media_type,
        title: title.into(),
        year: "2024".into(),
        overview: String::new(),
        poster_url: None,
        status: "",
        status_label: "",
        library_ids: Vec::new(),
    };
    app.inner.lists_heard(&[result("movie", 1, "Mushishi"), result("tv", 2, "Mushishi"), result("tv", 3, "Frieren")]);
    let targets: Vec<Target> = app.inner.lists().rows(Service::AniList).unwrap().iter().map(|r| r.target.clone()).collect();
    assert_eq!(targets[2], Target::tv(2, Of::Unclear));
    assert_eq!((&targets[0], &targets[3]), (&Target::Search, &Target::Search), "the library has one, and the other wasn't found");
}

#[tokio::test]
async fn a_listed_title_the_library_has_leads_there() {
    let (_server, app) = signed_in().await;
    app.inner.lists().shelves[0].loaded = Some(Loaded { user: "mika".into(), rows: rows(), note: String::new(), at: String::new(), asked: None, changes: 0 });
    let place = app.list_place(EntryId::AniList(1).card_id()).await.unwrap();
    assert_eq!(place.library.map(|c| c.id), Some("lib1".into()));
}
