//! An anime that Simkl has in one piece and AniList in three parts, from its
//! card to its page. Reading it is the longest chain of loads inside each
//! other, so it runs on half the stack a thread has: one that is too small
//! ends the app. A process has one tracker, so it is this test program again,
//! running [`one_start`].

use super::*;
use crate::{Tracking, TrackingListener};

const JELLYFIN: &str = "KURAGARI_TEST_PARTS_JELLYFIN";
const STACK: &str = "1048576";

pub(super) struct Quiet;

impl TrackingListener for Quiet {
    fn rating_offered(&self, _: Option<crate::RatingOffer>) {}
    fn changed(&self, _: Tracking) {}
    fn said(&self, _: String, _: bool, _: Option<crate::MessageGroup>, _: Option<crate::MessageAbout>, _: Option<crate::ToldOf>) {}
    fn sends_watched(&self, _: String, _: Arc<crate::WatchedOffer>) {}
    fn show_page(&self, _: String) {}
    fn standings_changed(&self) {}
    fn lists_changed(&self) {}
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
    kuragari_core::tracking::restored(std::time::Duration::from_secs(20)).await;
    let page = app.found_page("sk:anime:70".into()).await.unwrap();
    assert_eq!(page.main.entry, "al:2");
    assert!(page.note.ends_with("This is the one you're at."), "{}", page.note);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_anime_in_parts_opens_without_using_up_the_stack() {
    let (jellyfin, simkl, anilist) = (server().await, MockServer::start().await, MockServer::start().await);
    answer(&jellyfin, "GET", "/Items", json!({ "Items": [], "TotalRecordCount": 0 })).await;
    for id in 1..=3 {
        let next = json!({ "type": "ANIME", "id": id + 1, "format": "TV", "episodes": 12, "title": { "userPreferred": "Later" } });
        let edges = if id < 3 { json!([{ "relationType": "SEQUEL", "node": next }]) } else { json!([]) };
        let media = json!({ "id": id, "format": "TV", "episodes": 12, "title": { "userPreferred": "Part" }, "relations": { "edges": edges } });
        Mock::given(method("POST"))
            .and(body_partial_json(json!({ "variables": { "id": id } })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "Media": media } })))
            .mount(&anilist)
            .await;
    }
    answer(&simkl, "GET", "/anime/70", json!({ "title": "Whole", "ids": { "simkl": 70, "anilist": "1" }, "anime_type": "tv", "total_episodes": 36 })).await;
    let episodes: Vec<_> = (1..=14).map(|n| json!({ "number": n, "watched": true })).collect();
    let watched = json!([{ "result": true, "list": "watching", "simkl": 70, "episodes_watched": 14, "seasons": [{ "number": 1, "episodes": episodes }] }]);
    Mock::given(path("/sync/watched")).respond_with(ResponseTemplate::new(200).set_body_json(watched)).mount(&simkl).await;

    let mut test = std::process::Command::new(std::env::current_exe().unwrap());
    test.args(["tests::in_parts::one_start", "--exact", "--nocapture"])
        .env(JELLYFIN, jellyfin.uri())
        .env("KURAGARI_ANILIST_API", anilist.uri())
        .env("KURAGARI_SIMKL_API", simkl.uri())
        .env("RUST_MIN_STACK", STACK)
        // Nothing here needs the internet.
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("https_proxy", "http://127.0.0.1:9");
    let out = tokio::task::spawn_blocking(move || test.output()).await.unwrap().unwrap();
    let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
}
