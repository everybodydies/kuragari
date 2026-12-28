//! An anime that Simkl has in one piece and AniList in three parts, from its
//! card to its page. Reading it is the longest chain of loads inside each
//! other, so it runs on half the stack a thread has: one that is too small
//! ends the app. A process has one tracker, so it is this test program again,
//! running [`one_start`].

use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::app::{App, Paths};

const JELLYFIN: &str = "KURAGARI_TEST_JELLYFIN";
const STACK: usize = 1024 * 1024;

fn answer(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

/// Does nothing unless the test below runs it.
#[test]
fn one_start() {
    let Ok(server) = std::env::var(JELLYFIN) else { return };
    crate::test_secrets();
    store::secrets::set(crate::tracking::SIMKL_TOKEN, "token").unwrap();
    store::secrets::set(crate::tracking::ANILIST_TOKEN, "a.b.c").unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_stack_size(STACK).enable_all().build().unwrap();
    let dir = std::env::temp_dir().join(format!("kuragari-parts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let paths = Paths { data_dir: dir.clone(), cache_dir: dir.clone() };
    let app = App::new(slint::Weak::default(), rt.handle().clone(), store::Store::open_in_memory().unwrap(), paths, "test".into());
    let session = jellyfin::Session { access_token: "t".into(), user_id: "u".into(), user_name: "demo".into(), server_id: "s".into() };
    app.set_jf(Some(jellyfin::Client::new(&server, app.device_info()).unwrap().with_session(session)));
    app.store.set("simkl.client_id", &"cid").unwrap();
    crate::tracking::start(&app, "1.0.0");
    rt.block_on(crate::tracking::restored(Duration::from_secs(20)));
    let app2 = app.clone();
    // As `start` reads it.
    let load = noting(async move { read(&app2, Key::Simkl(Catalog::Anime, 70), AnimeOn::TOGETHER, false).await });
    let (opens, _) = rt.block_on(rt.spawn(async move { load.await })).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let Ok(Opens::AniList(id, Some(_), Some((from, note)))) = opens else { panic!("it isn't AniList's page") };
    assert_eq!((id, from), (2, (Catalog::Anime, 70)));
    assert!(note.ends_with("This is the one you're at."), "{note}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_anime_in_parts_opens_without_using_up_the_stack() {
    let [anilist, simkl, jellyfin] = [MockServer::start().await, MockServer::start().await, MockServer::start().await];
    for id in 1..=3 {
        let next = json!({ "type": "ANIME", "id": id + 1, "format": "TV", "episodes": 12, "title": { "userPreferred": "Later" } });
        let edges = if id < 3 { json!([{ "relationType": "SEQUEL", "node": next }]) } else { json!([]) };
        let media = json!({ "id": id, "format": "TV", "episodes": 12, "title": { "userPreferred": "Part" }, "relations": { "edges": edges } });
        let asked = body_partial_json(json!({ "variables": { "id": id } }));
        Mock::given(method("POST")).and(asked).respond_with(answer(json!({ "data": { "Media": media } }))).mount(&anilist).await;
    }
    let page = json!({ "title": "Whole", "ids": { "simkl": 70, "anilist": "1" }, "anime_type": "tv", "total_episodes": 36 });
    Mock::given(path("/anime/70")).respond_with(answer(page)).mount(&simkl).await;
    let episodes: Vec<_> = (1..=14).map(|n| json!({ "number": n, "watched": true })).collect();
    let watched = json!([{ "result": true, "list": "watching", "simkl": 70, "episodes_watched": 14, "seasons": [{ "number": 1, "episodes": episodes }] }]);
    Mock::given(path("/sync/watched")).respond_with(answer(watched)).mount(&simkl).await;
    Mock::given(path("/Items")).respond_with(answer(json!({ "Items": [], "TotalRecordCount": 0 }))).mount(&jellyfin).await;

    let mut test = std::process::Command::new(std::env::current_exe().unwrap());
    test.args(["titles::in_parts::one_start", "--exact", "--nocapture"])
        .env(JELLYFIN, jellyfin.uri())
        .env("KURAGARI_ANILIST_API", anilist.uri())
        .env("KURAGARI_SIMKL_API", simkl.uri())
        // Nothing here needs the internet.
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("https_proxy", "http://127.0.0.1:9");
    let out = tokio::task::spawn_blocking(move || test.output()).await.unwrap().unwrap();
    let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
}
