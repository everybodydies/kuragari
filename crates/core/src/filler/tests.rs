use super::*;

use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// Season 1 and 2 of show 1000 are an anime each, show 2000 is one long anime
/// counted through, and the second half of season 1 of 3000 is an anime of
/// its own.
const XML: &str = r#"<anime-list>
  <anime anidbid="1" tvdbid="1000" defaulttvdbseason="1" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid=""/>
  <anime anidbid="2" tvdbid="1000" defaulttvdbseason="2" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid=""/>
  <anime anidbid="3" tvdbid="2000" defaulttvdbseason="a" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid=""/>
  <anime anidbid="4" tvdbid="3000" defaulttvdbseason="1" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid=""/>
  <anime anidbid="5" tvdbid="3000" defaulttvdbseason="1" episodeoffset="2" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid=""/>
</anime-list>"#;
const JSON: &str = r#"[
  {"type":"TV","anidb_id":1,"anilist_id":101,"mal_id":11},{"type":"TV","anidb_id":2,"anilist_id":102,"mal_id":12},
  {"type":"TV","anidb_id":3,"anilist_id":103,"mal_id":13},{"type":"TV","anidb_id":4,"anilist_id":104,"mal_id":14},
  {"type":"TV","anidb_id":5,"anilist_id":105,"mal_id":15}]"#;

fn mapper() -> animemap::Mapper {
    animemap::Mapper::from_slices(JSON.as_bytes(), XML.as_bytes()).unwrap()
}

fn show(tvdb: &str) -> Item {
    Item { id: "show".into(), kind: ItemKind::Series, provider_ids: [("Tvdb".to_owned(), tvdb.to_owned())].into(), ..Default::default() }
}

fn episode(season: i32, first: i32, last: Option<i32>) -> Item {
    Item {
        id: format!("s{season}e{first}"),
        kind: ItemKind::Episode,
        series_id: Some("show".into()),
        parent_index_number: Some(season),
        index_number: Some(first),
        index_number_end: last,
        ..Default::default()
    }
}

fn marked(filler: &[u32], recap: &[u32]) -> Marked {
    Marked { filler: filler.into(), recap: recap.into() }
}

fn of(known: &[(u64, Marked)]) -> List {
    List { anime: known.iter().cloned().collect(), tvdb: [1000].into(), tmdb: [5].into() }
}

/// The marked ones of `episodes`, in order.
fn labels(tvdb: &str, episodes: &[Item], known: &[(u64, Marked)]) -> Vec<(String, &'static str)> {
    let marks = marks(&places(&mapper(), &show(tvdb), episodes), &of(known));
    assert_eq!(marks.0.len(), episodes.len(), "the unmarked ones are known too");
    let mut all: Vec<_> = marks.labels().map(|(id, label)| (id.to_owned(), label)).collect();
    all.sort_unstable();
    all
}

fn one(id: &str, label: &'static str) -> (String, &'static str) {
    (id.to_owned(), label)
}

#[test]
fn each_season_goes_by_its_own_anime() {
    let episodes: Vec<Item> = (1..=2).flat_map(|s| (1..=3).map(move |n| episode(s, n, None))).collect();
    let known = [(101, marked(&[2], &[])), (102, marked(&[], &[3]))];
    assert_eq!(labels("1000", &episodes, &known), [one("s1e2", "Filler"), one("s2e3", "Recap")]);
}

#[test]
fn seasons_of_an_anime_that_counts_through_still_fit() {
    let episodes: Vec<Item> = (1..=2).flat_map(|s| (1..=3).map(move |n| episode(s, n, None))).collect();
    assert_eq!(labels("2000", &episodes, &[(103, marked(&[3, 5], &[]))]), [one("s1e3", "Filler"), one("s2e2", "Filler")]);
}

#[test]
fn nothing_is_counted_through_a_season_that_is_missing() {
    let known = [(103, marked(&[1, 2, 5], &[])), (102, marked(&[1], &[]))];
    assert_eq!(labels("2000", &[episode(2, 1, None), episode(2, 2, None)], &known), []);
    // One that has its own anime needs no counting.
    assert_eq!(labels("1000", &[episode(2, 1, None)], &known), [one("s2e1", "Filler")]);
}

#[test]
fn a_season_that_is_two_anime_is_split() {
    let episodes: Vec<Item> = (1..=4).map(|n| episode(1, n, None)).collect();
    assert_eq!(labels("3000", &episodes, &[(104, marked(&[1], &[])), (105, marked(&[1], &[]))]), [one("s1e1", "Filler"), one("s1e3", "Filler")]);
}

#[test]
fn a_file_with_two_episodes_is_filler_only_if_both_are() {
    let episodes = [episode(1, 1, Some(2)), episode(1, 3, Some(4)), episode(1, 5, Some(6))];
    assert_eq!(labels("1000", &episodes, &[(101, marked(&[1, 2, 4, 5], &[6]))]), [one("s1e1", "Filler")]);
}

#[test]
fn a_file_with_too_many_episodes_is_not_judged_by_some() {
    let filler: Vec<u32> = (1..=10).collect();
    assert_eq!(labels("1000", &[episode(1, 1, Some(10))], &[(101, marked(&filler, &[]))]), [one("s1e1", "Filler")]);
    assert_eq!(labels("1000", &[episode(1, 1, Some(11))], &[(101, marked(&filler, &[]))]), []);
}

#[test]
fn filler_counts_for_more_than_recap() {
    assert_eq!(labels("1000", &[episode(1, 1, None)], &[(101, marked(&[1], &[1]))]), [one("s1e1", "Filler")]);
}

#[test]
fn a_show_the_lists_do_not_have_has_no_marks() {
    assert_eq!(labels("9", &[episode(1, 1, None)], &[(101, marked(&[1], &[]))]), []);
}

#[test]
fn only_a_show_of_the_list_needs_the_anime_lists() {
    let with = |ids: &[(&str, &str)]| may_have(&of(&[(101, marked(&[1], &[]))]), &Item { provider_ids: ids.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ..show("") });
    assert!(with(&[("Tvdb", "1000")]) && with(&[("Tvdb", "9"), ("AniList", "101")]));
    assert!(with(&[("Tmdb", "5")]) && with(&[("Tvdb", "9"), ("Tmdb", "5")]));
    // With IMDb's id alone it isn't known before.
    assert!(with(&[("Imdb", "tt5")]));
    assert!(!with(&[("Tvdb", "9"), ("Tmdb", "6"), ("Imdb", "tt5")]) && !with(&[]));
}

#[tokio::test]
async fn a_show_is_read_and_kept() {
    let store = store::Store::open_in_memory().unwrap();
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/Items/show")).respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Id": "show", "Name": "A", "Type": "Series", "ProviderIds": { "Tvdb": "1000" } }))).mount(&server).await;
    let one = |n: i32| json!({ "Id": format!("e{n}"), "Name": "B", "Type": "Episode", "SeriesId": "show", "ParentIndexNumber": 1, "IndexNumber": n });
    Mock::given(method("GET")).and(path("/Shows/show/Episodes")).respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": [one(1), one(2)], "TotalRecordCount": 2 }))).mount(&server).await;
    let device = jellyfin::DeviceInfo { client: "test".into(), version: "1".into(), device: "test".into(), device_id: "d".into() };
    let session = jellyfin::Session { access_token: "t".into(), user_id: "u1".into(), ..Default::default() };
    let client = Client::new(&server.uri(), device).unwrap().with_session(session);
    let list = of(&[(101, marked(&[2], &[]))]);
    let read = async || marks_of(&list, &store, &client, async { Some(mapper()) }, "show", &["new".into()]).await.unwrap();
    let mut marks = read().await;
    assert_eq!((marks.label("e1"), marks.label("e2"), marks.0.len()), ("", "Filler", 3));
    // A download that the server lost keeps its mark.
    marks.0.insert("gone".into(), Some(Kind::Filler));
    write(&store, "filler:show:show", &Kept { marks, fixed: Fixed::new() });
    assert_eq!((kept(&store, "show").label("e2"), read().await.label("gone")), ("Filler", "Filler"));
    // It was taken for the wrong show.
    let other = List { tvdb: [9].into(), ..List::default() };
    let none = marks_of(&other, &store, &client, async { panic!("not needed") }, "show", &["e2".into()]).await.unwrap();
    assert_eq!((none.labels().count(), none.0.len()), (0, 1));
    // What was read before a match was corrected no longer counts.
    write(&store, "filler:show:show", &Kept { marks: read().await, fixed: [(1, Choice::Skip)].into() });
    assert_eq!(kept(&store, "show"), Marks::default());
}

#[test]
fn every_list_can_be_read() {
    assert!(list().anime.values().all(|anime| !anime.filler.is_empty() || !anime.recap.is_empty()));
    assert!(list().anime[&20].filler.contains(&26), "Naruto's first filler episode");
}

#[test]
fn an_anime_goes_by_the_first_list_that_has_it() {
    let first = r#"{ "source": "a", "tvdb": [7], "tmdb": [], "anime": { "1": { "filler": [2] } } }"#;
    let second = r#"{ "source": "b", "tvdb": [8], "tmdb": [9], "anime": { "1": { "filler": [3] }, "4": { "recap": [5] } } }"#;
    let all = joined(&[first, second]);
    assert_eq!((all.anime.len(), &all.anime[&1].filler, &all.anime[&4].recap), (2, &vec![2], &vec![5]));
    assert_eq!((all.tvdb, all.tmdb), ([7, 8].into(), [9].into()));
}
