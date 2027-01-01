//! Downloads with a stand-in for iOS, which gets the videos when a test says.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use jellyfin::Item;
use kuragari_core::downloads::{Answers, Entry, Host as _, List, Lists, OnList, Server, Whole};
use kuragari_core::followed::{Episodes, Standing};
use kuragari_core::item_library::keep;
use trackers::anilist::ListStatus;

use super::*;
use crate::{
    AfterWatching, Deleted, DownloadFilters, DownloadMark, DownloadSeen, DownloadSettings, DownloadSort, DownloadsListener, DownloadsPage, LibraryLanguages, Link,
    LookSettings, News, NewsSettings, PlayerSettings, PlayerTrack, TrackingService, Transfer, TransferEnd, Transfers,
};

mod kept_marks;

const VIDEO: &[u8] = b"0123456789";

#[derive(Default)]
pub(super) struct Phone {
    started: Mutex<Vec<Transfer>>,
    stopped: Mutex<Vec<String>>,
    said: Mutex<Vec<String>>,
    offered: Mutex<Vec<(String, Arc<crate::downloads::PlacesOffer>)>>,
    finished: Mutex<Vec<News>>,
    changes: AtomicUsize,
    steps: AtomicUsize,
    free: Mutex<Option<u64>>,
    moves: AtomicUsize,
}

impl Transfers for Phone {
    fn start(&self, transfer: Transfer) {
        self.started.lock().expect("lock").push(transfer);
    }

    fn stop(&self, id: String) {
        self.stopped.lock().expect("lock").push(id);
    }

    fn free_space(&self) -> Option<u64> {
        *self.free.lock().expect("lock")
    }
}

impl DownloadsListener for Phone {
    fn changed(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }

    fn progressed(&self) {
        self.steps.fetch_add(1, Ordering::SeqCst);
    }

    fn said(&self, message: String, _: bool, _: Option<crate::MessageGroup>, _: Option<crate::MessageAbout>) {
        self.said.lock().expect("lock").push(message);
    }

    fn offered(&self, message: String, offer: Arc<crate::downloads::PlacesOffer>) {
        self.offered.lock().expect("lock").push((message, offer));
    }

    fn finished(&self, news: News) {
        self.finished.lock().expect("lock").push(news);
    }

    fn server_moved(&self) {
        self.moves.fetch_add(1, Ordering::SeqCst);
    }
}

impl Phone {
    fn started(&self) -> Vec<Transfer> {
        self.started.lock().expect("lock").clone()
    }
}

/// Waits until `check` gives something.
async fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(Instant::now() < end, "never happened: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// As the app does: `check` only reads what is there after the pages were told
/// since `seen`. They hear of other things too, so once may not be enough.
async fn until_told<T>(what: &str, phone: &Phone, seen: &mut usize, mut check: impl FnMut() -> Option<T>) -> T {
    until(what, || {
        // Counted before reading, or what comes in between would be missed.
        let changes = phone.changes.load(Ordering::SeqCst);
        let news = std::mem::replace(seen, changes) != changes;
        news.then(&mut check).flatten()
    })
    .await
}

/// A signed-in app that has said it has no transfers yet.
struct Test {
    server: MockServer,
    store: Store,
    secrets: Secrets,
    dir: tempfile::TempDir,
    app: Arc<Kuragari>,
    phone: Arc<Phone>,
}

impl Test {
    async fn new() -> Test {
        let server = server().await;
        for (id, name) in [("m1", "Meridian"), ("m2", "Foxglove"), ("m3", "Low Water")] {
            let item = json!({ "Id": id, "Name": name, "Type": "Movie", "ProductionYear": 2016, "RunTimeTicks": 6_000_000_000u64,
                "MediaSources": [source(id)], "UserData": { "PlaybackPositionTicks": 0, "Played": false } });
            title(&server, id, item).await;
        }
        let episodes: Vec<Value> = (1..=3)
            .map(|n| {
                json!({ "Id": format!("e{n}"), "Name": format!("Part {n}"), "Type": "Episode", "SeriesId": "s", "SeriesName": "Glasshouse",
                    "SeasonId": "s-1", "SeasonName": "Season 1", "Overview": format!("What happens in part {n}."), "ParentIndexNumber": 1, "IndexNumber": n, "RunTimeTicks": 6_000_000_000u64,
                    "MediaSources": [source(&format!("e{n}"))], "UserData": { "PlaybackPositionTicks": 0, "Played": false } })
            })
            .collect();
        for (n, e) in episodes.iter().enumerate() {
            title(&server, &format!("e{}", n + 1), e.clone()).await;
        }
        answer(&server, "GET", "/Items/s", json!({ "Id": "s", "Name": "Glasshouse", "Type": "Series" })).await;
        answer(&server, "GET", "/Shows/s/Episodes", json!({ "Items": episodes, "TotalRecordCount": 3 })).await;
        answer(&server, "GET", "/Users/Me", json!({ "Id": "u1", "Name": "demo" })).await;
        for at in ["/Sessions/Playing", "/Sessions/Playing/Progress", "/Sessions/Playing/Stopped"] {
            Mock::given(path(at)).respond_with(ResponseTemplate::new(204)).mount(&server).await;
        }
        let (store, secrets) = fresh();
        let dir = tempfile::tempdir().expect("folder");
        let (app, phone) = start(&store, &secrets, dir.path());
        app.sign_in(server.uri(), "demo".into(), "demo".into()).await.expect("sign in");
        app.transfers_found(Vec::new());
        Test { server, store, secrets, dir, app, phone }
    }

    /// Closes the app, and opens it with the downloads in `dir`.
    async fn relaunch(&mut self, dir: tempfile::TempDir) {
        // What is saved is written a moment later.
        tokio::time::sleep(Duration::from_millis(300)).await;
        (self.app, self.phone) = start(&self.store, &self.secrets, dir.path());
        self.dir = dir;
        self.app.restore().await.expect("restore").expect("an account");
    }

    async fn transfer(&self, id: &str, nth: usize) -> Transfer {
        until(&format!("transfer {nth} of {id}"), || self.phone.started().into_iter().filter(|t| t.id == id).nth(nth)).await
    }

    fn arrive(&self, t: &Transfer) {
        std::fs::write(&t.part, VIDEO).expect("video");
        self.app.transfer_ended(t.id.clone(), TransferEnd::Arrived);
    }

    fn page(&self) -> DownloadsPage {
        self.app.downloads(None)
    }

    fn mark(&self, id: &str) -> Option<DownloadMark> {
        self.page().marks.remove(id)
    }

    async fn state(&self, id: &str, state: &str) {
        until(&format!("{id} is {state}, not {:?}", self.mark(id)), || self.mark(id).filter(|m| m.state == state)).await;
    }

    async fn again(&self, id: &str) -> Option<String> {
        self.app.download_again(vec![id.into()]).await.expect("the server answers").map(|said| said.message)
    }

    /// The server has another file for the film now.
    async fn has_newer_film(&self) {
        let newer = json!({ "Id": "m1", "Name": "Meridian", "Type": "Movie", "RunTimeTicks": 6_000_000_000u64,
            "MediaSources": [{ "Id": "m1", "Container": "mkv", "Size": 3_300_000_000u64, "SupportsDirectPlay": true, "RunTimeTicks": 6_000_000_000u64 }] });
        Mock::given(path("/Items/m1")).respond_with(ResponseTemplate::new(200).set_body_json(&newer)).with_priority(1).mount(&self.server).await;
        answer(&self.server, "GET", "/Items", json!({ "Items": [newer], "TotalRecordCount": 1 })).await;
    }

    /// Downloads a film or episode to the end.
    async fn have(&self, id: &str) {
        self.app.download(id.into()).await.expect("download");
        self.arrive(&self.transfer(id, 0).await);
        self.state(id, "done").await;
    }

    async fn asked(&self, at: &str) -> usize {
        self.server.received_requests().await.expect("recording").iter().filter(|r| r.url.path() == at).count()
    }
}

pub(super) fn start(store: &Store, secrets: &Secrets, dir: &std::path::Path) -> (Arc<Kuragari>, Arc<Phone>) {
    let app = launch(store, secrets);
    let phone = Arc::new(Phone::default());
    app.start_downloads(dir.display().to_string(), phone.clone(), phone.clone()).expect("downloads");
    (app, phone)
}

fn source(id: &str) -> Value {
    json!({ "Id": id, "Container": "mkv", "Size": VIDEO.len(), "SupportsDirectPlay": true, "RunTimeTicks": 6_000_000_000u64 })
}

async fn title(server: &MockServer, id: &str, item: Value) {
    let playback = json!({ "MediaSources": item["MediaSources"], "PlaySessionId": "p" });
    answer(server, "GET", &format!("/Items/{id}"), item).await;
    answer(server, "POST", &format!("/Items/{id}/PlaybackInfo"), playback).await;
}

#[tokio::test]
async fn a_film_is_downloaded_and_plays_from_its_file() {
    let t = Test::new().await;
    let added = t.app.download("m1".into()).await.expect("download");
    assert_eq!((added.message.as_str(), added.ids.as_slice()), ("Downloading Meridian", ["m1".to_string()].as_slice()));
    let got = t.transfer("m1", 0).await;
    assert!(got.not_on_cellular, "on by default");
    assert!(got.resumable);
    assert!(!got.url.contains("tok") && got.authorization.contains("tok"), "the token belongs in the header");
    // What its start told of can still come in.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let changes = t.phone.changes.load(Ordering::SeqCst);
    t.app.transfer_progress("m1".into(), 5, Some(10));
    assert_eq!(t.mark("m1").expect("listed").progress, 0.5);
    assert_eq!(t.phone.steps.load(Ordering::SeqCst), 1);
    assert_eq!(t.phone.changes.load(Ordering::SeqCst), changes, "how far it is changes no page");
    t.arrive(&got);
    t.state("m1", "done").await;
    let page = t.page();
    assert_eq!((page.films.len(), page.shows.len()), (1, 0));
    assert_eq!((page.films[0].title.as_str(), page.films[0].play_label.as_str()), ("Meridian", "Play"));

    let playback = t.app.play("m1".into(), false).await.expect("play");
    let source = playback.source();
    assert!(source.url.starts_with("file:///") && source.url.ends_with(".mkv"), "{}", source.url);
    assert_eq!(t.asked("/Items/m1/PlaybackInfo").await, 1, "asked only to download it");
}

#[tokio::test]
async fn a_download_waits_for_the_server_to_be_gone_if_the_settings_say_so() {
    let mut t = Test::new().await;
    t.have("m1").await;
    t.app.set_download_settings(DownloadSettings { plays_downloads: false, ..t.app.download_settings() }).expect("saved");
    let address = |p: Arc<crate::Playback>| p.source().url;
    let streamed = address(t.app.play("m1".into(), false).await.expect("play"));
    assert!(streamed.starts_with("http"), "{streamed}");

    t.server.reset().await;
    let kept = address(t.app.play("m1".into(), false).await.expect("the server has it no more"));
    assert!(kept.starts_with("file:///"), "{kept}");

    // What else goes wrong is told, and not hidden behind the download.
    let broken = Mock::given(path("/Items/m1")).respond_with(ResponseTemplate::new(500)).with_priority(1).mount_as_scoped(&t.server).await;
    assert!(t.app.play("m1".into(), false).await.is_err());
    drop(broken);

    // Nobody has noticed yet that it is gone.
    drop(std::mem::replace(&mut t.server, MockServer::start().await));
    let local = address(t.app.play("m1".into(), false).await.expect("play"));
    assert!(local.starts_with("file:///"), "{local}");
    t.app.connection_changed(Link::Offline);
    let local = address(t.app.play("m1".into(), false).await.expect("play"));
    assert!(local.starts_with("file:///"), "{local}");
}

#[tokio::test]
async fn a_show_that_streams_never_plays_another_episode_instead() {
    let t = Test::new().await;
    t.have("e2").await;
    t.app.set_download_settings(DownloadSettings { plays_downloads: false, ..t.app.download_settings() }).expect("saved");
    for status in [404, 500] {
        let next = Mock::given(path("/Items/e1/PlaybackInfo")).respond_with(ResponseTemplate::new(status));
        let _next = next.with_priority(1).mount_as_scoped(&t.server).await;
        assert!(t.app.play("s".into(), false).await.is_err(), "{status}");
    }
}

#[tokio::test]
async fn nothing_starts_before_ios_has_said_what_it_still_has() {
    let mut t = Test::new().await;
    t.app.download("m1".into()).await.expect("download");
    t.transfer("m1", 0).await;
    t.relaunch(tempfile::tempdir().expect("folder")).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(t.phone.started().is_empty());
    t.app.transfers_found(vec!["m1".into(), "gone".into()]);
    t.state("m1", "downloading").await;
    assert!(t.phone.started().is_empty(), "it goes on by itself");
    assert_eq!(*t.phone.stopped.lock().expect("lock"), ["gone"], "nobody wants that one");
}

#[tokio::test]
async fn a_video_that_arrives_while_the_app_is_closed_is_kept_where_the_folder_is_now() {
    let mut t = Test::new().await;
    t.have("m2").await;
    t.app.download("m1".into()).await.expect("download");
    let got = t.transfer("m1", 0).await;
    // iOS moves the app's folder with an update.
    let moved = tempfile::tempdir().expect("folder");
    let old = t.dir.path().to_owned();
    for entry in std::fs::read_dir(&old).expect("downloads") {
        let entry = entry.expect("entry");
        std::fs::rename(entry.path(), moved.path().join(entry.file_name())).expect("move");
    }
    let part = moved.path().join(std::path::Path::new(&got.part).strip_prefix(&old).expect("in the folder"));
    t.relaunch(moved).await;
    std::fs::write(&part, VIDEO).expect("video");
    t.app.transfer_ended("m1".into(), TransferEnd::Arrived);
    t.state("m1", "done").await;
    t.state("m2", "done").await;
    for id in ["m1", "m2"] {
        let url = t.app.play(id.into(), false).await.expect("play").source().url;
        assert!(url.contains(t.dir.path().to_str().expect("text")), "{url}");
    }
    let saved: Value = t.store.get("downloads").expect("read").expect("saved");
    let file = saved[0]["file"].as_str().expect("a path").to_owned();
    assert!(file.starts_with("Movies"), "saved without the folder: {file}");
}

#[tokio::test]
async fn cellular_is_left_to_ios_and_said() {
    let t = Test::new().await;
    t.app.set_player_settings(PlayerSettings { max_mbit: 20, max_mbit_cellular: 4, ..PlayerSettings::default() }).expect("saved");
    assert_eq!(t.app.inner.max_bitrate(), Some(20_000_000));
    t.app.connection_changed(Link::Cellular);
    assert_eq!(t.app.inner.max_bitrate(), Some(4_000_000), "streaming has its own limit there");
    let added = t.app.download("m1".into()).await.expect("download");
    assert_eq!(added.message, "Waiting for Wi-Fi to download Meridian");
    let got = t.transfer("m1", 0).await;
    assert!(got.not_on_cellular);
    let mark = t.mark("m1").expect("listed");
    assert_eq!(mark.state, "queued");
    assert!(mark.status.starts_with("Waiting for Wi-Fi"), "{}", mark.status);
    assert_eq!(t.page().waiting, "Waiting for Wi-Fi");

    // Allowed after all: the transfer starts again without the rule.
    t.app.set_download_settings(DownloadSettings { not_on_cellular: false, ..DownloadSettings::default() }).expect("saved");
    until("the stop", || (!t.phone.stopped.lock().expect("lock").is_empty()).then_some(())).await;
    t.app.transfer_ended("m1".into(), TransferEnd::Stopped);
    assert!(!t.transfer("m1", 1).await.not_on_cellular);
    assert_eq!(t.page().waiting, "");
}

#[tokio::test]
async fn a_pause_stops_the_transfer_and_resume_goes_on() {
    let t = Test::new().await;
    t.app.download("m1".into()).await.expect("download");
    let got = t.transfer("m1", 0).await;
    t.app.pause_downloads(vec!["m1".into()]);
    until("the stop", || (*t.phone.stopped.lock().expect("lock") == ["m1"]).then_some(())).await;
    std::fs::write(&got.part, b"what ios needs").expect("resume data");
    t.app.transfer_ended("m1".into(), TransferEnd::Stopped);
    t.state("m1", "paused").await;
    t.app.resume_downloads(vec!["m1".into()]);
    let again = t.transfer("m1", 1).await;
    assert_eq!(again.part, got.part);
    assert_eq!(std::fs::read(&again.part).expect("still there"), b"what ios needs");
    // It isn't the video.
    t.state("m1", "downloading").await;
}

#[tokio::test]
async fn as_many_run_at_once_as_settings_say_also_once_the_app_is_left() {
    let t = Test::new().await;
    for id in ["m1", "m2", "m3", "e1"] {
        t.app.download(id.into()).await.expect("download");
    }
    t.transfer("m2", 0).await;
    t.app.leave_downloads().await;
    assert_eq!(t.phone.started().len(), 2);
    let set = |at_once| t.app.set_download_settings(DownloadSettings { at_once, ..t.app.download_settings() }).expect("save");
    // One that waits starts right away.
    set(3);
    t.transfer("m3", 0).await;
    // Fewer: what runs goes on, and nothing starts until it's below that.
    set(1);
    for id in ["m1", "m2"] {
        t.arrive(&t.transfer(id, 0).await);
        t.state(id, "done").await;
    }
    t.app.leave_downloads().await;
    assert_eq!(t.phone.started().len(), 3);
    // iOS wakes the app for the last one, which starts the next.
    t.arrive(&t.transfer("m3", 0).await);
    t.app.leave_downloads().await;
    t.transfer("e1", 0).await;
    assert!(t.phone.stopped.lock().expect("lock").is_empty());
}

#[tokio::test]
async fn a_full_iphone_makes_downloads_wait_until_there_is_room() {
    let t = Test::new().await;
    let shelf = &t.app.inner.downloads.get().expect("open").shelf;
    let free = |bytes| *t.phone.free.lock().expect("lock") = Some(bytes);
    free(u64::MAX / 2);
    t.app.download("m1".into()).await.expect("download");
    t.transfer("m1", 0).await;
    free(0);
    t.app.transfer_ended("m1".into(), TransferEnd::Full);
    t.state("m1", "no-space").await;
    let said = t.app.download("m2".into()).await.expect("download").message;
    assert_eq!(said, "No room for Foxglove on this iPhone. Waiting for space.");
    free(u64::MAX / 2);
    shelf.ask_shows();
    t.transfer("m1", 1).await;
    t.transfer("m2", 0).await;
    // Something else is wrong: it fails.
    t.app.transfer_ended("m2".into(), TransferEnd::NotSaved { reason: "Not allowed".into() });
    t.state("m2", "failed").await;
}

/// Else the app may sleep before what waits for the transfer goes on, and
/// nothing starts the next download.
#[tokio::test]
async fn a_transfer_that_ended_keeps_the_app_awake_at_once() {
    let t = Test::new().await;
    let shelf = &t.app.inner.downloads.get().expect("started").shelf;
    let told = shelf.await_arrival("x");
    let busy = || *shelf.busy.borrow();
    assert_eq!(busy(), 0);
    assert!(t.app.transfer_ended("x".into(), TransferEnd::Lost));
    assert_eq!(busy(), 1, "before anybody has looked");
    drop(told);
    assert_eq!(busy(), 0);
}

#[tokio::test]
async fn the_next_start_before_the_app_sleeps_though_one_broke_off() {
    let t = Test::new().await;
    for id in ["m1", "m2", "m3", "e1"] {
        t.app.download(id.into()).await.expect("download");
    }
    let got = t.transfer("m1", 0).await;
    t.transfer("m2", 0).await;
    // iOS wakes the app for these two, and nothing of it is with iOS now.
    t.app.transfer_ended("m2".into(), TransferEnd::Lost);
    t.arrive(&got);
    t.app.leave_downloads().await;
    assert_eq!(t.phone.started().len(), 4, "two more were handed over before it returned");
}

#[tokio::test]
async fn a_server_that_was_away_before_the_app_slept_is_asked_again() {
    let t = Test::new().await;
    let shelf = &t.app.inner.downloads.get().expect("open").shelf;
    t.app.download("m1".into()).await.expect("download");
    t.transfer("m1", 0).await;
    // One that broke off meanwhile, and one that never began.
    shelf.set_server(Server::Away);
    t.app.transfer_ended("m1".into(), TransferEnd::Lost);
    t.app.download("m2".into()).await.expect("download");
    t.app.leave_downloads().await;
    assert_eq!(t.phone.started().len(), 3);
}

#[tokio::test]
async fn a_show_that_finished_is_told_of_once_and_only_when_asked_for() {
    let t = Test::new().await;
    t.have("m1").await;
    // It shows as done a moment before it is told of.
    until("its task ends", || (*t.app.inner.downloads.get()?.shelf.busy.borrow() == 0).then_some(())).await;
    assert_eq!(*t.phone.finished.lock().expect("lock"), []);
    t.app.set_news_settings(NewsSettings { downloads: true, ..Default::default() }).expect("save");
    for id in ["e1", "e2"] {
        t.app.download(id.into()).await.expect("download");
    }
    for id in ["e1", "e2"] {
        t.arrive(&t.transfer(id, 0).await);
        t.state(id, "done").await;
    }
    let told = until("the news", || Some(t.phone.finished.lock().expect("lock").clone()).filter(|n| !n.is_empty())).await;
    let news = News { title: "Glasshouse".into(), body: "Finished downloading 2 episodes".into(), id: None, downloads: true };
    assert_eq!(told, [news]);
}

#[tokio::test]
async fn a_show_with_more_to_come_is_not_told_of_before_the_sign_in_is_read() {
    let t = Test::new().await;
    t.app.set_news_settings(NewsSettings { downloads: true, ..Default::default() }).expect("save");
    t.have("e1").await;
    t.app.set_look_settings(LookSettings { hide_spoilers: true, ..Default::default() }).expect("save");
    t.app.connection_changed(Link::Other);
    // As many as run at once, so the episode waits.
    for id in ["m1", "m2"] {
        t.app.download(id.into()).await.expect("download");
        t.transfer(id, 0).await;
    }
    assert_eq!(t.app.download("e2".into()).await.expect("download").message, "Downloading Glasshouse · S1 · E2");
    let desk = t.app.inner.downloads.get().expect("open");
    t.phone.finished.lock().expect("lock").clear();
    desk.shelf.unsaid(|ids| ids.push("e1".into()));
    desk.shelf.set_server(Server::Asked);
    desk.changed();
    assert_eq!(*t.phone.finished.lock().expect("lock"), []);
    desk.shelf.set_server(Server::Away);
    desk.changed();
    assert_eq!(t.phone.finished.lock().expect("lock").len(), 1, "held back for as long as the server is away");
}

#[tokio::test]
async fn a_deleted_download_can_come_back_until_its_files_go() {
    let t = Test::new().await;
    t.have("m1").await;
    let file = t.app.play("m1".into(), false).await.expect("play").source().url.replace("file://", "").replace("%20", " ");
    let Deleted { message, batch } = t.app.delete_downloads(vec!["m1".into()], true).expect("deleted");
    assert_eq!(message, "Deleted Meridian");
    assert!(t.mark("m1").is_none());
    t.app.undo_delete(batch);
    t.state("m1", "done").await;
    let again = t.app.delete_downloads(vec!["m1".into()], true).expect("deleted");
    assert!(std::path::Path::new(&file).exists());
    t.app.finish_delete(again.batch);
    until("the file is gone", || (!std::path::Path::new(&file).exists()).then_some(())).await;
}

#[tokio::test]
async fn a_server_that_goes_away_is_waited_for() {
    let t = Test::new().await;
    t.app.download("m1".into()).await.expect("download");
    t.transfer("m1", 0).await;
    t.app.transfer_ended("m1".into(), TransferEnd::Refused { status: 503 });
    // It answers, so this download is to blame: it waits a little.
    until("the wait", || t.mark("m1").filter(|m| m.status.contains("trying again soon"))).await;
    t.app.download("m2".into()).await.expect("download");
    t.transfer("m2", 0).await;
    t.app.transfer_ended("m2".into(), TransferEnd::Refused { status: 404 });
    t.state("m2", "failed").await;
    // It is said just after the state is set.
    let said = || t.phone.said.lock().expect("lock").iter().any(|s| s.starts_with("Download of Foxglove failed"));
    until("the message", || said().then_some(())).await;
}

#[tokio::test]
async fn an_answer_that_no_longer_fits_the_file_starts_it_over_once() {
    let t = Test::new().await;
    t.app.download("m1".into()).await.expect("download");
    let got = t.transfer("m1", 0).await;
    std::fs::write(&got.part, b"of the old file").expect("resume data");
    t.app.transfer_ended("m1".into(), TransferEnd::Refused { status: 416 });
    t.transfer("m1", 1).await;
    assert!(!std::path::Path::new(&got.part).exists());
    t.app.transfer_ended("m1".into(), TransferEnd::Refused { status: 416 });
    t.state("m1", "failed").await;
}

#[tokio::test]
async fn only_the_episodes_picked_are_downloaded() {
    let t = Test::new().await;
    let get = |ids: &[&str]| t.app.download_episodes("s".into(), "s-1".into(), ids.iter().map(ToString::to_string).collect());
    let added = get(&["e1", "e3", "gone"]).await.expect("download");
    assert_eq!((added.message.as_str(), added.ids), ("Downloading 2 episodes of Season 1", vec!["e1".to_string(), "e3".into()]));
    // One of them is there already.
    assert_eq!(get(&["e1", "e2"]).await.expect("download").ids, ["e2"]);
    assert!(get(&["e1"]).await.expect("nothing new").ids.is_empty());

    let row = |n: usize| t.app.downloaded_show("s".into()).expect("on the page").seasons[0].episodes[n].clone();
    assert_eq!(row(1).overview, "What happens in part 2.");
    assert_eq!([row(0).behind, row(1).behind, row(2).behind], [false, true, true]);
    t.app.inner.marked_downloads(&["e1".into()], true);
    assert!(row(0).played && !row(1).behind && row(2).behind);
}

#[tokio::test]
async fn a_show_is_downloaded_by_season_and_plays_without_the_server() {
    let mut t = Test::new().await;
    let options = t.app.download_options("s".into()).await.expect("options");
    assert_eq!(options.iter().map(|o| (o.name.as_str(), o.note.as_str())).collect::<Vec<_>>(), [("Season 1", "3 episodes")]);
    let added = t.app.download_option(options[0].clone()).expect("download");
    assert_eq!(added.message, "Downloading 3 episodes of Season 1");
    for id in ["e1", "e2", "e3"] {
        t.arrive(&t.transfer(id, 0).await);
        t.state(id, "done").await;
    }
    assert_eq!(t.app.download_options_now("s".into()).expect("options")[0].note, "Downloaded");
    let show = t.app.downloaded_show("s".into()).expect("on the page");
    assert_eq!((show.card.title.as_str(), show.card.play_label.as_str()), ("Glasshouse", "Play S1 · E1"));
    assert_eq!((show.seasons[0].number, show.seasons[0].episodes.len()), (1, 3));
    assert_eq!(show.seasons[0].episodes[1].safe_title, "Episode 2");
    assert!(show.marks_together);

    drop(std::mem::replace(&mut t.server, MockServer::start().await));
    t.app.connection_changed(Link::Offline);
    let playback = t.app.play("e1".into(), false).await.expect("play");
    playback.clone().report(1.0, 600.0, false, None, None);
    assert!(playback.clone().stop(599.0, 600.0).await.expect("kept here"), "watched");
    let row = &t.app.downloaded_show("s".into()).expect("on the page").seasons[0].episodes[0];
    assert!(row.played);
    assert!(row.mark.unsynced);
    let around = playback.clone().neighbours().await;
    assert_eq!(around.previous, None);
    let following = around.following.expect("the downloaded ones");
    let next = following.iter().map(|n| (n.id.as_str(), n.started, n.safe_subtitle.as_str())).collect::<Vec<_>>();
    assert_eq!(next, [("e2", false, "S1 · E2"), ("e3", false, "S1 · E3")]);
    assert!(playback.is_end(599.0, 600.0));
    assert!(!playback.is_end(200.0, 600.0), "a file that isn't whole");
    let of_show = t.app.play("s".into(), false).await.expect("goes on with the next");
    assert_eq!(of_show.source().item_id, "e2");
    let last = t.app.play("e3".into(), false).await.expect("play").neighbours().await;
    assert_eq!(last.previous.map(|p| p.id).as_deref(), Some("e2"));
}

#[tokio::test]
async fn the_pictures_for_the_timeline_show_without_the_server() {
    let mut t = Test::new().await;
    let sizes = json!({ "320": { "Width": 320, "Height": 180, "TileWidth": 10, "TileHeight": 10, "ThumbnailCount": 60, "Interval": 10_000 } });
    let film = json!({ "Id": "m1", "Name": "Meridian", "Type": "Movie", "RunTimeTicks": 6_000_000_000u64, "MediaSources": [source("m1")],
        "Trickplay": { "m1": sizes } });
    Mock::given(path("/Items/m1")).respond_with(ResponseTemplate::new(200).set_body_json(film)).with_priority(1).mount(&t.server).await;
    let image = ResponseTemplate::new(200).set_body_bytes(b"picture");
    Mock::given(path("/Videos/m1/Trickplay/320/0.jpg")).respond_with(image).mount(&t.server).await;
    t.have("m1").await;
    t.have("m2").await;

    drop(std::mem::replace(&mut t.server, MockServer::start().await));
    t.app.connection_changed(Link::Offline);
    let playback = t.app.play("m1".into(), false).await.expect("play");
    let frame = playback.preview_frame(125.0).expect("a picture");
    assert_eq!((frame.image, frame.x, frame.y, frame.made_here), (0, 640, 180, false));
    assert_eq!(playback.preview_image(0).await.as_deref(), Some(b"picture".as_slice()));
    // Only an iPhone makes them itself.
    let without = t.app.play("m2".into(), false).await.expect("play");
    assert_eq!(without.preview_frame(125.0), None);
}

#[tokio::test]
async fn a_download_shows_its_own_pictures_without_the_server() {
    let t = Test::new().await;
    let episodes: Vec<Value> = (1..=2)
        .map(|n| {
            json!({ "Id": format!("e{n}"), "Name": format!("Part {n}"), "Type": "Episode", "SeriesId": "s", "SeriesName": "Glasshouse",
                "SeriesPrimaryImageTag": "poster", "ImageTags": { "Primary": "still" }, "SeasonId": "s-1", "ParentIndexNumber": 1, "IndexNumber": n,
                "RunTimeTicks": 6_000_000_000u64, "MediaSources": [source(&format!("e{n}"))] })
        })
        .collect();
    for e in &episodes {
        let at = format!("/Items/{}", e["Id"].as_str().expect("an id"));
        Mock::given(path(at)).respond_with(ResponseTemplate::new(200).set_body_json(e)).with_priority(1).mount(&t.server).await;
    }
    let all = ResponseTemplate::new(200).set_body_json(json!({ "Items": episodes, "TotalRecordCount": 2 }));
    Mock::given(path("/Shows/s/Episodes")).respond_with(all).with_priority(1).mount(&t.server).await;
    let image = ResponseTemplate::new(200).set_body_bytes(b"picture");
    Mock::given(path_regex("^/Items/(s|e[12])/Images/Primary$")).respond_with(image).mount(&t.server).await;

    let playback = t.app.play("e1".into(), false).await.expect("play");
    let poster = playback.source().image_url.expect("a poster");
    assert!(poster.starts_with("http://"), "streamed: {poster}");
    for id in ["e1", "e2"] {
        t.have(id).await;
        let own = || t.app.inner.downloads.get()?.shelf.list.with_entry(id, |e| e.thumb.clone())?;
        until(&format!("the picture of {id}"), own).await;
    }
    let poster = || t.app.inner.poster_file("e1");
    until("the poster", poster).await;

    let playback = t.app.play("e1".into(), false).await.expect("play");
    let poster = playback.source().image_url.expect("a poster");
    assert!(poster.starts_with("file://") && poster.ends_with("/poster.jpg"), "{poster}");
    let next = playback.neighbours().await.following.expect("the server answers").remove(0);
    let still = next.image_url.expect("a picture");
    assert_eq!(next.id, "e2");
    assert!(still.starts_with("file://"), "it may be shown when the connection is gone: {still}");
}

/// How long it takes from the tap until the player gets a downloaded video.
async fn time_to_play(app: &Kuragari, id: &str) -> (Duration, String) {
    let tapped = Instant::now();
    let playback = app.play(id.into(), false).await.expect("play");
    assert_eq!(playback.rewatch_offer().await, None);
    let source = playback.source();
    assert!(source.url.starts_with("file://"), "{}", source.url);
    (tapped.elapsed(), source.item_id)
}

impl Test {
    /// The server takes every request from now on and answers none.
    async fn falls_silent(&self) {
        self.server.reset().await;
        let late = ResponseTemplate::new(200).set_delay(Duration::from_secs(60));
        Mock::given(wiremock::matchers::any()).respond_with(late).mount(&self.server).await;
    }

    /// A watched first episode has the most to ask about before it plays.
    async fn have_watched_first(&self) {
        for id in ["e1", "e2"] {
            self.have(id).await;
        }
        self.app.inner.downloads.get().expect("open").shelf.list.with_entry("e1", |e| e.played = true);
        let german = LibraryLanguages { audio: Some(vec!["ger".into()]), ..Default::default() };
        let settings = PlayerSettings { library_languages: HashMap::from([("l".into(), german)]), ..self.app.player_settings() };
        self.app.set_player_settings(settings).expect("saved");
    }
}

#[tokio::test]
async fn a_download_starts_at_once_without_a_connection() {
    let t = Test::new().await;
    t.have_watched_first().await;
    t.falls_silent().await;
    t.app.connection_changed(Link::Offline);
    let (took, _) = time_to_play(&t.app, "e1").await;
    assert!(took < Duration::from_millis(500), "{took:?}");
    let (took, plays) = time_to_play(&t.app, "s").await;
    assert_eq!(plays, "e2");
    assert!(took < Duration::from_millis(500), "a show goes on with its next one: {took:?}");
}

#[tokio::test]
async fn a_download_waits_for_a_silent_server_once_and_not_for_long() {
    let t = Test::new().await;
    t.have_watched_first().await;
    t.falls_silent().await;
    let (took, _) = time_to_play(&t.app, "e1").await;
    assert!(took < Duration::from_millis(1500), "{took:?}");
    let (took, _) = time_to_play(&t.app, "e1").await;
    assert!(took < Duration::from_millis(500), "{took:?}");
    // The server may only be slow, and name another episode than the next
    // downloaded one.
    let (took, plays) = time_to_play(&t.app, "s").await;
    assert_eq!(plays, "e2");
    assert!((4..6).contains(&took.as_secs()), "{took:?}");
    let (took, _) = time_to_play(&t.app, "s").await;
    assert!(took < Duration::from_millis(500), "{took:?}");
    // Another network, where the server may be.
    t.app.connection_changed(Link::Other);
    assert!(!t.app.plays_without_server());
}

#[tokio::test]
async fn the_next_download_is_known_and_starts_at_once_while_the_server_is_silent() {
    let t = Test::new().await;
    for id in ["e1", "e3"] {
        t.have(id).await;
    }
    let ids = |all: Option<Vec<crate::NextEpisode>>| all.map(|all| all.into_iter().map(|e| e.id).collect::<Vec<_>>());
    let playback = t.app.play("e1".into(), false).await.expect("play");
    assert!(playback.is_download());
    assert_eq!(ids(playback.clone().neighbours().await.following), Some(vec!["e2".into(), "e3".into()]), "the server knows of one in between");

    t.falls_silent().await;
    playback.clone().report(1.0, 600.0, false, None, None);
    let asked = Instant::now();
    assert_eq!(ids(playback.downloaded_neighbours().following), Some(vec!["e3".into()]));
    let stopping = tokio::spawn(playback.stop(300.0, 600.0));
    let last = t.app.play("e3".into(), false).await.expect("play");
    // The server gets a second to say where to go on.
    assert!(asked.elapsed() < Duration::from_millis(1500), "{:?}", asked.elapsed());
    let around = last.downloaded_neighbours();
    assert_eq!((around.previous.map(|p| p.id).as_deref(), ids(around.following)), (Some("e1"), None));
    stopping.abort();
}

#[tokio::test]
async fn a_server_that_is_only_slow_still_names_the_episode() {
    let t = Test::new().await;
    t.have("e3").await;
    let slow = ResponseTemplate::new(200).set_body_json(json!({ "Id": "s", "Name": "Glasshouse", "Type": "Series" }));
    Mock::given(path("/Items/s")).respond_with(slow.set_delay(Duration::from_millis(2500))).with_priority(1).mount(&t.server).await;
    answer(&t.server, "GET", "/Shows/NextUp", json!({ "Items": [], "TotalRecordCount": 0 })).await;
    let playback = t.app.play("s".into(), false).await.expect("play");
    assert_eq!(playback.source().item_id, "e1", "not the one that is downloaded");
}

#[tokio::test]
async fn home_and_search_show_the_downloads_without_the_server() {
    let mut t = Test::new().await;
    assert!(t.app.downloaded_home().is_empty());
    for id in ["m1", "m2", "e1", "e2"] {
        t.have(id).await;
    }
    drop(std::mem::replace(&mut t.server, MockServer::start().await));
    t.app.connection_changed(Link::Offline);
    let playback = t.app.play("m2".into(), false).await.expect("play");
    playback.clone().report(1.0, 600.0, false, None, None);
    playback.stop(300.0, 600.0).await.expect("kept here");

    let rows = t.app.downloaded_home();
    let shown: Vec<_> = rows.iter().map(|r| (r.key.as_str(), r.cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>())).collect();
    // What was begun, then the next episode of the show.
    assert_eq!(shown, [("continue", vec!["m2", "e1"]), ("downloads:shows", vec!["s"]), ("downloads:movies", vec!["m2", "m1"])]);
    assert_eq!((rows[0].cards[0].progress, rows[0].cards[1].title.as_str()), (0.5, "Glasshouse"));
    assert_eq!((rows[1].cards[0].subtitle.as_str(), rows[1].cards[0].unplayed), ("2 episodes", 2));

    // Watched before, and begun again: as with the server, it goes on.
    let desk = t.app.inner.downloads.get().expect("open");
    desk.shelf.list.with_entry("m2", |e| {
        e.played = true;
        e.item.user_data = Some(jellyfin::UserData { played: true, played_percentage: Some(10.0), ..Default::default() });
    });
    let again = &t.app.downloaded_home()[0].cards[0];
    assert_eq!((again.id.as_str(), again.progress, again.played), ("m2", 0.5, false));

    let found = |text: &str| t.app.search_downloads(text.into()).into_iter().map(|c| c.id).collect::<Vec<_>>();
    assert_eq!(found("glass"), ["s"]);
    assert_eq!(found("part 2"), ["e2"]);
    assert_eq!(found("low water"), Vec::<String>::new(), "not downloaded");
}

#[tokio::test]
async fn a_title_with_versions_is_found_under_each_and_shows_go_by_when_they_were_watched() {
    let t = Test::new().await;
    for id in ["m1", "e1", "e2"] {
        t.have(id).await;
    }
    let desk = t.app.inner.downloads.get().expect("open");
    desk.shelf.list.with_entry("m1", |e| {
        let other = jellyfin::MediaSource { id: "m1-4k".into(), ..e.item.media_sources[0].clone() };
        e.item.media_sources.push(other);
    });
    assert_eq!(t.app.downloaded_title("m1-4k".into()).expect("downloaded").key, "m1");

    // Two shows: the one of e2 comes last in the alphabet.
    desk.shelf.list.with_entry("e2", |e| (e.item.series_id, e.item.series_name) = (Some("z".into()), Some("Zodiac".into())));
    let go_on = || t.app.downloaded_home()[0].cards.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    assert_eq!(go_on(), ["e1", "e2"]);
    desk.shelf.list.with_entry("e2", |e| e.last_played = Some("2026-12-24T20:00:00Z".into()));
    assert_eq!(go_on(), ["e2", "e1"]);

    // A special waits until the seasons are watched.
    desk.shelf.list.with_entry("e2", |e| (e.item.series_id, e.item.parent_index_number) = (Some("s".into()), Some(0)));
    assert_eq!(go_on(), ["e1"]);
    desk.shelf.list.with_entry("e1", |e| e.played = true);
    assert_eq!(go_on(), ["e2"]);
}

#[tokio::test]
async fn pages_of_downloads_tell_of_them_without_the_server() {
    let mut t = Test::new().await;
    let film = json!({ "Id": "m1", "Name": "Meridian", "Type": "Movie", "ProductionYear": 2016, "RunTimeTicks": 6_000_000_000u64,
        "Overview": "A line on a map.", "Genres": ["Drama"], "MediaSources": [source("m1")], "ImageTags": { "Logo": "l" },
        "People": [{ "Id": "p1", "Name": "Ada Vale", "Role": "Captain", "Type": "Actor" }, { "Id": "p2", "Name": "Ben Ro", "Type": "Director" }] });
    let show = json!({ "Id": "s", "Name": "Glasshouse", "Type": "Series", "Overview": "Nobody throws stones.", "Genres": ["Mystery"] });
    for (at, body) in [("/Items/m1", film), ("/Items/s", show)] {
        Mock::given(path(at)).respond_with(ResponseTemplate::new(200).set_body_json(body)).with_priority(1).mount(&t.server).await;
    }
    for id in ["m1", "e1", "e2"] {
        t.have(id).await;
    }
    until("the show's details are kept", || t.app.downloaded_title("s".into()).filter(|s| !s.overview.is_empty())).await;
    // Also after a new start.
    let dir = std::mem::replace(&mut t.dir, tempfile::tempdir().expect("folder"));
    t.relaunch(dir).await;
    drop(std::mem::replace(&mut t.server, MockServer::start().await));
    t.app.connection_changed(Link::Offline);

    // Its page opens with the title as a picture, from Downloads and from Home.
    let on_home = t.app.downloaded_home().into_iter().flat_map(|row| row.cards).find(|c| c.id == "m1").expect("on Home");
    for logo in [t.app.downloads(None).films[0].logo_url.clone(), on_home.logo_url] {
        assert!(logo.as_deref().is_some_and(|l| l.contains("/Items/m1/Images/Logo?")), "{logo:?}");
    }

    let film = t.app.downloaded_title("m1".into()).expect("downloaded");
    assert_eq!((film.key.as_str(), film.series, film.season, film.title.as_str()), ("m1", false, None, "Meridian"));
    assert_eq!((film.overview.as_str(), film.directors.as_str(), film.cast[0].name.as_str()), ("A line on a map.", "Ben Ro", "Ada Vale"));
    assert!(film.meta.contains("2016"), "{}", film.meta);
    assert_eq!(film.play_label, "Play");
    // An episode leads to its show, at its season.
    let show = t.app.downloaded_title("e2".into()).expect("downloaded");
    assert_eq!((show.key.as_str(), show.series, show.season), ("s", true, Some(1)));
    // Play starts that one, though another comes first.
    let show = t.app.downloaded_title("e2".into()).expect("downloaded");
    assert_eq!((show.opened.as_deref(), show.opened_played, show.play_label.as_str()), (Some("e2"), false, "Play S1 · E2"));
    // It is what the line over Play names, and the genres can stand apart.
    assert!(show.progress_label.starts_with("S1 · E2"), "{}", show.progress_label);
    assert!(show.safe_progress_label.starts_with("S1 · E2"), "{}", show.safe_progress_label);
    assert_eq!(show.genres, "Mystery");
    assert!(show.meta.ends_with(&show.genres), "{}", show.meta);
    assert_eq!(t.app.downloaded_title("s".into()).expect("downloaded").opened, None);
    assert_eq!(show.overview, "Nobody throws stones.");
    // Its page was loaded since then.
    let newer = |id: &str| jellyfin::Item { id: id.into(), kind: jellyfin::ItemKind::Series, overview: Some("Now in three parts.".into()), ..Default::default() };
    for id in ["s", "other"] {
        t.app.inner.heard_of_series(&newer(id));
    }
    assert_eq!(t.app.downloaded_title("s".into()).expect("downloaded").overview, "Now in three parts.");
    assert_eq!(t.app.inner.downloads.get().expect("open").shelf.series(|kept| kept.len()), 1, "only of downloads");
    assert!(t.app.downloaded_title("m2".into()).is_none());
}

/// Its episodes are matched by them while the server is away.
#[tokio::test]
async fn a_downloaded_shows_details_are_renewed_once_a_day() {
    use kuragari_core::tracking::Host;
    let t = Test::new().await;
    t.have("e1").await;
    let kept = || t.app.inner.kept_series("s");
    let now = kuragari_core::downloads::now_unix();
    until("the details are kept", || kept().filter(|k| k.is_current(now))).await;
    // Its match was corrected in Jellyfin.
    let show = json!({ "Id": "s", "Name": "Glasshouse", "Type": "Series", "ProviderIds": { "Tvdb": "78" } });
    Mock::given(path("/Items/s")).respond_with(ResponseTemplate::new(200).set_body_json(show)).with_priority(1).mount(&t.server).await;
    let store = &t.app.inner.store;
    store.set("downloads.shows.checked", &json!({ "s": now - 25 * 3600 })).expect("saved");
    t.app.wake_downloads();
    let new = until("the new match", || kept().filter(|k| k.item.provider_ids.get("Tvdb").is_some_and(|id| id == "78"))).await;
    assert!(until("the time", || kept()?.checked.filter(|at| *at >= now)).await >= now, "{new:?}");
    assert!(t.app.inner.kept_series("other").is_none());
}

#[tokio::test]
async fn what_is_marked_on_the_server_shows_on_the_download() {
    let t = Test::new().await;
    t.have("e1").await;
    answer(&t.server, "POST", "/UserPlayedItems/s", json!({ "Played": true })).await;
    t.app.set_played("s".into(), true, 0).await.expect("marked");
    assert!(t.app.downloaded_show("s".into()).expect("on the page").card.played);
}

#[tokio::test]
async fn a_newer_file_is_told_of_and_downloaded_only_when_asked_for() {
    let t = Test::new().await;
    t.have("m1").await;
    assert_eq!(t.mark("m1").expect("listed").newer, "");
    t.has_newer_film().await;
    t.app.wake_downloads();
    until("the hint", || t.mark("m1").filter(|m| m.newer == "Newer file on the server · 3.1 GB")).await;
    let card = t.page().films.remove(0);
    assert_eq!((card.newer.as_str(), card.state.as_str(), card.play_id.as_deref()), ("Newer file · 3.1 GB", "", Some("m1")));
    assert!(!t.mark("m1").expect("listed").status.contains("ewer"), "an app without the button shows no hint");
    assert_eq!(t.phone.started().len(), 1, "nothing is replaced by itself");

    let playback = t.app.play("m1".into(), false).await.expect("play");
    playback.clone().report(1.0, 600.0, false, None, None);
    assert_eq!(t.again("m1").await, None, "not while it plays");
    playback.stop(120.0, 600.0).await.expect("saved");

    t.app.connection_changed(Link::Offline);
    assert_eq!((t.mark("m1").expect("listed").newer, t.page().films[0].newer.clone()), (String::new(), String::new()));
    t.app.connection_changed(Link::Cellular);
    assert!(t.again("m1").await.is_some_and(|m| m.contains("Wi-Fi")));
    t.state("m1", "done").await;
    t.app.connection_changed(Link::Other);

    Mock::given(path("/Users/Me")).respond_with(ResponseTemplate::new(503)).with_priority(1).up_to_n_times(1).mount(&t.server).await;
    assert!(t.app.download_again(vec!["m1".into()]).await.is_err());
    t.state("m1", "done").await;
    assert_eq!(t.again("m1").await.as_deref(), Some("Downloading Meridian again"));
    let transfer = t.transfer("m1", 1).await;
    let old = t.app.play("m1".into(), false).await.expect("play").source().url;
    assert!(t.mark("m1").expect("listed").old_plays && old.starts_with("file://"));
    t.arrive(&transfer);
    t.state("m1", "done").await;
    let new = t.app.play("m1".into(), false).await.expect("play").source().url;
    assert!(!t.mark("m1").expect("listed").old_plays && new.starts_with("file://") && new != old);
    assert_eq!(t.page().films[0].watched, 0.2, "how far it was watched stays");
}

#[tokio::test]
async fn progress_of_a_file_renamed_while_it_plays_is_not_lost() {
    let t = Test::new().await;
    t.have("m1").await;
    let playback = t.app.play("m1".into(), false).await.expect("play");
    playback.clone().report(1.0, 600.0, false, None, None);
    Mock::given(path("/Items/m1")).respond_with(ResponseTemplate::new(404)).with_priority(1).mount(&t.server).await;
    let _ = playback.stop(120.0, 600.0).await;
    let list = &t.app.inner.downloads.get().expect("started").shelf.list;
    assert_eq!(list.with_entry("m1", |e| (e.pending_sync || e.unplaced, e.position_ticks)), Some((true, 1_200_000_000)));
}

#[tokio::test]
async fn a_newer_file_comes_by_itself_once_that_is_turned_on() {
    let t = Test::new().await;
    t.have("m1").await;
    t.has_newer_film().await;
    t.app.wake_downloads();
    until("the hint", || t.mark("m1").filter(|m| !m.newer.is_empty() && !m.newer_comes)).await;
    assert_eq!(t.phone.started().len(), 1);
    t.app.connection_changed(Link::Other);
    let list = &t.app.inner.downloads.get().expect("started").shelf.list;
    t.set(|s| s.auto_newer = true);
    until("that it comes", || {
        let comes = t.mark("m1").filter(|m| m.newer_comes && m.newer == "Newer file, downloads by itself soon");
        comes.map(|_| t.page().films.remove(0)).filter(|c| c.newer_comes && c.newer == "Newer file, downloads by itself soon")
    })
    .await;
    list.with_entry("m1", |e| e.newer.as_mut().expect("a newer one").since = 0);
    t.app.wake_downloads();
    t.arrive(&t.transfer("m1", 1).await);
    t.state("m1", "done").await;
}

#[tokio::test]
async fn the_server_hears_of_a_download_that_plays_while_it_is_there() {
    let t = Test::new().await;
    t.have("m1").await;
    let playback = t.app.play("m1".into(), false).await.expect("play");
    playback.clone().report(1.0, 600.0, false, None, None);
    assert!(!playback.stop(120.0, 600.0).await.expect("saved"));
    let stopped = posted(&t.server, "/Sessions/Playing/Stopped").await;
    assert_eq!(stopped[0]["PositionTicks"], 1_200_000_000);
    let mark = t.mark("m1").expect("listed");
    assert!(!mark.unsynced);
    let card = &t.page().films[0];
    assert_eq!((card.watched, card.play_label.as_str()), (0.2, "Resume"));
}

#[tokio::test]
async fn what_was_watched_shows_before_a_silent_server_has_answered() {
    let t = Test::new().await;
    t.have("m1").await;
    let playback = t.app.play("m1".into(), false).await.expect("play");
    playback.clone().report(1.0, 600.0, false, None, None);
    let silent = ResponseTemplate::new(204).set_delay(Duration::from_secs(60));
    Mock::given(path("/Sessions/Playing/Stopped")).respond_with(silent).with_priority(1).mount(&t.server).await;
    let mut seen = t.phone.changes.load(Ordering::SeqCst);
    let stopping = tokio::spawn(playback.stop(120.0, 600.0));
    until_told("how far it was watched", &t.phone, &mut seen, || (t.page().films[0].watched == 0.2).then_some(())).await;
    assert!(!t.mark("m1").expect("listed").unsynced, "the server gets a moment");
    until_told("that it still has to sync", &t.phone, &mut seen, || {
        let page = t.page();
        (page.marks["m1"].unsynced && page.films[0].unsynced).then_some(())
    })
    .await;
    assert!(!stopping.is_finished());
    stopping.abort();
}

/// m1 and m2 were begun, 5 of their 10 minutes in, and the server says nothing
/// when playback stops.
async fn with_home() -> (Test, crate::Home) {
    let t = Test::new().await;
    let begun = |id: &str, name: &str| json!({ "Id": id, "Name": name, "Type": "Movie", "ProductionYear": 2016, "RunTimeTicks": 6_000_000_000u64,
        "MediaSources": [source(id)], "UserData": { "PlaybackPositionTicks": 3_000_000_000u64, "Played": false } });
    let list = json!({ "Items": [begun("m1", "Meridian"), begun("m2", "Foxglove")], "TotalRecordCount": 2 });
    answer(&t.server, "GET", "/UserItems/Resume", list).await;
    answer(&t.server, "GET", "/Shows/NextUp", json!({ "Items": [], "TotalRecordCount": 0 })).await;
    answer(&t.server, "GET", "/UserViews", json!({ "Items": [], "TotalRecordCount": 0 })).await;
    let silent = ResponseTemplate::new(204).set_delay(Duration::from_secs(60));
    Mock::given(path("/Sessions/Playing/Stopped")).respond_with(silent).with_priority(1).mount(&t.server).await;
    let home = t.app.home(None).await.expect("home");
    (t, home)
}

fn going_on(home: &crate::Home) -> Vec<(&str, &str)> {
    let row = home.rows.iter().find(|r| r.key == "continue").expect("Continue Watching");
    let cards: Vec<_> = row.cards.iter().map(|c| (c.id.as_str(), c.subtitle.as_str())).collect();
    assert_eq!(cards.len(), home.heroes.len());
    assert!(home.heroes.iter().zip(&cards).all(|(h, (id, left))| h.id == *id && h.meta.ends_with(left)), "{:?}", home.heroes);
    cards
}

#[tokio::test]
async fn home_shows_what_was_watched_before_a_silent_server_has_answered() {
    let (t, mut home) = with_home().await;
    assert_eq!(going_on(&home), [("m1", "5 min left"), ("m2", "5 min left")]);
    // One from the server, and one from its download.
    t.have("m2").await;
    for (id, at, left) in [("m1", 420.0, ["3 min left", "5 min left"]), ("m2", 480.0, ["3 min left", "2 min left"])] {
        let playback = t.app.play(id.into(), false).await.expect("play");
        playback.clone().report(1.0, 600.0, false, None, None);
        let mut seen = t.phone.changes.load(Ordering::SeqCst);
        let stopping = tokio::spawn(playback.stop(at, 600.0));
        home = until_told("Home shows it", &t.phone, &mut seen, || {
            let now = t.app.home_with_unsent(home.clone());
            (going_on(&now) == [("m1", left[0]), ("m2", left[1])]).then_some(now)
        })
        .await;
        // The server answers for Home, but doesn't know yet.
        assert_eq!(going_on(&t.app.home(None).await.expect("home")), [("m1", left[0]), ("m2", left[1])]);
        assert!(!stopping.is_finished());
        stopping.abort();
    }
}

#[tokio::test]
async fn what_was_watched_to_its_end_leaves_continue_watching_at_once() {
    let (t, home) = with_home().await;
    let now = || t.app.home_with_unsent(home.clone());
    let watch = async |id: &str| {
        let playback = t.app.play(id.into(), false).await.expect("play");
        playback.clone().report(1.0, 600.0, false, None, None);
        let stopping = tokio::spawn(playback.stop(599.0, 600.0));
        let there = || now().rows.iter().any(|r| r.cards.iter().any(|c| c.id == id));
        until("it is over", || (!there()).then_some(())).await;
        stopping.abort();
    };
    watch("m1").await;
    assert_eq!(going_on(&now()), [("m2", "5 min left")]);
    assert_eq!(going_on(&t.app.home(None).await.expect("home")), [("m2", "5 min left")]);
    // Nothing is left of the row, but the banner stays until the server says what is next.
    watch("m2").await;
    let after = now();
    assert!(after.rows.is_empty() && after.heroes.len() == 2);
}

#[tokio::test]
async fn an_episode_watched_to_its_end_isnt_next_up() {
    let t = Test::new().await;
    let episode = json!({ "Id": "m1", "Name": "Pilot", "Type": "Episode", "SeriesId": "s", "RunTimeTicks": 6_000_000_000u64, "MediaSources": [source("m1")],
        "UserData": { "PlaybackPositionTicks": 3_000_000_000u64, "Played": false } });
    let list = json!({ "Items": [episode], "TotalRecordCount": 1 });
    // The server has one that was begun in both rows.
    answer(&t.server, "GET", "/UserItems/Resume", list.clone()).await;
    answer(&t.server, "GET", "/Shows/NextUp", list).await;
    let view = json!({ "Id": "v", "Name": "Shows", "Type": "CollectionFolder", "CollectionType": "tvshows" });
    answer(&t.server, "GET", "/UserViews", json!({ "Items": [view], "TotalRecordCount": 1 })).await;
    answer(&t.server, "GET", "/Items/Latest", json!([])).await;
    let silent = ResponseTemplate::new(204).set_delay(Duration::from_secs(60));
    Mock::given(path("/Sessions/Playing/Stopped")).respond_with(silent).with_priority(1).mount(&t.server).await;
    let playback = t.app.play("m1".into(), false).await.expect("play");
    playback.clone().report(1.0, 600.0, false, None, None);

    // Home is loading while it ends: Continue Watching is there already.
    let slow = ResponseTemplate::new(200).set_body_json(json!([])).set_delay(Duration::from_millis(500));
    Mock::given(path("/Items/Latest")).respond_with(slow).with_priority(1).mount(&t.server).await;
    let loading = tokio::spawn({
        let app = t.app.clone();
        async move { app.home(None).await }
    });
    let asked = async || t.server.received_requests().await.unwrap_or_default().iter().any(|r| r.url.path() == "/Items/Latest");
    while !asked().await {
        assert!(!loading.is_finished(), "never asked for");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let stopping = tokio::spawn(playback.stop(599.0, 600.0));
    let home = loading.await.expect("joined").expect("home");
    assert!(home.rows.is_empty(), "{:?}", home.rows);
    assert!(t.app.home(None).await.expect("home").rows.is_empty());
    stopping.abort();
}

#[tokio::test]
async fn the_pages_hear_of_what_was_watched_offline_or_elsewhere() {
    let t = Test::new().await;
    t.have("m1").await;
    t.have("m2").await;
    let moves = || t.phone.moves.load(Ordering::SeqCst);
    assert_eq!(moves(), 0);
    // Watched on another device.
    let seen = json!({ "Id": "m2", "Name": "Foxglove", "Type": "Movie", "RunTimeTicks": 6_000_000_000u64,
        "MediaSources": [source("m2")], "UserData": { "PlaybackPositionTicks": 0, "Played": true } });
    answer(&t.server, "GET", "/Items", json!({ "Items": [seen], "TotalRecordCount": 1 })).await;
    t.app.wake_downloads();
    until("what was watched elsewhere", || (moves() == 1).then_some(())).await;
    assert_eq!(t.page().films.iter().filter(|f| f.watched == 1.0 || f.played).count(), 1);
    // Watched here while the server was away.
    let away = Mock::given(path("/Sessions/Playing/Stopped")).respond_with(ResponseTemplate::new(503)).with_priority(1).mount_as_scoped(&t.server).await;
    let playback = t.app.play("m1".into(), false).await.expect("play");
    playback.clone().report(1.0, 600.0, false, None, None);
    let _ = playback.stop(120.0, 600.0).await;
    drop(away);
    Mock::given(path("/UserItems/m1/UserData")).respond_with(ResponseTemplate::new(204)).mount(&t.server).await;
    t.app.wake_downloads();
    until("what was sent", || (moves() == 2).then_some(())).await;
    assert!(!t.mark("m1").expect("listed").unsynced);
}

#[tokio::test]
async fn what_the_server_said_before_it_went_away_is_told() {
    let t = Test::new().await;
    t.have("m1").await;
    let list = &t.app.inner.downloads.get().expect("started").shelf.list;
    // More than are asked about at once.
    let film = list.with_entry("m1", |e| e.clone()).expect("listed");
    list.with_entries(|es| es.extend((0..100).map(|n| Entry { id: format!("x{n}"), item: Item { id: format!("x{n}"), ..film.item.clone() }, ..film.clone() })));
    let seen = json!({ "Id": "m1", "Name": "Meridian", "Type": "Movie", "UserData": { "PlaybackPositionTicks": 0, "Played": true, "LastPlayedDate": "2026-12-26T20:00:00Z" } });
    answer(&t.server, "GET", "/Items", json!({ "Items": [seen], "TotalRecordCount": 1 })).await;
    Mock::given(path("/Items")).and(query_param("ids", "x99")).respond_with(ResponseTemplate::new(503)).with_priority(1).mount(&t.server).await;
    let client = t.app.inner.client().expect("signed in");
    let account = list.with_entry("m1", |e| (e.server_id.clone(), e.user_id.clone())).expect("listed");
    let count = kuragari_core::downloads::WatchedAt { rule: t.app.inner.player_settings().watched_rule(), by_chapters: false };
    let heard = list.ask_watched(&client, &account, count).await;
    assert!(heard.changed && !heard.reached);
    assert_eq!(heard.watched.len(), 1);
    assert!(!list.ask_watched(&client, &account, count).await.changed);
    // As downloads from before the date was kept: it has to be saved.
    list.with_entry("m1", |e| e.played_there = None);
    assert!(list.ask_watched(&client, &account, count).await.changed);
}

#[tokio::test]
async fn a_smaller_download_keeps_the_audio_that_would_play() {
    let t = Test::new().await;
    t.app.set_download_settings(DownloadSettings { quality: 4, ..t.app.download_settings() }).expect("saved");
    let prefer = |code: &str, library_languages| {
        let settings = PlayerSettings { audio_languages: vec![code.into()], library_languages, ..t.app.player_settings() };
        t.app.set_player_settings(settings).expect("saved");
    };
    let audio = |index: i32, language: &str| json!({ "Index": index, "Type": "Audio", "Language": language });
    for id in ["f1", "f2", "f3"] {
        let mut file = source(id);
        file["DefaultAudioStreamIndex"] = json!(1);
        file["MediaStreams"] = json!([audio(1, "eng"), audio(2, "jpn"), audio(3, "ger")]);
        title(&t.server, id, json!({ "Id": id, "Name": id, "Type": "Movie", "RunTimeTicks": 6_000_000_000u64, "MediaSources": [file] })).await;
    }
    let kept = async |id: &str| {
        t.app.download(id.into()).await.expect("download");
        t.transfer(id, 0).await.url.split('&').find_map(|p| p.strip_prefix("audioStreamIndex=").map(str::to_owned))
    };
    prefer("ja", HashMap::new());
    assert_eq!(kept("f1").await.as_deref(), Some("2"));
    // Not in the video: its own.
    prefer("fr", HashMap::new());
    assert_eq!(kept("f2").await.as_deref(), Some("1"));
    // Its library's own languages, asked for as it downloads: the server may
    // be slow, and the film may have been in another library before.
    keep(&t.store, &serde_json::from_value(json!({ "Id": "f3", "Name": "f3", "Type": "Movie" })).expect("item"), "shows");
    answer(&t.server, "GET", "/UserViews", json!({ "Items": [{ "Id": "films", "Name": "Films", "CollectionType": "movies" }], "TotalRecordCount": 1 })).await;
    let ancestors = json!([{ "Id": "films", "Name": "Films", "Type": "CollectionFolder" }]);
    let slow = ResponseTemplate::new(200).set_body_json(ancestors).set_delay(Duration::from_millis(1200));
    Mock::given(path("/Items/f3/Ancestors")).respond_with(slow).mount(&t.server).await;
    let own = |code: &str| LibraryLanguages { audio: Some(vec![code.into()]), ..Default::default() };
    prefer("ja", HashMap::from([("films".into(), own("de")), ("shows".into(), own("en"))]));
    // Only two run at once.
    t.arrive(&t.transfer("f1", 0).await);
    t.arrive(&t.transfer("f2", 0).await);
    assert_eq!(kept("f3").await.as_deref(), Some("3"));
}

#[tokio::test]
async fn a_smaller_download_comes_with_its_other_languages() {
    let mut t = Test::new().await;
    t.app.set_download_settings(DownloadSettings { quality: 4, at_once: 1, ..t.app.download_settings() }).expect("saved");
    let settings = PlayerSettings { audio_languages: vec!["en".into(), "ja".into()], ..t.app.player_settings() };
    t.app.set_player_settings(settings.clone()).expect("saved");
    let audio = |index: i32, language: &str| json!({ "Index": index, "Type": "Audio", "Language": language, "Title": "Stereo" });
    // Without its length, which these files don't have.
    let file = json!({ "Id": "f", "Container": "mkv", "SupportsDirectPlay": true, "DefaultAudioStreamIndex": 1,
        "MediaStreams": [audio(1, "eng"), audio(2, "jpn"), audio(3, "ger")] });
    title(&t.server, "f", json!({ "Id": "f", "Name": "Dune", "Type": "Movie", "MediaSources": [file] })).await;
    t.have("f").await;
    let key = "f#2#f";
    let first = t.transfer(key, 0).await;
    assert!(first.url.contains("audioStreamIndex=2") && !first.resumable && first.authorization.contains("tok"));
    assert_eq!(t.app.play("f".into(), false).await.expect("play").source().audio_files.len(), 0, "it plays without it");

    // iOS goes on with it while the app is closed.
    let relative = std::path::Path::new(&first.part).strip_prefix(t.dir.path()).expect("inside").to_owned();
    let moved = tempfile::tempdir().expect("folder");
    for made in [relative.parent().expect("folder")] {
        std::fs::create_dir_all(moved.path().join(made)).expect("folder");
        for f in std::fs::read_dir(t.dir.path().join(made)).expect("files").flatten() {
            std::fs::copy(f.path(), moved.path().join(made).join(f.file_name())).expect("moved");
        }
    }
    let part = moved.path().join(&relative);
    t.relaunch(moved).await;
    t.app.transfers_found(vec![key.into(), "gone#1#gone".into()]);
    assert_eq!(*t.phone.stopped.lock().expect("lock"), ["gone#1#gone"]);
    std::fs::write(&part, VIDEO).expect("audio");
    assert!(t.app.transfer_ended(key.into(), TransferEnd::Arrived));
    let there = part.with_extension("");
    until("the audio file", || there.is_file().then_some(())).await;
    assert!(t.phone.started().is_empty(), "nothing is asked for twice");

    until("the list knows", || t.app.inner.downloads.get()?.shelf.list.with_entry("f", |e| e.more_audio[0].bytes > 0).filter(|b| *b)).await;
    let playback = t.app.play("f".into(), false).await.expect("play");
    let source = playback.source();
    assert_eq!((source.kept_audio, source.audio_files.len(), source.audio_files[0].index), (Some(1), 1, 2));
    assert!(source.audio_files[0].url.starts_with("file://"));
    let track = |id, language: Option<&str>, selected, file| PlayerTrack {
        id, audio: true, language: language.map(Into::into), title: None, forced: false, selected, file,
    };
    // The one in the video doesn't say what it is.
    let tracks = vec![track(1, None, true, None), track(2, Some("jpn"), false, Some(2))];
    assert_eq!(playback.audio_pick(tracks.clone()), Some(1));
    t.app.set_player_settings(PlayerSettings { audio_languages: vec!["ja".into()], ..settings }).expect("saved");
    assert_eq!(playback.audio_pick(tracks.clone()), Some(2));
    playback.keep_track(tracks.clone(), true, Some(1));
    assert_eq!(playback.audio_pick(tracks), Some(1), "picked for the film");

    // Nobody waits for what was deleted.
    assert!(!t.app.transfer_ended("gone#1#gone".into(), TransferEnd::Arrived));
}

#[tokio::test]
async fn a_conversion_cut_short_while_the_app_was_closed_starts_again() {
    let mut t = Test::new().await;
    t.app.download("m1".into()).await.expect("download");
    let got = t.transfer("m1", 0).await;
    t.relaunch(tempfile::tempdir().expect("folder")).await;
    t.app.transfers_found(vec!["m1".into()]);
    t.state("m1", "downloading").await;
    // What iOS kept no longer fits, so it needs the address again.
    let part = t.dir.path().join(std::path::Path::new(&got.part).components().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<std::path::PathBuf>());
    std::fs::create_dir_all(part.parent().expect("folder")).expect("folder");
    std::fs::write(&part, b"old").expect("resume data");
    t.app.transfer_ended("m1".into(), TransferEnd::Refused { status: 416 });
    assert_eq!(t.transfer("m1", 0).await.url, got.url);
}

#[tokio::test]
async fn only_what_nobody_knows_any_more_can_go() {
    let t = Test::new().await;
    assert!(!t.app.transfer_ended("gone".into(), TransferEnd::Arrived));
    t.have("m1").await;
    let Deleted { batch, .. } = t.app.delete_downloads(vec!["m1".into()], true).expect("deleted");
    assert!(t.app.transfer_ended("m1".into(), TransferEnd::Arrived), "Undo may want it");
    t.app.finish_delete(batch);
    until("it is forgotten", || (!t.app.transfer_ended("m1".into(), TransferEnd::Arrived)).then_some(())).await;
}

#[tokio::test]
async fn a_menu_works_after_another_show_was_opened() {
    let t = Test::new().await;
    let options = t.app.download_options("s".into()).await.expect("options");
    answer(&t.server, "GET", "/Shows/other/Episodes", json!({ "Items": [], "TotalRecordCount": 0 })).await;
    t.app.download_options("other".into()).await.expect("options");
    assert_eq!(t.app.download_option(options[0].clone()).expect("download").ids.len(), 3);
}

#[tokio::test]
async fn a_waiting_download_says_that_it_is_another_accounts() {
    let t = Test::new().await;
    t.app.set_download_settings(DownloadSettings { at_once: 1, ..t.app.download_settings() }).expect("saved");
    for id in ["m1", "m2"] {
        t.app.download(id.into()).await.expect("download");
    }
    t.transfer("m1", 0).await;
    t.state("m2", "queued").await;
    assert!(!t.mark("m2").expect("there").foreign);

    t.desk().shelf.list.with_entry("m2", |e| e.user_id = "somebody else".into());
    assert!(t.mark("m2").expect("there").foreign);
    assert!(!t.mark("m1").expect("there").foreign);
}

#[tokio::test]
async fn an_expired_sign_in_puts_what_runs_back_in_the_queue() {
    let t = Test::new().await;
    t.app.download("m1".into()).await.expect("download");
    t.transfer("m1", 0).await;
    t.state("m1", "downloading").await;
    Mock::given(path_regex("(?i)views")).respond_with(ResponseTemplate::new(401)).with_priority(1).mount(&t.server).await;
    assert_eq!(t.app.libraries().await, Err(Error::SignedOut));
    // Or it would take the place of the next account's downloads.
    t.state("m1", "queued").await;
    until("its transfer stops", || t.phone.stopped.lock().expect("lock").contains(&"m1".to_owned()).then_some(())).await;
}

#[tokio::test]
async fn another_account_watches_a_download_without_changing_whose_it_is() {
    let t = Test::new().await;
    t.have("m1").await;
    let playback = t.app.play("m1".into(), false).await.expect("play");
    playback.clone().report(1.0, 600.0, false, None, None);
    playback.stop(120.0, 600.0).await.expect("saved");
    assert_eq!(t.page().films[0].watched, 0.2);
    let desk = t.app.inner.downloads.get().expect("open");
    // As if somebody else had downloaded it.
    desk.shelf.list.with_entry("m1", |e| e.user_id = "somebody else".into());
    assert_eq!(t.app.downloaded_home().len(), 1, "nothing to go on with");
    let title = t.app.downloaded_title("m1".into()).expect("downloaded");
    assert_eq!((title.play_label.as_str(), title.progress), ("Play", 0.0));
    let playback = t.app.play("m1".into(), false).await.expect("play");
    assert_eq!(playback.source().start_at, 0.0, "not where the other one stopped");
    assert!(playback.source().url.starts_with("file:///"));
    playback.clone().report(1.0, 600.0, false, None, None);
    playback.stop(599.0, 600.0).await.expect("saved");
    let kept = desk.shelf.list.with_entry("m1", |e| (e.watched_fraction(), e.played));
    assert_eq!(kept, Some((0.2, false)));
    assert_eq!(t.page().films[0].watched, 0.0, "nor does it show");
}

#[tokio::test]
async fn what_another_account_watched_doesnt_show_among_the_next_episodes() {
    let t = Test::new().await;
    for id in ["e1", "e2", "e3"] {
        t.have(id).await;
    }
    let desk = t.app.inner.downloads.get().expect("open");
    desk.shelf.list.with_entry("e1", |e| (e.user_id, e.position_ticks) = ("somebody else".into(), 1_200_000_000));
    desk.shelf.list.with_entry("e3", |e| (e.user_id, e.played) = ("somebody else".into(), true));
    let around = t.app.play("e2".into(), false).await.expect("play").downloaded_neighbours();
    let previous = around.previous.expect("the first one");
    assert_eq!((previous.id.as_str(), previous.progress, previous.started), ("e1", 0.0, false));
    let next = &around.following.expect("the last one")[0];
    assert_eq!((next.id.as_str(), next.played), ("e3", false));
}

#[tokio::test]
async fn a_download_from_before_the_server_had_markers_asks_for_them() {
    let t = Test::new().await;
    t.have("e1").await;
    let playback = t.app.play("e1".into(), false).await.expect("play");
    assert!(playback.clone().marks(Vec::new(), 600.0).await.segments.is_empty(), "none yet");
    answer(&t.server, "GET", "/MediaSegments/e1", json!({ "Items": [
        { "Id": "a", "ItemId": "e1", "Type": "Intro", "StartTicks": 100_000_000u64, "EndTicks": 900_000_000u64 },
    ], "TotalRecordCount": 1 })).await;
    let found = playback.clone().marks(Vec::new(), 600.0).await.segments;
    assert_eq!(found.iter().map(|s| (s.name.as_str(), s.start)).collect::<Vec<_>>(), [("intro", 10.0)]);

    // A server that says nothing doesn't hold up the chapters for long.
    t.falls_silent().await;
    let asked = Instant::now();
    playback.clone().marks(Vec::new(), 600.0).await;
    assert!(asked.elapsed() < Duration::from_secs(6), "{:?}", asked.elapsed());
    t.app.connection_changed(Link::Offline);
    let asked = Instant::now();
    playback.marks(Vec::new(), 600.0).await;
    assert!(asked.elapsed() < Duration::from_millis(500), "{:?}", asked.elapsed());
}

impl Test {
    /// The server says these episodes of the show are watched.
    async fn watched(&self, seen: &[usize], status: &str) {
        self.serve(seen, &[], status, 3).await;
    }

    /// The same with the third in a season of its own.
    async fn seasons_watched(&self, seen: &[usize]) {
        self.serve(seen, &[], "Ended", 2).await;
    }

    /// The same, with some `opened` for a moment, which gives them a date.
    async fn opened(&self, seen: &[usize], opened: &[usize]) {
        self.serve(seen, opened, "Continuing", 3).await;
    }

    async fn serve(&self, seen: &[usize], opened: &[usize], status: &str, first_season: usize) {
        let episodes: Vec<Value> = (1..=3)
            .map(|n| {
                let (season, number) = if n > first_season { (2, n - first_season) } else { (1, n) };
                json!({ "Id": format!("e{n}"), "Name": format!("Part {n}"), "Type": "Episode", "SeriesId": "s", "SeriesName": "Glasshouse",
                    "SeasonId": format!("s-{season}"), "ParentIndexNumber": season, "IndexNumber": number, "ProviderIds": { "AniList": (season * 10).to_string() }, "RunTimeTicks": 6_000_000_000u64,
                    "MediaSources": [source(&format!("e{n}"))],
                    "UserData": { "PlaybackPositionTicks": 0, "Played": seen.contains(&n), "LastPlayedDate": opened.contains(&n).then_some("2026-12-28T20:00:00Z") } })
            })
            .collect();
        self.server.reset().await;
        for (n, e) in episodes.iter().enumerate() {
            title(&self.server, &format!("e{}", n + 1), e.clone()).await;
        }
        let series = json!({ "Id": "s", "Name": "Glasshouse", "Type": "Series", "Status": status, "UserData": { "Played": seen.len() == 3 } });
        answer(&self.server, "GET", "/Items/s", series).await;
        answer(&self.server, "GET", "/Shows/s/Episodes", json!({ "Items": episodes, "TotalRecordCount": 3 })).await;
        answer(&self.server, "GET", "/Items", json!({ "Items": episodes, "TotalRecordCount": 3 })).await;
        answer(&self.server, "GET", "/Users/Me", json!({ "Id": "u1", "Name": "demo" })).await;
        for at in ["/Sessions/Playing", "/Sessions/Playing/Progress", "/Sessions/Playing/Stopped"] {
            Mock::given(path(at)).respond_with(ResponseTemplate::new(204)).mount(&self.server).await;
        }
    }

    async fn arrived(&self, id: &str) {
        self.arrive(&self.transfer(id, 0).await);
        self.state(id, "done").await;
    }

    async fn said(&self, what: &str) {
        until(what, || self.phone.said.lock().expect("lock").iter().any(|s| s.contains(what)).then_some(())).await;
    }

    async fn gone(&self, id: &str) {
        until(&format!("{id} goes"), || self.mark(id).is_none().then_some(())).await;
    }

    async fn watch(&self, id: &str) {
        let playback = self.app.play(id.into(), false).await.expect("play");
        playback.clone().report(1.0, 600.0, false, None, None);
        assert!(playback.stop(599.0, 600.0).await.expect("kept"), "watched");
    }

    fn after_watching(&self, after_watching: AfterWatching) {
        self.app.set_download_settings(DownloadSettings { after_watching, ..DownloadSettings::default() }).expect("saved");
    }
}

#[tokio::test]
async fn a_show_keeps_its_next_episodes_downloaded() {
    let mut t = Test::new().await;
    let said = t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(1)).expect("saved");
    assert_eq!(said, "Keeping the next 1 unwatched episode of Glasshouse downloaded. Watched episodes are kept.");
    t.arrived("e1").await;
    assert!(t.mark("e2").is_none());
    assert!(t.page().auto);
    assert_eq!(t.page().shows[0].next, 1);
    t.watch("e1").await;
    t.arrived("e2").await;
    assert!(t.mark("e1").is_some(), "nothing says to delete it");

    let dir = std::mem::replace(&mut t.dir, tempfile::tempdir().expect("folder"));
    t.relaunch(dir).await;
    assert_eq!(t.app.auto_downloads().iter().map(|s| (s.title.as_str(), s.next)).collect::<Vec<_>>(), [("Glasshouse", Some(1))]);
}

#[tokio::test]
async fn new_episodes_are_handed_to_ios_when_it_wakes_the_app() {
    let t = Test::new().await;
    t.watched(&[1, 2, 3], "Continuing").await;
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(2)).expect("saved");
    t.app.check_downloads().await;
    assert!(t.phone.started().is_empty());
    t.watched(&[1], "Continuing").await;
    t.app.check_downloads().await;
    let started: HashSet<String> = t.phone.started().into_iter().map(|s| s.id).collect();
    assert_eq!(started, HashSet::from(["e2".to_string(), "e3".to_string()]), "before it returned");
}

#[tokio::test]
async fn turning_auto_download_off_takes_back_what_only_waits() {
    let t = Test::new().await;
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(3)).expect("saved");
    t.transfer("e2", 0).await;
    t.state("e3", "queued").await;
    assert_eq!(t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(0)).expect("saved"), "");
    assert!(t.mark("e3").is_none());
    assert!(t.mark("e1").is_some(), "it had begun");
    assert!(!t.page().auto);
}

#[tokio::test]
async fn a_watched_download_goes_once_nothing_plays_it() {
    let t = Test::new().await;
    t.after_watching(AfterWatching::RightAway);
    t.have("m1").await;
    let playback = t.app.play("m1".into(), false).await.expect("play");
    playback.clone().report(1.0, 600.0, false, None, None);
    // Finished, but the credits still run.
    t.app.inner.downloads.get().expect("open").shelf.list.with_entry("m1", |e| e.finish(1));
    t.app.wake_downloads();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(t.mark("m1").is_some());
    assert!(playback.stop(599.0, 600.0).await.expect("told"), "and the player closes");
    t.gone("m1").await;
    t.said("Deleted 1 watched download").await;
}

#[tokio::test]
async fn the_credits_of_a_download_that_goes_at_once_can_still_be_watched() {
    let mut t = Test::new().await;
    t.after_watching(AfterWatching::RightAway);
    t.have("m1").await;
    drop(std::mem::replace(&mut t.server, MockServer::start().await));
    t.app.connection_changed(Link::Offline);
    let before = t.app.play("m1".into(), false).await.expect("play");
    before.clone().report(1.0, 600.0, false, None, None);
    assert!(before.clone().stop(599.0, 600.0).await.expect("kept"), "watched");
    t.app.wake_downloads();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let credits = t.app.play_at("m1".into(), 550.0, false).await.expect("play");
    assert!(credits.source().url.starts_with("file://"));
    credits.clone().report(551.0, 600.0, false, None, None);
    assert!(credits.clone().stop(599.0, 600.0).await.expect("kept"), "watched");
    drop(before);
    t.app.wake_downloads();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(t.mark("m1").is_some(), "the card is still open");
    drop(credits);
    t.gone("m1").await;
}

#[tokio::test]
async fn a_watched_download_goes_once_the_next_one_plays() {
    let t = Test::new().await;
    t.after_watching(AfterWatching::RightAway);
    for id in ["e1", "e2"] {
        t.have(id).await;
    }
    let first = t.app.play("e1".into(), false).await.expect("play");
    first.clone().report(1.0, 600.0, false, None, None);
    assert!(first.clone().stop(599.0, 600.0).await.expect("told"));
    let _next = t.app.play("e2".into(), false).await.expect("play");
    t.gone("e1").await;
}

#[tokio::test]
async fn a_rule_that_deletes_at_once_asks_first() {
    let t = Test::new().await;
    t.have("m1").await;
    assert_eq!(t.app.cleanup_question(None, Some(AfterWatching::RightAway)), None);
    t.watch("m1").await;
    let question = t.app.cleanup_question(None, Some(AfterWatching::RightAway)).expect("a question");
    assert!(question.starts_with("This deletes 1 watched download ("), "{question}");
    let file = json!({ "app": "kuragari", "format": 1, "settings": { "delete_watched": 1 } }).to_string().into_bytes();
    let import = t.app.ask_import("mine.json".into(), file).expect("fits").expect("a change");
    assert!(import.ends_with(&question), "{import}");
    assert!(t.mark("m1").is_some(), "asking deletes nothing");
    assert_eq!(t.app.cleanup_question(None, Some(AfterWatching::AfterDays { days: 7 })), None);
    // A film isn't of a show.
    assert_eq!(t.app.cleanup_question(Some("s".into()), Some(AfterWatching::RightAway)), None);
}

#[tokio::test]
async fn a_show_can_differ_from_the_settings() {
    let t = Test::new().await;
    t.after_watching(AfterWatching::RightAway);
    t.app.set_show_after_watching("s".into(), "Glasshouse".into(), Some(AfterWatching::Keep)).expect("saved");
    t.app.set_show_quality("s".into(), "Glasshouse".into(), Some(4)).expect("saved");
    t.app.download("e1".into()).await.expect("download");
    let got = t.transfer("e1", 0).await;
    assert!(!got.resumable, "converted: {}", got.url);
    t.app.download("m1".into()).await.expect("download");
    assert!(t.transfer("m1", 0).await.resumable, "a film goes by the settings");
    t.arrive(&got);
    t.state("e1", "done").await;
    t.watch("e1").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(t.mark("e1").is_some());
    let set = t.app.show_downloads("s".into());
    assert_eq!((set.after_watching, set.quality, set.next), (Some(AfterWatching::Keep), Some(4), Some(0)));
    // Back to Settings: nothing is left to remember.
    t.app.set_show_quality("s".into(), "Glasshouse".into(), None).expect("saved");
    t.app.set_show_after_watching("s".into(), "Glasshouse".into(), None).expect("saved");
    t.gone("e1").await;
    assert_eq!(t.store.get::<Value>("download_rules").expect("read"), Some(json!({})));
}

#[tokio::test]
async fn a_deleted_show_stops_auto_downloading_and_undo_brings_both_back() {
    let t = Test::new().await;
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(2)).expect("saved");
    t.arrived("e1").await;
    t.arrived("e2").await;
    let Deleted { message, batch } = t.app.delete_downloads(vec!["e1".into()], true).expect("deleted");
    assert_eq!(message, "Deleted 2 downloads and turned off auto-download for Glasshouse");
    assert!(!t.page().auto);
    t.app.undo_delete(batch);
    t.state("e1", "done").await;
    assert_eq!(t.page().shows[0].next, 2);
    // One episode, the last there: the show goes on.
    t.app.finish_delete(t.app.delete_downloads(vec!["e1".into()], false).expect("deleted").batch);
    assert!(t.page().auto);
}

#[tokio::test]
async fn the_watched_episodes_of_a_show_can_go_by_themselves() {
    let t = Test::new().await;
    t.have("e1").await;
    t.have("e2").await;
    let list = &t.app.inner.downloads.get().expect("open").shelf.list;
    let watched = || t.page().shows[0].watched_ids.clone();
    assert!(watched().is_empty(), "none is watched");
    list.with_entry("e1", |e| e.played = true);
    assert_eq!(watched(), ["e1"]);
    t.app.delete_downloads(watched(), false).expect("deleted");
    assert_eq!(t.page().shows[0].ids, ["e2"]);
    list.with_entry("e2", |e| e.played = true);
    assert!(watched().is_empty(), "all are watched: Delete Downloads does it");
}

#[tokio::test]
async fn the_last_few_go_once_the_show_has_ended_and_all_is_watched() {
    let t = Test::new().await;
    t.after_watching(AfterWatching::KeepLast { count: 2 });
    t.have("e2").await;
    t.have("e3").await;
    t.watched(&[1, 2, 3], "Continuing").await;
    t.app.check_downloads().await;
    until("they are watched", || t.page().shows.first().filter(|s| s.played).map(drop)).await;
    assert_eq!(t.page().marks.len(), 2, "more may come");
    t.watched(&[1, 2, 3], "Ended").await;
    t.after_watching(AfterWatching::Keep);
    let question = t.app.cleanup_question(None, Some(AfterWatching::KeepLast { count: 5 })).expect("the show may have ended");
    assert!(question.starts_with("A series that has ended"), "{question}");
    t.after_watching(AfterWatching::KeepLast { count: 5 });
    t.app.check_downloads().await;
    t.gone("e2").await;
    t.said("Deleted Glasshouse: it has ended").await;
}

#[tokio::test]
async fn a_mark_deletes_nothing_while_it_can_be_taken_back() {
    let t = Test::new().await;
    t.after_watching(AfterWatching::RightAway);
    t.have("m1").await;
    answer(&t.server, "POST", "/UserPlayedItems/m1", json!({ "Played": true })).await;
    answer(&t.server, "POST", "/UserItems/m1/UserData", json!({ "Played": false })).await;
    t.app.set_played("m1".into(), true, 0).await.expect("marked");
    t.app.check_downloads().await;
    assert!(t.page().films[0].played);
    t.app.set_played("m1".into(), false, 0).await.expect("taken back");
    assert!(!t.page().films[0].played);
}

/// The server has it as unwatched then, only its place is missing.
#[tokio::test]
async fn a_download_never_hears_of_a_mark_that_was_half_undone() {
    let t = Test::new().await;
    t.have("m1").await;
    let data = json!({ "Played": false, "PlaybackPositionTicks": 77, "LastPlayedDate": "2026-01-01" });
    let film = json!({ "Id": "m1", "Name": "Meridian", "Type": "Movie", "MediaSources": [{ "Id": "m1" }], "UserData": data });
    Mock::given(path("/Items/m1")).respond_with(ResponseTemplate::new(200).set_body_json(film)).with_priority(1).mount(&t.server).await;
    answer(&t.server, "POST", "/UserPlayedItems/m1", json!({ "Played": true })).await;
    let set = || Mock::given(method("POST")).and(path("/UserItems/m1/UserData"));
    set().respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Played": false }))).with_priority(1).up_to_n_times(1).mount(&t.server).await;
    set().respond_with(ResponseTemplate::new(400)).with_priority(2).mount(&t.server).await;
    let undo = t.app.set_played("m1".into(), true, 60).await.expect("marked").undo.expect("an offer");
    let failed = t.app.undo_mark(undo, 1).await.expect("undo");
    assert!(failed.error);
    assert!(!t.page().films[0].played);
    let again = failed.undo.expect("another offer");
    until("its time is up", || (!t.app.can_undo(again)).then_some(())).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!t.page().films[0].played);
}

/// The line over Play goes by the mark at once too, as what Play starts does.
#[tokio::test]
async fn a_downloaded_show_names_what_play_starts_while_a_mark_can_be_undone() {
    let t = Test::new().await;
    for id in ["e1", "e2"] {
        t.have(id).await;
    }
    answer(&t.server, "POST", "/UserPlayedItems/e1", json!({ "Played": true })).await;
    let line = || t.app.downloaded_title("s".into()).expect("downloaded").progress_label;
    assert!(line().starts_with("S1 · E1"), "{}", line());
    t.app.set_played("e1".into(), true, 60).await.expect("marked").undo.expect("an offer");
    assert_eq!(t.app.downloaded_show("s".into()).expect("downloaded").card.play_id.as_deref(), Some("e2"));
    assert!(line().starts_with("S1 · E2"), "{}", line());
}

/// They hear of the mark once it can't be undone any more, but show it at once.
#[tokio::test]
async fn a_download_shows_a_mark_while_it_can_be_taken_back() {
    let t = Test::new().await;
    t.after_watching(AfterWatching::RightAway);
    t.have("m1").await;
    answer(&t.server, "POST", "/UserPlayedItems/m1", json!({ "Played": true })).await;
    answer(&t.server, "DELETE", "/UserPlayedItems/m1", json!({ "Played": false })).await;
    answer(&t.server, "POST", "/UserItems/m1/UserData", json!({ "Played": false })).await;
    let undo = t.app.set_played("m1".into(), true, 60).await.expect("marked").undo.expect("an offer");
    assert!(t.page().films[0].played);
    t.app.check_downloads().await;
    assert!(t.page().films[0].played, "it isn't deleted yet");
    assert!(!t.app.undo_mark(undo, 60).await.expect("undone").error);
    assert!(!t.page().films[0].played);

    t.app.set_played("m1".into(), true, 0).await.expect("marked");
    assert!(t.page().films[0].played);
}

#[tokio::test]
async fn a_download_hears_of_its_mark_once_it_cannot_be_undone() {
    let t = Test::new().await;
    t.have("m1").await;
    answer(&t.server, "POST", "/UserPlayedItems/m1", json!({ "Played": true })).await;
    t.app.set_played("m1".into(), true, 1).await.expect("marked").undo.expect("an offer");
    let list = &t.app.inner.downloads.get().expect("started").shelf.list;
    let heard = || list.with_entry("m1", |e| e.played) == Some(true);
    assert!(!heard() && t.page().films[0].played);
    until("it hears", || heard().then_some(())).await;
    assert!(t.page().films[0].played);
}

#[tokio::test]
async fn one_show_the_server_cannot_answer_holds_up_no_other() {
    let t = Test::new().await;
    answer(&t.server, "GET", "/Items", json!({ "Items": [], "TotalRecordCount": 0 })).await;
    Mock::given(path("/Shows/a/Episodes")).respond_with(ResponseTemplate::new(504)).mount(&t.server).await;
    t.app.set_auto_download("a".into(), "Too long".into(), Some(1)).expect("saved");
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(1)).expect("saved");
    t.app.check_downloads().await;
    t.transfer("e1", 0).await;
}

#[tokio::test]
async fn a_season_picked_by_hand_stays_when_auto_download_goes_off() {
    let t = Test::new().await;
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(3)).expect("saved");
    t.state("e3", "queued").await;
    let options = t.app.download_options("s".into()).await.expect("options");
    assert_eq!(options[0].left, 0);
    t.app.download("s".into()).await.expect("picked");
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(0)).expect("saved");
    assert!(t.mark("e3").is_some());
}

#[tokio::test]
async fn a_show_auto_downloads_only_for_who_turned_it_on() {
    let t = Test::new().await;
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(1)).expect("saved");
    t.arrived("e1").await;
    let desk = t.app.inner.downloads.get().expect("open");
    // As if somebody else had turned it on.
    desk.shelf.list.with_rules(|r| r.get_mut("s").expect("a rule").synced_by = Some(("server".into(), "somebody else".into())));
    t.watched(&[1], "Continuing").await;
    t.app.check_downloads().await;
    assert!(t.mark("e2").is_none());
    assert!(t.app.auto_downloads().is_empty() && !t.page().auto && t.app.show_downloads("s".into()).next == Some(0));
}

#[tokio::test]
async fn a_show_as_in_settings_follows_the_number_there() {
    let t = Test::new().await;
    assert_eq!(t.app.show_downloads("s".into()).next, Some(0), "nothing starts by itself");
    t.set(|s| s.watching_per_show = 1);
    t.app.set_auto_download("s".into(), "Glasshouse".into(), None).expect("saved");
    t.arrived("e1").await;
    let show = t.app.show_downloads("s".into());
    assert_eq!((show.next, show.on_list, t.page().shows[0].next), (None, false, 1));
    assert_eq!(t.app.auto_downloads().len(), 1);
    assert!(t.mark("e2").is_none());
    t.set(|s| s.watching_per_show = 2);
    t.arrived("e2").await;
    assert_eq!((t.app.show_downloads("s".into()).next, t.page().shows[0].next), (None, 2));
    // With a number of its own it no longer follows.
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(3)).expect("saved");
    t.set(|s| s.watching_per_show = 12);
    assert_eq!((t.app.show_downloads("s".into()).next, t.page().shows[0].next), (Some(3), 3));
}

#[tokio::test]
async fn a_server_that_came_back_while_the_app_slept_is_noticed() {
    let t = Test::new().await;
    let desk = t.app.inner.downloads.get().expect("open");
    desk.shelf.set_server(Server::Away);
    t.app.inner.downloads.get().expect("open").shelf.list.change_rule("s", "Glasshouse", |r| r.sync = 1);
    t.app.check_downloads().await;
    assert_eq!(t.phone.started().len(), 1, "before it returned");
}

impl Test {
    fn set(&self, change: impl FnOnce(&mut DownloadSettings)) {
        let mut settings = self.app.download_settings();
        change(&mut settings);
        self.app.set_download_settings(settings).expect("saved");
    }

    fn desk(&self) -> &crate::downloads::Desk {
        self.app.inner.downloads.get().expect("open")
    }

    /// A look at the finished shows, with a service `connected` or not.
    async fn look_finished(&self, connected: bool) {
        let desk = self.desk();
        desk.ask_finished(&desk.client().expect("signed in"), &desk.account().expect("signed in"), Some(connected)).await;
    }

    /// A look at a Watching list with the show on it, `seen` episodes in.
    async fn look_watching(&self, seen: u32) {
        self.look_list(HashMap::from([(10, seen)]), HashMap::new(), Some(&[])).await;
    }

    /// The same after its first season was watched and has left the list.
    /// `lists`: the AniList lists of what is asked, `None` for no answer.
    async fn look_finished_season(&self, lists: Option<&[(u64, ListStatus)]>) {
        self.look_list(HashMap::new(), HashMap::from([(10, true)]), lists).await;
    }

    async fn look_list(&self, progress: HashMap<u64, u32>, left: HashMap<u64, bool>, lists: Option<&[(u64, ListStatus)]>) {
        self.look_at(progress, left, lists, 2).await;
    }

    /// `all`: how many episodes AniList has of the first season.
    async fn look_at(&self, progress: HashMap<u64, u32>, left: HashMap<u64, bool>, lists: Option<&[(u64, ListStatus)]>, all: u32) {
        let desk = self.desk();
        let series: jellyfin::Item =
            serde_json::from_value(json!({ "Id": "s", "Name": "Glasshouse", "Type": "Series", "ProviderIds": { "AniList": "10" } })).expect("a show");
        let shows = HashMap::from([("s".to_string(), OnList { progress, left, ..OnList::new(&series) })]);
        let mapper = animemap::Mapper::from_slices(b"[]", b"<anime-list></anime-list>").expect("empty lists");
        let mut round = Default::default();
        let (client, account) = (desk.client().expect("signed in"), desk.account().expect("signed in"));
        let known = lists.map(|l| Arc::new(l.iter().map(|(id, s)| (*id, Standing { status: Some(*s), progress: 0, episodes: Some(if *id == 10 { all } else { 1 }) })).collect()));
        let lists = Lists { anilist: List::Read { shows, whose: "me".into() }, mapper: Some(Arc::new(mapper)), ..Lists::default() };
        desk.follow(&client, &account, lists, |_| async { Answers { standings: known, ..Answers::default() } }, &mut round).await;
        desk.pump();
    }
}

impl Test {
    /// A look with the show on Simkl's list as a whole, `watched` episodes in,
    /// and on `anilist` too. `there`: which ones, `None` for no answer.
    async fn look_simkl(&self, watched: u32, anilist: List, there: Option<&[(u32, u32)]>) {
        let desk = self.desk();
        let series: jellyfin::Item = serde_json::from_value(json!({ "Id": "s", "Name": "Glasshouse", "Type": "Series" })).expect("a show");
        let whole = Whole { catalog: trackers::simkl::Catalog::Tv, id: 7, watched, last_watched_at: None, anime: false };
        let shows = HashMap::from([("s".to_string(), OnList { whole: Some(whole), ..OnList::new(&series) })]);
        let mapper = animemap::Mapper::from_slices(b"[]", b"<anime-list></anime-list>").expect("empty lists");
        let (client, account) = (desk.client().expect("signed in"), desk.account().expect("signed in"));
        let lists = Lists { anilist, simkl: List::Read { shows, whose: "me/simkl".into() }, mapper: Some(Arc::new(mapper)), ..Lists::default() };
        let episodes = there.map(|t| (7, Episodes { watched: t.iter().copied().collect(), ..Episodes::default() })).into_iter().collect();
        desk.follow(&client, &account, lists, |_| async { Answers { standings: Some(Arc::default()), episodes } }, &mut Default::default()).await;
        desk.pump();
    }
}

#[tokio::test]
async fn a_show_on_simkls_list_goes_on_after_what_was_watched_there() {
    let t = Test::new().await;
    t.set(|s| (s.auto_watching_simkl, s.watching_per_show) = (true, 1));
    t.look_simkl(1, List::Off, None).await;
    assert!(t.mark("e1").is_none() && t.mark("e2").is_none(), "Simkl didn't say which one was watched");
    t.look_simkl(1, List::Off, Some(&[(1, 1)])).await;
    t.arrived("e2").await;
    assert!(t.mark("e1").is_none() && t.mark("e3").is_none());
    assert_eq!(t.app.watching_status(TrackingService::Simkl), "1 series on your Simkl list is in your library.");
    assert!(t.page().auto && t.app.show_downloads("s".into()).on_list);
    // Without an answer it stays.
    t.look_simkl(2, List::Off, None).await;
    assert!(t.mark("e2").is_some());
}

#[tokio::test]
async fn a_show_on_both_lists_downloads_and_counts_once() {
    let t = Test::new().await;
    t.set(|s| (s.auto_watching, s.auto_watching_simkl, s.watching_per_show, s.watching_total) = (true, true, 1, 5));
    let series: jellyfin::Item =
        serde_json::from_value(json!({ "Id": "s", "Name": "Glasshouse", "Type": "Series", "ProviderIds": { "AniList": "10" } })).expect("a show");
    let on = |seen| List::Read {
        shows: HashMap::from([("s".to_string(), OnList { progress: HashMap::from([(10, seen)]), ..OnList::new(&series) })]),
        whose: "me".into(),
    };
    // AniList is one episode further.
    t.look_simkl(1, on(2), Some(&[(1, 1)])).await;
    t.arrived("e3").await;
    assert!(t.mark("e1").is_none() && t.mark("e2").is_none());
    assert_eq!(t.app.watching_total_status(), "1 of 5 unwatched episodes downloaded or waiting.");
    // One that doesn't answer leaves the show as it is.
    t.look_simkl(0, List::Failed, Some(&[])).await;
    assert!(t.mark("e3").is_some() && t.mark("e1").is_none());
    assert!(t.app.watching_status(TrackingService::AniList).starts_with("Couldn't read"));
}

#[tokio::test]
async fn the_list_is_sorted_and_filtered_and_stays_so() {
    let mut t = Test::new().await;
    for id in ["m1", "m2", "e1"] {
        t.have(id).await;
    }
    let films = |t: &Test| t.page().films.into_iter().map(|f| f.title).collect::<Vec<_>>();
    let filters = |sort, descending, seen, auto| DownloadFilters { sort, descending, seen, auto };
    t.app.set_download_filters(filters(DownloadSort::Title, true, None, None));
    assert_eq!((films(&t), t.page().hiding), (vec!["Meridian".to_string(), "Foxglove".into()], false));
    t.watch("m1").await;
    t.app.set_download_filters(filters(DownloadSort::Title, false, Some(DownloadSeen::Unwatched), None));
    assert_eq!((films(&t), t.page().hiding), (vec!["Foxglove".to_string()], true));
    assert_eq!(t.page().shows.len(), 1);
    assert_eq!(t.page().marks.len(), 3, "a title's page still knows them all");
    t.app.set_download_filters(filters(DownloadSort::Title, false, None, Some(true)));
    assert!(films(&t).is_empty() && t.page().shows.is_empty());
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(1)).expect("saved");
    assert_eq!(t.page().shows.len(), 1);

    let dir = std::mem::replace(&mut t.dir, tempfile::tempdir().expect("folder"));
    t.relaunch(dir).await;
    assert_eq!(t.page().filters, filters(DownloadSort::Title, false, None, Some(true)));
}

#[tokio::test]
async fn a_deleted_show_goes_on_auto_downloading_if_the_settings_say_so() {
    let t = Test::new().await;
    t.set(|s| s.stop_auto_on_delete = false);
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(1)).expect("saved");
    t.arrived("e1").await;
    let deleted = t.app.delete_downloads(vec!["e1".into()], true).expect("deleted");
    assert_eq!(deleted.message, "Deleted Part 1");
    assert_eq!(t.app.show_downloads("s".into()).next, Some(1));
}

#[tokio::test]
async fn a_finished_show_is_asked_about_and_only_a_yes_deletes_it() {
    let t = Test::new().await;
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(3)).expect("saved");
    for id in ["e1", "e2", "e3"] {
        t.arrived(id).await;
    }
    t.watched(&[1, 2, 3], "Ended").await;
    t.app.check_downloads().await;
    until("they are watched", || t.page().shows.first().filter(|s| s.played).map(drop)).await;
    t.look_finished(false).await;
    assert_eq!(t.app.finished_question(), None, "switched off");

    t.set(|s| s.delete_when_rated = true);
    t.look_finished(false).await;
    let question = t.app.finished_question().expect("watched before it was switched on");
    assert_eq!((question.title.as_str(), question.count), ("Finished with Glasshouse?", 3));
    assert!(question.text.ends_with("Deleting them also turns off auto-download."), "{}", question.text);
    let other = crate::FinishedQuestion { count: 2, ..question.clone() };
    assert_eq!(t.app.answer_finished(other, true), None, "not what is asked now");
    assert_eq!(t.app.answer_finished(question.clone(), false), None);
    t.look_finished(false).await;
    assert_eq!(t.app.finished_question(), None, "answered");

    // Its last episode is watched again.
    t.watch("e3").await;
    t.look_finished(false).await;
    let deleted = t.app.answer_finished(question, true).expect("deleted");
    assert_eq!(deleted.message, "Deleted 3 downloads and turned off auto-download for Glasshouse");
    t.app.undo_delete(deleted.batch);
    t.state("e1", "done").await;
    assert_eq!(t.app.show_downloads("s".into()).next, Some(3));
}

#[tokio::test]
async fn a_question_goes_with_its_downloads_and_when_a_service_decides() {
    let t = Test::new().await;
    t.set(|s| s.delete_when_rated = true);
    t.look_finished(false).await;
    t.have("e1").await;
    t.watched(&[1, 2, 3], "Ended").await;
    t.watch("e1").await;
    t.look_finished(false).await;
    assert!(t.app.finished_question().is_some());
    let batch = t.app.delete_downloads(vec!["e1".into()], false).expect("deleted").batch;
    assert_eq!(t.app.finished_question(), None);
    t.app.undo_delete(batch);
    t.look_finished(false).await;
    // Whatever was asked, the rating decides from now on.
    t.look_finished(true).await;
    assert_eq!(t.app.finished_question(), None);
}

#[tokio::test]
async fn what_is_completed_and_rated_goes() {
    let done = |season| kuragari_core::tracking::Finished { season, service: if season.is_some() { "AniList" } else { "Simkl" } };
    let t = Test::new().await;
    t.have("e1").await;
    t.have("e2").await;
    t.watch("e1").await;
    let account = t.desk().account().expect("signed in");
    t.desk().finish_rated(&account, "s", "Glasshouse", &[done(None)]);
    assert_eq!(t.page().marks.len(), 2, "not all of it is watched");
    t.desk().finish_rated(&account, "s", "Glasshouse", &[done(Some(2))]);
    assert_eq!(t.page().marks.len(), 2, "another season");
    t.desk().finish_rated(&account, "s", "Glasshouse", &[done(Some(1))]);
    t.said("Deleted Glasshouse season 1: completed and rated on AniList").await;
    assert!(t.mark("e1").is_none() && t.mark("e2").is_some(), "the one not watched stays");
    t.watch("e2").await;
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(1)).expect("saved");
    t.state("e2", "done").await;
    t.desk().shelf.list.with_entries(|es| es.retain(|e| e.id == "e2"));
    t.desk().finish_rated(&account, "s", "Glasshouse", &[done(None)]);
    t.said("Deleted Glasshouse: completed and rated on Simkl").await;
    assert_eq!(t.app.show_downloads("s".into()).next, Some(0));
}

#[tokio::test]
async fn shows_on_the_watching_list_keep_their_next_episodes() {
    let t = Test::new().await;
    t.set(|s| (s.auto_watching, s.watching_per_show, s.watching_total) = (true, 2, 1));
    t.look_watching(1).await;
    // AniList has the first as watched, and there is room for one.
    t.arrived("e2").await;
    assert!(t.mark("e1").is_none() && t.mark("e3").is_none());
    assert_eq!(t.app.watching_status(TrackingService::AniList), "1 series on your AniList list is in your library.");
    assert_eq!(t.app.watching_total_status(), "1 of 1 unwatched episodes downloaded or waiting.");
    let show = t.app.show_downloads("s".into());
    assert_eq!((show.next, show.on_list, t.page().shows[0].next), (None, true, 2));
    assert!(t.page().auto);

    t.set(|s| s.watching_total = 5);
    // Left out, so nothing comes.
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(0)).expect("saved");
    t.look_watching(1).await;
    assert!(t.mark("e3").is_none());
    assert_eq!(t.app.auto_downloads().iter().map(|s| (s.next, s.on_list)).collect::<Vec<_>>(), [(Some(0), true)]);
    let said = t.app.set_auto_download("s".into(), "Glasshouse".into(), None).expect("saved");
    assert_eq!(said, "Glasshouse auto-downloads with your Watching list, as in Settings");
    t.look_watching(1).await;
    t.transfer("e3", 0).await;
    assert!(t.app.auto_downloads().is_empty(), "it goes by the list");
    // Without the list it goes on by the number in Settings.
    t.set(|s| s.auto_watching = false);
    let show = t.app.show_downloads("s".into());
    assert_eq!((show.next, show.on_list, t.page().shows[0].next), (None, false, 2));
    assert_eq!(t.app.auto_downloads().len(), 1);
}

/// The later one fills the total, and AniList still has the first as watched.
#[tokio::test]
async fn an_episode_set_back_to_unwatched_comes_again_though_the_total_is_full() {
    let t = Test::new().await;
    t.set(|s| (s.auto_watching, s.watching_per_show, s.watching_total) = (true, 2, 1));
    t.watched(&[1], "Continuing").await;
    t.look_watching(1).await;
    t.arrived("e2").await;
    t.watched(&[], "Continuing").await;
    t.look_watching(1).await;
    t.arrived("e1").await;
    assert_eq!(t.mark("e2").map(|m| m.state).as_deref(), Some("done"), "nothing is deleted for it");
    assert!(t.mark("e3").is_none());
    assert_eq!(t.app.watching_total_status(), "2 of 1 unwatched episodes downloaded or waiting.");
    // Seen again, everything goes on as before.
    t.watched(&[1], "Continuing").await;
    t.look_watching(1).await;
    assert!(t.mark("e3").is_none());
    assert_eq!(t.app.watching_total_status(), "1 of 1 unwatched episodes downloaded or waiting.");
}

#[tokio::test]
async fn an_episode_of_a_show_on_simkl_comes_again_too() {
    let t = Test::new().await;
    t.set(|s| (s.auto_watching_simkl, s.watching_per_show, s.watching_total) = (true, 1, 1));
    let there = Some(&[(1, 1), (1, 2)][..]);
    t.watched(&[1, 2], "Continuing").await;
    t.look_simkl(2, List::Off, there).await;
    t.arrived("e3").await;
    t.watched(&[2], "Continuing").await;
    t.look_simkl(2, List::Off, there).await;
    t.arrived("e1").await;
    assert!(t.mark("e2").is_none() && t.mark("e3").is_some());
    assert_eq!(t.app.watching_total_status(), "2 of 1 unwatched episodes downloaded or waiting.");
}

#[tokio::test]
async fn an_episode_set_back_before_a_watched_one_comes_again() {
    let t = Test::new().await;
    t.watched(&[2], "Continuing").await;
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(1)).expect("saved");
    t.arrived("e3").await;
    // Opened for a moment.
    t.opened(&[2], &[1]).await;
    t.app.check_downloads().await;
    assert!(t.mark("e1").is_none(), "skipped, not set back");
    t.watched(&[1, 2], "Continuing").await;
    t.app.check_downloads().await;
    // In Jellyfin's own app, which clears the date.
    t.watched(&[2], "Continuing").await;
    t.app.check_downloads().await;
    t.arrived("e1").await;
    assert!(t.mark("e2").is_none() && t.mark("e3").is_some());
}

/// The show has two episodes in its first season, which is on the list, and
/// one in its second.
async fn two_seasons(seen: &[usize]) -> Test {
    let t = Test::new().await;
    t.set(|s| (s.auto_watching, s.watching_per_show) = (true, 2));
    t.seasons_watched(seen).await;
    t
}

#[tokio::test]
async fn the_next_season_follows_when_one_runs_out() {
    let t = two_seasons(&[1]).await;
    t.set(|s| s.watching_next_season = false);
    t.look_watching(1).await;
    t.arrived("e2").await;
    assert!(t.mark("e3").is_none(), "switched off");
    t.set(|s| s.watching_next_season = true);
    t.look_watching(1).await;
    t.arrived("e3").await;
}

#[tokio::test]
async fn a_finished_season_goes_on_after_it_left_the_list() {
    // Jellyfin has no record of the first season.
    let t = two_seasons(&[]).await;
    t.look_finished_season(Some(&[(20, ListStatus::Planning)])).await;
    assert!(t.app.show_downloads("s".into()).on_list);
    t.arrived("e3").await;
    assert!(t.mark("e1").is_none() && t.mark("e2").is_none());
    // Without an answer what is there stays.
    t.look_finished_season(None).await;
    assert!(t.mark("e3").is_some() && t.app.show_downloads("s".into()).on_list);
    t.seasons_watched(&[3]).await;
    t.look_finished_season(Some(&[])).await;
    assert!(!t.app.show_downloads("s".into()).on_list, "nothing more to go on with");
}

#[tokio::test]
async fn a_next_season_seen_or_given_up_on_anilist_doesnt_follow() {
    for status in [ListStatus::Completed, ListStatus::Dropped, ListStatus::Paused] {
        let t = two_seasons(&[1, 2]).await;
        t.look_finished_season(Some(&[(20, status)])).await;
        assert!(t.mark("e3").is_none() && !t.app.show_downloads("s".into()).on_list, "{status:?}");
    }
    let t = two_seasons(&[1, 2]).await;
    t.look_finished_season(None).await;
    assert!(t.mark("e3").is_none(), "AniList didn't answer");
    // So it is asked again.
    assert!(t.app.show_downloads("s".into()).on_list);
}

#[tokio::test]
async fn the_next_season_waits_while_the_server_lacks_episodes_of_this_one() {
    let t = two_seasons(&[1, 2]).await;
    let watching = [(10, ListStatus::Current)];
    t.look_at(HashMap::from([(10, 2)]), HashMap::new(), Some(&watching), 12).await;
    assert!(t.mark("e3").is_none());
    t.look_at(HashMap::from([(10, 2)]), HashMap::new(), Some(&watching), 2).await;
    t.arrived("e3").await;
}

#[tokio::test]
async fn a_show_left_out_between_two_seasons_can_be_put_back() {
    let t = two_seasons(&[1, 2]).await;
    t.look_finished_season(Some(&[])).await;
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(0)).expect("saved");
    t.look_finished_season(Some(&[])).await;
    assert_eq!(t.app.auto_downloads().iter().map(|s| (s.next, s.on_list)).collect::<Vec<_>>(), [(Some(0), true)]);
}

#[tokio::test]
async fn a_show_deleted_as_a_whole_is_left_out_of_the_watching_list() {
    let t = Test::new().await;
    t.set(|s| s.auto_watching = true);
    t.look_watching(2).await;
    t.arrived("e3").await;
    let deleted = t.app.delete_downloads(vec!["e3".into()], true).expect("deleted");
    assert_eq!(deleted.message, "Deleted Part 3 and turned off auto-download for Glasshouse");
    t.look_watching(2).await;
    assert!(t.mark("e3").is_none());
    t.app.undo_delete(deleted.batch);
    assert_eq!(t.app.show_downloads("s".into()).next, None);
}

#[tokio::test]
async fn another_accounts_number_doesnt_keep_a_listed_show_from_downloading() {
    let t = Test::new().await;
    t.set(|s| (s.auto_watching, s.watching_per_show) = (true, 1));
    t.app.set_auto_download("s".into(), "Glasshouse".into(), Some(0)).expect("saved");
    t.desk().shelf.list.change_rule("s", "Glasshouse", |r| {
        (r.sync, r.left_out) = (2, false);
        r.synced_by = Some(("elsewhere".into(), "somebody".into()));
    });
    t.look_watching(1).await;
    t.transfer("e2", 0).await;
    assert_eq!(t.app.show_downloads("s".into()).next, None);
}

/// The server has the show as unwatched already, but not yet what was watched
/// offline, which would mark it watched again.
#[tokio::test]
async fn marking_a_show_unwatched_counts_over_what_was_watched_offline() {
    let t = Test::new().await;
    t.have("e1").await;
    let list = &t.app.inner.downloads.get().expect("open").shelf.list;
    // Nothing is sent before the mark.
    let _hold = t.app.inner.hold_downloads_of(&["s".to_owned()]);
    list.with_entry("e1", |e| {
        e.finish(1);
        e.pending_sync = true;
    });
    let state = || list.with_entry("e1", |e| (e.played, e.pending_sync)).expect("there");

    let done = t.app.mark_episodes("s".into(), None, false, 6).await.expect("mark");
    assert_eq!(done.message, "Marked Glasshouse as unwatched");
    assert!(!state().1, "not sent any more");
    t.app.undo_mark(done.undo.expect("an offer"), 6).await.expect("undo");
    assert_eq!(state(), (true, true), "as it was");
    assert!(t.app.progress_waits(), "iOS is asked for a moment to send it");

    t.app.mark_episodes("s".into(), None, false, 0).await.expect("mark");
    until("the download hears of it", || (state() == (false, false)).then_some(())).await;
    assert!(!t.app.progress_waits());
    let done = t.app.mark_episodes("s".into(), None, false, 0).await.expect("mark");
    assert_eq!((done.message.as_str(), done.undo), ("Nothing left to change there", None));
}

/// Hears what can't be reached, and whether the iPhone is online.
#[derive(Default)]
struct Reaches(Mutex<Option<(Vec<crate::Party>, bool)>>);

impl crate::ReachListener for Reaches {
    fn changed(&self, away: Vec<crate::Party>, online: bool) {
        *self.0.lock().expect("lock") = Some((away, online));
    }
}

#[tokio::test]
async fn a_server_that_goes_away_while_the_app_is_open_is_noticed() {
    let t = Test::new().await;
    let heard = Arc::new(Reaches::default());
    t.app.watch_reach(heard.clone());
    let is = |away: Vec<crate::Party>, online| (heard.0.lock().expect("lock").as_ref() == Some(&(away, online))).then_some(());
    until("all is there", || is(vec![], true)).await;
    t.server.reset().await;
    Mock::given(wiremock::matchers::any()).respond_with(ResponseTemplate::new(503)).mount(&t.server).await;
    assert!(t.app.details("m1".into()).await.is_err());
    until("the server is away", || is(vec![crate::Party::Jellyfin], true)).await;
    // Another connection has it asked at once.
    t.app.connection_changed(Link::Offline);
    until("the iPhone is offline", || is(vec![crate::Party::Jellyfin], false)).await;
    t.server.reset().await;
    answer(&t.server, "GET", "/Users/Me", json!({ "Id": "u1", "Name": "demo" })).await;
    t.app.connection_changed(Link::Other);
    until("the server is back", || is(vec![], true)).await;
}

#[tokio::test]
async fn a_page_that_loads_again_tells_that_the_server_is_back() {
    let t = Test::new().await;
    let heard = Arc::new(Reaches::default());
    t.app.watch_reach(heard.clone());
    let is = |away: Vec<crate::Party>| (heard.0.lock().expect("lock").as_ref() == Some(&(away, true))).then_some(());
    t.server.reset().await;
    Mock::given(wiremock::matchers::any()).respond_with(ResponseTemplate::new(503)).mount(&t.server).await;
    assert!(t.app.details("m1".into()).await.is_err());
    until("the server is away", || is(vec![crate::Party::Jellyfin])).await;
    t.server.reset().await;
    answer(&t.server, "GET", "/Users/Me", json!({ "Id": "u1", "Name": "demo" })).await;
    answer(&t.server, "GET", "/Items/m1", json!({ "Id": "m1", "Name": "Meridian", "Type": "Movie" })).await;
    let loaded = Instant::now();
    t.app.details("m1".into()).await.expect("the page");
    until("the server is back", || is(vec![])).await;
    // It would have asked by itself after five.
    assert!(loaded.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn the_place_from_another_device_wins_over_an_older_one_from_offline() {
    let t = Test::new().await;
    t.have("m1").await;
    let film = |ticks: i64| {
        let at = kuragari_core::dates::text(store::unix_now() - 600).expect("a date");
        json!({ "Id": "m1", "Name": "Meridian", "Type": "Movie", "RunTimeTicks": 6_000_000_000u64, "MediaSources": [source("m1")],
            "UserData": { "PlaybackPositionTicks": ticks, "Played": false, "PlayCount": 1, "LastPlayedDate": at } })
    };
    // Watched a little without the server, which has the other device's place.
    let away = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let is_away = away.clone();
    Mock::given(move |_: &wiremock::Request| is_away.load(Ordering::SeqCst))
        .respond_with(ResponseTemplate::new(503))
        .with_priority(1)
        .mount(&t.server)
        .await;
    t.app.connection_changed(Link::Offline);
    let playback = t.app.play("m1".into(), false).await.expect("play");
    playback.clone().report(20.0, 600.0, false, None, None);
    Mock::given(path("/Items/m1")).respond_with(ResponseTemplate::new(200).set_body_json(film(4_000_000_000))).with_priority(2).mount(&t.server).await;
    answer(&t.server, "POST", "/UserItems/m1/UserData", json!({})).await;
    away.store(false, Ordering::SeqCst);

    // Online again with the player still open, which is then closed.
    t.app.connection_changed(Link::Other);
    playback.clone().report(30.0, 600.0, false, None, None);
    playback.stop(30.0, 600.0).await.expect("kept");
    let (message, offer) = until("the offer", || t.phone.offered.lock().expect("lock").pop()).await;
    assert_eq!((message.as_str(), offer.label().as_str()), ("Meridian stays at 6:40, where you left it on another device", "Use 0:30"));
    for at in ["/Sessions/Playing/Progress", "/Sessions/Playing/Stopped", "/UserItems/m1/UserData"] {
        assert!(!heard(&t.server, at).await, "{at}");
    }
    let place = || t.app.inner.downloads.get()?.shelf.list.with_entry("m1", |e| (e.position_ticks, e.pending_sync));
    assert_eq!(place(), Some((4_000_000_000, false)));

    offer.take();
    until("the place from here", || place().filter(|p| *p == (300_000_000, false))).await;
    assert!(heard(&t.server, "/UserItems/m1/UserData").await);
}

/// While the app is closed, too.
#[tokio::test]
async fn a_background_moment_sends_no_place_that_another_device_got_past() {
    let mut t = Test::new().await;
    t.have("m1").await;
    let at = |ago: i64| kuragari_core::dates::text(store::unix_now() - ago).expect("a date");
    let list = &t.app.inner.downloads.get().expect("started").shelf.list;
    // Watched here last, but further there.
    list.note_progress("m1", 300_000_000, false, true, at(0));
    list.with_entry("m1", |e| (e.live, e.open) = (kuragari_core::downloads::Live::No, false));
    assert!(t.app.progress_waits());
    let film = json!({ "Id": "m1", "Name": "Meridian", "Type": "Movie", "RunTimeTicks": 6_000_000_000u64, "MediaSources": [source("m1")],
        "UserData": { "PlaybackPositionTicks": 4_000_000_000u64, "Played": false, "PlayCount": 1, "LastPlayedDate": at(600) } });
    Mock::given(path("/Items/m1")).respond_with(ResponseTemplate::new(200).set_body_json(film)).with_priority(2).mount(&t.server).await;

    t.app.check_downloads().await;
    assert!(!t.app.progress_waits(), "settled when the moment is over");
    assert!(!heard(&t.server, "/UserItems/m1/UserData").await);
    assert_eq!(list.with_entry("m1", |e| e.position_ticks), Some(4_000_000_000));
    assert_eq!(t.phone.offered.lock().expect("lock").len(), 1);

    // iOS ended the app before the offer was on screen.
    let dir = std::mem::replace(&mut t.dir, tempfile::tempdir().expect("folder"));
    t.relaunch(dir).await;
    t.app.wake_downloads();
    let (message, offer) = until("the offer again", || t.phone.offered.lock().expect("lock").pop()).await;
    assert_eq!((message.as_str(), offer.label().as_str()), ("Meridian stays at 6:40, where you left it on another device", "Use 0:30"));
    offer.shown();
    let place = |t: &Test| t.app.inner.downloads.get()?.shelf.list.with_entry("m1", |e| e.position_ticks);
    offer.take();
    assert_eq!(place(&t), Some(300_000_000));

    let dir = std::mem::replace(&mut t.dir, tempfile::tempdir().expect("folder"));
    t.relaunch(dir).await;
    t.app.check_downloads().await;
    assert!(t.phone.offered.lock().expect("lock").is_empty(), "it was seen");
}

/// Whether the server took a request there. What it answered isn't recorded,
/// so only what came after it was back counts.
async fn heard(server: &MockServer, at: &str) -> bool {
    let all = server.received_requests().await.expect("recorded");
    all.iter().any(|r| r.method.as_str() == "POST" && r.url.path() == at)
}

#[tokio::test]
async fn a_download_follows_a_later_play_on_another_device_at_once() {
    let t = Test::new().await;
    t.have("m1").await;
    let list = &t.app.inner.downloads.get().expect("started").shelf.list;
    let at = |ago: i64| kuragari_core::dates::text(store::unix_now() - ago).expect("a date");
    let film = json!({ "Id": "m1", "Name": "Meridian", "Type": "Movie", "RunTimeTicks": 6_000_000_000u64, "MediaSources": [source("m1")],
        "UserData": { "PlaybackPositionTicks": 2_000_000_000u64, "Played": false, "PlayCount": 1, "LastPlayedDate": at(0) } });
    Mock::given(path("/Items/m1")).respond_with(ResponseTemplate::new(200).set_body_json(film)).with_priority(2).mount(&t.server).await;
    list.note_progress("m1", 4_000_000_000, false, true, at(600));
    let account = t.app.inner.downloads.get().and_then(|d| d.account());
    t.app.inner.stop_reported("m1", account.as_ref(), 4_000_000_000, false, false);
    until("the later place", || list.with_entry("m1", |e| (e.position_ticks, e.pending_sync)).filter(|p| *p == (2_000_000_000, false))).await;
    assert!(t.phone.offered.lock().expect("lock").is_empty());
}

/// A film that is `at` seconds in when iOS ends the app, with the server away:
/// whether it is watched at the next start, and what is left to send.
async fn ended_at(places: &[f64], stop: bool) -> (bool, i64, bool) {
    let mut t = Test::new().await;
    t.have("m1").await;
    drop(std::mem::replace(&mut t.server, MockServer::start().await));
    t.app.connection_changed(Link::Offline);
    let playback = t.app.play("m1".into(), true).await.expect("plays its file");
    playback.clone().marks(Vec::new(), 600.0).await;
    for at in places {
        playback.clone().report(*at, 600.0, false, None, None);
    }
    if stop {
        let _ = playback.clone().stop(*places.last().unwrap(), 600.0).await;
    }
    let dir = std::mem::replace(&mut t.dir, tempfile::tempdir().expect("folder"));
    t.relaunch(dir).await;
    t.app.connection_changed(Link::Offline);
    t.app.wake_downloads();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let list = &t.app.inner.downloads.get().expect("downloads").shelf.list;
    list.with_entry("m1", |e| (e.played, e.position_ticks, e.pending_sync)).expect("the film")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_film_ended_with_the_app_in_its_credits_is_watched_at_the_next_start() {
    assert_eq!(ended_at(&[1.0, 585.0], false).await, (true, 0, true));
    let back = ended_at(&[1.0, 585.0, 200.0], false).await;
    assert_eq!(back, (false, jellyfin::secs_to_ticks(200.0), true), "went back before the credits");
    assert_eq!(ended_at(&[1.0, 200.0], true).await.0, false, "closed as usual");
}
