//! Marks and their Undo while a show is watched again. What needs a tracker
//! runs in a process of its own, as in `marks_sent`.

use std::collections::BTreeSet;
use std::sync::Mutex;

use jellyfin::{Item, ItemKind};
use kuragari_core::tracking::Host as _;
use wiremock::Request;

use super::in_parts::Quiet;
use super::marks_sent::Library;
use super::*;

const JELLYFIN: &str = "KURAGARI_TEST_UNDO_JELLYFIN";

async fn with_library(watched: &[&str]) -> (MockServer, Library) {
    let jellyfin = server().await;
    let library = Library(Arc::new(Mutex::new(ids(watched))));
    let answers = library.clone();
    Mock::given(wiremock::matchers::any()).respond_with(move |r: &Request| answers.answer(r)).with_priority(8).mount(&jellyfin).await;
    (jellyfin, library)
}

fn ids(of: &[&str]) -> BTreeSet<String> {
    of.iter().map(|id| (*id).to_owned()).collect()
}

/// Does nothing unless the test below runs it.
#[tokio::test(flavor = "multi_thread")]
async fn one_start() {
    let Ok(server) = std::env::var(JELLYFIN) else { return };
    let (store, secrets) = fresh();
    secrets.set("anilist.token", "a.b.c").unwrap();
    let app = launch(&store, &secrets);
    app.sign_in(server, "demo".into(), "demo".into()).await.unwrap();
    app.start_tracking(Arc::new(Quiet)).unwrap();
    let begun = app.rewatch("show".into(), "Meridian".into(), None, 60).await.unwrap().undo.expect("an offer");
    // Whether watching it now counts for the rewatch.
    let counts = |id: &str| {
        let episode = Item { id: id.into(), kind: ItemKind::Episode, series_id: Some("show".into()), ..Default::default() };
        app.inner.would_finish(&[episode])[0].is_some()
    };
    let undo = async |offer| assert!(!app.undo_mark(offer, 6).await.unwrap().error);
    assert!(counts("e1"));

    let queued = || store.pending(99).unwrap().len();
    let offer = app.set_played("e1".into(), true, 6).await.unwrap().undo.expect("an offer");
    assert_eq!(queued(), 1);
    assert!(!counts("e1"), "it was seen by the mark");
    undo(offer).await;
    assert_eq!(app.details("show".into()).await.unwrap().rewatch_label, "Rewatching");
    assert!(counts("e1"), "it is still to be seen");

    // Two messages stand there, and the older is undone first.
    let first = app.set_played("e1".into(), true, 6).await.unwrap().undo.expect("an offer");
    let second = app.mark_picked("show".into(), vec!["e2".into()], true, 6).await.unwrap().undo.expect("an offer");
    undo(first).await;
    assert!(counts("e1") && !counts("e2"));
    undo(second).await;
    assert!(counts("e1") && counts("e2"), "each brings back only its own");

    // Undone, what was marked in it is told to nobody.
    app.set_played("e1".into(), true, 6).await.unwrap();
    assert_eq!(queued(), 1);
    undo(begun).await;
    assert_eq!(queued(), 0);

    // What was marked before it is.
    app.set_played("e1".into(), false, 0).await.unwrap();
    app.set_played("e1".into(), true, 6).await.unwrap();
    assert_eq!(queued(), 1);
    let begun = app.rewatch("show".into(), "Meridian".into(), None, 60).await.unwrap().undo.expect("an offer");
    undo(begun).await;
    assert_eq!(queued(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_undone_mark_is_still_to_be_seen() {
    let (jellyfin, _) = with_library(&["e1", "e2", "e3"]).await;
    let anilist = MockServer::start().await;
    answer(&anilist, "POST", "/", json!({ "data": { "Viewer": { "id": 1, "name": "me" } } })).await;
    let mut test = std::process::Command::new(std::env::current_exe().unwrap());
    test.args(["tests::undo_in_rewatch::one_start", "--exact", "--nocapture"])
        .env(JELLYFIN, jellyfin.uri())
        .env("KURAGARI_ANILIST_API", anilist.uri())
        // Nothing else is reached.
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("https_proxy", "http://127.0.0.1:9");
    let out = tokio::task::spawn_blocking(move || test.output()).await.unwrap().unwrap();
    let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
}

/// No service is connected, so nobody looks up what the mark is about.
#[tokio::test]
async fn undo_of_the_last_one_brings_the_rewatch_back() {
    let (jellyfin, _) = with_library(&["e1", "e2"]).await;
    let (store, secrets) = fresh();
    let rewatch = json!({ "started": store::unix_now() - 3600, "episodes": ["e1", "e2", "e3"], "season_ids": ["s1", "s1", "s1"], "seen": ["e1", "e2"] });
    store.set("rewatches", &json!({ "u1/show": rewatch })).unwrap();
    let app = launch(&store, &secrets);
    app.sign_in(jellyfin.uri(), "demo".into(), "demo".into()).await.unwrap();
    let label = async || app.details("show".into()).await.unwrap().rewatch_label;
    assert_eq!(label().await, "Rewatching · 2 of 3");
    let offer = app.set_played("e3".into(), true, 6).await.unwrap().undo.expect("an offer");
    assert_eq!(label().await, "", "nothing is left of it");
    assert!(!app.undo_mark(offer, 6).await.unwrap().error);
    assert_eq!(label().await, "Rewatching · 2 of 3");
}

/// `e3` came out since the page loaded.
#[tokio::test]
async fn undo_of_a_rewatch_leaves_a_new_episode_unwatched() {
    let (jellyfin, library) = with_library(&["e1", "e2"]).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    app.sign_in(jellyfin.uri(), "demo".into(), "demo".into()).await.unwrap();
    let offer = app.rewatch("show".into(), "Meridian".into(), None, 6).await.unwrap().undo.expect("an offer");
    assert_eq!(*library.0.lock().unwrap(), ids(&[]));
    assert!(!app.undo_mark(offer, 6).await.unwrap().error);
    assert_eq!(*library.0.lock().unwrap(), ids(&["e1", "e2"]));

    // What was marked in it can't bring it back.
    let offer = app.rewatch("show".into(), "Meridian".into(), None, 6).await.unwrap().undo.expect("an offer");
    let [old, new] = ["e1", "e3"].map(|id| app.set_played(id.into(), true, 6));
    let [old, new] = [old.await, new.await].map(|done| done.unwrap().undo.expect("an offer"));
    assert!(!app.undo_mark(offer, 6).await.unwrap().error);
    assert!(!app.can_undo(old));
    assert!(app.can_undo(new), "that one stays marked");
}
