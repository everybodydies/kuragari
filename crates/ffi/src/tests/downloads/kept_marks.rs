//! "Mark watched" and "Mark unwatched" while Jellyfin can't be reached, and
//! what it hears once it can.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use kuragari_core::dates::text;
use kuragari_core::downloads::Live;
use wiremock::Request;

use super::*;

/// What the server has of a title.
#[derive(Debug, Clone, Default, PartialEq)]
struct Has {
    played: bool,
    ticks: u64,
    last: Option<String>,
}

/// A server that remembers what is watched, and can be taken away.
#[derive(Clone, Default)]
struct Attic {
    has: Arc<Mutex<BTreeMap<String, Has>>>,
    away: Arc<AtomicBool>,
    /// Titles whose marks it can't take, with its answer.
    refuses: Arc<Mutex<HashMap<String, u16>>>,
}

impl Attic {
    async fn new(t: &Test) -> Self {
        let attic = Attic::default();
        for id in ["m1", "m2", "e1", "e2", "e3"] {
            attic.set(id, Has::default());
        }
        let away = attic.away.clone();
        Mock::given(move |_: &Request| away.load(Ordering::SeqCst))
            .respond_with(ResponseTemplate::new(503))
            .with_priority(1)
            .mount(&t.server)
            .await;
        for at in ["^/Items/[me][0-9]$", "^/Items$", "^/Shows/s/Episodes$", "^/UserPlayedItems/", "^/UserItems/.+/UserData$"] {
            let attic = attic.clone();
            Mock::given(path_regex(at)).respond_with(move |r: &Request| attic.answer(r)).with_priority(2).mount(&t.server).await;
        }
        attic
    }

    fn set(&self, id: &str, has: Has) {
        self.has.lock().expect("lock").insert(id.into(), has);
    }

    fn get(&self, id: &str) -> Has {
        self.has.lock().expect("lock")[id].clone()
    }

    /// The titles that are watched.
    fn watched(&self) -> Vec<String> {
        self.has.lock().expect("lock").iter().filter(|(_, h)| h.played).map(|(id, _)| id.clone()).collect()
    }

    fn goes(&self, t: &Test) {
        self.away.store(true, Ordering::SeqCst);
        t.app.connection_changed(Link::Offline);
    }

    fn comes_back(&self, t: &Test) {
        self.away.store(false, Ordering::SeqCst);
        t.app.connection_changed(Link::Other);
        t.app.wake_downloads();
    }

    fn item(&self, id: &str) -> Value {
        let has = self.get(id);
        let data = json!({ "Played": has.played, "PlaybackPositionTicks": has.ticks, "LastPlayedDate": has.last, "PlayCount": u8::from(has.last.is_some()) });
        let mut item = json!({ "Id": id, "Name": if id == "m1" { "Meridian" } else { "Foxglove" }, "Type": "Movie",
            "RunTimeTicks": 6_000_000_000u64, "MediaSources": [source(id)], "UserData": data });
        if let Some(n) = id.strip_prefix('e') {
            let of = json!({ "Name": format!("Part {n}"), "Type": "Episode", "SeriesId": "s", "SeriesName": "Glasshouse", "SeasonId": "s-1",
                "SeasonName": "Season 1", "ParentIndexNumber": 1, "IndexNumber": n.parse::<i32>().expect("a number") });
            item.as_object_mut().expect("object").extend(of.as_object().expect("object").clone());
        }
        item
    }

    fn answer(&self, r: &Request) -> ResponseTemplate {
        let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
        let list = |ids: Vec<&str>| ok(json!({ "TotalRecordCount": ids.len(), "Items": ids.into_iter().map(|id| self.item(id)).collect::<Vec<_>>() }));
        let asked = |name: &str| r.url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
        let parts: Vec<&str> = r.url.path().trim_matches('/').split('/').collect();
        match (r.method.as_str(), parts.as_slice()) {
            ("GET", ["Shows", ..]) => list(vec!["e1", "e2", "e3"]),
            ("GET", ["Items"]) => {
                let ids = asked("ids").unwrap_or_default();
                list(ids.split(',').filter(|id| self.has.lock().expect("lock").contains_key(*id)).collect())
            }
            ("GET", ["Items", id]) => ok(self.item(id)),
            (verb, [_, id, ..]) => {
                if let Some(status) = self.refuses.lock().expect("lock").get(*id) {
                    return ResponseTemplate::new(*status);
                }
                let mut has = self.get(id);
                if let Ok(body) = r.body_json::<Value>() {
                    has.played = body["Played"].as_bool().unwrap_or(has.played);
                    has.ticks = body["PlaybackPositionTicks"].as_u64().unwrap_or(has.ticks);
                    has.last = body["LastPlayedDate"].as_str().map(str::to_owned).or(has.last);
                } else {
                    // Without a date, it takes the time now.
                    let now = || text(store::unix_now()).filter(|_| verb == "POST");
                    has = Has { played: verb == "POST", ticks: 0, last: has.last.filter(|_| verb == "POST").or_else(|| asked("datePlayed")).or_else(now) };
                }
                self.set(id, has);
                ok(self.item(id)["UserData"].clone())
            }
            _ => ResponseTemplate::new(404),
        }
    }
}

impl Test {
    fn list(&self) -> &kuragari_core::downloads::Downloads {
        &self.app.inner.downloads.get().expect("started").shelf.list
    }

    /// Watched, unsent.
    fn seen(&self, id: &str) -> (bool, bool) {
        self.list().with_entry(id, |e| (e.played, e.pending_sync)).expect("listed")
    }

    async fn all_sent(&self) {
        until("everything is sent", || (!self.app.progress_waits()).then_some(())).await;
    }

    /// As the player leaves it when no report of it went out.
    fn watches_offline(&self, id: &str, seconds: i64, finished: bool) {
        self.list().note_progress(id, seconds * 10_000_000, finished, true, text(store::unix_now()).expect("a date"));
        self.list().with_entry(id, |e| (e.live, e.open) = (Live::No, false));
    }
}

#[tokio::test]
async fn marks_wait_for_the_server_and_a_restart_keeps_them() {
    let mut t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("m1").await;
    t.have("e2").await;
    attic.goes(&t);
    let said = t.app.set_played("m1".into(), true, 0).await.expect("kept");
    assert_eq!((said.message.as_str(), said.undo), ("Marked Meridian as watched. It's sent once your server is back", None));
    let done = t.app.mark_episodes("s".into(), Some("e2".into()), true, 0).await.expect("kept");
    assert_eq!((done.message.as_str(), done.error), ("Marked everything up to S1 · E2 as watched. It's sent once your server is back", false));
    assert_eq!((t.seen("m1"), t.seen("e2")), ((true, false), (true, false)), "at once here");
    assert!(t.app.progress_waits(), "iOS is asked for a moment to send it");
    let at = store::unix_now();

    // Closed meanwhile, the offer to undo it too.
    let dir = std::mem::replace(&mut t.dir, tempfile::tempdir().expect("folder"));
    t.relaunch(dir).await;
    assert!(t.app.progress_waits() && t.seen("m1").0);
    assert_eq!(attic.watched(), Vec::<String>::new());

    attic.comes_back(&t);
    t.all_sent().await;
    assert_eq!(attic.watched(), ["e1", "e2", "m1"], "also the one without a download");
    let last = kuragari_core::dates::unix(&attic.get("m1").last.expect("a date")).expect("a date");
    assert!((at - 5..=at).contains(&last), "when it was marked");
    let said = until("the message", || t.phone.said.lock().expect("lock").pop()).await;
    assert_eq!(said, "Synced what you watched offline (3 items)");
    assert_eq!(t.phone.moves.load(Ordering::SeqCst), 1);
    assert_eq!((t.seen("m1"), t.seen("e2")), ((true, false), (true, false)));
}

#[tokio::test]
async fn undo_of_a_kept_mark_leaves_no_trace() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("e1").await;
    t.have("e2").await;
    attic.goes(&t);
    t.watches_offline("e1", 0, true);
    t.watches_offline("e2", 77, false);
    let place = || t.list().with_entry("e2", |e| e.position_ticks).expect("listed");

    let done = t.app.mark_episodes("s".into(), None, true, 60).await.expect("kept");
    assert_eq!(done.message, "Marked Glasshouse as watched. It's sent once your server is back");
    assert_eq!((t.seen("e1"), t.seen("e2"), place()), ((true, true), (true, false), 0));
    // The server is back while Undo is offered.
    attic.comes_back(&t);
    t.app.check_downloads().await;
    assert_eq!(attic.watched(), Vec::<String>::new());

    let undo = done.undo.expect("an offer");
    assert_eq!(t.app.undo_mark(undo, 6).await.expect("undone").message, "Put back as it was");
    // It goes out with the undo, maybe before this looks.
    let (watched, waits) = t.seen("e2");
    assert_eq!((watched, place()), (false, 770_000_000));
    assert!(waits || attic.get("e2").ticks == 770_000_000, "neither waits nor was sent");
    t.app.wake_downloads();
    t.all_sent().await;
    assert_eq!((attic.watched(), attic.get("e2").ticks), (vec!["e1".to_owned()], 770_000_000), "what was really watched");
    assert!(t.app.undo_mark(undo, 6).await.expect("late").error, "only once");
}

#[tokio::test]
async fn one_kept_mark_can_be_undone_too() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("m1").await;
    attic.goes(&t);
    let done = t.app.set_played("m1".into(), true, 60).await.expect("kept");
    assert_eq!(done.message, "Marked Meridian as watched. It's sent once your server is back");
    assert!(t.seen("m1").0);
    assert!(!t.app.undo_mark(done.undo.expect("an offer"), 6).await.expect("undone").error);
    assert_eq!(t.seen("m1"), (false, false));
    attic.comes_back(&t);
    t.app.wake_downloads();
    t.all_sent().await;
    assert_eq!(attic.watched(), Vec::<String>::new());
}

/// No check for episodes saw them watched before.
#[tokio::test]
async fn auto_download_fetches_what_was_marked_unwatched_here() {
    for offline in [false, true] {
        let t = Test::new().await;
        let attic = Attic::new(&t).await;
        for id in ["e1", "e2"] {
            attic.set(id, Has { played: true, ticks: 0, last: Some("2024-01-02T00:00:00Z".into()) });
        }
        if offline {
            attic.goes(&t);
        }
        t.app.mark_picked("s".into(), vec!["e1".into()], false, 0).await.expect("marked");
        if offline {
            attic.comes_back(&t);
            t.all_sent().await;
        }
        until("the server has the mark", || (attic.watched() == ["e2"]).then_some(())).await;
        t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(1)).expect("saved");
        t.transfer("e1", 0).await;
        t.transfer("e3", 0).await;
    }
}

#[tokio::test]
async fn undo_of_a_watched_mark_downloads_nothing() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    attic.set("e2", Has { played: true, ticks: 0, last: Some("2024-01-02T00:00:00Z".into()) });
    let done = t.app.set_played("e1".into(), true, 60).await.expect("marked");
    // The check that sees it watched.
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(1)).expect("saved");
    t.transfer("e3", 0).await;
    assert!(!t.app.undo_mark(done.undo.expect("an offer"), 6).await.expect("undone").error);
    assert_eq!(attic.watched(), ["e2"]);
    t.app.check_downloads().await;
    assert!(t.app.downloads(None).marks.get("e1").is_none(), "never watched");
}

/// To see it again without the server.
#[tokio::test]
async fn what_is_watched_after_the_mark_counts_after_it() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    let long_ago = Has { played: true, ticks: 0, last: Some("2024-01-02T00:00:00Z".into()) };
    for id in ["e1", "e2", "e3"] {
        t.have(id).await;
        attic.set(id, long_ago.clone());
        t.list().with_entry(id, |e| e.finish(1));
    }
    attic.goes(&t);
    let season = t.app.mark_season("s".into(), "s-1".into(), false, 0).await.expect("kept");
    assert_eq!(season.message, "Marked Season 1 as unwatched. It's sent once your server is back");
    t.watches_offline("e1", 0, true);
    t.watches_offline("e2", 50, false);
    // Again until the Undo offer has gone.
    attic.comes_back(&t);
    until("the season is sent", || (attic.watched().len() < 3).then_some(())).await;
    // As soon as the downloads are no longer held for the mark.
    let end = Instant::now() + Duration::from_secs(20);
    while t.app.progress_waits() {
        assert!(Instant::now() < end, "never sent");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(attic.watched(), ["e1"]);
    assert_eq!((attic.get("e2").ticks, attic.get("e3")), (500_000_000, Has { played: false, ..long_ago }), "its date stays");
    assert_eq!((t.seen("e1"), t.seen("e2"), t.seen("e3")), ((true, false), (false, false), (false, false)));
}

#[tokio::test]
async fn a_later_play_on_another_device_counts_over_a_kept_mark() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("m1").await;
    t.have("m2").await;
    attic.goes(&t);
    for id in ["m1", "m2"] {
        t.app.set_played(id.into(), false, 0).await.expect("kept");
    }
    // Pressed again: the last one counts.
    t.app.set_played("m2".into(), true, 0).await.expect("kept");
    let later = Has { played: true, ticks: 0, last: text(store::unix_now() + 600) };
    attic.set("m1", later.clone());
    attic.comes_back(&t);
    t.all_sent().await;
    assert_eq!(attic.watched(), ["m1", "m2"]);
    assert_eq!(attic.get("m1"), later);
    for id in ["m1", "m2"] {
        let sent = t.server.received_requests().await.expect("recorded");
        let taken = sent.iter().filter(|r| r.method.as_str() != "GET" && r.url.path().contains(id) && !r.url.path().starts_with("/Items")).count();
        // While it was away it was asked once, by the first of them at most.
        assert!(taken <= usize::from(id == "m2"), "{id}: {taken}");
    }
}

#[tokio::test]
async fn a_mark_the_server_refuses_holds_up_no_other() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    for id in ["m1", "m2", "e1"] {
        t.have(id).await;
    }
    attic.refuses.lock().expect("lock").extend([("m1".to_owned(), 500), ("m2".to_owned(), 403)]);
    attic.goes(&t);
    for id in ["m1", "m2", "e1"] {
        t.app.set_played(id.into(), true, 0).await.expect("kept");
    }
    attic.comes_back(&t);
    until("the other one", || (attic.watched() == ["e1"]).then_some(())).await;
    let account = t.app.inner.downloads.get().expect("started").account().expect("signed in");
    let waiting = || t.list().kept_marks(&account).into_iter().map(|m| m.target.id().to_owned()).collect::<Vec<_>>();
    until("the one that never goes is let go", || (waiting() == ["m1"]).then_some(())).await;
    assert!(t.app.progress_waits(), "the first may go another time");
    attic.refuses.lock().expect("lock").clear();
    t.app.wake_downloads();
    t.all_sent().await;
    assert_eq!(attic.watched(), ["e1", "m1"]);
}

#[tokio::test]
async fn a_clean_up_waits_until_the_server_has_the_mark() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("m1").await;
    attic.goes(&t);
    t.app.set_played("m1".into(), true, 0).await.expect("kept");
    t.after_watching(AfterWatching::RightAway);
    t.app.wake_downloads();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(t.seen("m1").0, "it can still be marked unwatched");
    assert_eq!(t.app.set_played("m1".into(), false, 0).await.expect("kept").message, "Marked Meridian as unwatched. It's sent once your server is back");
    attic.comes_back(&t);
    t.all_sent().await;
    assert_eq!((t.seen("m1"), attic.watched()), ((false, false), vec![]));
}

/// The server took one of them, and then went away.
#[tokio::test]
async fn a_server_that_goes_away_halfway_gets_the_rest_later() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("e1").await;
    attic.refuses.lock().expect("lock").insert("e2".into(), 503);
    let done = t.app.mark_episodes("s".into(), None, true, 0).await.expect("kept");
    assert!(done.message.ends_with("It's sent once your server is back"), "{}", done.message);
    attic.refuses.lock().expect("lock").clear();
    t.app.wake_downloads();
    t.all_sent().await;
    assert_eq!(attic.watched(), ["e1", "e2", "e3"]);
}

/// The connection stays, and only the server was off.
#[tokio::test]
async fn marks_go_out_as_soon_as_the_server_answers() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    attic.away.store(true, Ordering::SeqCst);
    t.app.set_played("m1".into(), true, 0).await.expect("kept");
    until("it is found to be away", || (t.app.server_is_away()).then_some(())).await;
    attic.away.store(false, Ordering::SeqCst);
    // A page loads.
    t.app.details("m2".into()).await.expect("a page");
    t.all_sent().await;
    assert_eq!(attic.watched(), ["m1"]);
}

#[tokio::test]
async fn pages_show_a_mark_the_server_has_not_heard_of() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("m1").await;
    attic.set("e1", Has { ticks: 50, ..Has::default() });
    attic.goes(&t);
    t.app.set_played("s".into(), true, 0).await.expect("kept, without a download");
    let item = |id: &str| serde_json::from_value::<Item>(attic.item(id)).expect("item");
    let shown = |id: &str| t.app.inner.with_unsent(item(id)).user_data.map(|u| (u.played, u.playback_position_ticks));
    assert_eq!((shown("e1"), shown("m1")), (Some((true, 0)), Some((false, 0))));
    attic.comes_back(&t);
    t.all_sent().await;
    assert_eq!(attic.watched(), ["e1", "e2", "e3"]);
}

/// The server answers, but its mark still waits behind another.
#[tokio::test]
async fn a_page_loaded_before_the_mark_is_sent_keeps_it() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    answer(&t.server, "GET", "/Shows/s/Seasons", json!({ "Items": [{ "Id": "s-1", "Name": "Season 1", "Type": "Season", "IndexNumber": 1,
        "SeriesId": "s", "ChildCount": 3, "UserData": { "Played": false, "UnplayedItemCount": 3 } }], "TotalRecordCount": 1 })).await;
    answer(&t.server, "GET", "/Shows/NextUp", json!({ "Items": [], "TotalRecordCount": 0 })).await;
    let page = async || {
        let episodes = t.app.episodes("s".into(), "s-1".into()).await.expect("episodes");
        (t.app.details("s".into()).await.expect("details").seasons[0].played, episodes.iter().filter(|e| e.played).count())
    };
    assert_eq!(page().await, (false, 0));
    attic.goes(&t);
    let done = t.app.mark_season("s".into(), "s-1".into(), true, 60).await.expect("kept");
    attic.comes_back(&t);
    assert_eq!(page().await, (true, 3), "Undo is offered, so it isn't sent");
    t.app.undo_mark(done.undo.expect("an offer"), 6).await.expect("undone");
    assert_eq!(page().await, (false, 0));
}

/// Marked, and then opened again for a look.
#[tokio::test]
async fn a_place_from_after_the_mark_does_not_swallow_it() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("m1").await;
    attic.goes(&t);
    t.app.set_played("m1".into(), true, 0).await.expect("kept");
    t.watches_offline("m1", 50, false);
    attic.comes_back(&t);
    until("the mark", || attic.get("m1").played.then_some(())).await;
}

#[tokio::test]
async fn a_season_marked_as_a_whole_loses_its_places_too() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    answer(&t.server, "GET", "/Items/s-1", json!({ "Id": "s-1", "Name": "Season 1", "Type": "Season", "SeriesId": "s" })).await;
    attic.set("e1", Has { played: true, ..Has::default() });
    attic.set("e2", Has { ticks: 50, ..Has::default() });
    attic.goes(&t);
    t.app.set_played("s-1".into(), false, 0).await.expect("kept");
    attic.comes_back(&t);
    t.all_sent().await;
    assert_eq!((attic.watched(), attic.get("e2").ticks), (vec![], 0));
}

/// The first of them wasn't downloaded, so its show was only known later.
#[tokio::test]
async fn a_later_mark_of_the_show_waits_behind_one_that_is_stuck() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    attic.refuses.lock().expect("lock").insert("e3".into(), 500);
    attic.goes(&t);
    t.app.set_played("e3".into(), true, 0).await.expect("kept");
    t.app.mark_episodes("s".into(), Some("e2".into()), true, 0).await.expect("kept");
    t.app.mark_episodes("s".into(), None, false, 0).await.expect("kept");
    t.app.set_played("m1".into(), true, 0).await.expect("kept");
    attic.comes_back(&t);
    until("the film", || (attic.watched() == ["m1"]).then_some(())).await;
    attic.refuses.lock().expect("lock").clear();
    t.app.wake_downloads();
    t.all_sent().await;
    assert_eq!(attic.watched(), ["m1"], "the show was marked unwatched last");
}

/// Undo after the server took some of them and went away.
#[tokio::test]
async fn undo_reaches_what_the_server_had_taken_already() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("e1").await;
    let half = Has { ticks: 50, last: Some("2024-01-02T00:00:00.0000000Z".into()), ..Has::default() };
    attic.set("e1", half.clone());
    // Both: the marks go out at the same time, in any order.
    attic.refuses.lock().expect("lock").extend([("e2".to_owned(), 503), ("e3".to_owned(), 503)]);
    // It takes the first, and can't put it back.
    let (gone, answers) = (attic.away.clone(), attic.clone());
    Mock::given(path("/UserPlayedItems/e1"))
        .respond_with(move |r: &Request| {
            gone.store(true, Ordering::SeqCst);
            answers.answer(r)
        })
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&t.server)
        .await;
    let done = t.app.mark_episodes("s".into(), None, true, 60).await.expect("kept");
    assert_eq!(attic.watched(), ["e1"]);
    assert_eq!(t.app.undo_mark(done.undo.expect("an offer"), 6).await.expect("undone").message, "Put back as it was");
    attic.refuses.lock().expect("lock").clear();
    attic.comes_back(&t);
    t.all_sent().await;
    assert_eq!((attic.watched(), attic.get("e1")), (vec![], half));
}

#[tokio::test]
async fn a_mark_follows_a_film_whose_file_was_replaced() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("m1").await;
    attic.goes(&t);
    t.app.set_played("m1".into(), true, 0).await.expect("kept");
    // Another name, so another id.
    let film = |id: &str| json!({ "Id": id, "Name": "Meridian", "Type": "Movie", "RunTimeTicks": 6_000_000_000u64,
        "MediaSources": [source(id)], "UserData": { "Played": false } });
    Mock::given(path("/Items/m1")).respond_with(move |_: &Request| ResponseTemplate::new(404)).with_priority(1).mount(&t.server).await;
    Mock::given(path("/Items"))
        .and(query_param("searchTerm", "Meridian"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": [film("new")], "TotalRecordCount": 1 })))
        .with_priority(1)
        .mount(&t.server)
        .await;
    answer(&t.server, "GET", "/Items/new", film("new")).await;
    attic.set("new", Has::default());
    attic.comes_back(&t);
    until("the mark", || (attic.watched() == ["new"]).then_some(())).await;
}

/// The last one of "up to here" has another id by the time the server is back.
/// `moved`: its download knows that already.
#[tokio::test]
async fn a_mark_up_to_a_replaced_episode_finds_it() {
    for moved in [false, true] {
        let t = Test::new().await;
        let attic = Attic::new(&t).await;
        t.have("e2").await;
        attic.goes(&t);
        t.app.mark_episodes("s".into(), Some("e2".into()), true, 0).await.expect("kept");
        let mut replaced = attic.item("e2");
        replaced["Id"] = json!("new");
        replaced["MediaSources"] = json!([source("new")]);
        let listed = json!({ "Items": [attic.item("e1"), replaced, attic.item("e3")], "TotalRecordCount": 3 });
        Mock::given(path("/Shows/s/Episodes")).respond_with(ResponseTemplate::new(200).set_body_json(listed)).with_priority(1).mount(&t.server).await;
        Mock::given(path("/Items/e2")).respond_with(ResponseTemplate::new(404)).with_priority(1).mount(&t.server).await;
        answer(&t.server, "GET", "/Items/new", replaced).await;
        attic.set("new", Has::default());
        if moved {
            t.list().with_entry("e2", |e| {
                e.old_ids.push(std::mem::replace(&mut e.id, "new".into()));
                e.item.id = "new".into();
            });
        }
        attic.comes_back(&t);
        until("the marks", || (attic.watched() == ["e1", "new"]).then_some(())).await;
    }
}

/// Picked one by one, one of them not downloaded, and one whose file is
/// replaced meanwhile. A third is gone by then.
#[tokio::test]
async fn picked_episodes_wait_for_the_server_too() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("e1").await;
    t.have("e3").await;
    attic.goes(&t);
    let ids = ["e1", "e3", "gone"].map(String::from).to_vec();
    let done = t.app.mark_picked("s".into(), ids, true, 0).await.expect("kept");
    assert_eq!(done.message, "Marked 3 episodes as watched. It's sent once your server is back");
    assert_eq!((t.seen("e1").0, t.seen("e3").0), (true, true), "at once here");
    t.list().with_entry("e3", |e| {
        e.old_ids.push(std::mem::replace(&mut e.id, "new".into()));
        e.item.id = "new".into();
    });
    let mut replaced = attic.item("e3");
    replaced["Id"] = json!("new");
    replaced["MediaSources"] = json!([source("new")]);
    let listed = json!({ "Items": [attic.item("e1"), attic.item("e2"), replaced], "TotalRecordCount": 3 });
    Mock::given(path("/Shows/s/Episodes")).respond_with(ResponseTemplate::new(200).set_body_json(listed)).with_priority(1).mount(&t.server).await;
    answer(&t.server, "GET", "/Items/new", replaced).await;
    attic.set("new", Has::default());
    attic.comes_back(&t);
    until("the marks", || (attic.watched() == ["e1", "new"]).then_some(())).await;
}

/// Its download hasn't heard yet that the file has another id.
#[tokio::test]
async fn a_picked_episode_whose_file_was_replaced_is_marked() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("e3").await;
    let mut replaced = attic.item("e3");
    replaced["Id"] = json!("new");
    replaced["MediaSources"] = json!([source("new")]);
    let listed = json!({ "Items": [attic.item("e1"), replaced.clone()], "TotalRecordCount": 2 });
    Mock::given(path("/Shows/s/Episodes")).respond_with(ResponseTemplate::new(200).set_body_json(listed)).with_priority(1).mount(&t.server).await;
    Mock::given(path("/Items/e3")).respond_with(ResponseTemplate::new(404)).with_priority(1).mount(&t.server).await;
    answer(&t.server, "GET", "/Items/new", replaced).await;
    attic.set("new", Has::default());
    let done = t.app.mark_picked("s".into(), vec!["e1".into(), "e3".into()], true, 0).await.expect("marked");
    assert_eq!(done.message, "Marked 2 episodes as watched");
    assert_eq!(attic.watched(), ["e1", "new"]);

    // Up to it, too.
    attic.set("e1", Has::default());
    attic.set("new", Has::default());
    t.app.mark_episodes("s".into(), Some("e3".into()), true, 0).await.expect("marked");
    assert_eq!(attic.watched(), ["e1", "new"]);
}

/// The rest of the show goes, and what the server refused is as it is there.
#[tokio::test]
async fn an_episode_the_server_refuses_holds_up_no_other() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("e1").await;
    attic.refuses.lock().expect("lock").insert("e1".into(), 403);
    attic.goes(&t);
    t.app.set_played("s".into(), true, 0).await.expect("kept");
    assert!(t.seen("e1").0);
    attic.comes_back(&t);
    t.all_sent().await;
    assert_eq!((attic.watched(), t.seen("e1").0), (vec!["e2".to_owned(), "e3".into()], false), "a clean-up would delete it");
}

/// The page showed the last one, which isn't downloaded.
#[tokio::test]
async fn up_to_here_reaches_the_downloads_before_it() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("e1").await;
    t.app.episodes("s".into(), "s-1".into()).await.expect("episodes");
    attic.goes(&t);
    t.app.mark_episodes("s".into(), Some("e2".into()), true, 0).await.expect("kept");
    assert!(t.seen("e1").0);
}

/// A season was marked watched, with Undo still offered, and then one episode
/// of it unwatched without the server.
#[tokio::test]
async fn an_older_undo_that_ends_leaves_a_kept_mark_alone() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("e1").await;
    t.have("e2").await;
    t.app.mark_episodes("s".into(), None, true, 1).await.expect("marked");
    attic.goes(&t);
    t.app.set_played("e1".into(), false, 0).await.expect("kept");
    until("the offer is over", || t.seen("e2").0.then_some(())).await;
    assert!(!t.seen("e1").0);
    attic.comes_back(&t);
    t.all_sent().await;
    assert_eq!((attic.watched(), t.seen("e1").0), (vec!["e2".to_owned(), "e3".into()], false));
}

/// `e1` isn't downloaded, and no page showed it: only the server knows its show.
#[tokio::test]
async fn a_show_is_not_started_over_under_a_mark_that_waits() {
    for marked in ["s", "e1"] {
        let t = Test::new().await;
        let attic = Attic::new(&t).await;
        t.have("e2").await;
        attic.goes(&t);
        t.app.set_played(marked.into(), true, 0).await.expect("kept");
        attic.refuses.lock().expect("lock").insert("e1".into(), 500);
        attic.comes_back(&t);
        let again = || t.app.rewatch("s".into(), "Glasshouse".into(), None, 0);
        let refused = again().await.expect_err("it would end the rewatch").to_string();
        assert!(refused.contains("Something you marked"), "{refused}");
        attic.refuses.lock().expect("lock").clear();
        again().await.expect("the mark goes first");
        assert_eq!((attic.watched(), t.app.progress_waits()), (vec![], false));
    }
}

/// Half watched, marked by itself, and then with the others.
#[tokio::test]
async fn a_place_that_one_mark_clears_stays_gone_under_the_next() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    attic.set("e1", Has { ticks: 3_000_000_000, ..Has::default() });
    t.app.episodes("s".into(), "s-1".into()).await.expect("episodes");
    attic.goes(&t);
    t.app.set_played("e1".into(), true, 0).await.expect("kept");
    t.app.mark_season("s".into(), "s-1".into(), false, 60).await.expect("kept");
    let waits = t.app.marks_waiting()["e1"];
    assert_eq!((waits.played, waits.clears), (false, true));
    let mut item: Item = serde_json::from_value(attic.item("e1")).expect("an item");
    t.app.inner.show_kept_marks([&mut item]);
    assert_eq!((item.played(), item.resume_position_ticks()), (false, 0));
}

/// The server is back, and still names an episode that was marked watched.
#[tokio::test]
async fn play_goes_on_after_what_was_marked() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    answer(&t.server, "GET", "/Shows/NextUp", json!({ "Items": [attic.item("e2")], "TotalRecordCount": 1 })).await;
    answer(&t.server, "GET", "/Items/s", json!({ "Id": "s", "Name": "Glasshouse", "Type": "Series" })).await;
    attic.goes(&t);
    t.app.set_played("e2".into(), true, 0).await.expect("kept");
    attic.refuses.lock().expect("lock").insert("e2".into(), 500);
    attic.comes_back(&t);
    let client = t.app.inner.client().expect("signed in");
    let next = || async {
        let show = client.item("s").await.expect("the show");
        kuragari_core::play::playable(&client, show, None, |i| t.app.inner.show_kept_marks([i])).await.expect("an episode").id
    };
    assert_eq!(next().await, "e3", "not back to one before it");
    t.app.set_played("e3".into(), true, 0).await.expect("marked");
    assert_eq!(next().await, "e1");
}

/// Nothing is downloaded, and pages can't load again.
#[tokio::test]
async fn pages_that_are_open_hear_what_waits() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.app.episodes("s".into(), "s-1".into()).await.expect("episodes");
    t.have("m1").await;
    attic.goes(&t);
    let waiting = || t.app.marks_waiting().into_iter().map(|(id, w)| (id, w.played)).collect::<BTreeMap<_, _>>();
    let of = |all: &[(&str, bool)]| all.iter().map(|(id, played)| ((*id).to_owned(), *played)).collect::<BTreeMap<_, _>>();
    assert_eq!(waiting(), of(&[]));
    let done = t.app.mark_episodes("s".into(), Some("e2".into()), true, 60).await.expect("kept");
    assert_eq!(waiting(), of(&[("e1", true), ("e2", true)]));
    t.app.undo_mark(done.undo.expect("an offer"), 6).await.expect("undone");
    assert_eq!(waiting(), of(&[]));
    let done = t.app.mark_picked("s".into(), vec!["e1".into(), "e3".into()], true, 60).await.expect("kept");
    assert_eq!(waiting(), of(&[("e1", true), ("e3", true)]), "not the show, nor the one between them");
    t.app.undo_mark(done.undo.expect("an offer"), 6).await.expect("undone");
    t.app.set_played("s".into(), true, 0).await.expect("kept");
    t.app.set_played("e3".into(), false, 0).await.expect("kept");
    assert_eq!(waiting(), of(&[("e1", true), ("e2", true), ("e3", false), ("s", false), ("s-1", false)]));
    t.app.mark_episodes("s".into(), Some("e3".into()), true, 0).await.expect("kept");
    assert_eq!(waiting(), of(&[("e1", true), ("e2", true), ("e3", true), ("s", true)]), "watched again as a whole");
    t.app.set_played("e3".into(), false, 0).await.expect("kept");
    // Left halfway after the mark: its own place counts, and it stays marked.
    t.app.set_played("m1".into(), true, 0).await.expect("kept");
    let m1 = || t.app.marks_waiting().get("m1").map(|w| (w.played, w.clears));
    assert_eq!(m1(), Some((true, true)));
    t.watches_offline("m1", 100, false);
    assert_eq!(m1(), Some((true, false)));
    attic.comes_back(&t);
    until("the marks are sent", || (attic.watched() == ["e1", "e2", "m1"]).then_some(())).await;
    until("nothing waits", || waiting().is_empty().then_some(())).await;
}

/// The page of a show that is watched, with one season taken back.
#[tokio::test]
async fn one_season_unwatched_leaves_the_others_watched() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    let watched = json!({ "Played": true, "UnplayedItemCount": 0 });
    let season = |n: i32| json!({ "Id": format!("s-{n}"), "Name": format!("Season {n}"), "Type": "Season", "SeriesId": "s", "IndexNumber": n, "UserData": watched });
    answer(&t.server, "GET", "/Shows/s/Seasons", json!({ "Items": [season(1), season(2)], "TotalRecordCount": 2 })).await;
    let page = t.app.details("s".into()).await.expect("the page");
    assert_eq!(page.seasons.iter().map(|s| s.played).collect::<Vec<_>>(), [true, true]);
    attic.goes(&t);
    let waiting = || t.app.marks_waiting().into_iter().map(|(id, w)| (id, w.played)).collect::<BTreeMap<_, _>>();
    let done = t.app.mark_season("s".into(), "s-2".into(), false, 60).await.expect("kept");
    assert_eq!(waiting(), BTreeMap::from([("s".into(), false), ("s-2".into(), false)]), "nor is the show, but season 1 still is");
    t.app.undo_mark(done.undo.expect("an offer"), 6).await.expect("undone");
    assert_eq!(waiting(), BTreeMap::new());
}

/// Home may show an episode of a season that no page has read.
#[tokio::test]
async fn what_was_named_waits_without_having_been_shown() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    attic.goes(&t);
    let waiting = || t.app.marks_waiting().into_iter().map(|(id, w)| (id, w.played)).collect::<BTreeMap<_, _>>();
    let done = t.app.mark_picked("s".into(), vec!["e1".into(), "e3".into()], true, 60).await.expect("kept");
    assert_eq!(waiting(), BTreeMap::from([("e1".into(), true), ("e3".into(), true)]));
    t.app.undo_mark(done.undo.expect("an offer"), 6).await.expect("undone");
    t.app.mark_episodes("s".into(), Some("e2".into()), true, 60).await.expect("kept");
    assert_eq!(waiting(), BTreeMap::from([("e2".into(), true)]));
}

/// Against a real Jellyfin, behind a door that can be shut. Skipped unless
/// `JELLYFIN_TEST_URL` is set (`scripts/dev-jellyfin.sh`).
#[tokio::test]
async fn a_real_server_takes_what_was_marked_without_it() {
    let Some(url) = std::env::var("JELLYFIN_TEST_URL").ok().filter(|s| !s.is_empty()) else {
        eprintln!("JELLYFIN_TEST_URL not set; skipping live test");
        return;
    };
    let shut = Arc::new(AtomicBool::new(false));
    let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = format!("http://{}", door.local_addr().expect("an address"));
    let (closed, host) = (shut.clone(), url.trim_start_matches("http://").trim_end_matches('/').to_owned());
    tokio::spawn(async move {
        while let Ok((mut from, _)) = door.accept().await {
            let (closed, host) = (closed.clone(), host.clone());
            tokio::spawn(async move {
                if closed.load(Ordering::SeqCst) {
                    return;
                }
                let mut to = tokio::net::TcpStream::connect(host).await.expect("Jellyfin");
                let gone = async {
                    while !closed.load(Ordering::SeqCst) {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                };
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut from, &mut to) => {}
                    () = gone => {}
                }
            });
        }
    });

    let (store, secrets) = fresh();
    let dir = tempfile::tempdir().expect("folder");
    let (app, _phone) = start(&store, &secrets, dir.path());
    app.sign_in(address, "demo".into(), "demo".into()).await.expect("sign in");
    app.transfers_found(Vec::new());
    let device = jellyfin::DeviceInfo { client: "kuragari-tests".into(), version: "0.1.0".into(), device: "tv".into(), device_id: "kuragari-it-marks-tv".into() };
    let tv = jellyfin::Client::new(&url, device).expect("client");
    tv.authenticate_by_name("demo", "demo").await.expect("sign in");
    let of = |kind| jellyfin::ItemsQuery::new().recursive(true).types([kind]);
    let film = tv.items(&of(jellyfin::ItemKind::Movie)).await.expect("films").items.remove(0);
    let show = tv.items(&of(jellyfin::ItemKind::Series)).await.expect("shows").items.remove(0);
    let episodes = tv.episodes(&show.id, None).await.expect("episodes");
    for id in episodes.iter().map(|e| &e.id).chain([&film.id]) {
        tv.mark_unplayed(id).await.expect("fresh");
    }

    let state = async |id: &str| {
        let u = tv.item(id).await.expect("item").user_data.expect("user data");
        (u.played, u.play_count, u.last_played_date.as_deref().and_then(kuragari_core::dates::unix))
    };
    let sent = async || {
        let end = Instant::now() + Duration::from_secs(20);
        while app.progress_waits() {
            assert!(Instant::now() < end, "never sent");
            app.wake_downloads();
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    };

    let shut_it = async || {
        shut.store(true, Ordering::SeqCst);
        // What is still open closes.
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    shut_it().await;
    let at = store::unix_now();
    assert!(!app.set_played(film.id.clone(), true, 0).await.expect("kept").message.is_empty());
    app.mark_episodes(show.id.clone(), None, true, 0).await.expect("kept");
    assert_eq!(state(&film.id).await, (false, 0, None));
    tokio::time::sleep(Duration::from_secs(3)).await;
    shut.store(false, Ordering::SeqCst);
    sent().await;
    for id in episodes.iter().map(|e| &e.id).chain([&film.id]) {
        let (played, plays, last) = state(id).await;
        assert_eq!((played, plays), (true, 1));
        assert!(last.is_some_and(|last| (at..at + 2).contains(&last)), "when it was marked, not when it was sent: {last:?}, {at}");
    }

    // Back to unwatched, which keeps that it was played.
    shut_it().await;
    app.mark_episodes(show.id.clone(), None, false, 0).await.expect("kept");
    app.set_played(film.id.clone(), false, 0).await.expect("kept");
    shut.store(false, Ordering::SeqCst);
    sent().await;
    for id in episodes.iter().map(|e| &e.id).chain([&film.id]) {
        let (played, plays, last) = state(id).await;
        assert_eq!((played, plays, last.is_some()), (false, 1, true));
        tv.mark_unplayed(id).await.expect("as before");
    }
}

/// Marks `m1` as watched, and says how long that took.
async fn time_to_keep(t: &Test) -> Duration {
    let tapped = Instant::now();
    let done = t.app.set_played("m1".into(), true, 5).await.expect("kept");
    assert!(done.undo.is_some() && done.message.ends_with("It's sent once your server is back"), "{}", done.message);
    assert!(t.seen("m1").0);
    tapped.elapsed()
}

#[tokio::test]
async fn a_mark_doesnt_wait_long_for_a_server_that_hangs() {
    let t = Test::new().await;
    t.have("m1").await;
    t.falls_silent().await;
    let took = time_to_keep(&t).await;
    assert!(took < Duration::from_millis(5500), "{took:?}");
    let took = time_to_keep(&t).await;
    assert!(took < Duration::from_millis(500), "one waits already: {took:?}");
}

#[tokio::test]
async fn a_mark_waits_less_for_a_server_that_was_silent_before() {
    let t = Test::new().await;
    t.have("m1").await;
    t.falls_silent().await;
    let _ = t.app.play("m1".into(), false).await;
    let took = time_to_keep(&t).await;
    assert!(took < Duration::from_millis(2500), "{took:?}");
}

#[tokio::test]
async fn a_slow_server_still_gets_the_mark_at_once() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("m1").await;
    let slow = ResponseTemplate::new(200).set_body_json(json!({ "Id": "srv", "Version": "10.10.0" })).set_delay(Duration::from_millis(2500));
    Mock::given(path("/System/Info/Public")).respond_with(slow).with_priority(1).mount(&t.server).await;
    let done = t.app.set_played("m1".into(), true, 5).await.expect("marked");
    assert_eq!((done.message.as_str(), attic.watched()), ("Marked Meridian as watched", vec!["m1".to_string()]));
}

/// In the small window, a download tells every second where it is.
#[tokio::test]
async fn marks_stay_on_the_pages_while_it_plays() {
    let t = Test::new().await;
    let attic = Attic::new(&t).await;
    t.have("e1").await;
    attic.goes(&t);
    let playback = t.app.play("e1".into(), true).await.expect("plays");
    playback.clone().report(5.0, 600.0, false, None, None);
    for played in [true, false, true] {
        t.app.set_played("e1".into(), played, 0).await.expect("kept");
        playback.clone().report(6.0, 600.0, false, None, None);
        assert_eq!(t.app.marks_waiting().get("e1").map(|w| w.played), Some(played));
        assert_eq!(t.seen("e1").0, played);
    }
}

/// The app makes a mark only once the player has closed: that mustn't take as
/// long as each request to a server that says nothing.
#[tokio::test]
async fn a_mark_right_after_the_player_waits_for_no_silent_server() {
    for (known_away, started) in [(true, false), (false, false), (false, true)] {
        let t = Test::new().await;
        t.have("e1").await;
        if !started {
            t.falls_silent().await;
        }
        let playback = t.app.play("e1".into(), true).await.expect("plays");
        if started {
            playback.clone().report(1.0, 600.0, false, None, None);
            let told = || t.list().with_entry("e1", |e| !e.pending_sync) == Some(true);
            until("the start is told", || told().then_some(())).await;
            t.falls_silent().await;
        }
        playback.clone().report(5.0, 600.0, false, None, None);
        // Jumped to the beginning.
        playback.clone().report(0.0, 600.0, false, None, None);
        if known_away {
            t.app.inner.downloads.get().expect("started").shelf.set_server(kuragari_core::downloads::Server::Away);
        }
        let closed = std::time::Instant::now();
        assert!(!playback.stop(0.0, 600.0).await.expect("kept here"));
        // With the two seconds a mark itself gives a silent server.
        let limit = Duration::from_secs(if known_away { 5 } else { 9 });
        assert!(closed.elapsed() < limit, "{known_away} {started}: {:?}", closed.elapsed());
        for played in [true, false] {
            t.app.set_played("e1".into(), played, 0).await.expect("kept");
            assert_eq!(t.seen("e1").0, played);
        }
        assert!(closed.elapsed() < limit, "{known_away} {started}: {:?}", closed.elapsed());
    }
}
