//! Both services at a stand-in server each.

use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::lists::picks::ListsView;

const ON_SIMKL: EntryId = EntryId::Simkl(Catalog::Anime, 70);
const MATCHED: &str = "AniList splits this series into parts. This is the one you're at.";

struct App {
    store: Store,
    anime: AnimeOn,
    watched: u32,
    twin: Option<EntryId>,
}

impl Desk for App {
    fn store(&self) -> &Store {
        &self.store
    }
    fn device(&self) -> &str {
        "this iPhone"
    }
    fn anime_on(&self) -> AnimeOn {
        self.anime
    }
    async fn matcher(&self) -> Arc<Matcher> {
        Arc::new(Matcher { unchecked: false, ..Matcher::bare(ListsView::default(), Arc::new(|_| false)) })
    }
    async fn simkl_lists(&self) {}
    fn progress(&self, _: EntryId) -> u32 {
        self.watched
    }
    fn twin(&self, _: EntryId) -> Option<EntryId> {
        self.twin
    }
}

struct Services {
    servers: [MockServer; 2],
    anilist: anilist::Client,
    simkl: simkl::Client,
    app: App,
}

async fn services() -> Services {
    let servers = [MockServer::start().await, MockServer::start().await];
    let app = trackers::AppInfo::new("kuragari-test", "1.0");
    Services {
        anilist: anilist::Client::with_options("a.b.c", &servers[0].uri(), app.clone()),
        simkl: simkl::Client::with_options("id", simkl::Grant::legacy("token"), &servers[1].uri(), app),
        servers,
        app: App { store: Store::open_in_memory().unwrap(), anime: AnimeOn::TOGETHER, watched: 0, twin: None },
    }
}

fn answer(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

impl Services {
    /// AniList has a show of 12 episodes, and one that goes on from it.
    async fn anilist_has(&self, id: u64, sequel: Option<u64>) {
        let edges: Vec<_> = sequel
            .iter()
            .map(|s| json!({ "relationType": "SEQUEL", "node": { "type": "ANIME", "id": s, "format": "TV", "episodes": 12, "title": { "userPreferred": "Later" } } }))
            .collect();
        let media = json!({ "id": id, "format": "TV", "episodes": 12, "title": { "userPreferred": format!("Part {id}") }, "relations": { "edges": edges } });
        Mock::given(method("POST")).and(body_partial_json(json!({ "variables": { "id": id } }))).respond_with(answer(json!({ "data": { "Media": media } }))).mount(&self.servers[0]).await;
    }

    async fn anilist_says(&self, status: u16) {
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(status)).mount(&self.servers[0]).await;
    }

    async fn simkl_has(&self, ids: Value) {
        let page = json!({
            "title": "Whole", "ids": ids, "anime_type": "tv", "total_episodes": 24,
            "relations": [
                { "title": "Extra", "ids": { "simkl": 72 }, "type": "anime", "anime_type": "special", "relation_type": "side story" },
                { "title": "Next", "ids": { "simkl": 71 }, "type": "anime", "anime_type": "tv", "relation_type": "sequel" },
            ],
            "similar": (100..140).map(|id| json!({ "title": "Like it", "ids": { "simkl": id }, "type": "anime" })).collect::<Vec<_>>(),
        });
        Mock::given(path("/anime/70")).respond_with(answer(page)).mount(&self.servers[1]).await;
        Mock::given(path("/sync/watched")).respond_with(ResponseTemplate::new(500)).mount(&self.servers[1]).await;
    }

    async fn read(&self, entry: EntryId) -> (Result<Page, String>, bool) {
        let on = Clients { anilist: Some(&self.anilist), simkl: Some(&self.simkl) };
        let (read, missed) = noting(read(&self.app, on, entry)).await;
        (read.map(|(page, _)| page), missed.is_some())
    }
}

#[tokio::test]
async fn an_anime_of_simkls_shows_as_it_is_on_anilist() {
    let mut s = services().await;
    s.simkl_has(json!({ "simkl": 70, "anilist": "1" })).await;
    s.anilist_has(1, Some(2)).await;
    s.anilist_has(2, None).await;
    let (page, again) = s.read(ON_SIMKL).await;
    let page = page.unwrap();
    assert!(page.old && again, "Simkl didn't say how far the user is");
    assert_eq!((page.main.entry, page.about.service, page.simkl), (EntryId::AniList(1), "AniList", Some(ON_SIMKL)));
    assert!(page.note.ends_with("This is the first."), "{}", page.note);
    assert_eq!(page.related[0].lead.as_deref(), Some("Sequel"));
    // The user is at its second part.
    s.app.watched = 12;
    let page = s.read(ON_SIMKL).await.0.unwrap();
    assert_eq!((page.main.entry, page.note), (EntryId::AniList(2), MATCHED));
}

#[tokio::test]
async fn simkls_page_shows_where_anilist_cannot() {
    let mut s = services().await;
    s.simkl_has(json!({ "simkl": 70, "anilist": "1" })).await;
    s.anilist_says(500).await;
    let (page, again) = s.read(ON_SIMKL).await;
    let page = page.unwrap();
    assert_eq!((page.main.entry, page.about.service), (ON_SIMKL, "Simkl"));
    assert!(page.old && again, "AniList is asked again");
    // The story's own order, and not too many.
    assert_eq!(page.related.iter().map(|p| p.lead.as_deref().unwrap()).collect::<Vec<_>>(), ["Sequel", "Side story"]);
    assert_eq!(page.more.len(), MORE);
    // Nobody asks AniList with anime on Simkl alone.
    s.app.anime = AnimeOn { mal: false, ..AnimeOn::NOT_ANILIST };
    let page = s.read(ON_SIMKL).await.0.unwrap();
    assert_eq!((page.about.service, page.old), ("Simkl", false));
}

#[tokio::test]
async fn an_anime_anilist_lacks_has_simkls_page() {
    let s = services().await;
    s.simkl_has(json!({ "simkl": 70 })).await;
    let (page, _) = s.read(ON_SIMKL).await;
    let page = page.unwrap();
    assert_eq!((page.about.service, page.old, page.main.unchecked), ("Simkl", false, false));
}

#[tokio::test]
async fn while_anilist_is_down_its_page_is_simkls() {
    let mut s = services().await;
    s.simkl_has(json!({ "simkl": 70, "anilist": "1" })).await;
    s.anilist_says(500).await;
    let entry = EntryId::AniList(1);
    let (page, again) = s.read(entry).await;
    assert!(page.is_err_and(|e| e.contains("AniList")) && again);
    s.app.twin = Some(ON_SIMKL);
    let page = s.read(entry).await.0.unwrap();
    assert_eq!((page.main.entry, page.old), (ON_SIMKL, true));
}

#[tokio::test]
async fn it_waits_when_anilist_asked_for_a_minute() {
    let mut s = services().await;
    s.simkl_has(json!({ "simkl": 70, "anilist": "1" })).await;
    s.anilist_says(429).await;
    s.app.twin = Some(ON_SIMKL);
    let (page, again) = s.read(EntryId::AniList(1)).await;
    assert!(page.is_err() && again);
}

#[tokio::test]
async fn a_title_that_is_gone_says_so() {
    let s = services().await;
    Mock::given(path("/movies/5")).respond_with(answer(json!([]))).mount(&s.servers[1]).await;
    let (page, again) = s.read(EntryId::Simkl(Catalog::Movie, 5)).await;
    assert_eq!((page.unwrap_err().as_str(), again), ("Simkl no longer has this title.", false));
}

#[tokio::test]
async fn a_japanese_title_says_how_it_is_read() {
    let s = services().await;
    let media = json!({ "id": 7, "format": "TV", "title": { "romaji": "Spirit Circle", "english": "Spirit Circle", "native": "スピリットサークル", "userPreferred": "Spirit Circle" } });
    Mock::given(method("POST")).respond_with(answer(json!({ "data": { "Media": media } }))).mount(&s.servers[0]).await;
    let about = s.read(EntryId::AniList(7)).await.0.unwrap().about;
    assert!(about.facts.contains(&("Also known as".into(), "スピリットサークル\nSupirittosākuru".into())), "{:?}", about.facts);
}
