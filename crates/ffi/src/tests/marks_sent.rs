//! Marking by hand and Undo, up to what Jellyfin, Simkl and AniList end up
//! with. A process has one tracker, so it is this test program again, running
//! [`one_start`].

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use wiremock::Request;

use super::in_parts::Quiet;
use super::*;

const JELLYFIN: &str = "KURAGARI_TEST_MARKS_JELLYFIN";

/// A Jellyfin that remembers what is watched, by id.
#[derive(Clone)]
pub(super) struct Library(pub(super) Arc<Mutex<BTreeSet<String>>>);

impl Library {
    fn item(&self, id: &str) -> Value {
        let played = self.0.lock().unwrap().contains(id);
        let mut item = match id {
            "show" => json!({ "Type": "Series", "Name": "Meridian", "ProviderIds": { "AniList": "101", "Tvdb": "77" } }),
            "s1" => json!({ "Type": "Season", "Name": "Season 1", "SeriesId": "show", "SeriesName": "Meridian", "IndexNumber": 1 }),
            film if film.starts_with('m') => {
                json!({ "Type": "Movie", "Name": film, "LocationType": "FileSystem", "ProviderIds": { "Tmdb": film[1..] } })
            }
            episode => json!({
                "Type": "Episode", "Name": episode, "LocationType": "FileSystem", "SeriesId": "show", "SeriesName": "Meridian",
                "SeasonId": "s1", "SeasonName": "Season 1", "ParentIndexNumber": 1, "IndexNumber": episode[1..].parse::<i32>().unwrap()
            }),
        };
        item["Id"] = id.into();
        item["UserData"] = json!({ "Played": played, "PlaybackPositionTicks": 0, "Key": id });
        item
    }

    pub(super) fn answer(&self, asked: &Request) -> ResponseTemplate {
        let at: Vec<&str> = asked.url.path().trim_matches('/').split('/').collect();
        let list = |ids: &[&str]| {
            let items: Vec<_> = ids.iter().map(|id| self.item(id)).collect();
            json!({ "TotalRecordCount": items.len(), "StartIndex": 0, "Items": items })
        };
        let set = |id: &str, played: bool| {
            let mut watched = self.0.lock().unwrap();
            if played { watched.insert(id.to_owned()) } else { watched.remove(id) };
            json!({ "Played": played })
        };
        let body = match (asked.method.as_str(), &at[..]) {
            ("POST", ["UserPlayedItems", id]) => set(id, true),
            ("DELETE", ["UserPlayedItems", id]) => set(id, false),
            ("POST", ["UserItems", id, "UserData"]) => match asked.body_json::<Value>().unwrap()["Played"].as_bool() {
                Some(played) => set(id, played),
                None => json!({}),
            },
            ("GET", ["Shows", "show", "Seasons"]) => list(&["s1"]),
            ("GET", ["Shows", "show", "Episodes"]) => list(&["e1", "e2", "e3"]),
            // What is watched, for the look for what was watched elsewhere.
            ("GET", ["Items"]) => {
                let watched: Vec<String> = self.0.lock().unwrap().iter().cloned().collect();
                list(&watched.iter().map(String::as_str).collect::<Vec<_>>())
            }
            ("GET", ["Items", id]) => self.item(id),
            _ => return ResponseTemplate::new(404),
        };
        ResponseTemplate::new(200).set_body_json(body)
    }
}

/// The titles that wait to be sent.
fn waiting(store: &Store) -> BTreeSet<String> {
    store.pending(99).unwrap().iter().map(|p| p.payload["item_id"].as_str().unwrap().to_owned()).collect()
}

/// Does nothing unless the test below runs it.
#[tokio::test(flavor = "multi_thread")]
async fn one_start() {
    let Ok(server) = std::env::var(JELLYFIN) else { return };
    let (store, secrets) = fresh();
    secrets.set("simkl.token", "token").unwrap();
    secrets.set("anilist.token", "a.b.c").unwrap();
    store.set("simkl.client_id", &"cid").unwrap();
    let app = launch(&store, &secrets);
    app.sign_in(server, "demo".into(), "demo".into()).await.unwrap();
    app.start_tracking(Arc::new(Quiet)).unwrap();
    let ids = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<BTreeSet<_>>();
    let mark = async |played| {
        let done = app.mark_episodes("show".into(), None, played, 2).await.unwrap();
        assert!(!done.error, "{}", done.message);
        done.undo.expect("an offer")
    };
    let undo = async |offer| assert!(!app.undo_mark(offer, 2).await.unwrap().error);

    // Marked and taken back: nobody hears of it.
    let offer = mark(true).await;
    assert_eq!(waiting(&store), ids(&["e2", "e3"]), "only those it made watched");
    undo(offer).await;
    assert_eq!(waiting(&store), ids(&[]));

    // Marked, unmarked, and that is taken back: they are told after all.
    mark(true).await;
    let offer = mark(false).await;
    assert_eq!(waiting(&store), ids(&[]));
    undo(offer).await;
    assert_eq!(waiting(&store), ids(&["e2", "e3"]));

    // One title each, and one that is unmarked again.
    for (id, played) in [("m1", true), ("m2", true), ("m2", false)] {
        app.set_played(id.into(), played, 0).await.unwrap();
    }
    assert_eq!(waiting(&store), ids(&["e2", "e3", "m1"]));
    // Undone, the services don't hear of it.
    let offer = app.set_played("m2".into(), true, 2).await.unwrap().undo.expect("an offer");
    assert_eq!(waiting(&store), ids(&["e2", "e3", "m1", "m2"]));
    undo(offer).await;
    assert_eq!(waiting(&store), ids(&["e2", "e3", "m1"]));

    let end = Instant::now() + Duration::from_secs(40);
    while store.pending_count().unwrap() > 0 {
        assert!(Instant::now() < end, "still waiting: {:?}", store.pending(99).unwrap());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn marks_reach_each_service_once_and_undone_ones_dont() {
    let (jellyfin, simkl, anilist) = (server().await, MockServer::start().await, MockServer::start().await);
    let library = Library(Arc::new(Mutex::new(["e1".to_owned()].into())));
    let answers = library.clone();
    Mock::given(wiremock::matchers::any()).respond_with(move |r: &Request| answers.answer(r)).with_priority(8).mount(&jellyfin).await;
    answer(&simkl, "POST", "/sync/history", json!({ "added": { "movies": 1, "shows": 1, "episodes": 2 }, "not_found": {} })).await;
    let entry = |r: &Request| {
        let body: Value = r.body_json().unwrap();
        let query = body["query"].as_str().unwrap();
        let data = if query.contains("Viewer") {
            json!({ "Viewer": { "id": 1, "name": "me" } })
        } else if query.contains("SaveMediaListEntry") {
            json!({ "SaveMediaListEntry": { "id": 9, "mediaId": 101, "status": "COMPLETED", "progress": 3 } })
        } else {
            json!({ "Media": { "id": 101, "type": "ANIME", "episodes": 3, "format": "TV", "title": { "userPreferred": "Meridian" }, "mediaListEntry": null } })
        };
        ResponseTemplate::new(200).set_body_json(json!({ "data": data }))
    };
    Mock::given(method("POST")).respond_with(entry).mount(&anilist).await;

    let mut test = std::process::Command::new(std::env::current_exe().unwrap());
    test.args(["tests::marks_sent::one_start", "--exact", "--nocapture"])
        .env(JELLYFIN, jellyfin.uri())
        .env("KURAGARI_ANILIST_API", anilist.uri())
        .env("KURAGARI_SIMKL_API", simkl.uri())
        // Nothing here needs the internet.
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("https_proxy", "http://127.0.0.1:9");
    let out = tokio::task::spawn_blocking(move || test.output()).await.unwrap().unwrap();
    let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && said.contains("1 passed"), "{said}");

    assert_eq!(*library.0.lock().unwrap(), ["e1", "e2", "e3", "m1"].map(str::to_owned).into());

    let history = posted(&simkl, "/sync/history").await;
    let all = |kind: &str| history.iter().flat_map(|h| h[kind].as_array().cloned().unwrap_or_default()).collect::<Vec<_>>();
    assert_eq!(all("movies").iter().map(|m| m["title"].clone()).collect::<Vec<_>>(), ["m1"]);
    let seasons = all("shows").into_iter().flat_map(|s| s["seasons"].as_array().cloned().unwrap_or_default());
    let mut episodes: Vec<_> = seasons.flat_map(|s| s["episodes"].as_array().cloned().unwrap_or_default()).map(|e| e["number"].clone()).collect();
    episodes.sort_by_key(Value::as_i64);
    assert_eq!(episodes, [2, 3], "{history:?}");

    let saved: Vec<_> = posted(&anilist, "/").await.into_iter().filter(|b| b["query"].as_str().unwrap().contains("SaveMediaListEntry")).collect();
    assert_eq!(saved.iter().map(|b| (b["variables"]["mediaId"].clone(), b["variables"]["progress"].clone())).collect::<Vec<_>>(), [(101.into(), 3.into())]);
}
