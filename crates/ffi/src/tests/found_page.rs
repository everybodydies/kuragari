//! Reading a page is tested in `kuragari_core::lists::title_page`.

use kuragari_core::lists::about::About;
use kuragari_core::lists::picks::Plan;
use kuragari_core::lists::{Bucket, Of, Request, Target};

use super::*;
use crate::tests::signed_in;

const ANIME: EntryId = EntryId::AniList(1);
const ON_SIMKL: EntryId = EntryId::Simkl(trackers::simkl::Catalog::Anime, 70);

fn pick(entry: EntryId, title: &str, lead: Option<&str>) -> Pick {
    Pick {
        entry,
        ids: Default::default(),
        anime_type: None,
        title: title.into(),
        also: Vec::new(),
        year: Some(2021),
        movie: false,
        format: None,
        airing: None,
        episodes: None,
        cover: None,
        hit: None,
        target: Target::Search,
        request: Request::Missing,
        listed: None,
        plan: Some(Plan::Offer),
        average: Some(84),
        own: None,
        lead: lead.map(str::to_owned),
        unchecked: false,
    }
}

fn opened() -> Opened {
    let about = About { service: "AniList", url: "https://anilist.co/anime/1".into(), genres: vec!["Action".into(), "Drama".into()], faces: vec![("Mika Sora".into(), "Ann".into(), None)], ..About::default() };
    let page = Page {
        simkl: Some(ON_SIMKL),
        note: "",
        old: false,
        about,
        main: pick(ANIME, "Harbour", None),
        related: vec![pick(EntryId::AniList(2), "Harbour 2", Some("Sequel"))],
        more: Vec::new(),
    };
    Opened { asked: vec![ANIME, ON_SIMKL], read: Instant::now(), whole: true, by: (AnimeOn::default(), false, false), page }
}

fn keep(inner: &Inner) {
    let matcher = Arc::new(Matcher { unchecked: false, ..Matcher::bare(Default::default(), super::super::no_requests()) });
    let mut opened = opened();
    let mut finds = inner.finds_here().unwrap();
    picks(&mut opened.page).for_each(|p| finds.learn(std::slice::from_ref(p), &matcher));
    finds.keep_page(opened);
}

#[tokio::test]
async fn a_page_shows_again_by_either_entry() {
    let (_server, k) = signed_in().await;
    keep(&k.inner);
    let page = k.found_page(ON_SIMKL.card_id()).await.unwrap();
    assert_eq!((page.main.entry.as_str(), page.main.card.title.as_str(), page.main.can_plan), ("al:1", "Harbour", true));
    assert_eq!((page.genres.as_str(), page.cast[0].initials.as_str()), ("Action · Drama", "MS"));
    // Each opens the catalogue narrowed to it. One it doesn't list opens nothing.
    let link = page.genre_links.last().unwrap().clone();
    assert_eq!((page.genre_links.len(), link.title.as_str()), (2, "Drama"));
    assert_eq!(k.catalogue_filters(link.service, link.key).genres, ["Drama"]);
    assert_eq!(page.related[0].card.subtitle, "Sequel · 2021");
    assert_eq!(k.found_page_now(ANIME.card_id()).unwrap().main, page.main);
    assert!(k.found_page_now("al:9".into()).is_none());
}

#[tokio::test]
async fn a_page_says_what_was_put_on_a_list_since() {
    let (_server, k) = signed_in().await;
    keep(&k.inner);
    k.inner.finds().changed(EntryId::AniList(2), Some(Bucket::Planning), None);
    let page = k.found_page_now(ANIME.card_id()).unwrap();
    assert_eq!((page.related[0].card.subtitle.as_str(), page.related[0].can_plan), ("Sequel · 2021 · On Planning", false));
}

#[tokio::test]
async fn a_page_keeps_which_title_it_is_on_seerr() {
    let (_server, k) = signed_in().await;
    keep(&k.inner);
    k.inner.found_on_seerr(ANIME, &Target::tv(7, Of::Show));
    // Read again, by AniList alone.
    keep(&k.inner);
    let known = k.inner.finds().known[&ANIME].pick.target.clone();
    assert_eq!(known, Target::tv(7, Of::Show));
}

#[test]
fn a_page_of_before_a_service_was_connected_is_read_again() {
    let opened = opened();
    assert!(opened.is_fresh((AnimeOn::default(), false, false)));
    assert!(!opened.is_fresh((AnimeOn::default(), true, false)));
    assert!(!opened.is_fresh((AnimeOn::NOT_ANILIST, false, false)));
}

#[tokio::test]
async fn a_sign_out_forgets_its_pages() {
    let (_server, k) = signed_in().await;
    keep(&k.inner);
    k.inner.finds_signed_out(Service::Simkl);
    assert!(k.found_page_now(ANIME.card_id()).is_none());
}

#[tokio::test]
async fn without_the_service_the_page_says_what_to_do() {
    let (_server, k) = signed_in().await;
    let error = k.found_page(EntryId::Simkl(trackers::simkl::Catalog::Movie, 5).card_id()).await.unwrap_err();
    assert!(error.to_string().contains("Connect Simkl"), "{error}");
    assert!(k.found_page("nothing".into()).await.is_err());
}
