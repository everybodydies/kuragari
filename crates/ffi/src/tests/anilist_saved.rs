//! My list from an AniList of our own, over two starts of the app. A process
//! has one tracker, so each start is this test program again, running
//! [`one_start`].

use std::sync::mpsc;
use std::time::Duration;

use store::secrets::Secrets;
use wiremock::matchers::method;

use super::*;
use crate::{Tracking, TrackingListener};

const START: &str = "KURAGARI_TEST_START";
const DIR: &str = "KURAGARI_TEST_DIR";
const JELLYFIN: &str = "KURAGARI_TEST_JELLYFIN";
const NAME: &str = "tests::anilist_saved::one_start";

struct Lists(mpsc::Sender<()>);

impl TrackingListener for Lists {
    fn rating_offered(&self, _: Option<crate::RatingOffer>) {}
    fn changed(&self, _: Tracking) {}
    fn said(&self, _: String, _: bool, _: Option<crate::MessageGroup>, _: Option<crate::MessageAbout>, _: Option<crate::ToldOf>) {}
    fn sends_watched(&self, _: String, _: Arc<crate::WatchedOffer>) {}
    fn show_page(&self, _: String) {}
    fn standings_changed(&self) {}
    fn lists_changed(&self) {
        let _ = self.0.send(());
    }
}

fn titles(app: &Kuragari) -> Option<Vec<String>> {
    let list = app.my_list(None)?;
    Some(list.in_library.into_iter().chain(list.missing).map(|c| c.card.title).collect())
}

/// Does nothing unless the test below runs it.
#[tokio::test(flavor = "multi_thread")]
async fn one_start() {
    let Ok(start) = std::env::var(START) else { return };
    let dir = std::path::PathBuf::from(std::env::var(DIR).unwrap());
    let secrets = Secrets::in_memory();
    secrets.set("anilist.token", if start == "other account" { "theirs" } else { "mine" }).unwrap();
    let store = Store::open(dir.join("kuragari.db")).unwrap();
    let app = Kuragari::with(store, secrets, dir, "test phone".into(), "this iPhone".into(), "0.1.0".into()).unwrap();
    app.sign_in(std::env::var(JELLYFIN).unwrap(), "demo".into(), "demo".into()).await.unwrap();
    let (tell, changed) = mpsc::channel();
    app.start_tracking(Arc::new(Lists(tell))).unwrap();

    let opening = tokio::spawn({
        let app = app.clone();
        async move { app.open_my_list(true).await }
    });
    if start == "again" || start == "down" {
        tokio::task::spawn_blocking(move || changed.recv_timeout(Duration::from_secs(20))).await.unwrap().expect("the saved list");
        assert_eq!(titles(&app), Some(vec!["Saved".into()]));
    }
    if start == "other account" {
        tokio::time::sleep(Duration::from_millis(800)).await;
        assert_eq!(titles(&app), None, "another account's list");
    }
    opening.await.unwrap().unwrap();
    let after = if start == "first" || start == "down" { "Saved" } else { "New" };
    assert_eq!(titles(&app), Some(vec![after.into()]));
    if start == "down" {
        let list = app.my_list(None).unwrap();
        assert!(list.gone || list.note.contains("Couldn't refresh your AniList titles. They are from before."), "{}", list.note);
    }
}

/// An AniList whose viewer has `title` on the list, after `wait`.
async fn anilist(title: &str, wait: Duration) -> MockServer {
    let server = MockServer::builder().start().await;
    let title = title.to_owned();
    let answer = move |req: &wiremock::Request| {
        let body: Value = req.body_json().unwrap();
        let data = if body["query"].as_str().unwrap().contains("Viewer") {
            json!({ "Viewer": { "id": 1, "name": "me" } })
        } else {
            let media = json!({ "id": 5, "type": "ANIME", "status": "FINISHED", "title": { "userPreferred": title } });
            let entry = json!({ "id": 9, "mediaId": 5, "status": "CURRENT", "progress": 3, "score": 0, "media": media });
            json!({ "MediaListCollection": { "lists": [{ "entries": [entry] }] } })
        };
        ResponseTemplate::new(200).set_body_json(json!({ "data": data })).set_delay(wait)
    };
    Mock::given(method("POST")).respond_with(answer).mount(&server).await;
    server
}

async fn run(start: &str, dir: &std::path::Path, jellyfin: &MockServer, anilist: &str) {
    let mut test = std::process::Command::new(std::env::current_exe().unwrap());
    test.args([NAME, "--exact", "--nocapture"])
        .env(START, start)
        .env(DIR, dir)
        .env(JELLYFIN, jellyfin.uri())
        .env("KURAGARI_ANILIST_API", anilist)
        // Nothing here needs the internet.
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("https_proxy", "http://127.0.0.1:9");
    let out = tokio::task::spawn_blocking(move || test.output()).await.unwrap().unwrap();
    let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && said.contains("1 passed"), "{start}: {said}");
}

#[tokio::test(flavor = "multi_thread")]
async fn my_list_shows_as_last_known_until_anilist_answers() {
    let jellyfin = server().await;
    answer(&jellyfin, "GET", "/Items", json!({ "Items": [], "TotalRecordCount": 0 })).await;
    let dir = tempfile::tempdir().unwrap();
    let before = anilist("Saved", Duration::ZERO).await;
    run("first", dir.path(), &jellyfin, &before.uri()).await;

    // Out of reach: what was saved stays, and the page says so.
    run("down", dir.path(), &jellyfin, "http://127.0.0.1:9").await;

    let slow = anilist("New", Duration::from_secs(2)).await;
    run("again", dir.path(), &jellyfin, &slow.uri()).await;
    run("other account", dir.path(), &jellyfin, &slow.uri()).await;
}
