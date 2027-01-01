//! Downloads from the queue to the disk, and sending offline progress, as an
//! app without a window runs them, against wiremock.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use jellyfin::{Client, DeviceInfo, Item, ItemKind, MediaSource, Session};
use kuragari_core::downloads::{
    AudioEnd, AudioJob, Downloads, Entry, Expected, GB, Host, Limits, Newer, RunError, RunFlag, ShowRule, State, WatchedAt, complete, drop_removed, drop_unwanted, fetch, group_key, is_audio, kept_text,
    newer_text, now_unix, parse_list, parse_rules, prepare, save_group_art,
};
use kuragari_core::home::{OnHome, go_on_with};
use serde_json::json;
use wiremock::matchers::{body_partial_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const VIDEO: &[u8] = b"0123456789";
const NO_LIMIT: Limits = Limits { space: None, at_once: 2, quality: 0 };

fn me() -> (String, String) {
    ("s1".into(), "u1".into())
}

async fn is_up(server: &MockServer) {
    let info = json!({ "Id": "s1", "ServerName": "box", "Version": "10.10.0" });
    Mock::given(path("/System/Info/Public")).respond_with(ResponseTemplate::new(200).set_body_json(info)).mount(server).await;
}

/// An app that only keeps files.
struct App {
    list: Downloads,
    limits: Limits,
    dir: tempfile::TempDir,
    server: MockServer,
    client: Client,
}

impl Host for App {
    fn downloads(&self) -> &Downloads {
        &self.list
    }

    fn limits(&self) -> Limits {
        self.limits
    }

    fn root(&self) -> PathBuf {
        self.dir.path().into()
    }

    async fn free_space(&self) -> Option<u64> {
        Some(100 * GB)
    }

    fn subtitles(&self) -> bool {
        true
    }

    async fn settle(&self, _: &Client, item: Item, _: Option<&str>) -> Item {
        item
    }

    async fn keep_about(&self, _: &Client, _: &Item) {}

    fn audio(&self, _: &Item, _: &MediaSource) -> Option<i32> {
        None
    }

    fn audio_languages(&self, _: &Item) -> String {
        "ja,en,de".into()
    }

    fn measured(&self) {}

    fn changed(&self) {}

    fn progressed(&self, _: &str) {}

    fn save(&self) {}
}

impl App {
    /// With the film "m1" in the queue.
    async fn new(limits: Limits) -> App {
        let server = MockServer::start().await;
        let device =
            DeviceInfo { client: "Kuragari".into(), version: "0.1.0".into(), device: "test box".into(), device_id: "dev-123".into() };
        let session = Session { access_token: "tok".into(), user_id: "u1".into(), user_name: "demo".into(), server_id: "s1".into() };
        let client = Client::new(&server.uri(), device).expect("client").with_session(session);
        let source = json!({ "Id": "m1", "Container": "mkv", "Size": VIDEO.len(), "SupportsDirectPlay": true });
        Mock::given(method("GET"))
            .and(path("/Items/m1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "Id": "m1", "Name": "Meridian", "Type": "Movie", "ProductionYear": 2016, "MediaSources": [source],
            })))
            .mount(&server)
            .await;
        Mock::given(path("/Items/m1/PlaybackInfo"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "MediaSources": [source], "PlaySessionId": "p" })))
            .mount(&server)
            .await;
        is_up(&server).await;
        let app = App { list: Downloads::default(), limits, dir: tempfile::tempdir().expect("folder"), server, client };
        assert_eq!(app.list.add(&[Item { id: "m1".into(), ..Item::default() }], &me(), 1), 1);
        app
    }

    async fn video(&self, answer: ResponseTemplate) {
        Mock::given(path("/Items/m1/Download")).respond_with(answer).mount(&self.server).await;
    }

    fn start(&self) -> Option<Arc<RunFlag>> {
        self.list.start_next(&me(), &self.limits, || true)?.pop().map(|(_, flag)| flag)
    }

    async fn run(&self, flag: &RunFlag, written: &mut Vec<PathBuf>) -> Result<(), RunError> {
        let Some(job) = prepare(self, &self.client, "m1", flag, written).await? else { return Ok(()) };
        fetch(self, &self.client, "m1", &job, flag).await?;
        complete(&self.list, "m1", &job).await
    }

    /// A download task from start to end, as an app runs it.
    async fn task(&self, flag: &Arc<RunFlag>) -> Result<(), RunError> {
        let mut written = Vec::new();
        let result = self.run(flag, &mut written).await;
        let going = self.list.close("m1", flag, &written);
        if let Some(going) = &going {
            self.list.delete(going);
        }
        self.list.ended("m1", flag, result, going.is_some()).0
    }

    fn entry(&self) -> Entry {
        self.list.with_entry("m1", |e| e.clone()).expect("on the list")
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join("Movies/Meridian (2016)/Meridian (2016).mkv")
    }

    fn part(&self) -> PathBuf {
        self.file().with_extension("mkv.part")
    }

    /// The files in the download folder.
    fn files(&self) -> Vec<PathBuf> {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("readable").map(|e| e.expect("entry").path()) {
                if entry.is_dir() { walk(&entry, out) } else { out.push(entry) }
            }
        }
        let mut out = Vec::new();
        walk(self.dir.path(), &mut out);
        out
    }

    /// Waits until the server was asked for the video.
    async fn asked_for_video(&self) {
        let begun = Instant::now();
        loop {
            let requests = self.server.received_requests().await.expect("recorded");
            if requests.iter().any(|r| r.url.path() == "/Items/m1/Download") {
                return;
            }
            assert!(begun.elapsed() < Duration::from_secs(20), "the video was never asked for");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

fn slow() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_bytes(VIDEO).set_delay(Duration::from_secs(60))
}

#[tokio::test]
async fn nothing_starts_while_all_are_held() {
    let app = App::new(NO_LIMIT).await;
    assert!(app.list.start_next(&me(), &app.limits, || false).is_none(), "told apart from an empty queue");
    assert_eq!(app.entry().state, State::Queued);
    let first = app.start().expect("started");
    app.list.hold_running();
    assert!(first.is_cancelled());
    assert_eq!(app.entry().state, State::Queued);
}

#[tokio::test]
async fn a_download_goes_from_the_queue_to_its_file() {
    let app = App::new(NO_LIMIT).await;
    app.video(ResponseTemplate::new(200).set_body_bytes(VIDEO)).await;
    let flag = app.start().expect("started");
    assert!(app.start().is_none(), "it runs already");
    app.task(&flag).await.expect("downloaded");
    let e = app.entry();
    assert_eq!((e.state, e.bytes, e.item.name.as_str()), (State::Done, 10, "Meridian"));
    assert_eq!(PathBuf::from(&e.file), app.file());
    assert_eq!(app.files(), [app.file()]);
    assert_eq!(std::fs::read(app.file()).expect("file"), VIDEO);
    assert_eq!(e.playback("p".into()).expect("playable").item.id, "m1");
}

#[tokio::test]
async fn a_paused_download_goes_on_where_it_stopped() {
    let app = App::new(NO_LIMIT).await;
    Mock::given(path("/Items/m1/Download"))
        .and(header("range", "bytes=4-"))
        .respond_with(ResponseTemplate::new(206).insert_header("content-range", "bytes 4-9/10").set_body_bytes(&VIDEO[4..]))
        .expect(1)
        .mount(&app.server)
        .await;
    std::fs::create_dir_all(app.file().parent().expect("folder")).expect("folder");
    std::fs::write(app.part(), &VIDEO[..4]).expect("part");
    app.list.with_entry("m1", |e| {
        e.file = app.file().display().to_string();
        e.state = State::Paused;
        e.bytes = 4;
    });
    assert!(app.start().is_none(), "paused");
    app.list.resume(&["m1".into()]);
    app.task(&app.start().expect("started")).await.expect("downloaded");
    assert_eq!(std::fs::read(app.file()).expect("file"), VIDEO);
}

#[tokio::test]
async fn pausing_stops_the_transfer_at_once() {
    let app = App::new(NO_LIMIT).await;
    app.video(slow()).await;
    let flag = app.start().expect("started");
    let pause = async {
        app.asked_for_video().await;
        app.list.pause(&["m1".into()]);
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(app.task(&flag), pause) })
        .await
        .expect("stopped");
    assert!(matches!(result, Err(RunError::Cancelled)), "{result:?}");
    assert_eq!((app.entry().state, app.entry().error), (State::Paused, None));
}

#[tokio::test]
async fn a_download_deleted_while_it_runs_leaves_no_files() {
    let app = App::new(NO_LIMIT).await;
    app.video(slow()).await;
    let flag = app.start().expect("started");
    let delete = async {
        app.asked_for_video().await;
        // As an earlier attempt left it.
        std::fs::write(app.part(), &VIDEO[..4]).expect("part");
        let (batch, taken) = app.list.trash(&["m1".into()]);
        assert_eq!(taken.len(), 1);
        assert_eq!(app.files().len(), 1, "Undo is still offered");
        let done = app.list.commit(|b, _| b == batch, false).expect("committed");
        assert!(done.files.is_none(), "its task removes them once it has stopped");
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(app.task(&flag), delete) })
        .await
        .expect("stopped");
    assert!(matches!(result, Err(RunError::Cancelled)), "{result:?}");
    assert_eq!(app.files(), Vec::<PathBuf>::new());
    assert!(app.list.with_entry("m1", |_| ()).is_none());
}

#[tokio::test]
async fn a_download_deleted_after_its_last_write_doesnt_finish_the_next_one() {
    let app = App::new(NO_LIMIT).await;
    app.video(ResponseTemplate::new(200).set_body_bytes(VIDEO)).await;
    let flag = app.start().expect("started");
    let mut written = Vec::new();
    app.run(&flag, &mut written).await.expect("downloaded");
    assert!(app.list.close("m1", &flag, &written).is_none());
    let gone = app.list.with_entries(std::mem::take).expect("list");
    let going = app.list.discard(gone).expect("files to delete");
    // Downloaded again before the old one is out of the way.
    app.list.add(&[Item { id: "m1".into(), ..Item::default() }], &me(), 2);
    assert!(app.start().is_none(), "the old task is still there");
    let (result, _) = app.list.ended("m1", &flag, Ok(()), false);
    assert!(matches!(result, Err(RunError::Cancelled)), "{result:?}");
    assert_eq!(app.entry().state, State::Queued);
    assert!(app.start().is_none(), "the old files are still there");
    app.list.delete(&going);
    assert_eq!(app.files(), Vec::<PathBuf>::new());
    assert!(app.start().is_some());
}

#[tokio::test]
async fn a_server_that_stumbles_is_asked_again() {
    let app = App::new(NO_LIMIT).await;
    Mock::given(path("/Items/m1/Download"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .expect(1)
        .mount(&app.server)
        .await;
    app.video(ResponseTemplate::new(200).set_body_bytes(VIDEO)).await;
    app.task(&app.start().expect("started")).await.expect("downloaded");
    assert_eq!(app.entry().state, State::Done);
}

#[tokio::test]
async fn a_pause_doesnt_wait_for_the_next_try() {
    let app = App::new(NO_LIMIT).await;
    app.video(ResponseTemplate::new(503)).await;
    let flag = app.start().expect("started");
    let pause = async {
        app.asked_for_video().await;
        // It waits 4 seconds before it asks again.
        tokio::time::sleep(Duration::from_millis(300)).await;
        app.list.pause(&["m1".into()]);
        Instant::now()
    };
    let (result, paused) = tokio::join!(app.task(&flag), pause);
    assert!(matches!(result, Err(RunError::Cancelled)), "{result:?}");
    assert!(paused.elapsed() < Duration::from_secs(2), "stopped after {:?}", paused.elapsed());
    app.list.resume(&["m1".into()]);
    assert!(app.start().is_some(), "it can go on at once");
}

#[tokio::test]
async fn a_poster_left_empty_by_a_full_disk_is_fetched_again() {
    let app = App::new(NO_LIMIT).await;
    let item: Item = serde_json::from_value(json!({ "Id": "m1", "Name": "Meridian", "Type": "Movie", "ImageTags": { "Primary": "t" } })).expect("item");
    let picture = ResponseTemplate::new(200).set_body_bytes(b"picture");
    Mock::given(path("/Items/m1/Images/Primary")).respond_with(picture).expect(1).mount(&app.server).await;
    let poster = app.file().with_file_name("poster.jpg");
    std::fs::create_dir_all(poster.parent().expect("folder")).expect("folder");
    std::fs::write(&poster, b"").expect("empty");
    // Without another download. The second time it is there.
    let done = |e: &mut Entry| (e.state, e.item, e.file) = (State::Done, item.clone(), app.file().display().to_string());
    app.list.with_entry("m1", done);
    for first in [true, false] {
        assert_eq!(app.list.fill_art(&app.client).await, first);
        save_group_art(&app.client, &item, &app.file()).await;
        assert_eq!(std::fs::read(&poster).expect("poster"), b"picture");
    }
    assert_eq!(app.files(), [poster], "nothing else is left");
}

/// `/dev/full` takes a file and has no room for what is in it.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_download_that_filled_the_disk_waits_and_carries_on() {
    let app = App::new(NO_LIMIT).await;
    app.video(ResponseTemplate::new(200).set_body_bytes(VIDEO)).await;
    std::fs::create_dir_all(app.part().parent().expect("folder")).expect("folder");
    let flag = app.start().expect("started");
    // Taken as its own by a download that goes on.
    app.list.with_entry("m1", |e| e.file = app.file().display().to_string());
    std::os::unix::fs::symlink("/dev/full", app.part()).expect("link");
    let result = app.task(&flag).await;
    assert!(matches!(result, Err(RunError::DiskFull)), "{result:?}");
    assert_eq!((app.entry().state, app.entry().error), (State::Queued, None));
    assert!(app.start().is_none(), "there is no room yet");
    std::fs::remove_file(app.part()).expect("link");
    app.list.note_free(Some(100 * GB));
    let flag = app.start().expect("started by itself");
    app.task(&flag).await.expect("whole");
    assert_eq!(std::fs::read(app.file()).expect("video"), VIDEO);
}

#[tokio::test]
async fn a_refused_download_waits_or_fails_by_the_reason() {
    // Signed out: again once signed in. Gone: never.
    for (status, state) in [(401, State::Queued), (404, State::Failed)] {
        let app = App::new(NO_LIMIT).await;
        app.video(ResponseTemplate::new(status)).await;
        let result = app.task(&app.start().expect("started")).await;
        assert_eq!(matches!(result, Err(RunError::BrokeOff(_))), state == State::Queued, "{status}: {result:?}");
        assert_eq!((app.entry().state, app.entry().error.is_some()), (state, state == State::Failed), "{status}");
        assert!(app.start().is_none(), "{status}: not by itself");
    }
}

#[tokio::test]
async fn a_download_too_big_for_the_limit_writes_nothing() {
    let app = App::new(Limits { space: Some(9), ..NO_LIMIT }).await;
    let result = app.task(&app.start().expect("its size isn't known yet")).await;
    assert!(matches!(result, Err(RunError::NoSpace)), "{result:?}");
    assert_eq!(app.entry().state, State::Queued);
    assert!(app.list.no_room(&app.limits, |_| true).contains("m1"));
    assert_eq!(app.files(), Vec::<PathBuf>::new());
}

/// iOS moves the bytes itself, in the background.
#[tokio::test]
async fn an_app_can_bring_its_own_transfer() {
    let app = App::new(NO_LIMIT).await;
    let flag = app.start().expect("started");
    let mut written = Vec::new();
    let job = prepare(&app, &app.client, "m1", &flag, &mut written).await.expect("ready").expect("not there yet");
    assert!(job.resumable && job.url.contains("/Items/m1/Download"));
    assert_eq!((&job.part, &job.file), (&app.part(), &app.file()));
    assert!(written.contains(&job.part), "a delete meanwhile takes it along");
    std::fs::write(&job.part, VIDEO).expect("arrived");
    assert_eq!(job.cut_short().await, None);
    complete(&app.list, "m1", &job).await.expect("renamed");
    assert!(app.list.close("m1", &flag, &written).is_none());
    app.list.ended("m1", &flag, Ok(()), false).0.expect("done");
    assert_eq!((app.entry().state, app.entry().bytes), (State::Done, 10));
}

fn watched(id: &str, user: &str) -> Entry {
    Entry {
        id: id.into(),
        item: Item { id: id.into(), kind: ItemKind::Movie, ..Item::default() },
        state: State::Done,
        server_id: "s1".into(),
        user_id: user.into(),
        played: true,
        last_played: Some("2026-01-01T00:00:00Z".into()),
        pending_sync: true,
        ..Entry::default()
    }
}

#[tokio::test]
async fn progress_made_offline_goes_to_its_own_account() {
    let app = App::new(NO_LIMIT).await;
    let list = Downloads::default();
    let stopped = Entry { played: false, position_ticks: 700, ..watched("stopped", "u1") };
    list.with_entries(|es| es.extend([watched("gone", "u1"), watched("seen", "u1"), stopped, watched("theirs", "u2")]));
    Mock::given(path("/Items/seen"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Id": "seen" })))
        .mount(&app.server)
        .await;
    // It was never played there, so this is its first play.
    for (id, body) in [("seen", json!({ "Played": true, "PlayCount": 1 })), ("stopped", json!({ "PlaybackPositionTicks": 700 }))] {
        Mock::given(method("POST"))
            .and(path(format!("/UserItems/{id}/UserData")))
            .and(body_partial_json(body))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&app.server)
            .await;
    }
    assert_eq!(list.send_progress(&app.client, &me()).await.count, 2);
    let waiting = list.with_entries(|es| es.iter().filter(|e| e.pending_sync).map(|e| e.id.clone()).collect::<Vec<_>>());
    assert_eq!(waiting.expect("list"), ["theirs"], "one gone from the server has nowhere to go");
}

#[tokio::test]
async fn progress_waits_while_the_server_is_away() {
    let app = App::new(NO_LIMIT).await;
    let list = Downloads::default();
    list.with_entries(|es| es.extend([watched("a", "u1"), watched("b", "u1")]));
    Mock::given(path("/Items/a")).respond_with(ResponseTemplate::new(503)).expect(1).mount(&app.server).await;
    Mock::given(path("/Items/b")).respond_with(ResponseTemplate::new(200)).expect(0).mount(&app.server).await;
    assert_eq!(list.send_progress(&app.client, &me()).await.count, 0);
    assert_eq!(list.with_entries(|es| es.iter().all(|e| e.pending_sync)), Some(true));
}

#[tokio::test]
async fn one_title_the_server_cannot_answer_holds_up_no_other() {
    let app = App::new(NO_LIMIT).await;
    let list = Downloads::default();
    list.with_entries(|es| es.extend([watched("broken", "u1"), watched("refused", "u1"), watched("fine", "u1")]));
    Mock::given(path("/Items/broken")).respond_with(ResponseTemplate::new(500)).mount(&app.server).await;
    for id in ["refused", "fine"] {
        let item = json!({ "Id": id });
        Mock::given(path(format!("/Items/{id}"))).respond_with(ResponseTemplate::new(200).set_body_json(item)).mount(&app.server).await;
    }
    for (id, status) in [("refused", 500), ("fine", 200)] {
        Mock::given(method("POST"))
            .and(path(format!("/UserItems/{id}/UserData")))
            .respond_with(ResponseTemplate::new(status))
            .expect(1)
            .mount(&app.server)
            .await;
    }
    assert_eq!(list.send_progress(&app.client, &me()).await.count, 1);
    let waiting = list.with_entries(|es| es.iter().filter(|e| e.pending_sync).map(|e| e.id.clone()).collect::<Vec<_>>());
    assert_eq!(waiting.expect("list"), ["broken", "refused"], "they are tried again on the next pass");
}

fn at(minutes_ago: i64) -> String {
    kuragari_core::dates::text(store::unix_now() - minutes_ago * 60).unwrap()
}

/// Streamed by `account` until the server went away.
fn streamed(list: &Downloads, id: &str, ticks: i64, finished: bool, account: &(String, String)) -> bool {
    let source = MediaSource { id: id.into(), ..MediaSource::default() };
    let kept = list.keep_streamed(&Item { id: id.into(), ..Item::default() }, &source, ticks, finished, at(5), account);
    // Its own report gives up.
    list.stop_reported(id, Some(account), ticks, finished, false);
    kept
}

#[tokio::test]
async fn where_a_stream_stopped_is_sent_later() {
    let app = App::new(NO_LIMIT).await;
    let list = Downloads::default();
    assert!(streamed(&list, "half", 300, false, &me()) && streamed(&list, "half", 700, false, &me()));
    assert!(streamed(&list, "seen", 900, true, &me()));
    assert_eq!(list.with_entries(|es| (es.len(), es.iter().all(|e| e.removed))), Some((2, true)), "no downloads to show");
    // Its place was taken over on another device.
    assert!(streamed(&list, "elsewhere", 700, false, &me()));
    for (id, last) in [("half", at(6)), ("seen", at(6)), ("elsewhere", at(1))] {
        let item = json!({ "Id": id, "UserData": { "PlayCount": 1, "LastPlayedDate": last } });
        Mock::given(path(format!("/Items/{id}"))).respond_with(ResponseTemplate::new(200).set_body_json(item)).mount(&app.server).await;
    }
    for (id, body, times) in [
        ("half", json!({ "PlaybackPositionTicks": 700 }), 1),
        ("seen", json!({ "PlaybackPositionTicks": 0, "Played": true }), 1),
        ("elsewhere", json!({}), 0),
    ] {
        Mock::given(method("POST"))
            .and(path(format!("/UserItems/{id}/UserData")))
            .and(body_partial_json(body))
            .respond_with(ResponseTemplate::new(200))
            .expect(times)
            .mount(&app.server)
            .await;
    }
    assert_eq!(list.send_progress(&app.client, &me()).await.count, 2);
    list.with_entries(drop_removed);
    assert_eq!(list.with_entries(|es| es.len()), Some(0));
}

#[test]
fn a_stream_goes_on_where_it_stopped_before_the_server_knows() {
    let list = Downloads::default();
    streamed(&list, "film", 700, false, &me());
    let sent = |last: Option<String>| {
        let user_data = jellyfin::UserData { playback_position_ticks: 100, last_played_date: last, ..Default::default() };
        Item { id: "film".into(), user_data: Some(user_data), ..Item::default() }
    };
    let from = |item: Item, account: &(String, String)| list.with_unsent(item, account).user_data.map(|u| u.playback_position_ticks);
    assert_eq!(from(sent(Some(at(6))), &me()), Some(700));
    assert_eq!(from(sent(Some(at(1))), &me()), Some(100), "played on elsewhere since");
    let other = ("s1".to_string(), "u2".to_string());
    assert_eq!(from(sent(None), &other), Some(100), "somebody else's place");
}

#[tokio::test]
async fn two_users_stream_and_download_the_same_film() {
    let app = App::new(NO_LIMIT).await;
    let list = Downloads::default();
    let other = ("s1".to_string(), "u2".to_string());
    let film = || Item { id: "m1".into(), kind: ItemKind::Movie, ..Item::default() };
    assert!(streamed(&list, "m1", 700, false, &other) && streamed(&list, "m1", 300, false, &me()));
    // The one who downloads it gets a download of their own.
    assert_eq!(list.add(&[film()], &other, now_unix()), 1);
    assert_eq!(list.add(&[film()], &me(), now_unix()), 0, "downloaded already");
    let all = |list: &Downloads| {
        let raw = list.saved().expect("saved").0;
        parse_list(raw).expect("list").0.into_iter().map(|e| (e.user_id, e.position_ticks, e.removed)).collect::<Vec<_>>()
    };
    let now = vec![("u2".to_string(), 700, false), ("u1".to_string(), 300, true)];
    assert_eq!(all(&list), now);
    let list = Downloads::new(parse_list(list.saved().expect("saved").0).expect("list"), Default::default());
    assert_eq!(list.with_entries(|es| es.len()), Some(1), "one is only kept aside");
    assert_eq!(all(&list), now, "after a restart");
    Mock::given(method("POST"))
        .and(path("/UserItems/m1/UserData"))
        .and(body_partial_json(json!({ "PlaybackPositionTicks": 300 })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&app.server)
        .await;
    assert_eq!(list.send_progress(&app.client, &me()).await.count, 1);
    assert_eq!(all(&list), now[..1]);
    // The other way round: theirs makes way for my download.
    let list = Downloads::default();
    streamed(&list, "m1", 700, false, &other);
    assert_eq!(list.add(&[film()], &me(), now_unix()), 1);
    assert_eq!(all(&list), [("u1".to_string(), 0, false), ("u2".to_string(), 700, true)]);
}

#[test]
fn what_is_kept_aside_follows_its_title() {
    let list = Downloads::default();
    let other = ("s1".to_string(), "u2".to_string());
    let film = Item { id: "film".into(), kind: ItemKind::Movie, ..Item::default() };
    let place = || list.with_unsent(Item { id: "film".into(), ..Item::default() }, &me()).user_data.map(|u| u.playback_position_ticks);
    list.add(std::slice::from_ref(&film), &other, 1);
    streamed(&list, "film", 700, false, &me());
    // Started over, and undone.
    let was = list.unwatch(&["film".into()], &me());
    assert_eq!(place(), None);
    list.rewatched(&was);
    assert_eq!(place(), Some(700));
    // Theirs is gone, and I download it.
    list.with_entries(|es| es.clear());
    assert_eq!(list.add(&[film], &me(), 1), 1);
    assert_eq!(list.with_entry("film", |e| (e.position_ticks, e.pending_sync, e.removed)), Some((700, true, false)));
}

/// A stream while Undo is offered for another user's download.
#[test]
fn a_kept_stream_leaves_undo_of_a_delete_alone() {
    let list = Downloads::default();
    let other = ("s1".to_string(), "u2".to_string());
    list.add(&[Item { id: "film".into(), kind: ItemKind::Movie, ..Item::default() }], &other, 1);
    list.trash(&["film".into()]);
    assert!(streamed(&list, "film", 700, false, &me()));
    assert_eq!(list.with_entries(|es| es.len()), Some(0), "nothing in its place");
    let film = Item { id: "film".into(), ..Item::default() };
    assert_eq!(list.with_unsent(film, &me()).user_data.map(|u| u.playback_position_ticks), Some(700));
}

/// Home as the server sent it, and what of it changes with what `list` knows.
fn on_home(list: &Downloads, items: &[serde_json::Value]) -> (Vec<String>, Vec<(String, f32, bool)>) {
    let device = DeviceInfo { client: "t".into(), device: "t".into(), device_id: "t".into(), version: "1".into() };
    let client = Client::new("http://localhost", device).expect("client");
    let items: Vec<Item> = items.iter().map(|i| serde_json::from_value(i.clone()).expect("item")).collect();
    let mut sent = OnHome::default();
    sent.add(&items);
    let unsent = |i: Item| list.with_unsent(i, &me());
    let changed = sent.unsent(&client, unsent);
    let cards = changed.iter().map(|u| u.card(false)).map(|c| (c.id.clone(), c.progress, c.played)).collect();
    (go_on_with(items, unsent).into_iter().map(|i| i.id).collect(), cards)
}

#[test]
fn home_keeps_what_the_server_knows_better() {
    let list = Downloads::default();
    let film = |ticks: i64, played: bool, ago: i64| json!({ "Id": "film", "Type": "Movie", "RunTimeTicks": 1000,
        "UserData": { "PlaybackPositionTicks": ticks, "PlayedPercentage": ticks as f64 / 10.0, "Played": played, "LastPlayedDate": at(ago) } });
    let one = |id: &str| vec![id.to_string()];
    assert_eq!(on_home(&list, &[film(500, false, 60)]), (one("film"), vec![]));
    // Stopped here five minutes ago.
    streamed(&list, "film", 700, false, &me());
    assert_eq!(on_home(&list, &[film(500, false, 60)]).1, [("film".into(), 0.7, false)]);
    assert_eq!(on_home(&list, &[film(900, false, 1)]), (one("film"), vec![]), "another device got further since");
    assert!(on_home(&list, &[film(0, true, 60)]).1[0].2, "it was watched before, and still is");
    // Seen to its end.
    streamed(&list, "film", 1000, true, &me());
    let (going_on, changed) = on_home(&list, &[film(500, false, 60)]);
    assert_eq!((going_on, changed), (vec![], vec![("film".into(), 0.0, true)]));
    assert_eq!(on_home(&list, &[film(0, true, 60)]), (one("film"), vec![]), "one that is watched again stays");
}

#[test]
fn home_knows_a_film_watched_in_another_cut() {
    let list = Downloads::default();
    let source = |id: &str, ticks: i64| MediaSource { id: id.into(), run_time_ticks: Some(ticks), ..MediaSource::default() };
    let (short, long) = (source("film", 60_000_000_000), source("long", 80_000_000_000));
    let film = Item { id: "film".into(), media_sources: vec![short, long.clone()], ..Item::default() };
    let sent = json!({ "Id": "film", "Type": "Movie", "RunTimeTicks": 60_000_000_000i64,
        "MediaSources": [{ "Id": "film", "RunTimeTicks": 60_000_000_000i64 }, { "Id": "long", "RunTimeTicks": 80_000_000_000i64 }],
        "UserData": { "PlaybackPositionTicks": 30_000_000_000i64, "LastPlayedDate": at(60) } });
    // Its place there says nothing about the one that shows.
    list.keep_streamed(&film, &long, 50_000_000_000, false, at(5), &me());
    assert_eq!(on_home(&list, std::slice::from_ref(&sent)), (vec!["film".into()], vec![]));
    // That it was seen to its end does.
    list.keep_streamed(&film, &long, 80_000_000_000, true, at(4), &me());
    assert_eq!(on_home(&list, &[sent]), (vec![], vec![("film".into(), 0.0, true)]));
}

#[test]
fn a_report_only_settles_the_stop_it_was_for() {
    let list = Downloads::default();
    let pending = || list.with_entries(|es| es.iter().map(|e| (e.position_ticks, e.played, e.pending_sync)).collect::<Vec<_>>());
    let source = MediaSource { id: "film".into(), ..MediaSource::default() };
    let stop = |ticks, finished| list.keep_streamed(&Item { id: "film".into(), ..Item::default() }, &source, ticks, finished, at(0), &me());
    let told = |ticks, finished| {
        assert!(list.stop_reported("film", Some(&me()), ticks, finished, true));
        list.with_entries(drop_removed);
    };
    stop(300, false);
    stop(700, false);
    told(300, false);
    assert_eq!(pending(), Some(vec![(700, false, true)]), "of the stop before");
    told(700, false);
    assert_eq!(pending(), Some(vec![]));
    // Watched to the end while the server was away, then opened again.
    stop(900, true);
    list.stop_reported("film", Some(&me()), 900, true, false);
    stop(50, false);
    told(50, false);
    assert_eq!(pending(), Some(vec![(50, true, true)]), "it was watched, and the report didn't say so");
}

#[tokio::test]
async fn a_newer_place_elsewhere_stays_when_it_was_watched_here() {
    let app = App::new(NO_LIMIT).await;
    let list = Downloads::default();
    streamed(&list, "film", 900, true, &me());
    streamed(&list, "film", 50, false, &me());
    let there = json!({ "Id": "film", "UserData": { "PlaybackPositionTicks": 600, "PlayCount": 1, "LastPlayedDate": at(1) } });
    let now: Item = serde_json::from_value(there.clone()).expect("item");
    let data = list.with_unsent(now, &me()).user_data.expect("data");
    assert_eq!((data.playback_position_ticks, data.played), (600, true));
    Mock::given(path("/Items/film")).respond_with(ResponseTemplate::new(200).set_body_json(there)).mount(&app.server).await;
    Mock::given(method("POST"))
        .and(path("/UserItems/film/UserData"))
        .and(body_partial_json(json!({ "PlaybackPositionTicks": 600, "Played": true })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&app.server)
        .await;
    assert_eq!(list.send_progress(&app.client, &me()).await.count, 1);
}

#[tokio::test]
async fn a_place_waits_while_something_else_answers_for_the_server() {
    // Every address says 404, as a reverse proxy does for a stopped container.
    let app = App::new(NO_LIMIT).await;
    app.server.reset().await;
    let list = Downloads::default();
    streamed(&list, "film", 700, false, &me());
    assert_eq!(list.send_progress(&app.client, &me()).await.count, 0);
    assert_eq!(list.with_entry("film", |e| e.pending_sync), Some(true));
    is_up(&app.server).await;
    Mock::given(path("/Items")).respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": [], "TotalRecordCount": 0 }))).mount(&app.server).await;
    list.send_progress(&app.client, &me()).await;
    assert_eq!(list.with_entry("film", |e| e.pending_sync), Some(false), "the server has no such title");
}

#[test]
fn a_place_taken_away_by_hand_doesnt_come_back() {
    let list = Downloads::default();
    let pending = |id: &str| list.with_entry(id, |e| (e.position_ticks, e.pending_sync));
    streamed(&list, "film", 700, false, &me());
    let dropped = list.drop_place("film", &me());
    assert_eq!(pending("film"), Some((700, false)));
    list.unsent_again(&dropped, |_| true);
    assert_eq!(pending("film"), Some((700, true)), "Undo");
    streamed(&list, "seen", 900, true, &me());
    streamed(&list, "seen", 50, false, &me());
    let dropped = list.drop_place("seen", &me());
    assert_eq!(pending("seen"), Some((0, true)), "still to be marked watched");
    list.unsent_again(&dropped, |_| true);
    assert_eq!(pending("seen"), Some((50, true)));
}

#[test]
fn a_mark_made_by_hand_counts_over_progress_not_sent_yet() {
    let list = Downloads::default();
    let mut episode = watched("episode", "u1");
    episode.item.season_id = Some("season".into());
    let left_off = Entry { played: false, position_ticks: 700, ..watched("left off", "u1") };
    list.with_entries(|es| es.extend([watched("film", "u1"), episode, left_off, watched("theirs", "u2")]));
    let waiting = || list.with_entries(|es| es.iter().filter(|e| e.pending_sync).map(|e| e.id.clone()).collect::<Vec<_>>()).expect("list");
    let ids = ["film", "season", "left off", "theirs"].map(String::from);
    let dropped = list.drop_unsent(&ids, false, &me());
    assert_eq!(waiting(), ["left off", "theirs"], "a place it was left at says nothing else");
    // Undone, but for one of them.
    list.unsent_again(&dropped, |id| id != "episode");
    assert_eq!(waiting(), ["film", "left off", "theirs"]);
    let dropped = list.drop_unsent(&ids, true, &me());
    assert_eq!(waiting(), ["film", "theirs"]);
    list.with_entry("left off", |e| e.position_ticks = 900);
    list.unsent_again(&dropped, |_| true);
    assert_eq!(waiting(), ["film", "theirs"], "not over what was played since");
    // As a whole season is marked, and undone.
    let dropped = list.drop_unsent(&ids[..1], false, &me());
    let was = list.unwatch(&ids[..1], &me());
    list.with_entry("film", |e| was[0].put_back(e));
    list.unsent_again(&dropped, |_| true);
    assert_eq!(list.with_entry("film", |e| (e.played, e.pending_sync)), Some((true, true)));
    // Deleted after watching: on the list only until it is sent.
    list.with_entry("film", |e| e.removed = true);
    let dropped = list.drop_unsent(&ids, false, &me());
    list.with_entries(kuragari_core::downloads::drop_removed);
    list.unsent_again(&dropped, |_| true);
    assert_eq!(list.with_entry("film", |e| (e.removed, e.pending_sync, e.played)), Some((true, true, true)));
}

/// What versions before this module wrote has to come back the same.
#[test]
fn a_saved_list_is_written_back_as_it_was() {
    let saved = json!([
        {
            "id": "m1", "state": "done", "error": null, "server_fault": false, "file": "/dl/Meridian.mkv", "bytes": 10,
            "total": 10, "quality": 4, "added": 1_700_000_000, "position_ticks": 500, "played": true,
            "last_played": "2026-01-01T00:00:00Z", "pending_sync": true, "removed": false, "watched_at": 1_700_000_500,
            "again": false, "again_since": 0, "server_id": "s1", "user_id": "u1", "validator": "\"tag\"",
            "expected": { "quality": 4, "bytes": 10 }, "auto": true, "listed": true, "seen_on_anilist": true,
            "subtitles": [{ "path": "/dl/a.srt", "title": "English", "language": "eng", "index": 2 }],
            "segments": [{ "kind": "outro", "start": 1.0, "end": 2.0 }], "thumb": "/dl/a.jpg",
        },
        { "id": 5, "from": "a newer version" },
    ]);
    let rules = json!({
        "show": { "title": "Show", "sync": 3, "cleanup": { "keep_last": 2 }, "quality": 6, "left_out": true },
        "odd": "from a newer version",
    });
    let list = Downloads::new(parse_list(saved.clone()).expect("a list"), parse_rules(rules.clone()));
    let (now, trash) = list.saved().expect("saved");
    assert_eq!(trash, json!([]));
    assert_eq!(now[1], saved[1]);
    for (key, value) in saved[0].as_object().expect("entry") {
        assert_eq!(&now[0][key], value, "{key}");
    }
    assert_eq!((list.with_entries(|es| es.len()), list.rules().len()), (Some(1), 1));
    let now = list.saved_rules().expect("rules");
    assert_eq!(now["odd"], rules["odd"]);
    for (key, value) in rules["show"].as_object().expect("rule") {
        assert_eq!(&now["show"][key], value, "{key}");
    }
}

// ----- Files replaced on the server -----------------------------------------------

fn film(id: &str, size: u64, secs: i64) -> serde_json::Value {
    json!({
        "Id": id, "Name": "Meridian", "Type": "Movie", "ProductionYear": 2016, "ProviderIds": { "Tmdb": "7" },
        "MediaSources": [{ "Id": id, "Container": "mkv", "Size": size, "RunTimeTicks": secs * 10_000_000, "SupportsDirectPlay": true }],
    })
}

/// A server with only these titles, whatever is asked for.
async fn server_with(app: &App, items: &[serde_json::Value]) {
    app.server.reset().await;
    is_up(&app.server).await;
    let gone = ResponseTemplate::new(404);
    for item in items {
        let id = item["Id"].as_str().expect("an id");
        Mock::given(method("GET")).and(path(format!("/Items/{id}"))).respond_with(ResponseTemplate::new(200).set_body_json(item)).mount(&app.server).await;
        Mock::given(method("POST"))
            .and(path(format!("/UserItems/{id}/UserData")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(&app.server)
            .await;
    }
    let all = items.to_vec();
    Mock::given(method("GET"))
        .and(path("/Items"))
        .respond_with(move |r: &wiremock::Request| {
            let ids = r.url.query_pairs().find(|(k, _)| k == "ids").map(|(_, v)| v.into_owned());
            let there = all.iter().filter(|i| ids.as_ref().is_none_or(|ids| ids.split(',').any(|id| i["Id"] == id)));
            ResponseTemplate::new(200).set_body_json(json!({ "Items": there.collect::<Vec<_>>() }))
        })
        .mount(&app.server)
        .await;
    Mock::given(wiremock::matchers::any()).respond_with(gone).with_priority(10).mount(&app.server).await;
}

/// With the film "m1" downloaded: 10 bytes, 100 minutes.
async fn with_film(limits: Limits) -> App {
    let app = App::new(limits).await;
    app.video(ResponseTemplate::new(200).set_body_bytes(VIDEO)).await;
    let flag = app.start().expect("starts");
    app.task(&flag).await.expect("downloads");
    app.list.with_entry("m1", |e| {
        let secs = Some(6000 * 10_000_000);
        e.item = serde_json::from_value(film("m1", 10, 6000)).expect("an item");
        e.media_source.as_mut().expect("its file").run_time_ticks = secs;
    });
    app
}

async fn look(app: &App) -> bool {
    let (changed, looked) = app.list.look_for_newer(&app.client, &me(), |_| false).await;
    looked.expect("the server answers");
    changed
}

#[tokio::test]
async fn a_file_replaced_under_its_name_is_noticed() {
    let app = with_film(NO_LIMIT).await;
    server_with(&app, &[film("m1", 10, 6000)]).await;
    assert!(!look(&app).await);
    assert_eq!(app.entry().newer, None);

    server_with(&app, &[film("m1", 25, 6000)]).await;
    assert!(look(&app).await);
    let newer = app.entry().newer.expect("another file");
    assert_eq!((newer.source.as_str(), newer.bytes, newer.same_cut), ("m1", 25, true));
    assert!(!look(&app).await, "told once");
    // Nothing is replaced by itself.
    assert!(app.file().exists() && app.entry().playback("p".into()).is_some());

    // The old file is back.
    server_with(&app, &[film("m1", 10, 6000)]).await;
    assert!(look(&app).await && app.entry().newer.is_none());
}

/// The server had looked at the file before it was replaced: what arrived was
/// the new one already.
#[tokio::test]
async fn a_file_that_arrived_newer_than_the_server_knew_is_no_news() {
    let app = with_film(NO_LIMIT).await;
    app.list.with_entry("m1", |e| e.media_source.as_mut().expect("its file").size = Some(7));
    for size in [7, 10] {
        server_with(&app, &[film("m1", size, 6000)]).await;
        assert!(!look(&app).await, "{size}");
    }
}

#[tokio::test]
async fn a_film_under_a_new_id_is_still_the_downloaded_one() {
    let app = with_film(NO_LIMIT).await;
    let other = json!({ "Id": "x", "Name": "Meridian", "Type": "Movie", "ProductionYear": 2016, "ProviderIds": { "Tmdb": "8" } });
    server_with(&app, &[other, film("m2", 25, 6100)]).await;
    assert!(look(&app).await);
    let e = app.entry();
    assert_eq!((e.id.as_str(), e.item.id.as_str()), ("m2", "m2"));
    assert!(e.has_version("m1") && e.newer.as_ref().is_some_and(|n| !n.same_cut));
    // Its length is still that of the file that plays, and the server hears of
    // a file it knows.
    assert_eq!(e.item.run_time_ticks, Some(6000 * 10_000_000));
    assert_eq!(e.playback("p".into()).expect("plays").start.media_source_id, "m2");
    assert!(!look(&app).await, "the hint stays");
    assert!(app.entry().newer.is_some());
    // Auto-download has it.
    assert_eq!(app.list.add(&[Item { id: "m2".into(), ..Item::default() }], &me(), 2), 0);
}

#[tokio::test]
async fn a_renamed_file_is_no_newer_one() {
    let app = with_film(NO_LIMIT).await;
    server_with(&app, &[film("m2", 10, 6000)]).await;
    assert!(look(&app).await);
    let e = app.entry();
    assert_eq!((e.id.as_str(), e.newer.is_none()), ("m2", true));
    assert_eq!(e.media_source.expect("its file").id, "m2");
}

#[tokio::test]
async fn one_that_plays_or_is_there_twice_keeps_its_id() {
    let app = with_film(NO_LIMIT).await;
    server_with(&app, &[film("m2", 25, 6000)]).await;
    let (changed, _) = app.list.look_for_newer(&app.client, &me(), |_| true).await;
    assert!(!changed);
    assert_eq!(app.entry().id, "m1");
    app.list.add(&[Item { id: "m2".into(), ..Item::default() }], &me(), 2);
    assert!(!look(&app).await);
    let e = app.entry();
    assert_eq!((e.id.as_str(), e.newer.is_none()), ("m1", true));
}

/// Watched offline, and the file got another name meanwhile.
#[tokio::test]
async fn offline_progress_goes_to_the_new_id() {
    let app = with_film(NO_LIMIT).await;
    let watched = |e: &mut Entry| {
        (e.position_ticks, e.pending_sync) = (420, true);
        e.last_played = Some("2026-05-01T10:00:00Z".into());
    };
    app.list.with_entry("m1", watched);
    server_with(&app, &[film("m2", 25, 6000)]).await;
    assert_eq!(app.list.send_progress(&app.client, &me()).await.count, 1);
    assert!(!app.entry().pending_sync);
    let sent = sent_to(&app, "/UserItems/m2/UserData").await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["PlaybackPositionTicks"], 420);

    // Played there since: that comes first.
    app.list.with_entry("m1", watched);
    let mut later = film("m2", 25, 6000);
    later["UserData"] = json!({ "PlaybackPositionTicks": 900, "LastPlayedDate": "2026-05-02T10:00:00Z" });
    server_with(&app, &[later]).await;
    app.list.send_progress(&app.client, &me()).await;
    assert!(sent_to(&app, "/UserItems/m2/UserData").await.is_empty());
    assert!(!app.entry().pending_sync);
}

/// The old file is gone before the new one is there.
#[tokio::test]
async fn offline_progress_waits_for_the_title_to_come_back() {
    let app = with_film(NO_LIMIT).await;
    app.list.with_entry("m1", |e| (e.played, e.pending_sync) = (true, true));
    server_with(&app, &[]).await;
    assert_eq!(app.list.send_progress(&app.client, &me()).await.count, 0);
    let e = app.entry();
    assert!(!e.pending_sync && e.unplaced && e.played);
    assert!(!look(&app).await);

    server_with(&app, &[film("m2", 25, 6000)]).await;
    assert!(look(&app).await);
    assert!(app.entry().pending_sync && !app.entry().unplaced);
    assert_eq!(app.list.send_progress(&app.client, &me()).await.count, 1);
    let sent = sent_to(&app, "/UserItems/m2/UserData").await;
    assert_eq!((&sent[0]["Played"], &sent[0]["PlayCount"]), (&json!(true), &json!(1)));
}

#[tokio::test]
async fn a_server_that_is_away_changes_nothing() {
    let app = with_film(NO_LIMIT).await;
    app.list.with_entry("m1", |e| e.pending_sync = true);
    app.server.reset().await;
    is_up(&app.server).await;
    Mock::given(wiremock::matchers::any()).respond_with(ResponseTemplate::new(503)).mount(&app.server).await;
    let (changed, looked) = app.list.look_for_newer(&app.client, &me(), |_| false).await;
    assert!(!changed && looked.is_err());
    app.list.send_progress(&app.client, &me()).await;
    assert!(app.entry().pending_sync && !app.entry().unplaced);
}

async fn sent_to(app: &App, to: &str) -> Vec<serde_json::Value> {
    let all = app.server.received_requests().await.unwrap_or_default();
    all.iter().filter(|r| r.url.path() == to).map(|r| serde_json::from_slice(&r.body).expect("json")).collect()
}

#[tokio::test]
async fn download_again_gets_the_newer_file_and_keeps_the_progress() {
    let app = with_film(NO_LIMIT).await;
    assert!(app.list.download_again(&["m1".into()], &me(), &NO_LIMIT, 5).old.is_empty(), "there is no newer one");
    app.list.with_entry("m1", |e| (e.position_ticks, e.pending_sync, e.auto) = (420, true, true));
    let item = film("m1", 25, 6000);
    server_with(&app, std::slice::from_ref(&item)).await;
    Mock::given(path("/Items/m1/PlaybackInfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "MediaSources": item["MediaSources"], "PlaySessionId": "p" })))
        .mount(&app.server)
        .await;
    app.video(ResponseTemplate::new(200).set_body_bytes([7; 25])).await;
    look(&app).await;

    let again = app.list.download_again(&["m1".into()], &me(), &NO_LIMIT, 5);
    assert_eq!((again.old.len(), again.no_room.len()), (1, 0));
    assert!(again.files.is_none(), "the old copy stays");
    let old = app.file();
    let plays = || app.entry().playback("p".into()).map(|p| (PathBuf::from(p.start.stream_url), p.item.resume_position_ticks()));
    assert_eq!(plays(), Some((old.clone(), 420)));
    let flag = app.start().expect("starts");
    assert_eq!(plays(), Some((old.clone(), 420)), "while the new one downloads");
    app.task(&flag).await.expect("downloads");
    let e = app.entry();
    assert_eq!(plays(), Some((PathBuf::from(&e.file), 420)));
    assert!(app.list.let_go(|_| true).is_none(), "the old one still plays");
    assert!(old.exists());
    app.list.delete(&app.list.let_go(|_| false).expect("the old file"));
    assert!(!old.exists() && app.list.let_go(|_| false).is_none());
    assert_eq!((e.state, e.bytes, e.position_ticks, e.pending_sync), (State::Done, 25, 420, true));
    assert!(e.newer.is_none() && !e.auto);
    assert_eq!(std::fs::read(&e.file).expect("the file"), [7; 25]);
}

#[tokio::test]
async fn an_old_copy_stays_when_the_newer_file_has_no_room() {
    let app = with_film(NO_LIMIT).await;
    server_with(&app, &[film("m1", 25, 6000)]).await;
    look(&app).await;
    let small = |space| Limits { space: Some(space), ..NO_LIMIT };
    let again = app.list.download_again(&["m1".into()], &me(), &small(24), 5);
    assert_eq!((again.old.len(), again.no_room.len()), (0, 1));
    assert_eq!(app.entry().state, State::Done);
    assert!(app.file().exists());
    // The old one makes room for it.
    let again = app.list.download_again(&["m1".into()], &me(), &small(25), 5);
    assert_eq!(again.old.len(), 1);
    let going = again.files.expect("the old file");
    assert!(app.start().is_none(), "not before the old file is gone");
    app.list.delete(&going);
    assert!(app.files().is_empty());
    assert!(app.start().is_some());
}

#[tokio::test]
async fn a_place_in_the_old_cut_goes_with_its_file() {
    let app = with_film(NO_LIMIT).await;
    server_with(&app, &[film("m1", 25, 7500)]).await;
    look(&app).await;
    app.list.download_again(&["m1".into()], &me(), &NO_LIMIT, 5);
    app.list.with_entry("m1", |e| (e.state, e.file, e.position_ticks) = (State::Done, app.file().display().to_string(), 420));
    let from = || app.entry().playback("p".into()).expect("plays").item.resume_position_ticks();
    assert_eq!(from(), 0, "the new file is another cut");
    // The old one played on meanwhile.
    app.list.with_entry("m1", |e| e.position_ticks = 500);
    app.list.note_stopped("m1");
    assert_eq!(app.entry().position_ticks, 0);
    // The new one is begun before the old one's file is deleted.
    assert!(app.list.note_progress("m1", 300, false, true, "2026-05-01T10:00:00Z".into()));
    app.list.note_stopped("m1");
    assert_eq!(from(), 300);
    assert!(app.list.let_go(|_| false).is_some());
    assert_eq!((app.entry().position_ticks, app.entry().pending_sync), (300, true));
}

#[tokio::test]
async fn an_old_copy_that_is_gone_no_longer_counts_as_here() {
    let app = with_film(NO_LIMIT).await;
    server_with(&app, &[film("m1", 25, 6000)]).await;
    look(&app).await;
    app.list.download_again(&["m1".into()], &me(), &NO_LIMIT, 5);
    assert!(!app.list.look_for_files(false, |_| Some(10)));
    assert!(app.list.look_for_files(false, |_| None));
    assert!(!app.entry().is_here() && app.entry().state == State::Queued);
    assert_eq!(app.entry().takes(), 0);
    assert!(app.list.look_for_files(true, |_| Some(10)), "its drive is back");
    assert!(app.entry().is_here());
}

#[tokio::test]
async fn both_copies_count_while_a_newer_file_downloads() {
    let app = with_film(NO_LIMIT).await;
    server_with(&app, &[film("m1", 25, 6000)]).await;
    look(&app).await;
    let both = Limits { space: Some(35), ..NO_LIMIT };
    let again = app.list.download_again(&["m1".into()], &me(), &both, 5);
    assert!(again.old.len() == 1 && again.files.is_none(), "room for both");
    assert_eq!(app.entry().takes(), 10);
    assert!(app.list.no_room(&both, |_| true).is_empty());
    assert_eq!(app.list.no_room(&Limits { space: Some(34), ..NO_LIMIT }, |_| true).len(), 1);
}

#[tokio::test]
async fn deleting_a_download_takes_its_old_copy_along() {
    let app = with_film(NO_LIMIT).await;
    server_with(&app, &[film("m1", 25, 6000)]).await;
    look(&app).await;
    app.list.download_again(&["m1".into()], &me(), &NO_LIMIT, 5);
    let old = PathBuf::from(&app.entry().old.expect("the old copy").file);
    let (batch, _) = app.list.trash(&["m1".into()]);
    app.list.restore(batch);
    assert!(app.entry().is_here(), "Undo brings both back");
    app.list.trash(&["m1".into()]);
    let going = app.list.commit(|_, _| true, false).and_then(|c| c.files).expect("the files");
    assert!(old.exists());
    app.list.delete(&going);
    assert!(app.files().is_empty());
}

#[tokio::test]
async fn an_episode_is_found_by_its_number() {
    let app = with_film(NO_LIMIT).await;
    let episode = |id: &str, n: i32, size: u64| {
        json!({
            "Id": id, "Name": "Low Water", "Type": "Episode", "SeriesId": "s", "SeriesName": "Show", "SeasonId": "s1",
            "ParentIndexNumber": 1, "IndexNumber": n, "MediaSources": [{ "Id": id, "Size": size }],
        })
    };
    app.list.with_entry("m1", |e| e.item = serde_json::from_value(episode("m1", 2, 10)).expect("an item"));
    let mut missing = episode("missing", 2, 0);
    missing["LocationType"] = json!("Virtual");
    server_with(&app, &[episode("e1", 1, 30), missing.clone(), episode("e2", 2, 30)]).await;
    Mock::given(path("/Shows/s/Episodes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": [episode("e1", 1, 30), missing, episode("e2", 2, 30)] })))
        .with_priority(1)
        .mount(&app.server)
        .await;
    assert!(look(&app).await);
    assert_eq!((app.entry().id.as_str(), app.entry().newer.map(|n| n.bytes)), ("e2", Some(30)));
}

/// Its show's folder has another name: `id` is found by the show's.
async fn with_renamed_show(app: &App, name: &str, imdb: Option<&str>) {
    let episode = |id: &str, series: &str, name: &str, size: u64| {
        json!({
            "Id": id, "Name": name, "Type": "Episode", "SeriesId": series, "SeriesName": "Ghosts",
            "ParentIndexNumber": 1, "IndexNumber": 2, "MediaSources": [{ "Id": id, "Size": size }],
        })
    };
    let mut old = episode("m1", "old", "Gorilla War", 10);
    let mut new = episode("e2", "new", name, 30);
    if let Some(imdb) = imdb {
        old["ProviderIds"] = json!({ "Imdb": "tt1" });
        new["ProviderIds"] = json!({ "Imdb": imdb });
    }
    app.list.with_entry("m1", |e| e.item = serde_json::from_value(old).expect("an item"));
    let show = json!({ "Id": "new", "Name": "Ghosts", "Type": "Series" });
    server_with(app, &[show, new.clone()]).await;
    Mock::given(path("/Items"))
        .and(wiremock::matchers::query_param("searchTerm", "Ghosts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": [{ "Id": "new", "Name": "Ghosts", "Type": "Series" }] })))
        .with_priority(1)
        .mount(&app.server)
        .await;
    Mock::given(path("/Shows/new/Episodes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": [new] })))
        .with_priority(1)
        .mount(&app.server)
        .await;
}

#[tokio::test]
async fn a_renamed_show_keeps_its_settings() {
    let app = with_film(NO_LIMIT).await;
    let rule = ShowRule { sync: 3, ..ShowRule::default() };
    app.list.with_rules(|r| r.insert("old".into(), rule));
    with_renamed_show(&app, "Gorilla war", None).await;
    assert!(look(&app).await);
    assert_eq!(app.entry().id, "e2");
    let rules = app.list.rules();
    assert_eq!((rules.get("new").map(|r| r.sync), rules.contains_key("old")), (Some(3), false));
}

#[tokio::test]
async fn another_show_of_the_same_name_is_left_alone() {
    for (name, imdb) in [("Hello!", None), ("Gorilla War", Some("tt2"))] {
        let app = with_film(NO_LIMIT).await;
        with_renamed_show(&app, name, imdb).await;
        assert!(!look(&app).await, "{name}");
        assert_eq!(app.entry().id, "m1");
    }
}

#[tokio::test]
async fn offline_progress_waits_for_a_file_that_comes_back_under_its_name() {
    let app = with_film(NO_LIMIT).await;
    app.list.with_entry("m1", |e| {
        (e.played, e.pending_sync, e.removed) = (true, true, true);
        e.last_played = kuragari_core::dates::text(store::unix_now());
    });
    server_with(&app, &[]).await;
    app.list.send_progress(&app.client, &me()).await;
    assert_eq!(app.list.with_entries(drop_removed), Some(false), "deleted, but not told of yet");
    server_with(&app, &[film("m1", 25, 6000)]).await;
    assert!(look(&app).await);
    assert_eq!(app.list.send_progress(&app.client, &me()).await.count, 1);
    assert_eq!(app.list.with_entries(|es| es.len()), Some(0));
}

#[tokio::test]
async fn progress_of_a_deleted_download_does_not_wait_for_ever() {
    let app = with_film(NO_LIMIT).await;
    app.list.with_entry("m1", |e| {
        (e.unplaced, e.removed) = (true, true);
        e.last_played = Some("2020-01-01T10:00:00Z".into());
    });
    assert_eq!(app.list.with_entries(drop_removed), Some(true));
}

#[tokio::test]
async fn a_place_in_another_cut_is_not_kept() {
    let app = with_film(NO_LIMIT).await;
    app.list.with_entry("m1", |e| (e.position_ticks, e.pending_sync) = (420, true));
    server_with(&app, &[film("m2", 25, 7500)]).await;
    app.list.send_progress(&app.client, &me()).await;
    assert!(sent_to(&app, "/UserItems/m2/UserData").await.is_empty());
    look(&app).await;
    assert_eq!(app.list.download_again(&["m2".into()], &me(), &NO_LIMIT, 5).old.len(), 1);
    assert_eq!((app.entry().position_ticks, app.entry().version), (420, Some("m2".into())), "the old one goes on there");
    app.list.with_entry("m2", |e| (e.state, e.old, e.bytes) = (State::Done, None, 10));
    app.list.with_entry("m2", |e| e.newer = Some(Newer { source: "m2".into(), bytes: 25, ..Newer::default() }));
    app.list.download_again(&["m2".into()], &me(), &Limits { space: Some(25), ..NO_LIMIT }, 5);
    assert_eq!(app.entry().position_ticks, 0, "gone at once, as there is no room for both");
}

#[tokio::test]
async fn a_version_that_was_always_there_is_no_newer_file() {
    let app = with_film(NO_LIMIT).await;
    let mut both = film("m1", 10, 6000);
    both["MediaSources"] = json!([{ "Id": "m1", "Size": 10 }, { "Id": "m2", "Size": 60 }]);
    app.list.with_entry("m1", |e| e.item = serde_json::from_value(both).expect("an item"));
    server_with(&app, &[film("m2", 60, 6000)]).await;
    look(&app).await;
    assert_eq!((app.entry().id.as_str(), app.entry().newer), ("m2", None));
    assert!(!look(&app).await);
}

#[tokio::test]
async fn only_the_account_it_is_for_hears_of_a_newer_file_and_gets_it() {
    let app = with_film(NO_LIMIT).await;
    let item: jellyfin::Item = serde_json::from_value(film("m1", 25, 6000)).expect("an item");
    app.list.with_entry("m1", |e| (e.server_id, e.user_id) = me());
    let other = ("elsewhere".to_string(), "someone".to_string());
    assert!(!app.list.compare(&item, &other));
    assert!(app.list.compare(&item, &me()));
    let again = app.list.download_again(&["m1".into()], &other, &NO_LIMIT, 5);
    assert!(again.old.is_empty() && again.files.is_none() && again.others.len() == 1);
    assert_eq!(app.entry().state, State::Done);
    // A page may know it by the id it had.
    app.list.with_entry("m1", |e| e.old_ids.push("m0".into()));
    assert_eq!(app.list.download_again(&["m0".into()], &me(), &NO_LIMIT, 5).old.len(), 1);
}

#[tokio::test]
async fn the_room_of_the_old_file_goes_to_the_new_one() {
    let app = with_film(NO_LIMIT).await;
    let item: jellyfin::Item = serde_json::from_value(film("m1", 25, 6000)).expect("an item");
    app.list.compare(&item, &me());
    // Another one has waited for longer.
    app.list.with_entries(|es| {
        let waits = Entry {
            id: "w".into(),
            item: jellyfin::Item { id: "w".into(), ..Default::default() },
            expected: Some(Expected { quality: 0, bytes: 10 }),
            ..Entry::default()
        };
        es.insert(0, waits);
    });
    let limits = Limits { space: Some(30), ..NO_LIMIT };
    let again = app.list.download_again(&["m1".into()], &me(), &limits, 5);
    let start = || app.list.start_next(&me(), &limits, || true).unwrap().into_iter().map(|(id, _)| id).collect::<Vec<_>>();
    assert!(start().is_empty(), "the room is taken");
    app.list.delete(&again.files.expect("the old file"));
    assert_eq!(start(), ["m1"]);
}

/// When a newer file that was just seen has settled.
fn later() -> i64 {
    now_unix() + 600
}

/// Takes over what the server says is watched, as the apps do.
fn told(app: &App, item: &Item) {
    if let Some(data) = &item.user_data {
        app.list.with_entry(&item.id, |e| app.list.take_watch(e, data, WatchedAt { rule: Default::default(), by_chapters: false }));
    }
}

/// What [`Downloads::replace_next`] starts on, with its old file deleted.
async fn replaced(app: &App, limits: &Limits, may_start: bool) -> Vec<String> {
    let again = app.list.replace_next(&app.client, &me(), limits, || may_start, |_| false, |item| told(&app, item), later()).await;
    if let Some(files) = &again.files {
        app.list.delete(files);
    }
    again.old.into_iter().map(|e| e.id).collect()
}

/// Two finished films, both replaced on the server by one of 25 bytes.
async fn two_replaced() -> App {
    let app = with_film(NO_LIMIT).await;
    app.list.with_entries(|es| {
        let mut second = es[0].clone();
        (second.id, second.item.id) = ("m2".into(), "m2".into());
        second.file = format!("{}.2", second.file);
        if let Some(source) = &mut second.media_source {
            source.id = "m2".into();
        }
        es.push(second);
    });
    server_with(&app, &[film("m1", 25, 6000), film("m2", 25, 6000)]).await;
    look(&app).await;
    app
}

#[tokio::test]
async fn newer_files_replace_the_downloads_one_at_a_time() {
    let app = two_replaced().await;
    app.list.with_entry("m1", |e| (e.auto, e.position_ticks) = (true, 420));
    assert!(replaced(&app, &NO_LIMIT, false).await.is_empty(), "nothing may download now");
    assert!(replaced(&app, &Limits { at_once: 0, ..NO_LIMIT }, true).await.is_empty(), "there is no slot for it");
    assert!(app.file().exists());

    assert_eq!(replaced(&app, &NO_LIMIT, true).await, ["m1"]);
    let e = app.entry();
    assert_eq!((e.state, e.auto, e.added, e.position_ticks), (State::Queued, true, 1, 420));
    // Also when it fails: the other copy still plays.
    for state in [State::Queued, State::Downloading, State::Failed, State::Paused] {
        app.list.with_entry("m1", |e| e.state = state);
        assert!(replaced(&app, &NO_LIMIT, true).await.is_empty(), "{state:?}");
    }
    app.list.with_entry("m1", |e| e.state = State::Queued);
    Mock::given(path("/Items/m1/PlaybackInfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "MediaSources": film("m1", 25, 6000)["MediaSources"], "PlaySessionId": "p" })))
        .with_priority(1)
        .mount(&app.server)
        .await;
    app.video(ResponseTemplate::new(200).set_body_bytes([7; 25])).await;
    let flag = app.start().expect("starts");
    app.task(&flag).await.expect("downloads");
    assert_eq!((app.entry().state, app.entry().replacing), (State::Done, false));
    assert_eq!(replaced(&app, &NO_LIMIT, true).await, ["m2"]);
}

#[tokio::test]
async fn what_would_lose_something_is_not_replaced_unasked() {
    type Change = fn(&mut Entry);
    let cases: [(&str, Change); 3] = [
        ("watched", |e| e.played = true),
        ("left in another cut", |e| {
            e.position_ticks = 420;
            e.newer.as_mut().expect("a newer one").same_cut = false;
        }),
        ("of another account", |e| e.user_id = "u2".into()),
    ];
    for (why, change) in cases {
        let app = two_replaced().await;
        app.list.with_entry("m1", change);
        assert_eq!(replaced(&app, &NO_LIMIT, true).await, ["m2"], "{why}");
        assert!(app.entry().newer.is_some(), "it can still be asked for");
    }
    let app = two_replaced().await;
    assert!(app.list.replace_next(&app.client, &me(), &NO_LIMIT, || true, |_| true, |item| told(&app, item), later()).await.old.is_empty(), "while it plays");
    app.list.hold(&["m1".into()]);
    assert_eq!(replaced(&app, &NO_LIMIT, true).await, ["m2"], "a mark on it can still be undone");
}

#[tokio::test]
async fn a_newer_file_says_that_it_comes_by_itself_only_when_it_does() {
    let app = two_replaced().await;
    app.list.with_entry("m1", |e| e.played = true);
    let coming = app.list.coming_newer(&me(), &NO_LIMIT);
    assert_eq!(coming, HashSet::from(["m2".to_owned()]), "also before it has settled");
    let texts = |coming: &HashSet<String>| app.list.with_entries(|es| es.iter().map(|e| newer_text(e, coming)).collect::<Vec<_>>()).expect("the list");
    assert_eq!(texts(&coming), ["Newer file on the server · 1 KB", "Newer file, downloads by itself soon"]);
    app.list.hold(&["m2".into()]);
    app.list.with_entry("m1", |e| (e.played, e.replacing, e.state) = (false, true, State::Downloading));
    assert_eq!(app.list.coming_newer(&me(), &NO_LIMIT), coming, "after the one on its way, and once a mark on it can't be undone");
    app.list.with_entry("m1", |e| e.state = State::Failed);
    assert!(app.list.coming_newer(&me(), &NO_LIMIT).is_empty(), "one that failed stops the others");
}

#[tokio::test]
async fn one_without_room_does_not_hold_up_the_next() {
    let app = two_replaced().await;
    app.list.with_entry("m1", |e| e.newer.as_mut().expect("a newer one").bytes = 500);
    let limits = Limits { space: Some(100), ..NO_LIMIT };
    assert_eq!(replaced(&app, &limits, true).await, ["m2"]);
    assert_eq!(app.entry().state, State::Done);
}

#[tokio::test]
async fn an_old_copy_stays_until_the_server_shows_its_newer_file_again() {
    let app = two_replaced().await;
    app.server.reset().await;
    is_up(&app.server).await;
    assert!(replaced(&app, &NO_LIMIT, true).await.is_empty(), "the server isn't there");
    // Still being copied when it was seen first.
    server_with(&app, &[film("m1", 30, 6000), film("m2", 30, 6000)]).await;
    let again = app.list.replace_next(&app.client, &me(), &NO_LIMIT, || true, |_| false, |item| told(&app, item), later()).await;
    assert!(again.changed && again.old.is_empty());
    let soon = app.list.replace_next(&app.client, &me(), &NO_LIMIT, || true, |_| false, |item| told(&app, item), now_unix()).await;
    assert!(soon.old.is_empty(), "it may still change");
    assert!(app.file().exists());
    assert_eq!(replaced(&app, &NO_LIMIT, true).await, ["m1"]);
    app.list.with_entry("m1", |e| e.auto = true);
    let key = group_key(&app.entry().item);
    assert!(app.list.with_entries(|es| drop_unwanted(es, &key, &HashSet::new())).expect("the list").is_empty());
}

#[tokio::test]
async fn an_original_is_not_replaced_by_a_conversion() {
    let app = two_replaced().await;
    assert!(replaced(&app, &Limits { quality: 4, ..NO_LIMIT }, true).await.is_empty());
}

#[tokio::test]
async fn one_watched_or_left_in_another_cut_elsewhere_is_not_replaced() {
    let elsewhere = [(true, 0, 6000), (false, 3_000, 7500)];
    for (played, position, length) in elsewhere {
        let app = with_film(NO_LIMIT).await;
        let mut there = film("m1", 25, length);
        there["UserData"] = json!({ "Played": played, "PlaybackPositionTicks": position, "LastPlayedDate": "2030-01-01T10:00:00Z" });
        server_with(&app, &[there]).await;
        look(&app).await;
        assert_eq!((app.entry().played, app.entry().position_ticks), (false, 0), "not known here yet");
        assert!(replaced(&app, &NO_LIMIT, true).await.is_empty());
        assert!(app.file().exists() && app.entry().newer.is_some());
        assert_eq!((app.entry().played, app.entry().position_ticks), (played, position));
    }
}

/// A Matroska file that reaches `secs` seconds.
fn sound(secs: u8) -> Vec<u8> {
    // 0x0400 ms is about a second.
    let mut file = vec![0x1A, 0x45, 0xDF, 0xA3, 0x84, 0, 0, 0, 0, 0x2A, 0xD7, 0xB1, 0x83, 0x0F, 0x42, 0x40];
    file.extend([0x1F, 0x43, 0xB6, 0x75, 0x40, 0x10, 0xE7, 0x82, secs * 4, 0x00]);
    file
}

const SMALLER: Limits = Limits { space: None, at_once: 2, quality: 4 };

/// "m1" downloaded in a lower quality: in English, with Japanese and German
/// left out.
async fn converted(limits: Limits) -> App {
    let app = App::new(limits).await;
    let audio = |index: i32, language: &str| json!({ "Index": index, "Type": "Audio", "Language": language, "Title": format!("{language} 2.0") });
    let source = json!({ "Id": "m1", "Container": "mkv", "SupportsDirectPlay": true, "RunTimeTicks": 600_000_000u64, "DefaultAudioStreamIndex": 1,
        "MediaStreams": [audio(1, "eng"), audio(2, "jpn"), audio(3, "ger"), audio(4, "fre")] });
    let info = json!({ "MediaSources": [source], "PlaySessionId": "p" });
    Mock::given(path("/Items/m1/PlaybackInfo")).respond_with(ResponseTemplate::new(200).set_body_json(info)).with_priority(1).mount(&app.server).await;
    let video = ResponseTemplate::new(200).set_body_bytes(sound(60));
    Mock::given(path("/Videos/m1/stream.mkv")).and(query_param("videoBitRate", "3808000")).respond_with(video).mount(&app.server).await;
    app.task(&app.start().expect("started")).await.expect("downloaded");
    app
}

impl App {
    async fn answers_audio(&self, index: &str, answer: ResponseTemplate) {
        Mock::given(path("/Videos/m1/stream.mkv"))
            .and(query_param("audioStreamIndex", index))
            .and(query_param("maxFramerate", "1"))
            .respond_with(answer)
            .mount(&self.server)
            .await;
    }

    fn next_audio(&self) -> Vec<AudioJob> {
        self.list.next_audio(&self.client, &self.limits, |_| true)
    }

    async fn get_audio(&self, job: &AudioJob) -> bool {
        let end = self.list.fetch_audio(&self.client, job, || true).await;
        self.list.audio_ended(&job.key, Some(&job.part), end).await
    }

    fn languages(&self) -> Vec<(i32, String)> {
        let playback = self.entry().playback("p".into()).expect("playable");
        playback.start.more_audio.iter().map(|a| (a.index, a.language.clone().unwrap_or_default())).collect()
    }
}

#[tokio::test]
async fn a_smaller_download_gets_the_other_preferred_languages_after_the_video() {
    let app = converted(SMALLER).await;
    app.answers_audio("2", ResponseTemplate::new(200).set_body_bytes(sound(60))).await;
    app.answers_audio("3", ResponseTemplate::new(200).set_body_bytes(sound(60))).await;
    assert_eq!((app.entry().state, app.files().len(), app.languages()), (State::Done, 1, vec![]), "it plays without them");
    let jobs = app.next_audio();
    assert_eq!(jobs.len(), 2, "not French, which nobody asked for, nor English, which it has");
    assert!(jobs.iter().all(|j| is_audio(&j.key) && !j.url.contains("tok")), "the token belongs in the header");
    assert!(app.next_audio().is_empty(), "they are on their way");
    for job in &jobs {
        assert!(app.get_audio(job).await);
    }
    assert_eq!(app.languages(), [(2, "jpn".into()), (3, "ger".into())]);
    assert!(app.next_audio().is_empty());
    let video = std::fs::metadata(app.file()).expect("video").len();
    assert_eq!(app.entry().size(), video + 2 * sound(60).len() as u64);
    // They go with the video.
    let gone = app.list.with_entries(std::mem::take).expect("list");
    app.list.delete(&app.list.discard(gone).expect("files to delete"));
    assert_eq!(app.files(), Vec::<PathBuf>::new());
}

#[tokio::test]
async fn an_audio_file_that_comes_incomplete_is_given_up_after_a_few_tries() {
    let app = converted(Limits { at_once: 1, ..SMALLER }).await;
    app.answers_audio("2", ResponseTemplate::new(200).set_body_bytes(sound(20))).await;
    let job = app.next_audio().pop().expect("Japanese");
    assert!(app.get_audio(&job).await, "a failure is noted");
    assert_eq!((app.files().len(), app.entry().more_audio[0].tries), (1, 1));
    let next = app.next_audio();
    assert!(next.iter().all(|j| j.key != job.key) && next.len() == 1, "the others don't wait for it");
    app.list.with_entry("m1", |e| e.more_audio[0].tries = 4);
    assert!(!app.list.wants_audio(&job.key));
}

#[tokio::test]
async fn a_server_that_is_away_costs_an_audio_file_no_try() {
    let app = converted(SMALLER).await;
    app.answers_audio("2", ResponseTemplate::new(503)).await;
    let job = app.next_audio().remove(0);
    assert!(!app.get_audio(&job).await);
    assert_eq!(app.entry().more_audio[0].tries, 0);
    assert!(app.list.wants_audio(&job.key) && app.next_audio().is_empty(), "it waits a while");
}

#[tokio::test]
async fn an_audio_track_the_server_cannot_convert_is_given_up() {
    let app = converted(SMALLER).await;
    app.answers_audio("2", ResponseTemplate::new(500)).await;
    let job = app.next_audio().remove(0);
    assert!(app.get_audio(&job).await);
    assert_eq!(app.entry().more_audio[0].tries, 1);
}

#[tokio::test]
async fn a_disk_that_is_away_costs_an_audio_file_no_try() {
    let app = converted(SMALLER).await;
    let job = app.next_audio().remove(0);
    // Its folder can't be written to.
    std::fs::create_dir(&job.part).expect("in the way");
    assert_eq!(app.list.fetch_audio(&app.client, &job, || true).await, AudioEnd::NotSaved);
    assert!(!app.list.audio_ended(&job.key, Some(&job.part), AudioEnd::NotSaved).await);
    assert_eq!(app.entry().more_audio[0].tries, 0);
}

#[tokio::test]
async fn an_audio_file_that_is_deleted_stops_while_the_server_still_thinks() {
    let app = converted(SMALLER).await;
    app.answers_audio("2", ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(50))).await;
    let job = app.next_audio().remove(0);
    let gone = app.list.with_entries(std::mem::take).expect("list");
    app.list.discard(gone);
    let end = tokio::time::timeout(std::time::Duration::from_secs(10), app.list.fetch_audio(&app.client, &job, || true)).await;
    assert_eq!(end.expect("stopped"), AudioEnd::Lost);
}

#[tokio::test]
async fn no_audio_comes_from_a_file_that_replaced_the_downloaded_one() {
    let app = converted(SMALLER).await;
    let job = app.next_audio().remove(0);
    app.list.with_entry("m1", |e| e.newer = Some(kuragari_core::downloads::Newer { source: "other".into(), ..Default::default() }));
    assert!(app.next_audio().is_empty() && !app.list.wants_audio(&job.key));
}

#[tokio::test]
async fn an_audio_file_that_arrives_after_its_download_was_deleted_goes_too() {
    let app = converted(SMALLER).await;
    let job = app.next_audio().remove(0);
    std::fs::write(&job.part, sound(60)).expect("arrived");
    let gone = app.list.with_entries(std::mem::take).expect("list");
    app.list.discard(gone);
    assert!(app.list.audio_to_stop(true).contains(&job.key));
    assert!(!app.list.audio_ended(&job.key, Some(&job.part), AudioEnd::Arrived).await);
    assert!(!job.part.exists());
}

#[tokio::test]
async fn audio_files_stay_under_the_space_limit() {
    let app = converted(SMALLER).await;
    // A minute of sound takes up to 1.9 MB.
    let tight = Limits { space: Some(2_000_000), ..SMALLER };
    assert_eq!(app.list.next_audio(&app.client, &tight, |_| true).len(), 1);
    // The first one counts while it is on its way.
    assert!(app.list.next_audio(&app.client, &tight, |_| true).is_empty());
}

/// Against the server of `scripts/dev-jellyfin.sh`, at `JELLYFIN_TEST_URL`: an
/// English track and a Japanese one, each a tone of its own.
#[tokio::test]
async fn a_real_server_sends_the_language_it_is_asked_for() {
    let Some(url) = std::env::var("JELLYFIN_TEST_URL").ok().filter(|s| !s.is_empty()) else {
        eprintln!("JELLYFIN_TEST_URL not set; skipping");
        return;
    };
    let device =
        DeviceInfo { client: "Kuragari".into(), version: "0.1.0".into(), device: "test box".into(), device_id: "more-audio-test".into() };
    let client = Client::new(&url, device).expect("client");
    client.authenticate_by_name("demo", "demo").await.expect("sign in");
    let session = client.session().expect("session");
    let me = (session.server_id, session.user_id);
    let query = jellyfin::ItemsQuery { recursive: Some(true), include_item_types: vec![ItemKind::Movie], ..Default::default() };
    let films = client.items(&query).await.expect("films");
    let film = films.items.iter().find(|i| i.name.starts_with("Another Test Movie")).expect("the test film").clone();
    let app = App { list: Downloads::default(), limits: SMALLER, dir: tempfile::tempdir().expect("folder"), server: MockServer::start().await, client };
    app.list.add(std::slice::from_ref(&film), &me, 1);
    let (id, flag) = app.list.start_next(&me, &app.limits, || true).expect("may start").pop().expect("started");
    let job = prepare(&app, &app.client, &id, &flag, &mut Vec::new()).await.expect("ready").expect("a video to get");
    fetch(&app, &app.client, &id, &job, &flag).await.expect("the video");
    complete(&app.list, &id, &job).await.expect("its name");
    app.list.close(&id, &flag, &[]);
    app.list.ended(&id, &flag, Ok(()), false).0.expect("done");
    let jobs = app.next_audio();
    assert_eq!(jobs.len(), 1, "Japanese, as the video is in English");
    assert!(app.get_audio(&jobs[0]).await);
    let start = app.list.with_entry(&id, |e| e.playback("p".into())).flatten().expect("playable").start;
    assert_eq!(start.more_audio.len(), 1);
    if let Ok(keep) = std::env::var("KEEP_DOWNLOADS") {
        std::fs::copy(&start.stream_url, format!("{keep}/video.mkv")).expect("copied");
        std::fs::copy(&start.more_audio[0].url, format!("{keep}/beside.mka")).expect("copied");
    }
}

const MINUTE: i64 = 60 * jellyfin::TICKS_PER_SECOND;

/// The film "film" is downloaded, left at 5 minutes when the server was last
/// asked. Then it was played here without the server, up to `minutes`.
fn watched_offline(minutes: i64) -> Downloads {
    let list = Downloads::default();
    let source = MediaSource { id: "film".into(), ..MediaSource::default() };
    let film = Entry {
        played: false,
        pending_sync: false,
        last_played: Some(at(600)),
        position_ticks: 5 * MINUTE,
        media_source: Some(source),
        item: Item { id: "film".into(), name: "Meridian".into(), kind: ItemKind::Movie, ..Item::default() },
        ..watched("film", "u1")
    };
    list.with_entries(|es| es.push(film));
    play_offline(&list, minutes);
    list
}

fn play_offline(list: &Downloads, minutes: i64) {
    list.note_progress("film", minutes * MINUTE, false, true, at(1));
    list.stop_reported("film", Some(&me()), minutes * MINUTE, false, false);
}

/// Another device left it there half an hour ago, before it was played here.
async fn is_there(app: &App, minutes: i64, played: bool) -> Item {
    let data = json!({ "PlaybackPositionTicks": minutes * MINUTE, "Played": played, "PlayCount": 1, "LastPlayedDate": at(30) });
    let film = json!({ "Id": "film", "Name": "Meridian", "Type": "Movie", "UserData": data });
    app.server.reset().await;
    is_up(&app.server).await;
    Mock::given(method("GET")).and(path("/Items/film")).respond_with(ResponseTemplate::new(200).set_body_json(&film)).mount(&app.server).await;
    Mock::given(method("POST")).and(path("/UserItems/film/UserData")).respond_with(ResponseTemplate::new(200)).mount(&app.server).await;
    serde_json::from_value(film).expect("item")
}

/// The places the server was told, in minutes.
async fn places_sent(app: &App) -> Vec<i64> {
    let all = app.server.received_requests().await.expect("recorded");
    let sent = all.iter().filter(|r| r.method.as_str() == "POST");
    sent.map(|r| r.body_json::<serde_json::Value>().expect("json")["PlaybackPositionTicks"].as_i64().expect("a place") / MINUTE).collect()
}

fn place(list: &Downloads) -> (i64, bool, bool) {
    list.with_entry("film", |e| (e.position_ticks / MINUTE, e.played, e.pending_sync)).expect("listed")
}

#[tokio::test]
async fn a_place_further_on_another_device_stays() {
    let app = App::new(NO_LIMIT).await;
    let list = watched_offline(7);
    let there = is_there(&app, 40, false).await;
    // Before anything is sent, too.
    assert_eq!(list.with_unsent(there.clone(), &me()).resume_position_ticks(), 40 * MINUTE);

    let sent = list.send_progress(&app.client, &me()).await;
    assert_eq!((sent.count, sent.changed, places_sent(&app).await), (0, true, vec![]));
    let (message, button) = kept_text(&sent.kept, false).expect("something to say");
    assert_eq!((message.as_str(), button.as_str()), ("Meridian stays at 40:00, where you left it on another device", "Use 7:00"));
    // As the apps do with it.
    let data = sent.kept[0].there.user_data.clone().expect("data");
    list.with_entry("film", |e| list.take_watch(e, &data, WatchedAt { rule: Default::default(), by_chapters: false }));
    assert_eq!(place(&list), (40, false, false), "playback goes on there");

    // The place from here is wanted after all.
    list.use_places_from_here(&sent.kept, &me());
    assert_eq!(place(&list), (7, false, true));
    let sent = list.send_progress(&app.client, &me()).await;
    assert_eq!((sent.count, sent.kept.len(), places_sent(&app).await), (1, 0, vec![7]));
}

#[tokio::test]
async fn a_title_finished_on_another_device_gets_no_old_place() {
    let app = App::new(NO_LIMIT).await;
    let list = watched_offline(7);
    is_there(&app, 0, true).await;
    let sent = list.send_progress(&app.client, &me()).await;
    assert!(places_sent(&app).await.is_empty());
    let (message, button) = kept_text(&sent.kept, false).expect("something to say");
    assert_eq!((message.as_str(), button.as_str()), ("Meridian stays watched, as you left it on another device", "Use 7:00"));
}

#[tokio::test]
async fn the_place_from_here_counts_when_it_is_further_or_nothing_moved() {
    let app = App::new(NO_LIMIT).await;
    // Watched on from the old place, or jumped to the right one: past it.
    for (here, there) in [(50, 40), (40, 40), (1, 5), (7, 3)] {
        let list = watched_offline(here);
        is_there(&app, there, false).await;
        let sent = list.send_progress(&app.client, &me()).await;
        assert_eq!((sent.count, sent.kept.len(), places_sent(&app).await), (1, 0, vec![here]), "{here} here, {there} there");
    }
    // Seen to its end here.
    let list = watched_offline(7);
    list.note_progress("film", 0, true, true, at(1));
    list.stop_reported("film", Some(&me()), 0, true, false);
    is_there(&app, 40, false).await;
    assert_eq!(list.send_progress(&app.client, &me()).await.count, 1);
    assert_eq!(place(&list), (0, true, false));
}

#[tokio::test]
async fn the_server_hears_nothing_older_from_an_open_player() {
    let app = App::new(NO_LIMIT).await;
    // The second time it plays without the server.
    let list = watched_offline(6);
    list.note_progress("film", 7 * MINUTE, false, true, at(1));
    is_there(&app, 40, false).await;
    let may = async |minutes: i64| list.may_report(&app.client, &me(), "film", minutes * MINUTE).await.expect("an answer");
    assert!(!may(7).await);
    let sent = list.send_progress(&app.client, &me()).await;
    assert!(sent.kept.is_empty() && !sent.changed, "it may get further yet");
    assert_eq!((place(&list), places_sent(&app).await), ((7, false, true), vec![]));

    // Jumped to where it was left. From here on going back counts.
    assert!(may(41).await);
    list.note_progress("film", 41 * MINUTE, false, true, at(0));
    list.with_entry("film", |e| e.take_report(41 * MINUTE));
    play_offline(&list, 20);
    is_there(&app, 41, false).await;
    assert!(may(20).await);
    assert_eq!(list.send_progress(&app.client, &me()).await.count, 1);
    assert_eq!(places_sent(&app).await, [20]);
}

#[tokio::test]
async fn reports_from_here_are_no_other_device() {
    let app = App::new(NO_LIMIT).await;
    let list = watched_offline(7);
    // Its last report made the server call it watched, then it went back.
    list.with_entry("film", |e| {
        e.item.run_time_ticks = Some(100 * MINUTE);
        e.take_report(95 * MINUTE)
    });
    play_offline(&list, 50);
    is_there(&app, 0, true).await;
    let sent = list.send_progress(&app.client, &me()).await;
    assert_eq!((sent.count, sent.kept.len(), places_sent(&app).await), (1, 0, vec![50]));
}

#[tokio::test]
async fn unwatched_on_another_device_stays_unwatched() {
    let app = App::new(NO_LIMIT).await;
    let list = watched_offline(7);
    list.with_entry("film", |e| {
        e.played = true;
        e.begun_from.as_mut().expect("a place").played = true;
    });
    is_there(&app, 0, false).await;
    assert_eq!(list.send_progress(&app.client, &me()).await.count, 1);
    let all = app.server.received_requests().await.expect("recorded");
    let sent = all.iter().find(|r| r.method.as_str() == "POST").expect("sent").body_json::<serde_json::Value>().expect("json");
    assert_eq!((&sent["PlaybackPositionTicks"], &sent["Played"]), (&json!(7 * MINUTE), &json!(null)));
}

#[tokio::test]
async fn the_button_takes_nothing_back_that_was_played_since() {
    let app = App::new(NO_LIMIT).await;
    let list = watched_offline(7);
    is_there(&app, 40, false).await;
    let kept = list.send_progress(&app.client, &me()).await.kept;
    // Played on from there, which the server has heard.
    list.note_progress("film", 42 * MINUTE, false, true, at(0));
    list.with_entry("film", |e| e.take_report(42 * MINUTE));
    list.stop_reported("film", Some(&me()), 42 * MINUTE, false, true);
    list.use_places_from_here(&kept, &me());
    assert_eq!(place(&list), (42, false, false));
}

/// The iPhone offers it at the next start if nobody saw it before.
#[tokio::test]
async fn a_saved_offer_is_good_until_the_title_is_played_on() {
    let app = App::new(NO_LIMIT).await;
    let list = watched_offline(7);
    is_there(&app, 40, false).await;
    let kept = list.send_progress(&app.client, &me()).await.kept;
    let still = async || list.still_kept(&app.client, &kept, &me()).await.map(|k| k.len());
    assert_eq!(still().await.expect("asked"), 1);
    assert!(list.still_kept(&app.client, &kept, &("s1".into(), "u2".into())).await.expect("asked").is_empty(), "somebody else's");
    // Finished on the other device meanwhile.
    is_there(&app, 0, true).await;
    assert_eq!(still().await.expect("asked"), 0);
    // Not known while the server is away or fails, or a proxy answers for it.
    for status in [503, 500, 404] {
        app.server.reset().await;
        Mock::given(wiremock::matchers::any()).respond_with(ResponseTemplate::new(status)).mount(&app.server).await;
        assert!(still().await.is_err(), "{status}");
    }
    // Played on here.
    is_there(&app, 40, false).await;
    list.note_progress("film", 42 * MINUTE, false, true, at(0));
    assert_eq!(still().await.expect("asked"), 0);
}

#[tokio::test]
async fn a_file_replaced_on_the_server_gets_no_old_place_either() {
    let app = App::new(NO_LIMIT).await;
    let list = watched_offline(7);
    list.with_entry("film", |e| e.item.provider_ids.insert("Tmdb".into(), "7".into()));
    app.server.reset().await;
    is_up(&app.server).await;
    let data = json!({ "PlaybackPositionTicks": 40 * MINUTE, "Played": false, "PlayCount": 1, "LastPlayedDate": at(30) });
    let film = json!({ "Id": "new", "Name": "Meridian", "Type": "Movie", "ProviderIds": { "Tmdb": "7" }, "UserData": data });
    Mock::given(path("/Items/film")).respond_with(ResponseTemplate::new(404)).mount(&app.server).await;
    for at in ["/Items/new", "/Items"] {
        let body = if at == "/Items" { json!({ "Items": [film], "TotalRecordCount": 1 }) } else { film.clone() };
        Mock::given(path(at)).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(&app.server).await;
    }
    let sent = list.send_progress(&app.client, &me()).await;
    assert_eq!((sent.count, sent.kept.len()), (0, 1));
    let all = app.server.received_requests().await.expect("recorded");
    assert!(!all.iter().any(|r| r.method.as_str() == "POST" && r.url.path().contains("/new")));
}

#[tokio::test]
async fn places_from_here_can_be_used_after_the_download_is_gone() {
    let app = App::new(NO_LIMIT).await;
    let list = watched_offline(7);
    is_there(&app, 0, true).await;
    let kept = list.send_progress(&app.client, &me()).await.kept;
    list.with_entries(|es| es.clear());
    list.use_places_from_here(&kept, &me());
    list.send_progress(&app.client, &me()).await;
    assert_eq!(places_sent(&app).await, [7]);
    assert_eq!(list.with_entries(|es| es.len()), Some(0));
}
