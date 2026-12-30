//! Neither service is connected here; reading and picking the titles is
//! tested in `kuragari_core::lists`.

use kuragari_core::lists::{LibHit, LibraryIndex, Request, Target};
use trackers::simkl::Catalog;

use super::*;
use crate::tests::signed_in;

const FILM: EntryId = EntryId::Simkl(Catalog::Movie, 7);
const ANIME: EntryId = EntryId::AniList(1);

fn pick(entry: EntryId, title: &str) -> Pick {
    Pick {
        entry,
        ids: Default::default(),
        anime_type: None,
        title: title.into(),
        also: Vec::new(),
        year: Some(2021),
        movie: entry == FILM,
        format: None,
        airing: None,
        episodes: None,
        cover: Some("https://covers/1.jpg".into()),
        hit: None,
        target: Target::Search,
        request: Request::Missing,
        listed: None,
        plan: Some(Plan::Offer),
        average: Some(84),
        own: None,
        lead: None,
        unchecked: false,
    }
}

fn matcher() -> Arc<Matcher> {
    let mut library = LibraryIndex::default();
    library.hits.push(LibHit { id: "lib1".into(), kind: "movie", poster: None, favourite: true, read: Instant::now() });
    library.by_tmdb_movie.insert(603, 0);
    Arc::new(Matcher { library, unchecked: false, ..Matcher::bare(ListsView::default(), no_requests()) })
}

/// Simkl's page of the film, which is `tmdb`.
fn page_of(tmdb: u64) -> trackers::simkl::TitlePage {
    trackers::simkl::TitlePage {
        id: 7,
        catalog: Catalog::Movie,
        title: "Harbour Nine".into(),
        ids: trackers::Ids { tmdb: Some(tmdb), ..Default::default() },
        year: None,
        anime_type: None,
        poster: None,
        fanart: None,
        overview: String::new(),
        released: None,
        last_aired: None,
        status: None,
        episodes: None,
        runtime: None,
        genres: Vec::new(),
        network: None,
        studios: Vec::new(),
        director: None,
        certification: None,
        season: None,
        other_titles: Vec::new(),
        rating: None,
        trailer: None,
        relations: Vec::new(),
        more: Vec::new(),
    }
}

fn nothing() -> Views {
    Default::default()
}

#[tokio::test]
async fn a_title_reads_the_same_wherever_it_shows() {
    let (_server, app) = signed_in().await;
    let store = &app.inner.store;
    let mut finds = Finds::default();
    finds.learn(&[pick(ANIME, "Frieren")], &matcher());
    let mut in_a_row = Pick { lead: Some("Like Mushishi".into()), ..pick(ANIME, "Frieren") };
    finds.changed(ANIME, Some(Bucket::Planning), None);
    finds.follow(store, &nothing(), &mut in_a_row);
    assert_eq!((subtitle(&in_a_row).as_str(), in_a_row.plan), ("Like Mushishi · 2021 · On Planning", None));
    // Read again before the service knows of it.
    finds.learn(&[pick(ANIME, "Frieren")], &matcher());
    finds.follow(store, &nothing(), &mut in_a_row);
    assert_eq!(in_a_row.listed, Some(Bucket::Planning));
    // The lists have the last word on what is on them.
    let lists = (HashMap::from([(ANIME, Bucket::Completed)]), HashMap::new(), HashMap::from([(ANIME, 90)]));
    finds.follow(store, &[Some(Lists { view: lists, asked: Some(Instant::now()) }), None], &mut in_a_row);
    assert_eq!((in_a_row.listed, in_a_row.own), (Some(Bucket::Completed), Some(90)));
    // Put on Planning here a moment ago, which lists without it don't know yet.
    let without = || [Some(Lists { view: ListsView::default(), asked: Some(Instant::now()) }), None];
    finds.follow(store, &without(), &mut in_a_row);
    assert_eq!(in_a_row.listed, Some(Bucket::Planning));
    finds.changed(ANIME, None, None);
    finds.follow(store, &nothing(), &mut in_a_row);
    assert_eq!((in_a_row.listed, in_a_row.own, in_a_row.plan), (None, None, Some(Plan::Offer)));
}

#[tokio::test]
async fn a_title_of_simkls_is_told_apart_once_its_page_was_read() {
    let (_server, app) = signed_in().await;
    let store = &app.inner.store;
    let mut finds = Finds::default();
    let film = Pick { unchecked: true, ..pick(FILM, "Harbour Nine") };
    finds.learn(std::slice::from_ref(&film), &matcher());
    let mut shown = film.clone();
    finds.follow(store, &nothing(), &mut shown);
    assert!(shown.unchecked && shown.hit.is_none());
    scores::take(store, vec![(FILM.card_id(), Ok(page_of(603)))]);
    finds.follow(store, &nothing(), &mut shown);
    assert_eq!(shown.hit.as_ref().map(|h| h.id.as_str()), Some("lib1"));
    let card = app.inner.found_card(&shown);
    assert_eq!((card.card.id.as_str(), card.card.kind.as_str(), card.card.favourite, card.average.as_str()), ("lib1", "movie", true, "8.4"));
}

#[tokio::test]
async fn a_sign_out_takes_its_titles_along() {
    let (_server, app) = signed_in().await;
    app.inner.finds_here().unwrap().learn(&[pick(ANIME, "Frieren"), pick(FILM, "Harbour Nine")], &matcher());
    let entries = vec![ANIME.card_id(), FILM.card_id(), "al:99".into()];
    let titles = |app: &Kuragari| app.found_titles(entries.clone()).into_iter().map(|c| (c.card.title, c.can_plan)).collect::<Vec<_>>();
    assert_eq!(titles(&app), [("Frieren".to_owned(), true), ("Harbour Nine".to_owned(), true)]);
    app.inner.finds_signed_out(Service::AniList);
    assert_eq!(titles(&app), [("Harbour Nine".to_owned(), true)]);
}

#[tokio::test]
async fn without_a_service_there_is_nothing_to_discover() {
    let (_server, app) = signed_in().await;
    app.open_discover(false).await.unwrap();
    assert_eq!(app.discover(), None);
    assert!(app.discover_settings().rows.is_empty());
    let search = app.title_search(" dune ".into(), "services".into()).unwrap();
    search.clone().load().await.unwrap();
    let found = search.found(Default::default());
    assert!(found.titles.is_empty() && !found.waiting && !found.more);
    assert!(matches!(app.catalogue_page(app.catalogue_filters("Simkl".into(), String::new()), 1).await, Err(Error::Failed { .. })));
}

#[tokio::test]
async fn a_link_opens_what_it_says() {
    let (_server, app) = signed_in().await;
    let f = app.catalogue_filters("AniList".into(), "season:FALL:2024".into());
    assert_eq!((f.season.as_str(), f.year, f.kind.as_str()), ("fall", Some(2024), "anime"));
    let c = app.catalogue_choices(f.clone());
    assert_eq!(c.title, "Fall 2024");
    assert_eq!(c.later.map(|l| (l.season, l.year)), Some(("winter".into(), Some(2025))));
    assert_eq!(c.earlier.map(|l| (l.season, l.year)), Some(("summer".into(), Some(2024))));
    // No year, no season.
    let any = CatalogueFilters { year: None, ..f };
    assert_eq!(app.catalogue_choices(any.clone()).title, "All anime");
    assert!(app.with_season(any, "spring".into()).year.is_some());
    let shows = app.catalogue_filters("Simkl".into(), "shows:top".into());
    let c = app.catalogue_choices(shows);
    assert_eq!((c.title.as_str(), c.formats.len(), c.earlier), ("Top rated series", 0, None));
    assert!(c.genres.iter().any(|g| g.key == "korean-drama" && g.name == "Korean drama"));
}

#[tokio::test]
async fn a_catalogue_search_covers_everything_and_goes_back() {
    let (_server, app) = signed_in().await;
    let start = CatalogueFilters { genres: vec!["Drama".into()], sort: "title".into(), descending: false, ..app.catalogue_filters("AniList".into(), "season:FALL:2024".into()) };
    let search = |f: &CatalogueFilters, text: &str| app.catalogue_search(f.clone(), Some(start.clone()), text.into());
    let found = search(&start, "  frieren ");
    assert_eq!((found.search.as_str(), found.season.as_str(), found.year, found.sort.as_str()), ("frieren", "", None, "match"));
    assert_eq!(found.genres, ["Drama"]);
    // More letters, clearing it, and nothing but spaces.
    assert_eq!(search(&found, "frieren 2"), CatalogueFilters { search: "frieren 2".into(), ..found.clone() });
    assert_eq!(search(&found, ""), start);
    assert_eq!(search(&start, " "), start);
    // What is picked during a search stays.
    let picked = CatalogueFilters { season: "winter".into(), year: Some(2012), sort: "score".into(), descending: true, ..found };
    assert_eq!(search(&picked, ""), CatalogueFilters { search: String::new(), ..picked });
}

#[tokio::test]
async fn a_simkl_search_goes_by_text_alone() {
    let (_server, app) = signed_in().await;
    let start = CatalogueFilters { year: Some(2020), ..app.catalogue_filters("Simkl".into(), "shows:genre:drama".into()) };
    assert_eq!(start.genres, ["drama"]);
    let found = app.catalogue_search(start.clone(), None, "harbour".into());
    assert_eq!((found.search.as_str(), found.genres.len(), found.year, found.sort.as_str()), ("harbour", 0, None, "match"));
    assert_eq!(app.catalogue_choices(found.clone()).title, "Series");
    assert_eq!(app.catalogue_search(found.clone(), Some(start.clone()), String::new()), start);
    // Another kind doesn't have these genres.
    let movies = app.catalogue_search(CatalogueFilters { kind: "movies".into(), ..found }, Some(start.clone()), String::new());
    assert_eq!(movies, CatalogueFilters { kind: "movies".into(), genres: Vec::new(), ..start });
}

#[tokio::test]
async fn a_title_taken_off_on_the_website_can_be_added_again() {
    let (_server, app) = signed_in().await;
    let store = &app.inner.store;
    let mut finds = Finds::default();
    let before = Instant::now();
    let on = Pick { listed: Some(Bucket::Planning), plan: None, ..pick(FILM, "Harbour Nine") };
    finds.learn(std::slice::from_ref(&on), &matcher());
    let mut shown = on.clone();
    let without = |asked| [None, Some(Lists { view: ListsView::default(), asked: Some(asked) })];
    // Lists older than the title know less than it does.
    finds.follow(store, &without(before), &mut shown);
    assert_eq!(shown.listed, Some(Bucket::Planning));
    finds.follow(store, &without(Instant::now()), &mut shown);
    assert_eq!((shown.listed, shown.plan), (None, Some(Plan::Offer)));
    // Put on one here, long enough ago for only the lists to say so. These
    // were asked for before.
    let before = Instant::now();
    finds.changed(FILM, Some(Bucket::Planning), None);
    finds.saved = JustSaved::default();
    finds.follow(store, &without(before), &mut shown);
    assert_eq!(shown.listed, Some(Bucket::Planning));
}

#[tokio::test]
async fn a_catalogue_keeps_its_lines() {
    let (_server, app) = signed_in().await;
    {
        let mut finds = app.inner.finds_here().unwrap();
        finds.lines.insert(ANIME, Line { lead: None, airing: None });
        // Found again in a row.
        finds.learn(&[Pick { lead: Some("Like Mushishi".into()), ..pick(ANIME, "Frieren") }], &matcher());
    }
    assert_eq!(app.found_titles(vec![ANIME.card_id()])[0].card.subtitle, "2021");
}

#[tokio::test]
async fn what_comes_to_the_library_is_matched() {
    let (_server, app) = signed_in().await;
    let mut finds = Finds::default();
    let ids = trackers::Ids { tmdb: Some(603), ..Default::default() };
    let film = Pick { ids, ..pick(FILM, "Harbour Nine") };
    finds.learn(std::slice::from_ref(&film), &Arc::new(Matcher { unchecked: false, ..Matcher::bare(ListsView::default(), no_requests()) }));
    let mut shown = film;
    finds.follow(&app.inner.store, &nothing(), &mut shown);
    assert!(shown.hit.is_none());
    // Another page read the library again.
    finds.learn(&[pick(ANIME, "Frieren")], &matcher());
    finds.follow(&app.inner.store, &nothing(), &mut shown);
    assert_eq!(shown.hit.as_ref().map(|h| h.id.as_str()), Some("lib1"));
    // One that couldn't be read says nothing of what is known, and the title
    // is looked up in what was read before.
    let blind = Pick { hit: None, unchecked: true, ..shown };
    finds.learn(&[blind], &Arc::new(Matcher::bare(ListsView::default(), no_requests())));
    assert_eq!(finds.known[&FILM].pick.hit.as_ref().map(|h| h.id.as_str()), Some("lib1"));
}

#[tokio::test]
async fn searchs_order_is_kept() {
    let (_server, app) = signed_in().await;
    let keys = |app: &Kuragari| app.search_settings().sections.into_iter().map(|s| s.key).collect::<Vec<_>>();
    assert_eq!(keys(&app), ["library"], "nothing else is connected");
    assert_eq!(app.search_settings().split, None);
    assert!(!app.inner.is_above_request("simkl"));
    app.inner.arrange_search(|a| a.order = ["services", "library", "lists", "request"].map(String::from).to_vec()).unwrap();
    assert!(app.search_settings().custom && app.inner.is_above_request("simkl"));
    app.reset_search_sections().unwrap();
    assert!(!app.search_settings().custom && !app.inner.is_above_request("services"));
    assert!(app.inner.search_split());
    app.set_search_split(false).unwrap();
    assert!(!app.inner.search_split());
}
