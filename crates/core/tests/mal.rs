//! MyAnimeList the whole way: signing in with one's own client ID, alone and
//! beside AniList, as an app without a window runs it, against wiremock. No
//! real account is part of it: the stand-in answers as MyAnimeList's docs say.
//!
//! One test: the sign-ins are the process's own.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jellyfin::{Client, DeviceInfo, Item, Session};
use kuragari_core::list_entry::{Form, ListChange, PAUSED, WATCHING};
use kuragari_core::lists::editor::session::{self, Session as Editor};
use kuragari_core::lists::{self, Bucket, EntryId};
use kuragari_core::messages::MessageGroup;
use kuragari_core::my_list::AnimeOn;
use kuragari_core::tracking::{self, Change, Host, ListTitle, News, Rules, Seen, SendOffer, Service};
use serde_json::{Value, json};
use wiremock::matchers::{any, method, path, path_regex};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

struct App {
    store: store::Store,
    rt: tokio::runtime::Handle,
    dir: tempfile::TempDir,
    jellyfin: String,
    rules: Mutex<Rules>,
    opened: Mutex<Option<String>>,
    /// What each service's card says.
    cards: Mutex<BTreeMap<&'static str, (bool, String)>>,
    toasts: Mutex<Vec<String>>,
    /// What is about to be sent after signing in again.
    offers: Mutex<Vec<(String, SendOffer)>>,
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
        let session = Session { access_token: "t".into(), user_id: "u".into(), user_name: "demo".into(), server_id: "s".into() };
        Some(Client::new(&self.jellyfin, device).unwrap().with_session(session))
    }
    fn cache_dir(&self) -> &Path {
        self.dir.path()
    }
    fn rules(&self) -> Rules {
        self.rules.lock().unwrap().clone()
    }
    fn shows(&self, _: MessageGroup) -> bool {
        true
    }
    fn toast(self: &Arc<Self>, message: impl Into<String>, _: bool) {
        self.toasts.lock().unwrap().push(message.into());
    }
    fn tell(self: &Arc<Self>, news: News) {
        match news {
            News::Status { service, connected, label, .. } => {
                self.cards.lock().unwrap().insert(service.name(), (connected, label));
            }
            News::SendsWatched { message, offer } => self.offers.lock().unwrap().push((message, offer)),
            _ => {}
        }
    }
    fn changed(_: Change<'_>) {}
    fn on_main(&self, f: impl FnOnce() + Send + 'static) {
        f();
    }
    fn open_url(self: &Arc<Self>, url: &str) {
        *self.opened.lock().unwrap() = Some(url.to_owned());
    }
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

/// The user's list on one service, by its own ids.
type List = Arc<Mutex<BTreeMap<u64, Value>>>;

fn form(r: &Request) -> BTreeMap<String, String> {
    url::form_urlencoded::parse(&r.body).into_owned().collect()
}

fn json_answer(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

/// MyAnimeList has anime 1 (AniList's 101) and 9, which AniList lacks.
async fn mal_answers(server: &MockServer, list: &List) {
    let node = |id: u64| json!({ "id": id, "title": format!("Mal {id}"), "num_episodes": 12, "media_type": "tv", "status": "currently_airing", "mean": 8.44 });
    let id_of = |r: &Request| r.url.path().split('/').nth(3).unwrap().parse::<u64>().unwrap();
    let token = |r: &Request| {
        let f = form(r);
        if f["client_id"] == "web-app" {
            return ResponseTemplate::new(401).set_body_json(json!({ "error": "invalid_request", "message": "The client needs a secret" }));
        }
        assert_eq!((f["client_id"].as_str(), f["code"].as_str(), f.contains_key("client_secret")), ("my-own-id", "the-code", false));
        json_answer(json!({ "token_type": "Bearer", "expires_in": 2_415_600, "access_token": "access", "refresh_token": "refresh" }))
    };
    Mock::given(method("POST")).and(path("/v1/oauth2/token")).respond_with(token).mount(server).await;
    Mock::given(path("/v2/users/@me")).respond_with(json_answer(json!({ "id": 7, "name": "sam" }))).mount(server).await;
    let l = list.clone();
    let all = move |_: &Request| {
        let data: Vec<_> = l.lock().unwrap().iter().map(|(id, e)| json!({ "node": node(*id), "list_status": e })).collect();
        json_answer(json!({ "data": data, "paging": {} }))
    };
    Mock::given(path("/v2/users/@me/animelist")).respond_with(all).mount(server).await;
    let l = list.clone();
    let one = move |r: &Request| {
        let mut anime = node(id_of(r));
        if let Some(e) = l.lock().unwrap().get(&id_of(r)) {
            anime["my_list_status"] = e.clone();
        }
        json_answer(anime)
    };
    Mock::given(method("GET")).and(path_regex(r"^/v2/anime/\d+$")).respond_with(one).mount(server).await;
    let l = list.clone();
    let change = move |r: &Request| {
        let mut l = l.lock().unwrap();
        let e = l.entry(id_of(r)).or_insert_with(|| on_mal("watching", 0, 0));
        for (k, v) in form(r) {
            let k = if k == "num_watched_episodes" { "num_episodes_watched" } else { &k };
            e[k] = v.parse::<u32>().map_or_else(|_| v.parse::<bool>().map_or_else(|_| json!(v), |b| json!(b)), |n| json!(n));
        }
        json_answer(e.clone())
    };
    Mock::given(method("PATCH")).and(path_regex(r"^/v2/anime/\d+/my_list_status$")).respond_with(change).mount(server).await;
}

fn on_mal(status: &str, watched: u32, score: u32) -> Value {
    json!({ "status": status, "score": score, "num_episodes_watched": watched, "is_rewatching": false, "updated_at": "2026-12-01T10:00:00+00:00" })
}

/// AniList has 101, on the list of whoever is signed in, and 103, which
/// MyAnimeList lacks.
async fn anilist_answers(server: &MockServer, list: &List) {
    let list = list.clone();
    let answer = move |r: &Request| {
        let body: Value = r.body_json().unwrap();
        let (q, vars) = (body["query"].as_str().unwrap(), &body["variables"]);
        let signed_in = r.headers.contains_key("authorization");
        let mut list = list.lock().unwrap();
        let media = |entry: Option<&Value>| {
            json!({ "id": 101, "idMal": 1, "episodes": 12, "format": "TV", "status": "RELEASING", "title": { "userPreferred": "Ani 101", "romaji": "Ani 101" }, "mediaListEntry": entry })
        };
        let asks_for_account = ["Viewer", "MediaListCollection", "SaveMediaListEntry"].iter().any(|w| q.contains(w));
        assert!(signed_in || !asks_for_account, "asked for an account without one: {q}");
        let data = if q.contains("SaveMediaListEntry") {
            let e = list.entry(101).or_insert_with(|| json!({ "id": 5, "mediaId": 101 }));
            for (k, v) in vars.as_object().unwrap().iter().filter(|(_, v)| !v.is_null()) {
                e[if k == "scoreRaw" { "score" } else { k }] = v.clone();
            }
            json!({ "SaveMediaListEntry": e })
        } else if q.contains("MediaListCollection") {
            let entries: Vec<_> = list.values().map(|e| { let mut e = e.clone(); e["media"] = media(None); e }).collect();
            json!({ "MediaListCollection": { "lists": [{ "name": "Watching", "isCustomList": false, "entries": entries }] } })
        } else if q.contains("Viewer") {
            json!({ "Viewer": { "id": 3, "name": "sam" } })
        } else if q.contains("Media(id") && vars["id"] == 103 {
            json!({ "Media": { "id": 103, "idMal": null, "title": { "userPreferred": "Ani 103" } } })
        } else if q.contains("Media(id") {
            json!({ "Media": media(list.get(&101).filter(|_| signed_in)) })
        } else {
            let asked: Vec<u64> = vars["ids"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
            let known = asked.iter().any(|id| [1, 101].contains(id));
            json!({ "Page": { "pageInfo": { "hasNextPage": false }, "media": if known { vec![media(None)] } else { vec![] }, "airingSchedules": [] } })
        };
        json_answer(json!({ "data": data }))
    };
    Mock::given(method("POST")).respond_with(answer).mount(server).await;
}

struct Test {
    app: Arc<App>,
    mal: MockServer,
    on_mal: List,
    on_anilist: List,
}

/// Waits for what happens on its own, as in the app.
async fn until(what: &str, is: impl Fn() -> bool) {
    for _ in 0..400 {
        if is() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("never happened: {what}");
}

impl Test {
    fn card(&self, service: &str) -> (bool, String) {
        self.app.cards.lock().unwrap().get(service).cloned().unwrap_or_default()
    }

    async fn card_says(&self, service: &str, connected: bool, label: &str) {
        until(&format!("{service}: {label}"), || self.card(service) == (connected, label.to_owned())).await;
    }

    fn mal(&self, id: u64) -> Value {
        self.on_mal.lock().unwrap().get(&id).cloned().unwrap_or_default()
    }

    fn anilist(&self) -> Value {
        self.on_anilist.lock().unwrap().get(&101).cloned().unwrap_or_default()
    }

    fn finish(&self, n: u32) {
        let item = json!({ "Id": format!("e{n}"), "Name": "E", "Type": "Episode", "SeriesId": "show", "SeriesName": "Show", "ParentIndexNumber": 1, "IndexNumber": n, "ProviderIds": { "AniList": "101" } });
        tracking::on_finished(&self.app, serde_json::from_value(item).unwrap());
    }

    async fn edit(&self, id: EntryId, own: Service) -> Editor {
        session::open(&self.app, id, own, "Show", None, None, "this computer").await.unwrap()
    }

    async fn rows(&self) -> Vec<lists::Row> {
        let mut rows = lists::fetch(&self.app, tracking::anime_service(), true, |_| false).await.unwrap_or_else(|e| panic!("{}", e.text("this computer"))).rows;
        rows.sort_by_key(|r| r.progress);
        rows
    }
}

#[test]
fn myanimelist_alone_and_beside_anilist() {
    store::secrets::install(store::secrets::Secrets::in_memory());
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let (jellyfin, mal, anilist) = rt.block_on(async { (MockServer::start().await, MockServer::start().await, MockServer::start().await) });
    // SAFETY: only the mock servers' threads run, and they don't read this.
    unsafe {
        std::env::set_var("KURAGARI_MAL_API", mal.uri());
        std::env::set_var("KURAGARI_ANILIST_API", anilist.uri());
    }
    rt.block_on(run(jellyfin, mal, anilist));
}

async fn run(jellyfin: MockServer, mal: MockServer, anilist: MockServer) {
    let on_mal: List = Arc::new(Mutex::new([(1, self::on_mal("watching", 3, 8)), (9, self::on_mal("plan_to_watch", 0, 0))].into()));
    let on_anilist: List = Arc::default();
    mal_answers(&mal, &on_mal).await;
    anilist_answers(&anilist, &on_anilist).await;
    Mock::given(any()).respond_with(json_answer(json!({ "Items": [], "TotalRecordCount": 0 }))).mount(&jellyfin).await;
    let dir = tempfile::tempdir().unwrap();
    // As if downloaded a moment ago, so that nobody asks for the real ones.
    let lists = dir.path().join("anime-lists");
    std::fs::create_dir_all(&lists).unwrap();
    std::fs::write(lists.join(animemap::FRIBB_FILE), r#"[{"type":"TV","anidb_id":1,"anilist_id":101,"mal_id":1}]"#).unwrap();
    std::fs::write(lists.join(animemap::ANIME_LISTS_FILE), r#"<anime-list><anime anidbid="1" tvdbid="77" defaulttvdbseason="1"/></anime-list>"#).unwrap();
    let app = Arc::new(App {
        store: store::Store::open_in_memory().unwrap(),
        rt: tokio::runtime::Handle::current(),
        dir,
        jellyfin: jellyfin.uri(),
        rules: Mutex::default(),
        opened: Mutex::default(),
        cards: Mutex::default(),
        toasts: Mutex::default(),
        offers: Mutex::default(),
    });
    let t = Test { app: app.clone(), mal, on_mal, on_anilist };
    tracking::start(&app, "1.0.0");
    tracking::restored(Duration::from_secs(10)).await;

    // Without a client ID there is nothing to open.
    tracking::mal_connect(&app, "  ".into());
    assert!(app.toasts.lock().unwrap().pop().unwrap().contains("client ID"));
    assert!(app.opened.lock().unwrap().is_none());

    let browser = reqwest::Client::builder().no_proxy().build().unwrap();
    let page = async |id: &str| {
        tracking::mal_connect(&app, id.into());
        until("the page to sign in", || app.opened.lock().unwrap().is_some()).await;
        let page = url::Url::parse(&app.opened.lock().unwrap().take().unwrap()).unwrap();
        page.query_pairs().into_owned().collect::<BTreeMap<String, String>>()
    };

    // An app of the wrong type: nobody was signed out, so it says what to check.
    let asked = page("web-app").await;
    let back = format!("{}?code=the-code&state={}", asked["redirect_uri"].replace("localhost", "127.0.0.1"), asked["state"]);
    browser.get(back).send().await.unwrap();
    until("why it didn't work", || !app.toasts.lock().unwrap().is_empty()).await;
    assert!(app.toasts.lock().unwrap().pop().unwrap().contains("the app's type there is other"));
    assert!(!t.card("MyAnimeList").0);

    // Signed in in the browser, with the user's own ID.
    let asked = page("my-own-id").await;
    assert_eq!((asked["client_id"].as_str(), asked["redirect_uri"].as_str()), ("my-own-id", tracking::mal_redirect_url().as_str()));
    let back = format!("{}?code=the-code&state={}", asked["redirect_uri"].replace("localhost", "127.0.0.1"), asked["state"]);
    assert_eq!(browser.get(back).send().await.unwrap().status(), 200);
    t.card_says("MyAnimeList", true, "Signed in as sam").await;
    assert!(store::secrets::get(tracking::MAL_TOKEN).unwrap().is_some_and(|s| s.contains("refresh")));
    assert_eq!(tracking::own_client_id(&app.store, Service::MyAnimeList), "my-own-id");
    assert_eq!(tracking::anime_service(), Service::MyAnimeList);
    assert!(!tracking::is_on_mal_too(EntryId::AniList(101)), "it has the one line there is");

    // Its list, with AniList's ids where AniList has the anime.
    let rows = t.rows().await;
    let seen: Vec<_> = rows.iter().map(|r| (r.entry, r.bucket, r.progress, r.score)).collect();
    assert_eq!(seen, [(EntryId::AniList(1_000_000_009), Bucket::Planning, 0, None), (EntryId::AniList(101), Bucket::Watching, 3, Some(80))]);

    // The page of one that AniList lacks has MyAnimeList's scale.
    let its_page = tracking::anilist_client().unwrap().anime_page(1_000_000_009).await.unwrap();
    let about = lists::about::of_anilist(&its_page);
    assert_eq!((about.service, about.meta.as_str()), ("MyAnimeList", "TV · Airing · 12 episodes · ★ 8.4"));
    assert!(about.facts.contains(&("Score on MyAnimeList".into(), "★ 8.4/10".into())), "{:?}", about.facts);

    // An episode, and an edit.
    t.finish(4);
    until("episode 4 on MyAnimeList", || t.mal(1)["num_episodes_watched"] == 4).await;
    let mut e = t.edit(EntryId::AniList(101), Service::MyAnimeList).await;
    assert_eq!((e.own, e.start.now.status, e.start.now.progress.as_str(), e.start.now.score), (Service::MyAnimeList, WATCHING, "4", 80));
    assert!(!e.is_for_both());
    let form = Form { status: PAUSED, score: 90, ..e.start.now.clone() };
    assert_eq!(e.save(&app, form).await.unwrap().message, "Saved Mal 1 on MyAnimeList");
    assert_eq!((&t.mal(1)["status"], &t.mal(1)["score"]), (&json!("on_hold"), &json!(9)));
    // One that AniList lacks is edited the same way.
    let mut e = t.edit(EntryId::AniList(1_000_000_009), Service::MyAnimeList).await;
    let form = Form { progress: "2".into(), status: WATCHING, ..e.start.now.clone() };
    assert_eq!(e.save(&app, form).await.unwrap().message, "Saved Mal 9 on MyAnimeList");
    assert_eq!((&t.mal(9)["status"], &t.mal(9)["num_episodes_watched"]), (&json!("watching"), &json!(2)));

    // AniList as well: its entry is the one in the form, and the other
    // service's follows.
    t.on_anilist.lock().unwrap().insert(101, json!({ "id": 5, "mediaId": 101, "status": "CURRENT", "progress": 4, "score": 70, "repeat": 0 }));
    tracking::anilist_paste(&app, "e30.e30.c2ln".into());
    t.card_says("AniList", true, "Signed in as sam").await;
    assert_eq!(tracking::anime_service(), Service::AniList);
    // The page of an anime says where it stands on both.
    assert!(tracking::is_on_mal_too(EntryId::AniList(101)));
    assert!(!tracking::is_on_mal_too(EntryId::AniList(1_000_000_009)), "that page is MyAnimeList's");
    let line = tracking::mal_line(&app, 101, false).await.and_then(|s| s.line).unwrap();
    assert_eq!((line.service, line.state, line.label.as_str(), line.score), ("MyAnimeList", "paused", "Paused · 4 of 12", Some(Some(90))));
    assert_eq!((line.entry.as_str(), line.url.as_str(), line.scope.as_str()), ("mal:101", "https://myanimelist.net/anime/1", ""));
    let without = tracking::mal_line(&app, 103, false).await.unwrap();
    assert!(without.line.is_none() && !without.silent, "MyAnimeList doesn't have that one");
    let mut e = t.edit(EntryId::AniList(101), Service::AniList).await;
    assert_eq!((e.start.now.score, e.services().mal, e.differing().mal), (70, true, true));
    e.set_same(true);
    // What the edit says counts, not that it was to be completed.
    let completes = json!({ "item_id": "x", "label": "Ani 101", "media_id": 101, "complete": true });
    app.store.enqueue_at(store::SERVICE_MAL, "mal:complete:101", &completes, store::unix_now() + 3600).unwrap();
    let form = Form { progress: "5".into(), ..e.start.now.clone() };
    assert_eq!(e.save(&app, form).await.unwrap().message, "Saved Ani 101 on AniList and MyAnimeList");
    assert_eq!(app.store.pending(10).unwrap().len(), 0);
    assert_eq!((&t.anilist()["progress"], &t.anilist()["score"]), (&json!(5), &json!(70)));
    let there = t.mal(1);
    assert_eq!((&there["status"], &there["num_episodes_watched"], &there["score"]), (&json!("watching"), &json!(5), &json!(7)));
    let rows = t.rows().await;
    assert_eq!(rows.iter().map(|r| r.entry).collect::<Vec<_>>(), [EntryId::AniList(1_000_000_009), EntryId::AniList(101)], "one title each");

    // An episode goes to both. While MyAnimeList is down, its part waits.
    t.finish(6);
    until("episode 6 on both", || t.anilist()["progress"] == 6 && t.mal(1)["num_episodes_watched"] == 6).await;
    t.mal.reset().await;
    Mock::given(any()).respond_with(ResponseTemplate::new(503)).mount(&t.mal).await;
    t.finish(7);
    until("episode 7 on AniList", || t.anilist()["progress"] == 7).await;
    until("the rest waits", || app.store.pending(10).unwrap().iter().any(|p| p.service == store::SERVICE_MAL)).await;
    assert_eq!(t.mal(1)["num_episodes_watched"], 6);
    // The list shows what waits where its entry is the one shown.
    for id in [1_000_000_009, 101] {
        let was = lists::last_form(t.rows().await.iter().find(|r| r.entry == EntryId::AniList(id)).unwrap());
        let now = Some(Form { status: PAUSED, ..was.clone() });
        let change = ListChange { was, now, unread: false, at: 1 };
        tracking::change_later(&app, ListTitle::anime(Service::MyAnimeList, id), "Show", change).unwrap();
    }
    let shown: Vec<_> = t.rows().await.iter().map(|r| (r.entry, r.bucket)).collect();
    assert_eq!(shown, [(EntryId::AniList(1_000_000_009), Bucket::Paused), (EntryId::AniList(101), Bucket::Watching)]);
    for id in [1_000_000_009, 101] {
        tracking::drop_anilist_change(&app, Service::MyAnimeList, id);
    }
    t.mal.reset().await;
    mal_answers(&t.mal, &t.on_mal).await;
    tracking::sync_now(&app);
    until("episode 7 on MyAnimeList", || t.mal(1)["num_episodes_watched"] == 7).await;

    // Switched off for anime, it stays as it is.
    app.rules.lock().unwrap().anime = AnimeOn { mal: false, ..AnimeOn::TOGETHER };
    tracking::set_anime_on(app.rules().anime);
    t.finish(8);
    until("episode 8 on AniList", || t.anilist()["progress"] == 8).await;
    until("nothing waits", || app.store.pending(10).unwrap().is_empty()).await;
    assert_eq!(t.mal(1)["num_episodes_watched"], 7);
    assert!(!t.edit(EntryId::AniList(101), Service::AniList).await.is_for_both());
    assert!(!tracking::is_on_mal_too(EntryId::AniList(101)));

    // Its sign-in expires. What is watched until the next one waits, and goes
    // there only after an offer to undo that.
    app.rules.lock().unwrap().anime = AnimeOn::TOGETHER;
    tracking::set_anime_on(AnimeOn::TOGETHER);
    let expires_and_returns = async |episodes: [u32; 2]| {
        t.mal.reset().await;
        Mock::given(any()).respond_with(ResponseTemplate::new(401).set_body_json(json!({ "error": "invalid_token" }))).mount(&t.mal).await;
        for n in episodes {
            t.finish(n);
            until("the episode on AniList", || t.anilist()["progress"] == n).await;
            t.card_says("MyAnimeList", false, "Signed out, connect again").await;
        }
        until("both wait", || app.store.pending(10).unwrap().len() == 2).await;
        t.mal.reset().await;
        mal_answers(&t.mal, &t.on_mal).await;
        let asked = page("my-own-id").await;
        let back = format!("{}?code=the-code&state={}", asked["redirect_uri"].replace("localhost", "127.0.0.1"), asked["state"]);
        browser.get(back).send().await.unwrap();
        until("the offer", || !app.offers.lock().unwrap().is_empty()).await;
        let (message, offer) = app.offers.lock().unwrap().pop().unwrap();
        assert_eq!(message, "Sending 2 episodes of Show to MyAnimeList, watched while you were signed out");
        // Longer than sending takes.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!((&t.mal(1)["num_episodes_watched"], app.store.pending(10).unwrap().len()), (&json!(7), 2), "not while Undo shows");
        offer
    };
    let offer = expires_and_returns([9, 10]).await;
    assert!(tracking::undo_watched(&app, offer));
    assert!(app.store.pending(10).unwrap().is_empty());
    assert!(!tracking::undo_watched(&app, offer), "only once");
    // Times are whole seconds: what follows is watched after that sign-in.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let offer = expires_and_returns([11, 12]).await;
    tracking::send_watched_now(offer);
    until("episode 12 on MyAnimeList", || t.mal(1)["num_episodes_watched"] == 12).await;
    assert!(!tracking::undo_watched(&app, offer), "too late");

    // Without AniList it has the anime again, also while switched off.
    app.rules.lock().unwrap().anime = AnimeOn { mal: false, ..AnimeOn::TOGETHER };
    tracking::set_anime_on(app.rules().anime);
    tracking::disconnect(&app, Service::AniList);
    assert_eq!(tracking::anime_service(), Service::MyAnimeList);
    assert_eq!(t.rows().await.last().map(|r| (r.entry, r.progress)), Some((EntryId::AniList(101), 12)));
    tracking::disconnect(&app, Service::MyAnimeList);
    until("the sign-in is gone", || store::secrets::get(tracking::MAL_TOKEN).unwrap().is_none()).await;
    assert!(!t.card("MyAnimeList").0);
}
