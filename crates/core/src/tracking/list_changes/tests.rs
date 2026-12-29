use serde_json::{Value, json};
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::list_entry::{DROPPED, PAUSED, PLANNING, WATCHING, form_of};

/// 2026-12-20, at noon in UTC.
const THEN: i64 = 1_797_768_000;

fn form(status: i32, progress: u32) -> Form {
    Form { status, progress: progress.to_string(), ..form_of(None) }
}

fn change(was: Form, now: Option<Form>) -> ListChange {
    ListChange { was, now, unread: true, at: THEN }
}

fn show(simkl: u64) -> ListTitle {
    let ids = Ids { tvdb: Some(77), ..Ids::default() };
    ListTitle::Simkl { catalog: simkl::Catalog::Tv, title: SimklTitleRef { simkl, film: false, seasons: Seasons::All, ids } }
}

fn queue(store: &store::Store, title: ListTitle, change: ListChange) {
    let job = ListJob { item_id: title.page_id(), label: "Frieren".into(), change, title };
    store.enqueue_replacing(job.title.service().as_str(), &job.title.key(), &job).unwrap();
}

/// Both services at one address, signed in to.
async fn services() -> (MockServer, Tracker, store::Store) {
    let srv = MockServer::start().await;
    let t = Tracker::new(srv.uri(), srv.uri(), mal::Hosts::at(&srv.uri()));
    t.set_simkl(Some(t.simkl_client("cid", simkl::Grant::legacy("tok"))));
    t.set_anilist(Some(t.anilist_client("a.b.c")));
    (srv, t, store::Store::open_in_memory().unwrap())
}

/// AniList has this entry of 12 episodes, and takes changes to it.
async fn anilist_has(srv: &MockServer, entry: Value) {
    let ok = |data: Value| ResponseTemplate::new(200).set_body_json(json!({ "data": data }));
    let media = json!({ "Media": { "id": 7, "episodes": 12, "format": "TV", "title": { "romaji": "Frieren" }, "mediaListEntry": entry } });
    Mock::given(body_string_contains("Media(id")).respond_with(ok(media)).mount(srv).await;
    let saved = json!({ "SaveMediaListEntry": { "id": 9, "mediaId": 7, "status": "PAUSED", "progress": 6 } });
    Mock::given(body_string_contains("SaveMediaListEntry")).respond_with(ok(saved)).mount(srv).await;
    let deleted = json!({ "DeleteMediaListEntry": { "deleted": true } });
    Mock::given(body_string_contains("DeleteMediaListEntry")).respond_with(ok(deleted)).mount(srv).await;
}

/// The bodies sent to where `find` is in the address or the body.
async fn sent_to(srv: &MockServer, find: &str) -> Vec<Value> {
    let all = srv.received_requests().await.unwrap();
    let body = |r: &wiremock::Request| serde_json::from_slice(&r.body).unwrap_or_default();
    all.iter().filter(|r| r.url.path() == find || String::from_utf8_lossy(&r.body).contains(find)).map(body).collect()
}

#[tokio::test]
async fn a_change_waits_until_anilist_is_back() {
    let (srv, t, store) = services().await;
    let down = Mock::given(method("POST")).respond_with(ResponseTemplate::new(503)).mount_as_scoped(&srv).await;
    queue(&store, ListTitle::AniList(7), change(form(WATCHING, 5), Some(Form { score: 80, ..form(PAUSED, 5) })));
    let r = run_pass(&t, &store).await;
    assert_eq!((r.toasts.len(), store.pending_count().unwrap()), (0, 1), "it waits without a fuss");
    drop(down);
    // Another episode was watched on the phone, with a note.
    anilist_has(&srv, json!({ "id": 9, "status": "CURRENT", "progress": 6, "score": 0, "notes": "Theirs" })).await;
    store.retry_now(None, store::unix_now()).unwrap();
    let r = run_pass(&t, &store).await;
    assert_eq!(r.successes, [Success { item_id: "al:7".into(), label: "Frieren".into(), message: Said::on(Service::AniList, "Saved", ""), group: Some(MessageGroup::Lists) }]);
    let vars = &sent_to(&srv, "SaveMediaListEntry").await[0]["variables"];
    assert_eq!(*vars, json!({ "id": 9, "mediaId": 7, "status": "PAUSED", "scoreRaw": 80 }), "only what the user changed");
    assert_eq!(kept_score(&store, &anilist_rate_key(Service::AniList, 7)), Some(80));
}

#[tokio::test]
async fn what_is_there_already_is_not_sent_again() {
    let (srv, t, store) = services().await;
    anilist_has(&srv, json!({ "id": 9, "status": "PAUSED", "progress": 5 })).await;
    // The answer to the first try never arrived.
    queue(&store, ListTitle::AniList(7), change(form(WATCHING, 5), Some(form(PAUSED, 5))));
    let r = run_pass(&t, &store).await;
    assert!(r.errors.is_empty() && r.successes.is_empty() && store.pending_count().unwrap() == 0);
    assert!(sent_to(&srv, "SaveMediaListEntry").await.is_empty());
}

#[tokio::test]
async fn an_entry_deleted_meanwhile_is_not_added_back() {
    let (srv, t, store) = services().await;
    anilist_has(&srv, Value::Null).await;
    queue(&store, ListTitle::AniList(7), change(form(WATCHING, 5), Some(form(PAUSED, 5))));
    let r = run_pass(&t, &store).await;
    assert!(r.sent, "the app showed it as made, so it asks again");
    assert_eq!(r.toasts, ["Couldn't change “Frieren” on AniList. It is no longer on your list."]);
    assert!(sent_to(&srv, "SaveMediaListEntry").await.is_empty());
}

#[tokio::test]
async fn removing_waits_too_but_not_over_a_new_episode() {
    let (srv, t, store) = services().await;
    anilist_has(&srv, json!({ "id": 9, "status": "CURRENT", "progress": 6 })).await;
    queue(&store, ListTitle::AniList(7), change(form(WATCHING, 5), None));
    let r = run_pass(&t, &store).await;
    assert_eq!(r.successes[0].message.full(), "Kept on AniList, because more of it was watched since");
    assert_eq!(r.successes[0].group, None, "it went another way than asked");
    queue(&store, ListTitle::AniList(7), change(form(WATCHING, 6), None));
    let r = run_pass(&t, &store).await;
    assert_eq!(r.successes[0].message.full(), "Removed from your AniList");
    assert_eq!(sent_to(&srv, "DeleteMediaListEntry").await.len(), 1);
}

#[tokio::test]
async fn completing_without_knowing_the_episodes_counts_all_of_them() {
    let (srv, t, store) = services().await;
    anilist_has(&srv, Value::Null).await;
    queue(&store, ListTitle::AniList(7), change(form_of(None), Some(form(COMPLETED, 0))));
    let r = run_pass(&t, &store).await;
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let vars = &sent_to(&srv, "SaveMediaListEntry").await[0]["variables"];
    assert_eq!((&vars["status"], &vars["progress"]), (&json!("COMPLETED"), &json!(12)));
}

/// Simkl has a show of three episodes, all out, with the first watched.
async fn simkl_has(srv: &MockServer, list: Option<&str>) {
    let seen = |n: u32| json!({ "number": n, "aired": true, "watched": n == 1 && list.is_some(), "last_watched_at": null });
    let state = json!([{ "result": true, "list": list, "episodes_total": 3, "seasons": [{ "number": 1, "episodes": [seen(1), seen(2), seen(3)] }] }]);
    Mock::given(path("/sync/watched")).respond_with(ResponseTemplate::new(200).set_body_json(state)).mount(srv).await;
    Mock::given(path("/sync/add-to-list"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "added": { "shows": [{ "to": "completed" }] }, "not_found": {} })))
        .mount(srv)
        .await;
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(201).set_body_json(json!({ "not_found": {} }))).with_priority(9).mount(srv).await;
}

#[tokio::test]
async fn simkl_hears_when_it_was_watched() {
    let (srv, t, store) = services().await;
    simkl_has(&srv, Some("watching")).await;
    // The editor knew of more episodes than are out.
    queue(&store, show(5), change(form(WATCHING, 1), Some(form(COMPLETED, 4))));
    let r = run_pass(&t, &store).await;
    assert_eq!(r.successes, [Success { item_id: "sk:tv:5".into(), label: "Frieren".into(), message: Said::on(Service::Simkl, "Saved", ""), group: Some(MessageGroup::Lists) }], "{:?}", r.errors);
    let marked = &sent_to(&srv, "/sync/history").await[0]["shows"][0]["seasons"][0]["episodes"];
    let day = |e: &Value| e["watched_at"].as_str().unwrap()[..10].to_owned();
    let marked: Vec<_> = marked.as_array().unwrap().iter().map(|e| (e["number"].as_u64().unwrap(), day(e))).collect();
    assert_eq!(marked, [(2, "2026-12-20".into()), (3, "2026-12-20".into())]);
}

#[tokio::test]
async fn a_note_and_a_cleared_score_reach_simkl() {
    let (srv, t, store) = services().await;
    simkl_has(&srv, Some("watching")).await;
    let was = Form { score: 80, notes: "Old".into(), ..form(WATCHING, 1) };
    let now = Form { score: 0, notes: "New".into(), ..was.clone() };
    queue(&store, show(5), ListChange { unread: false, ..change(was, Some(now)) });
    let r = run_pass(&t, &store).await;
    assert_eq!(r.notes, [(simkl::Catalog::Tv, 5, "New".into())]);
    assert_eq!(sent_to(&srv, "/sync/ratings/remove").await.len(), 1);
    assert_eq!(sent_to(&srv, "/sync/history/edit-memos").await[0]["shows"][0]["memo"], "New", "who sees it stays as it is");
    assert!(sent_to(&srv, "/sync/add-to-list").await.is_empty());
}

/// Taking off what isn't there needs no request.
#[tokio::test]
async fn simkl_has_nothing_to_remove() {
    let (srv, t, store) = services().await;
    simkl_has(&srv, None).await;
    queue(&store, show(5), change(form(WATCHING, 0), None));
    let r = run_pass(&t, &store).await;
    assert!(r.errors.is_empty() && store.pending_count().unwrap() == 0);
    assert!(sent_to(&srv, "/sync/history/remove").await.is_empty());
}

#[test]
fn a_change_goes_onto_what_is_there_by_then() {
    let onto = |was: Form, now: Form, there: Form| change(was, Some(now)).onto(&there).map(|f| (f.status, f.progress)).unwrap();
    // Added to Planning, but by then being watched.
    assert_eq!(onto(form_of(None), form(PLANNING, 0), form(WATCHING, 2)), (WATCHING, "2".into()));
    assert_eq!(onto(form_of(None), form(DROPPED, 0), form(WATCHING, 2)), (DROPPED, "2".into()));
    // Set back by hand, unless it moved on.
    assert_eq!(onto(form(WATCHING, 5), form(WATCHING, 3), form(WATCHING, 5)), (WATCHING, "3".into()));
    assert_eq!(onto(form(WATCHING, 5), form(WATCHING, 3), form(WATCHING, 6)), (WATCHING, "6".into()));
    // A date the editor couldn't see isn't replaced by the one filled in.
    let there = Form { started: "2026-10-01".into(), ..form(PLANNING, 0) };
    let now = Form { started: "2026-12-20".into(), ..form(WATCHING, 0) };
    let to = change(form(PLANNING, 0), Some(now.clone())).onto(&there).unwrap();
    assert_eq!(to.started, "2026-10-01");
    let read = ListChange { unread: false, ..change(there.clone(), Some(now)) };
    assert_eq!(read.onto(&there).unwrap().started, "2026-12-20");
}

#[test]
fn a_newer_rating_wins_over_the_one_that_waits() {
    let store = store::Store::open_in_memory().unwrap();
    let was = form(WATCHING, 5);
    queue(&store, ListTitle::AniList(7), change(was.clone(), Some(Form { score: 80, ..form(PAUSED, 5) })));
    queue(&store, ListTitle::AniList(8), change(was.clone(), Some(Form { score: 80, ..was.clone() })));
    rated_since(&store, Service::AniList, |t| *t == ListTitle::AniList(6)).unwrap();
    assert_eq!(waiting_anilist_change(&store, Service::AniList, 7).unwrap().score(), Some(Some(80)));
    // Rating one leaves the other as it is.
    rated_since(&store, Service::AniList, |t| *t == ListTitle::AniList(8)).unwrap();
    assert_eq!(waiting_anilist_change(&store, Service::AniList, 7).unwrap().score(), Some(Some(80)));
    rated_since(&store, Service::AniList, |_| true).unwrap();
    let left = waiting_anilist_change(&store, Service::AniList, 7).unwrap();
    assert_eq!((left.score(), left.now.unwrap().status), (None, PAUSED));
    assert_eq!(waiting_anilist_change(&store, Service::AniList, 8), None, "nothing else was in it");
}

#[test]
fn ratings_that_wait_count_as_changes() {
    let store = store::Store::open_in_memory().unwrap();
    queue(&store, show(5), change(form(WATCHING, 1), Some(form(PAUSED, 1))));
    store.enqueue(store::SERVICE_SIMKL, "simkl:rate:a", &serde_json::json!({ "item_id": "a", "label": "A", "rate": {} })).unwrap();
    // What was watched isn't a change by hand.
    store.enqueue(store::SERVICE_SIMKL, "simkl:b", &serde_json::json!({ "item_id": "b", "label": "B" })).unwrap();
    assert_eq!(waiting_count(&store, Service::Simkl), 2);
}

#[test]
fn one_change_waits_per_title() {
    let store = store::Store::open_in_memory().unwrap();
    queue(&store, show(5), change(form(WATCHING, 1), Some(form(PAUSED, 1))));
    queue(&store, show(5), change(form(WATCHING, 1), Some(form(DROPPED, 1))));
    assert_eq!(waiting_changes(&store, Service::Simkl).len(), 1);
    // A pill calls anime a show; a film can have the same number.
    let status = |catalog| waiting_simkl_change(&store, catalog, 5).and_then(|c| c.now).map(|f| f.status);
    assert_eq!((status(simkl::Catalog::Anime), status(simkl::Catalog::Movie)), (Some(DROPPED), None));
    assert!(drop_change(&store, |t| matches!(t, ListTitle::Simkl { title, .. } if title.simkl == 5)));
    assert_eq!(store.pending_count().unwrap(), 0);
}

/// An episode couldn't be sent for a while, so it is tried again later than
/// what the user did to the entry after it.
#[tokio::test]
async fn a_title_put_on_hold_stays_there_after_an_older_episode() {
    let (srv, t, store) = services().await;
    anilist_has(&srv, json!({ "id": 9, "mediaId": 7, "status": "CURRENT", "progress": 5 })).await;
    let watched = |episode, watched_at| AniListJob { item_id: format!("e{episode}"), label: "Frieren".into(), media_id: 7, movie: false, episode, first: false, watched_at: Some(watched_at), rewatch: None };
    let queue_episode = |n, at| store.enqueue("anilist", &format!("anilist:e{n}"), &watched(n, at)).unwrap();
    let steps = async || {
        let sent = sent_to(&srv, "SaveMediaListEntry").await;
        sent.iter().map(|v| (v["variables"]["status"].as_str().unwrap_or_default().to_owned(), v["variables"]["progress"].as_u64())).collect::<Vec<_>>()
    };
    queue_episode(6, THEN - 60);
    store.mark_failed(store.pending(1).unwrap()[0].id, "down", true).unwrap();
    queue(&store, ListTitle::AniList(7), change(form(WATCHING, 5), Some(form(PAUSED, 5))));
    let r = run_pass(&t, &store).await;
    assert_eq!(steps().await, [("CURRENT".to_owned(), Some(6)), ("PAUSED".to_owned(), None)], "{r:?}");
    assert_eq!(store.pending_count().unwrap(), 0);

    // One watched since the change goes after it, and not with the older one.
    srv.reset().await;
    anilist_has(&srv, json!({ "id": 9, "mediaId": 7, "status": "CURRENT", "progress": 5 })).await;
    store.allow_again("anilist", |_| true).unwrap();
    queue_episode(6, THEN - 60);
    queue(&store, ListTitle::AniList(7), change(form(WATCHING, 5), Some(form(PAUSED, 5))));
    for p in store.pending(2).unwrap() {
        store.mark_failed(p.id, "down", true).unwrap();
    }
    queue_episode(7, THEN + 60);
    run_pass(&t, &store).await;
    assert_eq!(steps().await, [("CURRENT".to_owned(), Some(6)), ("PAUSED".to_owned(), None), ("CURRENT".to_owned(), Some(7))]);

    // Finished offline, an episode is only queued once Jellyfin is back.
    srv.reset().await;
    anilist_has(&srv, json!({ "id": 9, "mediaId": 7, "status": "CURRENT", "progress": 5 })).await;
    store.allow_again("anilist", |_| true).unwrap();
    queue(&store, ListTitle::AniList(7), change(form(WATCHING, 5), Some(form(PAUSED, 5))));
    queue_episode(6, THEN - 60);
    run_pass(&t, &store).await;
    assert_eq!(steps().await, [("CURRENT".to_owned(), Some(6)), ("PAUSED".to_owned(), None)]);
}

/// Only that episode can't be sent, so AniList isn't left alone for a while.
#[tokio::test]
async fn a_change_waits_for_an_older_episode_that_failed() {
    let (srv, t, store) = services().await;
    let media = json!({ "Media": { "id": 7, "episodes": 12, "format": "TV", "title": { "romaji": "Frieren" }, "mediaListEntry": { "id": 9, "mediaId": 7, "status": "CURRENT", "progress": 5 } } });
    Mock::given(body_string_contains("Media(id")).respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": media }))).mount(&srv).await;
    Mock::given(body_string_contains("SaveMediaListEntry")).respond_with(ResponseTemplate::new(500)).mount(&srv).await;
    let watched = AniListJob { item_id: "e6".into(), label: "Frieren".into(), media_id: 7, movie: false, episode: 6, first: false, watched_at: Some(THEN - 60), rewatch: None };
    store.enqueue("anilist", "anilist:e6", &watched).unwrap();
    queue(&store, ListTitle::AniList(7), change(form(WATCHING, 5), Some(form(PAUSED, 5))));
    run_pass(&t, &store).await;
    let sent = sent_to(&srv, "SaveMediaListEntry").await;
    assert!(!sent.is_empty() && sent.iter().all(|v| v["variables"]["status"] != "PAUSED"), "{sent:?}");
    // Both try again later, not at once.
    assert_eq!(store.pending_count().unwrap(), 2);
    assert!(store.due_except("later", store::unix_now(), 10).unwrap().is_empty());
}
