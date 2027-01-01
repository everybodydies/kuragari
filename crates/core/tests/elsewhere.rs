//! What was watched without Kuragari's player, from Jellyfin's list to what
//! Simkl is sent, as an app without a window runs it, against wiremock.
//!
//! One test: the sign-ins and what is known here are the process's own.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jellyfin::{Client, DeviceInfo, Item, Session};
use kuragari_core::downloads::{Before, Dropped};
use kuragari_core::elsewhere::{self, Looks};
use kuragari_core::marking::change::{self, MarkedOne, Place};
use kuragari_core::rewatch::{self, Rewatches};
use kuragari_core::tracking::{self, Change, Host, News, Rules, Seen, Services};
use serde_json::{Value, json};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

/// A minute more than the longest time between two looks.
const LONG: Duration = Duration::from_secs(11 * 60);

struct App {
    store: store::Store,
    rt: tokio::runtime::Handle,
    dir: tempfile::TempDir,
    jellyfin: String,
    user: Mutex<&'static str>,
    rules: Mutex<Rules>,
    looks: AtomicBool,
    undo_offered: AtomicBool,
    playing: AtomicBool,
    /// The titles it was told were finished elsewhere.
    told: Mutex<Vec<String>>,
    rewatches: Rewatches,
    marking: tokio::sync::Mutex<()>,
}

impl Host for App {
    fn store(&self) -> &store::Store {
        &self.store
    }
    fn rt(&self) -> &tokio::runtime::Handle {
        &self.rt
    }
    fn jf(&self) -> Option<Client> {
        let device = DeviceInfo { client: "test".into(), device: "test".into(), device_id: "test".into(), version: "1".into() };
        let session = Session { access_token: "t".into(), user_id: (*self.user.lock().unwrap()).into(), user_name: "demo".into(), server_id: "s".into() };
        Some(Client::new(&self.jellyfin, device).unwrap().with_session(session))
    }
    fn cache_dir(&self) -> &Path {
        self.dir.path()
    }
    fn rules(&self) -> Rules {
        self.rules.lock().unwrap().clone()
    }
    fn shows(&self, _: kuragari_core::messages::MessageGroup) -> bool {
        true
    }

    fn toast(self: &Arc<Self>, _: impl Into<String>, _: bool) {}
    fn tell(self: &Arc<Self>, _: News) {}
    fn changed(_: Change<'_>) {}
    fn on_main(&self, f: impl FnOnce() + Send + 'static) {
        f();
    }
    fn open_url(self: &Arc<Self>, _: &str) {}
    async fn count_down(&self, _: Duration) {}
    fn keep_until_exit(&self, _: tokio::task::JoinHandle<()>) {}
    fn finished_here(self: &Arc<Self>, _: &Item) -> Option<Seen> {
        None
    }
    fn would_finish(self: &Arc<Self>, items: &[Item]) -> Vec<Option<Seen>> {
        vec![None; items.len()]
    }
    fn kept_series(self: &Arc<Self>, _: &str) -> Option<kuragari_core::downloads::KeptSeries> {
        None
    }

    fn unsynced_watched(&self, _: &str, _: &(String, String)) -> Vec<Item> {
        Vec::new()
    }
}

impl Looks for App {
    fn looks_elsewhere(&self) -> bool {
        self.looks.load(SeqCst)
    }
    fn undo_offered(&self) -> bool {
        self.undo_offered.load(SeqCst)
    }
    async fn is_playing(&self) -> bool {
        self.playing.load(SeqCst)
    }
    fn finished_elsewhere(self: &Arc<Self>, item: &Item) {
        self.told.lock().unwrap().push(item.id.clone());
    }
}

impl rewatch::Host for App {
    fn store(&self) -> &store::Store {
        &self.store
    }
    fn rewatches(&self) -> &Rewatches {
        &self.rewatches
    }
    fn user_id(&self) -> Option<String> {
        Some((*self.user.lock().unwrap()).into())
    }
    fn looks_elsewhere(&self) -> bool {
        elsewhere::looks(self)
    }
    fn look_elsewhere(&self) {
        elsewhere::look_now();
    }
    fn unwatched_here(self: &Arc<Self>, episodes: &[String]) {
        elsewhere::marked(self, episodes, false);
    }
    fn unwatch_downloads(self: &Arc<Self>, _: &[String]) -> Vec<Before> {
        Vec::new()
    }
    fn downloads_not_watched(self: &Arc<Self>, _: &[String]) {}
    fn downloads_rewatched(self: &Arc<Self>, _: &[Before]) {}
    fn film_again(self: &Arc<Self>, _: &str) {}
    fn check_downloads(self: &Arc<Self>) {}
}

/// As the desktop app: the next look tells of what is marked.
impl change::Host for App {
    type Hold = ();

    fn marking_turn(&self) -> &tokio::sync::Mutex<()> {
        &self.marking
    }
    fn hold(self: &Arc<Self>, _: &[String]) {}
    fn release(self: &Arc<Self>, (): ()) {}
    fn drop_unsent(self: &Arc<Self>, _: &[String], _: bool) -> Dropped {
        Dropped::default()
    }
    fn drop_place(self: &Arc<Self>, _: &str) -> Dropped {
        Dropped::default()
    }
    fn unsent_again(self: &Arc<Self>, _: &Dropped, _: impl Fn(&str) -> bool) {}
    fn downloads_marked(self: &Arc<Self>, _: &[String], _: bool) {}
    fn marked_again(&self, _: &[String]) {}
    fn downloads(&self) -> Option<&kuragari_core::downloads::Downloads> {
        None
    }
    fn downloads_changed(self: &Arc<Self>) {}
    fn watching_again(self: &Arc<Self>) {}
    fn send_soon(&self) {}
    fn newly_watched(self: &Arc<Self>, _: &[Item]) {}
    fn look_tells(&self) -> bool {
        elsewhere::looks(self)
    }
}

/// The films Jellyfin calls watched, the last watched first, and what happens
/// here while it is asked for them the next time.
#[derive(Clone, Default)]
struct Watched(Arc<Mutex<Vec<Value>>>, Arc<Mutex<Option<Meanwhile>>>);

type Meanwhile = Box<dyn FnOnce() + Send>;

/// Film `n`, watched a moment after everything before it.
fn film(n: u32) -> Value {
    let at = kuragari_core::dates::text(store::unix_now() + i64::from(n)).unwrap();
    json!({
        "Id": format!("film{n}"), "Type": "Movie", "Name": format!("Film {n}"), "ProviderIds": { "Tmdb": n.to_string() },
        "UserData": { "Played": true, "Key": format!("key{n}"), "LastPlayedDate": at },
    })
}

fn item(n: u32) -> Item {
    serde_json::from_value(film(n)).unwrap()
}

impl Watched {
    fn add(&self, n: u32) {
        self.0.lock().unwrap().insert(0, film(n));
    }

    fn remove(&self, n: u32) {
        self.0.lock().unwrap().retain(|f| f["Id"] != format!("film{n}"));
    }

    fn meanwhile(&self, f: impl FnOnce() + Send + 'static) {
        // By the app's clock, though the server's thread runs it.
        let app = tokio::runtime::Handle::current();
        *self.1.lock().unwrap() = Some(Box::new(move || {
            let _app = app.enter();
            f();
        }));
    }

    fn answer(&self, asked: &Request) -> ResponseTemplate {
        if let Some(f) = self.1.lock().unwrap().take() {
            f();
        }
        let asked = |name: &str| asked.url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
        let mut items = self.0.lock().unwrap().clone();
        let total = items.len();
        if let Some(ids) = asked("ids") {
            items = ids.split(',').map(|id| json!({ "Id": id, "Type": "Movie", "UserData": { "Played": false, "Key": id.replace("film", "key") } })).collect();
        }
        items.truncate(asked("limit").map_or(usize::MAX, |n| n.parse().unwrap()));
        ResponseTemplate::new(200).set_body_json(json!({ "Items": items, "TotalRecordCount": total, "StartIndex": 0 }))
    }
}

struct Test {
    app: Arc<App>,
    watched: Watched,
    jellyfin: MockServer,
    simkl: MockServer,
}

impl Test {
    /// Lets everything run that is due, without the clock moving.
    async fn settled(&self) {
        let count = async || self.looks().await + self.simkl.received_requests().await.unwrap().len();
        let (mut before, mut quiet) = (count().await, 0);
        while quiet < 15 {
            tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_millis(10))).await.unwrap();
            let now = count().await;
            quiet = if now == before { quiet + 1 } else { 0 };
            before = now;
        }
    }

    async fn pass(&self, time: Duration) {
        self.settled().await;
        tokio::time::advance(time).await;
        self.settled().await;
    }

    async fn pass_secs(&self, secs: u64) {
        self.pass(Duration::from_secs(secs)).await;
    }

    /// How often Jellyfin was asked.
    async fn looks(&self) -> usize {
        self.jellyfin.received_requests().await.unwrap().len()
    }

    /// Whether it was asked for all that is watched the last time, not only
    /// for the newest.
    async fn looked_at_all(&self) -> bool {
        self.jellyfin.received_requests().await.unwrap().last().unwrap().url.query_pairs().all(|(k, v)| k != "limit" || v != "50")
    }

    /// The films Simkl has heard of, each time it did.
    async fn sent(&self) -> Vec<u32> {
        let requests = self.simkl.received_requests().await.unwrap();
        let history = requests.iter().filter(|r| r.url.path() == "/sync/history");
        let films = history.flat_map(|r| r.body_json::<Value>().unwrap()["movies"].as_array().cloned().unwrap_or_default());
        films.map(|f| f["title"].as_str().unwrap().trim_start_matches("Film ").parse().unwrap()).collect()
    }

    fn told(&self) -> Vec<String> {
        self.app.told.lock().unwrap().clone()
    }

    fn saved(&self, key: &str) -> Option<Value> {
        self.app.store.get(key).unwrap()
    }
}

#[test]
fn what_is_watched_elsewhere_is_sent_once() {
    store::secrets::install(store::secrets::Secrets::in_memory());
    store::secrets::set(tracking::SIMKL_TOKEN, "token").unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let (jellyfin, simkl) = rt.block_on(async { (MockServer::start().await, MockServer::start().await) });
    // SAFETY: only the mock servers' threads run, and they don't read this.
    unsafe { std::env::set_var("KURAGARI_SIMKL_API", simkl.uri()) };

    // The servers keep a runtime of their own, whose clock goes on.
    let app_rt = tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build().unwrap();
    app_rt.block_on(async {
        // Only `advance` moves the clock: a request under way would time out.
        let (_done, wait) = std::sync::mpsc::channel::<()>();
        tokio::task::spawn_blocking(move || wait.recv());
        run(jellyfin, simkl).await;
    });
}

async fn run(jellyfin: MockServer, simkl: MockServer) {
    let watched = Watched::default();
    let list = watched.clone();
    Mock::given(method("GET")).and(path("/Items")).respond_with(move |r: &Request| list.answer(r)).mount(&jellyfin).await;
    Mock::given(method("POST"))
        .and(path("/sync/history"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "added": { "movies": 1 }, "not_found": {} })))
        .mount(&simkl)
        .await;
    let app = Arc::new(App {
        store: store::Store::open_in_memory().unwrap(),
        rt: tokio::runtime::Handle::current(),
        dir: tempfile::tempdir().unwrap(),
        jellyfin: jellyfin.uri(),
        user: Mutex::new("u"),
        rules: Mutex::default(),
        looks: AtomicBool::new(true),
        undo_offered: AtomicBool::default(),
        playing: AtomicBool::default(),
        told: Mutex::default(),
        rewatches: Rewatches::default(),
        marking: tokio::sync::Mutex::default(),
    });
    app.store.set("simkl.client_id", &"cid").unwrap();
    let t = Test { app: app.clone(), watched, jellyfin, simkl };

    // The first look only notes what is watched.
    t.watched.add(1);
    tracking::start(&app, "1.0.0");
    elsewhere::init(&app);
    t.settled().await;
    t.pass_secs(6).await;
    assert_eq!(t.looks().await, 1);
    assert_eq!(t.saved("elsewhere.known").unwrap()["total"], 1);
    assert!(elsewhere::looks(&*app));

    // Watched in another app: seen at the next look, sent once.
    t.watched.add(2);
    elsewhere::came_to_front();
    t.pass_secs(60).await;
    assert_eq!(t.looks().await, 1, "it looked just now");
    t.pass(LONG).await;
    assert_eq!((t.sent().await, t.told()), (vec![2], vec!["film2".to_owned()]));
    t.pass(LONG).await;
    assert_eq!(t.sent().await, [2]);

    // Finished in the player: the player tells the trackers itself.
    elsewhere::finished_here(&app, &item(3));
    assert!(t.saved("elsewhere.here").unwrap()["finished"]["film3"].is_object(), "a restart must not forget it");
    t.watched.add(3);
    t.pass(LONG).await;
    assert_eq!(t.saved("elsewhere.here").unwrap()["finished"], json!({}), "a look has seen it");

    // Stopped there early, though Jellyfin calls it watched. Looked at once
    // Jellyfin has settled, and not before.
    let before = t.looks().await;
    elsewhere::stopped_here(&app, &item(4));
    t.watched.add(4);
    t.pass_secs(9).await;
    assert_eq!(t.looks().await, before);
    t.pass_secs(2).await;
    assert_eq!(t.looks().await, before + 1);
    assert_eq!(t.sent().await, [2]);
    assert_eq!(t.saved("elsewhere.here").unwrap()["stopped"], json!({}));

    // Marked by hand: nothing is compared until all marks are made.
    let changing = elsewhere::changing();
    let second = elsewhere::changing();
    t.watched.add(5);
    t.pass(LONG).await;
    drop(second);
    t.pass(LONG).await;
    assert_eq!(t.looks().await, before + 1);
    // Nor while they can be undone, or something plays.
    app.undo_offered.store(true, SeqCst);
    drop(changing);
    t.pass(LONG).await;
    app.undo_offered.store(false, SeqCst);
    app.playing.store(true, SeqCst);
    t.pass(LONG).await;
    t.pass(LONG).await;
    assert_eq!(t.looks().await, before + 1);
    app.playing.store(false, SeqCst);
    t.pass(LONG).await;
    assert_eq!(t.sent().await, [2, 5]);

    // Marked unwatched here and watched again elsewhere before the next look.
    let films = ["film1".to_owned(), "film3".to_owned()];
    let kept = elsewhere::keep();
    elsewhere::marked(&app, &films, false);
    // The mark of the other one was undone.
    elsewhere::put_back(&app, &kept, &films[1..]);
    drop(elsewhere::changing());
    for n in [1, 3] {
        t.watched.remove(n);
        t.watched.add(n);
    }
    t.pass_secs(11).await;
    assert_eq!(t.sent().await, [2, 5, 1]);
    assert_eq!(t.saved("elsewhere.here").unwrap()["unwatched"], json!({}));

    // Jellyfin is away: again in half a minute.
    t.jellyfin.reset().await;
    Mock::given(method("GET")).respond_with(ResponseTemplate::new(503)).mount(&t.jellyfin).await;
    t.watched.add(6);
    elsewhere::look_now();
    t.settled().await;
    let failed = t.looks().await;
    assert!(failed > 0);
    t.jellyfin.reset().await;
    let list = t.watched.clone();
    Mock::given(method("GET")).and(path("/Items")).respond_with(move |r: &Request| list.answer(r)).mount(&t.jellyfin).await;
    t.pass_secs(29).await;
    assert_eq!(t.looks().await, 0);
    t.pass_secs(2).await;
    assert_eq!(t.sent().await, [2, 5, 1, 6]);

    // Switched off, it notes nothing and forgets what it knew.
    app.looks.store(false, SeqCst);
    elsewhere::switched(&app);
    let nothing_known = || ["elsewhere.known", "elsewhere.here", "elsewhere.looked"].iter().all(|key| t.saved(key).is_none());
    assert!(nothing_known() && !elsewhere::looks(&*app));
    elsewhere::finished_here(&app, &item(7));
    elsewhere::stopped_here(&app, &item(7));
    elsewhere::marked(&app, &films, false);
    t.watched.add(7);
    t.pass(LONG).await;
    assert!(nothing_known());
    // On again, it starts afresh.
    app.looks.store(true, SeqCst);
    elsewhere::switched(&app);
    t.settled().await;
    assert!(!nothing_known());
    t.watched.add(8);
    t.pass(LONG).await;
    assert_eq!(t.sent().await, [2, 5, 1, 6, 8]);

    // With updates off for each service there is nobody to tell either.
    let updating = |on| app.rules.lock().unwrap().updates = Services { simkl: on, anilist: on, mal: on };
    updating(false);
    elsewhere::switched(&app);
    assert!(nothing_known() && !elsewhere::looks(&*app));
    updating(true);
    elsewhere::switched(&app);
    t.settled().await;
    // One service goes, but another is still there.
    elsewhere::disconnected(&app);
    assert!(!nothing_known());
    updating(false);
    elsewhere::disconnected(&app);
    assert!(nothing_known());
    updating(true);
    elsewhere::look_now();
    t.settled().await;

    // Another account has watched other things.
    *app.user.lock().unwrap() = "somebody else";
    t.watched.add(9);
    t.pass(LONG).await;
    t.watched.add(10);
    t.pass(LONG).await;
    assert_eq!(t.sent().await, [2, 5, 1, 6, 8, 10]);

    // Marked by hand while a look runs, which may have seen half of it: the
    // next one goes through everything, and those after it needn't.
    t.pass(LONG).await;
    assert!(!t.looked_at_all().await);
    t.watched.add(11);
    t.watched.meanwhile(|| drop(elsewhere::changing()));
    elsewhere::look_now();
    t.pass_secs(1).await;
    assert_eq!(t.sent().await, [2, 5, 1, 6, 8, 10]);
    t.pass_secs(11).await;
    assert!(t.looked_at_all().await);
    assert_eq!(t.sent().await, [2, 5, 1, 6, 8, 10, 11]);
    t.pass(LONG).await;
    assert!(!t.looked_at_all().await);

    // Switched off and on while a look runs: it starts afresh all the same.
    let off = app.clone();
    t.watched.add(12);
    t.watched.meanwhile(move || {
        off.looks.store(false, SeqCst);
        elsewhere::switched(&off);
        off.looks.store(true, SeqCst);
    });
    elsewhere::look_now();
    t.pass_secs(1).await;
    assert!(nothing_known());
    t.pass(LONG).await;
    assert!(!nothing_known());
    assert_eq!(t.sent().await, [2, 5, 1, 6, 8, 10, 11]);

    // Marked by hand: the next look tells of it, and of one that is taken back
    // nobody hears. An update from before that mark stays.
    for verb in ["POST", "DELETE"] {
        let answer = ResponseTemplate::new(200).set_body_json(json!({}));
        Mock::given(method(verb)).and(path_regex("^/User(Played)?Items/")).respond_with(answer).mount(&t.jellyfin).await;
    }
    let mark = async |n: u32| match change::mark_one(&app, app.jf().unwrap(), format!("film{n}"), true, Place::Goes, 0).await {
        Ok(MarkedOne::Now(one)) => one,
        Ok(MarkedOne::Later(_)) => panic!("the server is there"),
        Err(e) => panic!("{e}"),
    };
    let kept = mark(13).await;
    t.watched.add(13);
    drop(kept);
    let taken_back = mark(14).await;
    tracking::on_marked(&app, &[item(15)], 0).unwrap();
    let waited = mark(15).await;
    for mut one in [taken_back, waited] {
        change::undo_one(&app, &mut one, 0, change::Host::marking_turn(&*app).lock().await).await.expect("undone");
    }
    // It goes by the real time, and so still waits.
    let waiting: Vec<_> = app.store.pending(9).unwrap().iter().map(|p| p.payload["item_id"].clone()).collect();
    assert_eq!(waiting, ["film15"]);
    t.pass(LONG).await;
    t.pass(LONG).await;
    assert_eq!(t.sent().await, [2, 5, 1, 6, 8, 10, 11, 13]);
}
