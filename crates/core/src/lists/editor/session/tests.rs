//! The whole way from opening a title to saving it, with both services at
//! one stand-in server.

use serde_json::{Value, json};
use tokio::sync::MutexGuard;
use wiremock::matchers::{body_string_contains, method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::list_entry::{DROPPED, PAUSED, WATCHING};
use crate::tracking::tests::{TestApp, app_with_jellyfin, signed_in_alone};

/// AniList's Frieren, and the same on Simkl.
const ON_ANILIST: EntryId = EntryId::AniList(7);
const ON_SIMKL: EntryId = EntryId::Simkl(Catalog::Anime, 70);

struct Services {
    server: &'static MockServer,
    app: Arc<TestApp>,
    /// The sign-ins are the whole process's, so one test at a time.
    _alone: MutexGuard<'static, ()>,
}

async fn services() -> Services {
    let (server, _alone) = signed_in_alone().await;
    Services { server, app: app_with_jellyfin("http://127.0.0.1:9", "server1"), _alone }
}

fn answer(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

impl Services {
    async fn anilist(&self, find: &str, data: Value) {
        Mock::given(body_string_contains(find)).respond_with(answer(json!({ "data": data }))).mount(self.server).await;
    }

    /// AniList has this entry of 12 episodes.
    async fn anilist_has(&self, entry: Value) {
        self.anilist("Media(id", json!({ "Media": { "id": 7, "episodes": 12, "format": "TV", "title": { "romaji": "Frieren" }, "mediaListEntry": entry } })).await;
    }

    async fn anilist_takes(&self, status: &str, progress: u32) {
        self.anilist("SaveMediaListEntry", json!({ "SaveMediaListEntry": { "id": 9, "status": status, "progress": progress } })).await;
    }

    async fn simkl(&self, at: &str, answer: ResponseTemplate) {
        Mock::given(path(at)).respond_with(answer).mount(self.server).await;
    }

    /// Simkl has it on this list with 3 of 12 episodes watched.
    async fn simkl_has(&self, list: &str) {
        self.simkl("/users/settings", answer(json!({ "user": { "name": "sam" }, "account": { "id": 1 } }))).await;
        self.simkl("/sync/activities", answer(json!({ "all": "2026-12-01T10:00:00Z" }))).await;
        self.simkl("/sync/all-items/anime", answer(json!({ "anime": [{
            "status": list, "user_rating": null, "watched_episodes_count": 3, "total_episodes_count": 12, "not_aired_episodes_count": 0,
            "anime_type": "tv", "show": { "title": "Frieren", "ids": { "simkl": 70, "anilist": "7" } }
        }] }))).await;
        Mock::given(path_regex("^/sync/all-items/(shows|movies)$")).respond_with(answer(Value::Null)).mount(self.server).await;
        let episodes: Vec<_> = (1..=12).map(|n| json!({ "number": n, "watched": n <= 3, "aired": true })).collect();
        self.simkl("/sync/watched", answer(json!([{
            "result": true, "simkl": 70, "list": list, "episodes_total": 12, "episodes_aired": 12, "episodes_watched": 3,
            "seasons": [{ "number": 1, "episodes": episodes }]
        }]))).await;
    }

    async fn simkl_takes(&self) {
        let paths = "^/sync/(history|add-to-list|ratings)(/.+)?$";
        Mock::given(path_regex(paths)).respond_with(answer(json!({ "added": {}, "not_found": {} }))).mount(self.server).await;
    }

    async fn down(&self) {
        self.server.reset().await;
        Mock::given(wiremock::matchers::any()).respond_with(ResponseTemplate::new(503)).mount(self.server).await;
    }

    /// The bodies sent to where `find` is in the address or the body.
    async fn sent(&self, find: &str) -> Vec<Value> {
        let all = self.server.received_requests().await.unwrap();
        let there = |r: &&wiremock::Request| r.url.path() == find || String::from_utf8_lossy(&r.body).contains(find);
        all.iter().filter(there).map(|r| serde_json::from_slice(&r.body).unwrap_or_default()).collect()
    }

    async fn open(&self, id: EntryId, beside: Option<Option<EntryId>>) -> Session {
        open(&self.app, id, id.named_on(), "Frieren", beside, None, "this iPhone").await.unwrap()
    }
}

fn watching() -> Value {
    json!({ "id": 9, "status": "CURRENT", "progress": 3, "score": 80, "startedAt": { "year": 2026, "month": 12, "day": 1 } })
}

#[tokio::test]
async fn only_what_changed_is_sent_to_anilist() {
    let s = services().await;
    s.anilist_has(watching()).await;
    s.anilist_takes("PAUSED", 3).await;
    let mut e = s.open(ON_ANILIST, None).await;
    assert_eq!((e.title.as_str(), e.facts.as_str(), e.total, e.start.now.status), ("Frieren", "TV · 12 episodes", 12, WATCHING));
    assert!(!is_changed(&e.start, &e.start.now));
    let form = e.pick(e.start.now.clone(), PAUSED);
    assert!(is_changed(&e.start, &form));
    let done = e.save(&s.app, form).await.unwrap();
    assert_eq!((done.message.as_str(), done.error), ("Saved Frieren on AniList", false));
    assert!(done.plain);
    let sent = s.sent("SaveMediaListEntry").await;
    assert_eq!(sent[0]["variables"], json!({ "id": 9, "mediaId": 7, "status": "PAUSED" }));
    assert_eq!(e.take_shown(), [Shown { entry: ON_ANILIST, now: Some((Bucket::Paused, false, 3)), score: None }]);
    assert!(e.take_shown().is_empty(), "told once");
}

#[tokio::test]
async fn nothing_changed_sends_nothing() {
    let s = services().await;
    s.anilist_has(watching()).await;
    let mut e = s.open(ON_ANILIST, None).await;
    let form = e.start.now.clone();
    assert_eq!(e.save(&s.app, form).await.unwrap(), Done::default());
    assert!(e.take_shown().is_empty());
}

/// Watching an episode adds a title by itself. Saving over that would undo it.
#[tokio::test]
async fn a_title_added_meanwhile_is_not_overwritten() {
    let s = services().await;
    s.anilist_has(Value::Null).await;
    let mut e = s.open(ON_ANILIST, None).await;
    assert_eq!((e.start.now.status, e.start.listed), (PLANNING, false));
    s.server.reset().await;
    s.anilist_has(watching()).await;
    s.anilist_takes("PLANNING", 0).await;
    let form = e.start.now.clone();
    assert_eq!(e.save(&s.app, form).await.unwrap_err(), ADDED_SINCE);
    assert!(s.sent("SaveMediaListEntry").await.is_empty());
}

#[tokio::test]
async fn a_change_waits_while_anilist_is_down_and_can_be_taken_back() {
    let s = services().await;
    s.anilist_has(watching()).await;
    let mut e = s.open(ON_ANILIST, None).await;
    s.down().await;
    let was = e.start.now.clone();
    let done = e.save(&s.app, Form { status: DROPPED, score: 40, ..was.clone() }).await.unwrap();
    assert_eq!(done.message, "AniList isn't answering. Your change to Frieren goes there when it's back.");
    assert!(!done.plain);
    assert_eq!(e.take_shown(), [Shown { entry: ON_ANILIST, now: Some((Bucket::Dropped, false, 3)), score: Some(Some(40)) }]);
    // Opened again it has the change, and knows the rest from it.
    let mut e = s.open(ON_ANILIST, None).await;
    assert!(e.start.source.waiting && e.start.source.down && !e.start.source.unread);
    assert_eq!((e.start.was.clone(), e.start.now.status), (was.clone(), DROPPED));
    assert!(!e.would_lose(&e.start.now) && e.would_lose(&was), "closing it leaves the change");
    assert_eq!(e.save(&s.app, was).await.unwrap(), Done::default());
    assert_eq!(e.take_shown(), [Shown { entry: ON_ANILIST, now: Some((Bucket::Watching, false, 3)), score: Some(Some(80)) }]);
    assert_eq!(tracking::waiting_anilist_change(s.app.store(), Service::AniList, 7), None);
}

#[tokio::test]
async fn anilist_down_and_nothing_known_does_not_open() {
    let s = services().await;
    s.down().await;
    assert!(open(&s.app, ON_ANILIST, Service::AniList, "Frieren", None, None, "this iPhone").await.is_err());
    // On none of its lists, as they were last read.
    let e = open(&s.app, ON_ANILIST, Service::AniList, "Frieren", None, Some(None), "this iPhone").await.unwrap();
    assert!(e.start.source.unread && !e.start.listed);
    assert_eq!(e.title, "Frieren", "its card's name");
}

#[tokio::test]
async fn a_change_of_both_goes_to_both() {
    let s = services().await;
    s.anilist_has(watching()).await;
    s.anilist_takes("CURRENT", 5).await;
    s.simkl_has("watching").await;
    s.simkl_takes().await;
    let mut e = s.open(ON_ANILIST, Some(Some(ON_SIMKL))).await;
    assert!(e.is_for_both() && e.listed_beside().simkl && e.goes_along().simkl);
    assert!(e.differing().simkl, "rated on AniList only");
    let form = Form { progress: "5".into(), ..e.start.now.clone() };
    let done = e.save(&s.app, form).await.unwrap();
    assert_eq!((done.message.as_str(), done.error), ("Saved Frieren on AniList and Simkl", false));
    assert!(done.plain);
    let history = s.sent("/sync/history").await;
    let numbers: Vec<_> = history[0]["shows"][0]["seasons"][0]["episodes"].as_array().unwrap().iter().map(|e| e["number"].clone()).collect();
    assert_eq!(numbers, [4, 5]);
    assert!(s.sent("/sync/ratings").await.is_empty(), "the score wasn't changed");
    let shown: Vec<_> = e.take_shown().into_iter().map(|s| (s.entry, s.now)).collect();
    assert_eq!(shown, [(ON_ANILIST, Some((Bucket::Watching, false, 5))), (ON_SIMKL, Some((Bucket::Watching, false, 5)))]);
}

#[tokio::test]
async fn simkl_can_be_made_the_same() {
    let s = services().await;
    s.anilist_has(watching()).await;
    s.simkl_has("watching").await;
    s.simkl_takes().await;
    let mut e = s.open(ON_ANILIST, Some(Some(ON_SIMKL))).await;
    e.set_same(true);
    let form = e.start.now.clone();
    let done = e.save(&s.app, form).await.unwrap();
    assert_eq!(done.message, "Saved Frieren on Simkl", "AniList had nothing to change");
    assert!(done.plain);
    assert_eq!(s.sent("/sync/ratings").await[0]["shows"][0]["rating"], 8);
}

/// AniList has its part, so the editor closes and says what is missing.
#[tokio::test]
async fn simkl_refusing_its_part_is_said() {
    let s = services().await;
    s.anilist_has(watching()).await;
    s.anilist_takes("DROPPED", 3).await;
    s.simkl_has("watching").await;
    s.simkl("/sync/add-to-list", answer(json!({ "added": {}, "not_found": { "shows": [{ "ids": { "simkl": 70 } }] } }))).await;
    let mut e = s.open(ON_ANILIST, Some(Some(ON_SIMKL))).await;
    let form = Form { status: DROPPED, ..e.start.now.clone() };
    let done = e.save(&s.app, form).await.unwrap();
    assert!(done.error);
    assert_eq!(done.message, "Saved Frieren on AniList, but not on Simkl. It is no longer on your list. Close this and open it again.");
    assert!(!done.plain);
}

/// What Simkl took before it refused is what the editor goes by then, and
/// what the user typed stays.
#[tokio::test]
async fn a_save_that_stops_partway_can_be_tried_again() {
    let s = services().await;
    s.simkl_has("watching").await;
    s.simkl("/sync/history", answer(json!({ "added": {}, "not_found": {} }))).await;
    s.simkl("/sync/ratings", ResponseTemplate::new(400)).await;
    let mut e = s.open(ON_SIMKL, None).await;
    let typed = Form { progress: "5".into(), score: 90, ..e.start.now.clone() };
    e.save(&s.app, typed.clone()).await.unwrap_err();
    assert_eq!((e.start.now.progress.as_str(), e.start.now.score), ("5", 90));
    assert_eq!(e.start.was.score, 0);
    let shown = e.take_shown();
    assert_eq!((shown.len(), shown[0].entry, shown[0].score), (1, ON_SIMKL, None));
}

#[tokio::test]
async fn taking_it_off_takes_it_off_both() {
    let s = services().await;
    s.anilist_has(watching()).await;
    s.anilist("DeleteMediaListEntry", json!({ "DeleteMediaListEntry": { "deleted": true } })).await;
    s.simkl_has("watching").await;
    s.simkl_takes().await;
    let mut e = s.open(ON_ANILIST, Some(Some(ON_SIMKL))).await;
    let form = e.start.now.clone();
    let done = e.remove(&s.app, form).await.unwrap();
    assert_eq!(done.message, "Removed Frieren on AniList and Simkl");
    assert!(done.plain);
    assert_eq!(s.sent("/sync/history/remove").await[0], json!({ "shows": [{ "ids": { "simkl": 70 } }] }));
    let shown: Vec<_> = e.take_shown().into_iter().map(|s| (s.entry, s.now, s.score)).collect();
    assert_eq!(shown, [(ON_ANILIST, None, Some(None)), (ON_SIMKL, None, Some(None))]);
}

#[tokio::test]
async fn simkl_without_the_anime_leaves_anilist_alone() {
    let s = services().await;
    s.anilist_has(watching()).await;
    Mock::given(method("GET")).and(path("/redirect")).respond_with(ResponseTemplate::new(404)).mount(s.server).await;
    let mut e = s.open(ON_ANILIST, Some(None)).await;
    assert!(!e.is_for_both());
    assert!(e.line(&e.start.now).contains("changes here don't go there"), "{}", e.line(&e.start.now));
    s.anilist_takes("PAUSED", 3).await;
    let form = Form { status: PAUSED, ..e.start.now.clone() };
    assert_eq!(e.save(&s.app, form).await.unwrap().message, "Saved Frieren on AniList");
}

#[tokio::test]
async fn what_was_typed_stays_when_it_cannot_be_taken_off() {
    let s = services().await;
    s.anilist_has(watching()).await;
    let mut e = s.open(ON_ANILIST, None).await;
    Mock::given(body_string_contains("DeleteMediaListEntry")).respond_with(ResponseTemplate::new(400)).mount(s.server).await;
    let typed = Form { notes: "Good".into(), ..e.start.now.clone() };
    e.remove(&s.app, typed.clone()).await.unwrap_err();
    assert_eq!(e.start.now, typed);
}

/// Simkl completes nothing that still airs.
#[tokio::test]
async fn it_says_where_simkl_put_it() {
    let s = services().await;
    s.anilist_has(watching()).await;
    s.anilist_takes("COMPLETED", 12).await;
    s.simkl_has("watching").await;
    s.simkl("/sync/add-to-list", answer(json!({ "added": { "shows": [{ "to": "watching", "ids": { "simkl": 70 } }] }, "not_found": {} }))).await;
    s.simkl_takes().await;
    let mut e = s.open(ON_ANILIST, Some(Some(ON_SIMKL))).await;
    let form = e.pick(e.start.now.clone(), COMPLETED);
    let done = e.save(&s.app, form).await.unwrap();
    assert_eq!(done.message, "Saved Frieren on AniList and Simkl. Simkl put Frieren on Watching, because it isn't over yet");
    assert!(!done.plain);
}

/// Also while nothing is known of the title but the change.
#[tokio::test]
async fn a_change_that_waits_shows_on_the_titles_page() {
    let s = services().await;
    let title = tracking::SimklTitleRef { simkl: 5, film: false, seasons: tracking::Seasons::All, ids: trackers::Ids { tvdb: Some(77), ..Default::default() } };
    let was = Form { status: WATCHING, progress: "5".into(), ..blank() };
    let change = ListChange { was: was.clone(), now: Some(Form { status: DROPPED, score: 40, ..was }), unread: false, at: 0 };
    tracking::change_later(&s.app, ListTitle::Simkl { catalog: Catalog::Tv, title }, "Harbour Nine", change).unwrap();
    let show = serde_json::from_value(json!({ "Id": "s1", "Name": "Harbour Nine", "Type": "Series", "ProviderIds": { "Tvdb": "77" } })).unwrap();
    let line = async || tracking::status_lines(&s.app, &show, None).await.into_iter().find(|s| s.service == "Simkl").and_then(|s| s.line).expect("a line for Simkl");
    s.down().await;
    let down = line().await;
    assert_eq!((down.state, down.score, down.entry.as_str()), ("dropped", Some(Some(40)), "sk:tv:5"));
    s.server.reset().await;
    s.simkl("/sync/watched", answer(json!([{ "result": true, "simkl": 5, "list": "watching", "episodes_watched": 5, "episodes_aired": 12 }]))).await;
    let up = line().await;
    assert_eq!((up.state, up.label.as_str(), up.scope.as_str(), up.score), ("dropped", "Dropped · 5 of 12", "Whole series", Some(Some(40))));
}

/// Seerr's page of a title the library lacks.
#[tokio::test]
async fn a_title_the_library_lacks_shows_the_users_own_score() {
    let s = services().await;
    let entry = json!({ "id": 9, "mediaId": 8801, "status": "COMPLETED", "progress": 12, "score": 85 });
    s.anilist("8801", json!({ "Media": { "id": 8801, "episodes": 12, "mediaListEntry": entry } })).await;
    s.simkl("/sync/watched", answer(json!([{ "result": true, "simkl": 8802, "list": "watching", "episodes_watched": 5, "episodes_aired": 12 }]))).await;
    let entries = [EntryId::AniList(8801), EntryId::Simkl(Catalog::Tv, 8802)];
    let lines = async |movie| tracking::entry_lines(&s.app, &entries, movie).await.into_iter().map(|s| s.line.expect("an answer")).collect::<Vec<_>>();
    let both = lines(false).await;
    let [anilist, simkl] = &both[..] else { panic!("a line for each: {both:?}") };
    assert_eq!((anilist.state, anilist.scope.as_str(), anilist.score), ("completed", "Season 1", Some(Some(85))));
    assert_eq!((anilist.entry.as_str(), anilist.url.as_str()), ("al:8801", "https://anilist.co/anime/8801"));
    assert_eq!((simkl.label.as_str(), simkl.scope.as_str(), simkl.entry.as_str()), ("Watching · 5 of 12", "Whole series", "sk:tv:8802"));
    assert!(lines(true).await.iter().all(|l| l.scope.is_empty()), "a film has no seasons");
    let anime = tracking::entry_lines(&s.app, &[EntryId::Simkl(Catalog::Anime, 8802)], false).await;
    let anime = anime[0].line.as_ref().expect("an answer");
    assert_eq!((anime.scope.as_str(), anime.entry.as_str()), ("", "sk:anime:8802"), "an entry for each season");

    // One that was just rated here, and that Simkl doesn't have yet.
    let title = tracking::SimklTitleRef { simkl: 8802, film: false, seasons: tracking::Seasons::All, ids: trackers::Ids::default() };
    let was = Form { status: WATCHING, progress: "5".into(), ..blank() };
    let change = ListChange { was: was.clone(), now: Some(Form { score: 70, ..was }), unread: false, at: 0 };
    tracking::change_later(&s.app, ListTitle::Simkl { catalog: Catalog::Tv, title }, "Harbour Nine", change).unwrap();
    assert_eq!(lines(false).await[1].score, Some(Some(70)));
    s.down().await;
    let unknown = tracking::entry_lines(&s.app, &[EntryId::AniList(8803)], false).await;
    assert_eq!(unknown, [tracking::Stand::silent("AniList", "al:8803".into(), None)], "not the same as being on no list");
}

/// The star on that page.
#[tokio::test]
async fn a_title_the_library_lacks_can_be_rated() {
    let s = services().await;
    let entry = json!({ "id": 9, "mediaId": 8811, "status": "COMPLETED", "progress": 12, "score": 85 });
    s.anilist("8811", json!({ "Media": { "id": 8811, "episodes": 12, "mediaListEntry": entry } })).await;
    s.simkl("/sync/watched", answer(json!([{ "result": true, "simkl": 8812, "list": "watching", "episodes_watched": 5, "episodes_aired": 12 }]))).await;
    let known = |entry: &str, score| tracking::EntryScore { entry: entry.into(), scope: String::new(), score };
    let on_both = [known("al:8811", Some(85)), known("sk:anime:8812", None)];
    let (item, targets) = tracking::entry_targets(&s.app, "Harbour Nine", false, &on_both).unwrap();
    assert_eq!(targets.iter().map(|t| (t.service, t.current, t.waiting)).collect::<Vec<_>>(), [("AniList", Some(85), false), ("Simkl", None, false)]);
    // One that says nothing now has what it said last.
    tracking::entry_lines(&s.app, &[EntryId::AniList(8811)], false).await;
    let silent = tracking::entry_targets(&s.app, "Harbour Nine", false, &[known("al:8811", None)]).unwrap().1;
    assert_eq!(silent[0].current, Some(85));
    tracking::rate(&s.app, &item, &targets, Some(70)).unwrap();

    // The page says so before they have it, also when they don't answer.
    let entries = [EntryId::AniList(8811), EntryId::Simkl(Catalog::Anime, 8812)];
    let there = tracking::entry_lines(&s.app, &entries, false).await;
    assert_eq!(there.iter().map(|l| l.line.as_ref().unwrap().score).collect::<Vec<_>>(), [Some(Some(70)), Some(Some(70))]);
    let (_, again) = tracking::entry_targets(&s.app, "Harbour Nine", false, &on_both).unwrap();
    assert!(again.iter().all(|t| t.current == Some(70) && t.waiting));
    let (other, targets) = tracking::entry_targets(&s.app, "Low Water", false, &[known("sk:tv:8813", None)]).unwrap();
    tracking::rate(&s.app, &other, &targets, Some(70)).unwrap();
    s.down().await;
    let gone = tracking::entry_lines(&s.app, &[EntryId::Simkl(Catalog::Tv, 8813)], false).await;
    assert_eq!((gone[0].silent, gone[0].rated), (true, Some(Some(70))));

    assert!(tracking::entry_targets(&s.app, "Harbour Nine", false, &[known("", None)]).is_none(), "neither has it");
    // Simkl numbers its films apart.
    let film = tracking::entry_targets(&s.app, "Harbour Nine", true, &[known("sk:movie:8812", None)]).unwrap().1;
    assert_eq!((film[0].current, film[0].is_simkl_film()), (None, true));
}

#[test]
fn a_score_is_read_as_it_was_written() {
    for (service, score, text) in [("AniList", 85, "85"), ("Simkl", 80, "8"), ("MyAnimeList", 75, "7.5"), ("AniList", 100, "100"), ("Simkl", 100, "10")] {
        assert_eq!(tracking::score_text(service, score.into()), text);
        assert_eq!(tracking::score_of_text(service, text), Some(score));
    }
    assert_eq!(tracking::score_of_text("Simkl", ""), None);
}

/// A status line calls an anime a show, which Simkl's catalogue doesn't.
#[tokio::test]
async fn an_average_is_found_for_an_anime_too_and_kept() {
    let s = services().await;
    s.simkl("/tv/70", answer(json!([]))).await;
    let page = json!({ "title": "Frieren", "ids": { "simkl": 70 }, "ratings": { "simkl": { "rating": 8.94, "votes": 1200 } } });
    Mock::given(path("/anime/70")).respond_with(answer(page)).expect(1).mount(s.server).await;
    for _ in 0..2 {
        assert_eq!(tracking::simkl_average(&s.app, "sk:tv:70").await, Some(89));
    }
    assert_eq!(tracking::simkl_average(&s.app, "").await, None, "not tracked");
}

#[tokio::test]
async fn it_says_where_the_anime_stands_on_both() {
    let s = services().await;
    s.anilist_has(watching()).await;
    s.simkl_has("hold").await;
    let lines = |lines: Vec<StatusLine>| lines.into_iter().map(|l| (l.service, l.state, l.label, l.url)).collect::<Vec<_>>();
    let on_anilist = ("AniList", "watching", "Watching · 3 of 12".to_owned(), "https://anilist.co/anime/7".to_owned());
    let on_simkl = ("Simkl", "paused", "On hold · 3 of 12".to_owned(), "https://simkl.com/anime/70".to_owned());
    assert_eq!(lines(s.open(ON_ANILIST, Some(Some(ON_SIMKL))).await.stands()), [on_anilist.clone(), on_simkl.clone()]);
    // Each with an editor of its own.
    assert_eq!(lines(s.open(ON_ANILIST, None).await.stands()), std::slice::from_ref(&on_anilist));
    assert_eq!(lines(stand_of(&s.app, ON_SIMKL, Service::Simkl, "this PC").await.into_iter().collect()), [on_simkl]);
    assert_eq!(lines(stand_of(&s.app, ON_ANILIST, Service::AniList, "this PC").await.into_iter().collect()), [on_anilist]);
}

#[tokio::test]
async fn a_change_that_waits_counts_beside_another_editor() {
    let s = services().await;
    s.anilist_has(watching()).await;
    let mut e = s.open(ON_ANILIST, None).await;
    s.down().await;
    let now = Form { status: DROPPED, ..e.start.now.clone() };
    e.save(&s.app, now).await.unwrap();
    let state = async || stand_of(&s.app, ON_ANILIST, Service::AniList, "this PC").await.map(|l| l.state);
    assert_eq!(state().await, Some("dropped"), "while it is down");
    s.server.reset().await;
    s.anilist_has(watching()).await;
    assert_eq!(state().await, Some("dropped"), "until the change went");
}

#[tokio::test]
async fn the_users_own_match_goes_before_simkls_page() {
    use crate::lists::planning::{Twin, twin};
    use crate::match_fixes::{Choice, Pick, SimklChoice, change};

    let s = services().await;
    for id in [71, 72] {
        s.simkl(&format!("/anime/{id}"), answer(json!({ "title": "Dusk", "anime_type": "tv", "ids": { "simkl": id, "anilist": "21" } }))).await;
    }
    let pick = |id| Choice::Use(Pick { id, title: "Dusk".into(), note: String::new(), offset: 0, episodes: None });
    change(s.app.store(), |f| {
        f.set_anilist("own-match", 1, Some(pick(20)), None);
        f.set_simkl("own-match", 1, Some(SimklChoice { choice: pick(71), seasonal: true }));
    })
    .unwrap();
    let on_anilist = async |id| match twin(EntryId::Simkl(Catalog::Anime, id), None, "this PC").await {
        Ok(Twin::Is(EntryId::AniList(id))) => Some(id),
        _ => None,
    };
    assert_eq!((on_anilist(71).await, on_anilist(72).await), (Some(20), Some(21)));
}
