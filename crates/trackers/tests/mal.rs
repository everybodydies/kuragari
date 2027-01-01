//! MyAnimeList against a stand-in that answers as its docs say
//! (<https://myanimelist.net/apiconfig/references/api/v2> and
//! `/references/authorization`), and AniList without an account beside it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use trackers::anilist::{self, Browse, Client, EntryEdit, FuzzyDate, ListStatus, MalIds, MalList, RewatchStep, SaveOutcome, Shelf, WatchedDays};
use trackers::mal::{self, Grant, Hosts, Login};
use trackers::{AppInfo, Error};
use wiremock::matchers::{header, method, path, path_regex};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn app() -> AppInfo {
    AppInfo::new("kuragari-test", "1.0")
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

fn grant(lasts: u64) -> Grant {
    Grant { access_token: "access".into(), refresh_token: "refresh".into(), expires_at: unix_now() + lasts, lifetime: 3600 }
}

fn query(r: &Request, name: &str) -> Option<String> {
    r.url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned())
}

fn form(r: &Request) -> BTreeMap<String, String> {
    url::form_urlencoded::parse(&r.body).into_owned().collect()
}

/// A list on MyAnimeList: the entry of each anime, `null` when it has none.
#[derive(Default)]
struct Site {
    entries: BTreeMap<u64, Value>,
    episodes: BTreeMap<u64, u32>,
}

type Shared = Arc<Mutex<Site>>;

fn node(id: u64, episodes: u32) -> Value {
    json!({
        "id": id, "title": format!("Mal {id}"), "main_picture": { "medium": "https://cdn.myanimelist.net/m.jpg", "large": "https://cdn.myanimelist.net/l.jpg" },
        "alternative_titles": { "synonyms": [], "en": "", "ja": "日本" }, "num_episodes": episodes, "media_type": "tv",
        "status": "currently_airing", "start_season": { "year": 2026, "season": "fall" }, "start_date": "2026-10", "mean": 8.44
    })
}

async fn site(list: &[(u64, u32, Value)]) -> (MockServer, Shared) {
    let server = MockServer::start().await;
    let shared: Shared = Arc::default();
    {
        let mut s = shared.lock().unwrap();
        for (id, episodes, entry) in list {
            s.episodes.insert(*id, *episodes);
            s.entries.insert(*id, entry.clone());
        }
    }
    let id_of = |r: &Request| r.url.path().split('/').nth(3).unwrap().parse::<u64>().unwrap();
    let missing = || ResponseTemplate::new(404).set_body_json(json!({ "message": "", "error": "not_found" }));
    let s = shared.clone();
    Mock::given(method("GET"))
        .and(path("/v2/users/@me/animelist"))
        .and(header("authorization", "Bearer access"))
        .respond_with(move |r: &Request| {
            let s = s.lock().unwrap();
            assert_eq!(query(r, "nsfw").as_deref(), Some("true"), "or it leaves some out");
            let (limit, offset): (usize, usize) = (query(r, "limit").unwrap().parse().unwrap(), query(r, "offset").unwrap().parse().unwrap());
            let on: Vec<Value> = s.entries.iter().filter(|(_, e)| !e.is_null()).map(|(id, e)| json!({ "node": node(*id, s.episodes[id]), "list_status": e })).collect();
            let more = on.len() > offset + limit;
            let data: Vec<Value> = on.into_iter().skip(offset).take(limit).collect();
            let paging = if more { json!({ "next": "https://elsewhere.example/steal" }) } else { json!({}) };
            ResponseTemplate::new(200).set_body_json(json!({ "data": data, "paging": paging }))
        })
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/users/@me"))
        .and(header("authorization", "Bearer access"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": 7, "name": "mia", "joined_at": "2013-11-05T03:41:50+00:00" })))
        .mount(&server)
        .await;
    let s = shared.clone();
    Mock::given(method("GET"))
        .and(path_regex(r"^/v2/anime/\d+$"))
        .respond_with(move |r: &Request| {
            let (s, id) = (s.lock().unwrap(), id_of(r));
            let Some(episodes) = s.episodes.get(&id) else { return missing() };
            let mut n = node(id, *episodes);
            if let Some(e) = s.entries.get(&id).filter(|e| !e.is_null()) {
                n["my_list_status"] = e.clone();
            }
            n["synopsis"] = json!("About<br>it &mdash; all.");
            n["related_anime"] = json!([{ "node": node(2, 12), "relation_type": "side_story", "relation_type_formatted": "Side story" }]);
            ResponseTemplate::new(200).set_body_json(n)
        })
        .mount(&server)
        .await;
    let s = shared.clone();
    Mock::given(method("PATCH"))
        .and(path_regex(r"^/v2/anime/\d+/my_list_status$"))
        .respond_with(move |r: &Request| {
            let (mut s, id) = (s.lock().unwrap(), id_of(r));
            let e = s.entries.entry(id).or_insert(Value::Null);
            if e.is_null() {
                *e = entry("watching", 0, 0);
            }
            for (k, v) in form(r) {
                match k.as_str() {
                    "num_watched_episodes" => e["num_episodes_watched"] = json!(v.parse::<u32>().unwrap()),
                    "num_times_rewatched" | "score" => e[k] = json!(v.parse::<u32>().unwrap()),
                    "is_rewatching" => e[k] = json!(v == "true"),
                    "status" | "comments" | "start_date" | "finish_date" => e[k] = json!(v),
                    _ => return ResponseTemplate::new(400).set_body_json(json!({ "error": "bad_request", "message": k })),
                }
            }
            // The answer to a change has the other name.
            let mut answer = e.clone();
            answer["num_watched_episodes"] = answer.as_object_mut().unwrap().remove("num_episodes_watched").unwrap();
            ResponseTemplate::new(200).set_body_json(answer)
        })
        .mount(&server)
        .await;
    let s = shared.clone();
    Mock::given(method("DELETE"))
        .and(path_regex(r"^/v2/anime/\d+/my_list_status$"))
        .respond_with(move |r: &Request| match s.lock().unwrap().entries.remove(&id_of(r)) {
            Some(e) if !e.is_null() => ResponseTemplate::new(200),
            _ => missing(),
        })
        .mount(&server)
        .await;
    (server, shared)
}

fn entry(status: &str, episodes: u32, score: u32) -> Value {
    json!({ "status": status, "score": score, "num_episodes_watched": episodes, "is_rewatching": false, "updated_at": "2026-12-01T10:00:00+00:00" })
}

/// AniList without a sign-in: every anime it is asked for, but no entries.
/// `lacks`: MyAnimeList ids it doesn't know. The AniList id is that plus 100.
async fn public_anilist(lacks: &'static [u64]) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(move |r: &Request| {
            assert!(!r.headers.contains_key("authorization"), "no account is used");
            let body: Value = serde_json::from_slice(&r.body).unwrap();
            let (q, vars) = (body["query"].as_str().unwrap(), &body["variables"]);
            assert!(!q.contains("Viewer") && !q.contains("onList") && !q.contains("MediaListCollection"), "{q}");
            let media = |id: u64| {
                json!({
                    "id": id, "idMal": id - 100, "episodes": 12, "format": "TV", "status": "RELEASING", "title": { "userPreferred": format!("Ani {id}") },
                    "nextAiringEpisode": { "episode": 5, "airingAt": 4_000_000_000_i64 }, "mediaListEntry": null
                })
            };
            let ids = |v: &Value| v.as_array().into_iter().flatten().filter_map(Value::as_u64).collect::<Vec<_>>();
            let data = if q.contains("idMal_in") {
                let known: Vec<Value> = ids(&vars["ids"]).into_iter().filter(|m| !lacks.contains(m)).map(|m| media(m + 100)).collect();
                json!({ "Page": { "media": known } })
            } else if vars["ids"].is_array() {
                json!({ "Page": { "media": ids(&vars["ids"]).into_iter().map(media).collect::<Vec<_>>() } })
            } else if let Some(id) = vars["id"].as_u64() {
                json!({ "Media": media(id), "last": { "airingSchedules": [{ "episode": 12, "airingAt": 4_004_233_600_i64 }] } })
            } else {
                json!({ "Page": { "pageInfo": { "hasNextPage": true }, "media": [media(101), media(102), media(103)] } })
            };
            ResponseTemplate::new(200).set_body_json(json!({ "data": data }))
        })
        .mount(&server)
        .await;
    server
}

fn list_at(mal: &MockServer, ids: Arc<MalIds>, shelf: Option<Arc<dyn Shelf>>) -> Arc<MalList> {
    Arc::new(MalList::new(mal::Client::new("id", grant(3600), Hosts::at(&mal.uri()), &app()), ids, shelf))
}

/// Both sites' ids for 1 to 3.
fn some_ids() -> Arc<MalIds> {
    let ids = Arc::new(MalIds::default());
    ids.load([(101, 1), (102, 2), (103, 3)].into_iter());
    ids
}

fn client(anilist: &MockServer, mal: &MockServer) -> Client {
    Client::public(&anilist.uri(), app()).with_mal(list_at(mal, some_ids(), None))
}

fn days() -> WatchedDays {
    let day = Some(FuzzyDate { year: Some(2026), month: Some(12), day: Some(3) });
    WatchedDays { first: day, last: day, at: None }
}

#[tokio::test]
async fn signing_in_uses_the_users_own_app_without_a_secret() {
    let server = MockServer::start().await;
    let login = Login::bind_on("my-client", Hosts::at(&server.uri()), &app(), 0).await.unwrap();
    let port = login.port();
    let page = url::Url::parse(&login.authorize_url()).unwrap();
    let asked: BTreeMap<String, String> = page.query_pairs().into_owned().collect();
    assert_eq!(page.path(), "/v1/oauth2/authorize");
    assert_eq!((asked["response_type"].as_str(), asked["client_id"].as_str(), asked["code_challenge_method"].as_str()), ("code", "my-client", "plain"));
    assert_eq!(asked["redirect_uri"], format!("http://localhost:{port}/mal-callback"));
    let verifier = asked["code_challenge"].clone();
    assert!((43..=128).contains(&verifier.len()), "{verifier}");
    let redirect = asked["redirect_uri"].clone();
    Mock::given(method("POST"))
        .and(path("/v1/oauth2/token"))
        .respond_with(move |r: &Request| {
            let f = form(r);
            assert_eq!((f["client_id"].as_str(), f["grant_type"].as_str(), f["code"].as_str()), ("my-client", "authorization_code", "the-code"));
            assert_eq!((&f["code_verifier"], &f["redirect_uri"]), (&verifier, &redirect));
            assert!(!f.contains_key("client_secret"));
            ResponseTemplate::new(200).set_body_json(json!({ "token_type": "Bearer", "expires_in": 2_415_600, "access_token": "a", "refresh_token": "r" }))
        })
        .expect(1)
        .mount(&server)
        .await;
    let waiter = tokio::spawn(login.wait(Duration::from_secs(10)));
    let browser = reqwest::Client::builder().no_proxy().build().unwrap();
    let come_back = async |q: &str| browser.get(format!("http://localhost:{port}/mal-callback?{q}")).send().await.unwrap().status().as_u16();
    assert_eq!(come_back("code=evil").await, 403, "from another page");
    assert_eq!(come_back("code=evil&state=guess").await, 403);
    assert_eq!(come_back(&format!("code=the-code&state={}", asked["state"])).await, 200);
    let grant = waiter.await.unwrap().unwrap();
    assert_eq!((grant.access_token.as_str(), grant.refresh_token.as_str(), grant.lifetime), ("a", "r", 2_415_600));
    assert_eq!(Grant::from_secret(&grant.to_secret()), Some(grant.clone()));
    assert!(!format!("{grant:?}").contains("\"a\""), "{grant:?}");
}

#[tokio::test]
async fn declining_or_a_wrong_client_id_ends_the_sign_in() {
    let server = MockServer::start().await;
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(401).set_body_json(json!({ "error": "invalid_client", "error_description": "Client authentication failed", "message": "Client authentication failed" }))).mount(&server).await;
    for (answer, want) in [("error=access_denied&message=no", "denied"), ("code=c", "client")] {
        let login = Login::bind_on("x", Hosts::at(&server.uri()), &app(), 0).await.unwrap();
        let port = login.port();
        let page = url::Url::parse(&login.authorize_url()).unwrap();
        let state = page.query_pairs().find(|(k, _)| k == "state").unwrap().1.into_owned();
        let waiter = tokio::spawn(login.wait(Duration::from_secs(10)));
        let browser = reqwest::Client::builder().no_proxy().build().unwrap();
        browser.get(format!("http://localhost:{port}/mal-callback?{answer}&state={state}")).send().await.unwrap();
        let e = waiter.await.unwrap().unwrap_err();
        match want {
            "denied" => assert!(matches!(e, Error::AccessDenied(_)), "{e}"),
            _ => assert!(matches!(&e, Error::Unauthorized(m) if m.starts_with("invalid_client")), "{e}"),
        }
    }
}

#[tokio::test]
async fn a_token_that_runs_out_is_renewed_and_saved() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/oauth2/token"))
        .respond_with(|r: &Request| {
            let f = form(r);
            assert_eq!((f["grant_type"].as_str(), f["refresh_token"].as_str(), f["client_id"].as_str()), ("refresh_token", "refresh", "id"));
            ResponseTemplate::new(200).set_body_json(json!({ "expires_in": 3600, "access_token": "new", "refresh_token": "refresh2" }))
        })
        .expect(2)
        .mount(&server)
        .await;
    let user = |token| Mock::given(path("/v2/users/@me")).and(header("authorization", token)).respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": 1, "name": "me" })));
    user("Bearer new").expect(3).mount(&server).await;
    Mock::given(path("/v2/users/@me")).and(header("authorization", "Bearer access")).respond_with(ResponseTemplate::new(401).set_body_json(json!({ "error": "invalid_token" }))).expect(1).mount(&server).await;
    let saved: Arc<Mutex<Vec<String>>> = Arc::default();
    for lasts in [600, 3600] {
        // Due already, or ended by MyAnimeList before its time.
        let keep = saved.clone();
        let c = mal::Client::new("id", grant(lasts), Hosts::at(&server.uri()), &app()).on_renew(move |g| keep.lock().unwrap().push(g.refresh_token.clone()));
        assert_eq!(c.user().await.unwrap().name, "me");
        if lasts == 600 {
            c.user().await.unwrap();
        }
    }
    assert_eq!(*saved.lock().unwrap(), ["refresh2", "refresh2"]);
}

#[tokio::test]
async fn a_renewed_sign_in_is_saved_also_when_nobody_waits_any_more() {
    let server = MockServer::start().await;
    let answer = ResponseTemplate::new(200).set_body_json(json!({ "expires_in": 3600, "access_token": "new", "refresh_token": "refresh2" }));
    Mock::given(path("/v1/oauth2/token")).respond_with(answer.set_delay(Duration::from_millis(200))).expect(1).mount(&server).await;
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    let c = mal::Client::new("id", grant(600), Hosts::at(&server.uri()), &app()).on_renew(move |g| tell.send(g.refresh_token.clone()).unwrap());
    // The page that asked is closed in the middle of it.
    assert!(tokio::time::timeout(Duration::from_millis(50), c.user()).await.is_err());
    let saved = tokio::time::timeout(Duration::from_secs(5), told.recv()).await.expect("the renewal was dropped");
    assert_eq!(saved.as_deref(), Some("refresh2"));
}

#[tokio::test]
async fn a_sign_in_that_ended_is_told_and_too_many_requests_wait() {
    let server = MockServer::start().await;
    Mock::given(path("/v1/oauth2/token")).respond_with(ResponseTemplate::new(400).set_body_json(json!({ "error": "invalid_grant" }))).mount(&server).await;
    Mock::given(path("/v2/users/@me")).respond_with(ResponseTemplate::new(401)).mount(&server).await;
    Mock::given(path("/v2/anime/1")).respond_with(ResponseTemplate::new(403)).expect(1).mount(&server).await;
    let c = mal::Client::new("id", grant(3600), Hosts::at(&server.uri()), &app());
    assert!(c.user().await.unwrap_err().is_unauthorized());
    for _ in 0..2 {
        // The second isn't sent: that would only make it last longer.
        let e = c.anime(1).await.unwrap_err();
        assert!(e.is_retryable() && e.retry_after().is_some(), "{e}");
    }
}

#[tokio::test]
async fn the_list_is_read_in_anilists_words() {
    let mut rewatching = entry("completed", 3, 9);
    rewatching["is_rewatching"] = json!(true);
    let (mal, _) = site(&[(1, 12, entry("on_hold", 4, 0)), (2, 0, rewatching), (9, 24, entry("plan_to_watch", 0, 0))]).await;
    let anilist = public_anilist(&[9]).await;
    let c = client(&anilist, &mal);
    assert!(c.is_mal());
    assert_eq!(c.viewer().await.unwrap().name, "mia");
    let mut list = c.anime_list(0).await.unwrap();
    list.sort_by_key(|e| e.media.id);
    let seen: Vec<_> = list.iter().map(|e| (e.media.id, e.status, e.progress, e.score, e.media.episodes)).collect();
    use ListStatus::{Paused, Planning, Repeating};
    assert_eq!(
        seen,
        [(101, Some(Paused), Some(4), None, Some(12)), (102, Some(Repeating), Some(3), Some(90), None), (1_000_000_009, Some(Planning), Some(0), None, Some(24))]
    );
    let m = &list[0].media;
    assert_eq!((m.title.display(), m.title.english.as_deref(), m.format.as_deref(), m.average_score, m.year()), (Some("Mal 1"), None, Some("TV"), Some(84), Some(2026)));
    assert_eq!(anilist::mal_only(1_000_000_009), Some(9));
    assert_eq!((anilist::website(1_000_000_009).as_str(), anilist::website(101).as_str()), ("https://myanimelist.net/anime/9", "https://anilist.co/anime/101"));
    // One request for the list, however often it is looked at.
    c.anime_list(0).await.unwrap();
    assert_eq!(mal.received_requests().await.unwrap().iter().filter(|r| r.url.path().ends_with("/animelist")).count(), 1);
}

#[tokio::test]
async fn a_long_list_is_read_whole_without_following_its_link() {
    let long: Vec<(u64, u32, Value)> = (1..=1001).map(|id| (id, 12, entry("completed", 12, 7))).collect();
    let (mal, _) = site(&long).await;
    let anilist = public_anilist(&[]).await;
    let ids = Arc::new(MalIds::default());
    ids.load((1..=1001).map(|m| (m + 100, m)));
    let c = Client::public(&anilist.uri(), app()).with_mal(list_at(&mal, ids, None));
    assert_eq!(c.anime_list(0).await.unwrap().len(), 1001);
    assert_eq!(anilist.received_requests().await.unwrap().len(), 0, "every id was known");
}

#[tokio::test]
async fn progress_only_goes_up_and_anilist_isnt_needed_for_it() {
    let (mal, site) = site(&[(1, 12, entry("watching", 4, 0)), (2, 12, entry("completed", 12, 8)), (3, 12, Value::Null)]).await;
    let nowhere = MockServer::start().await;
    let c = client(&nowhere, &mal);
    let patches = async || mal.received_requests().await.unwrap().iter().filter(|r| r.method.as_str() == "PATCH").count();
    assert!(matches!(c.set_progress(101, 3, None).await.unwrap(), SaveOutcome::Unchanged(_)));
    assert!(matches!(c.set_progress(102, 3, None).await.unwrap(), SaveOutcome::Unchanged(_)));
    assert_eq!(patches().await, 0);
    let SaveOutcome::Updated(e) = c.set_progress(101, 5, None).await.unwrap() else { panic!() };
    assert_eq!((e.status, e.progress, e.media_id), (Some(ListStatus::Current), Some(5), 101));
    let SaveOutcome::Updated(e) = c.set_furthest(103, &[(1, None)], days()).await.unwrap() else { panic!() };
    assert_eq!((e.status, e.progress), (Some(ListStatus::Current), Some(1)));
    assert_eq!(site.lock().unwrap().entries[&3]["start_date"], json!("2026-12-03"));
    let SaveOutcome::Updated(e) = c.set_progress(101, 12, None).await.unwrap() else { panic!() };
    assert_eq!(e.status, Some(ListStatus::Completed));
    assert!(nowhere.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_rewatch_is_a_mark_on_what_is_completed() {
    let (mal, site) = site(&[(1, 2, entry("completed", 2, 8))]).await;
    let anilist = public_anilist(&[]).await;
    let c = client(&anilist, &mal);
    let media = c.media_to_change(101).await.unwrap();
    c.save_rewatch(&media, RewatchStep { episode: Some(1), restart: true, last: false }).await.unwrap();
    let now = |k: &str| site.lock().unwrap().entries[&1][k].clone();
    assert_eq!((now("status"), now("is_rewatching"), now("num_episodes_watched")), (json!("completed"), json!(true), json!(1)));
    let media = c.media_to_change(101).await.unwrap();
    assert_eq!(media.media_list_entry.as_ref().unwrap().status, Some(ListStatus::Repeating));
    c.save_rewatch(&media, RewatchStep { episode: Some(2), restart: false, last: true }).await.unwrap();
    assert_eq!((now("is_rewatching"), now("num_times_rewatched"), now("score")), (json!(false), json!(1), json!(8)));
}

#[tokio::test]
async fn scores_are_whole_and_leave_the_rest() {
    let (mal, site) = site(&[(1, 12, entry("dropped", 4, 0)), (2, 12, Value::Null), (3, 12, Value::Null)]).await;
    let anilist = public_anilist(&[]).await;
    let c = client(&anilist, &mal);
    for (score, want) in [(Some(85), 9), (Some(84), 8), (Some(3), 1), (Some(100), 10), (None, 0)] {
        c.set_score(101, score, ListStatus::Completed, None).await.unwrap();
        assert_eq!(site.lock().unwrap().entries[&1]["score"], json!(want), "{score:?}");
    }
    assert_eq!(site.lock().unwrap().entries[&1]["status"], json!("dropped"));
    // New, and more episodes are to come after the one watched.
    c.set_score(102, Some(70), ListStatus::Completed, Some(3)).await.unwrap();
    assert_eq!(site.lock().unwrap().entries[&2]["status"], json!("watching"));
    // New and seen to the end, with all its episodes.
    c.set_score(103, Some(70), ListStatus::Completed, None).await.unwrap();
    let now = site.lock().unwrap().entries[&3].clone();
    assert_eq!((&now["status"], &now["num_episodes_watched"]), (&json!("completed"), &json!(12)));
}

#[tokio::test]
async fn an_entry_is_edited_and_taken_off() {
    let mut had = entry("completed", 12, 8);
    had["comments"] = json!("good");
    had["finish_date"] = json!("2026-11");
    let (mal, site) = site(&[(1, 12, had)]).await;
    let anilist = public_anilist(&[]).await;
    let c = client(&anilist, &mal);
    c.anime_list(0).await.unwrap();
    let e = c.entry(101).await.unwrap().entry.unwrap();
    assert_eq!((e.score, e.notes.as_deref(), e.completed_at), (Some(80), Some("good"), Some(FuzzyDate { year: Some(2026), month: Some(11), day: None })));
    let edit = EntryEdit { status: Some(ListStatus::Repeating), notes: Some(String::new()), ..EntryEdit::default() };
    c.save_entry(101, Some(e.id), &edit).await.unwrap();
    {
        let s = site.lock().unwrap();
        let now = &s.entries[&1];
        assert_eq!((&now["is_rewatching"], &now["comments"], &now["score"], &now["finish_date"]), (&json!(true), &json!(""), &json!(8), &json!("2026-11")));
    }
    // The list knows without being read again.
    assert_eq!(c.anime_list(0).await.unwrap()[0].status, Some(ListStatus::Repeating));
    c.delete_entry(e.id).await.unwrap();
    c.delete_entry(e.id).await.unwrap();
    assert!(c.anime_list(0).await.unwrap().is_empty());
}

#[tokio::test]
async fn anilist_tells_the_next_episodes_without_an_account() {
    let mut ended = node(2, 12);
    ended["status"] = json!("finished_airing");
    let (mal, _) = site(&[(1, 12, entry("watching", 4, 0)), (3, 12, entry("dropped", 1, 0)), (9, 12, entry("watching", 1, 0))]).await;
    let anilist = public_anilist(&[9]).await;
    let c = client(&anilist, &mal);
    let mut followed = c.followed().await.unwrap();
    followed.sort_by_key(|f| f.media_id);
    assert_eq!(followed.iter().map(|f| (f.media_id, f.progress, f.next.map(|n| n.episode))).collect::<Vec<_>>(), [(101, 4, Some(5)), (1_000_000_009, 1, None)]);
    let m = c.media(101).await.unwrap();
    assert_eq!((m.next_airing_episode.map(|n| n.episode), m.media_list_entry.and_then(|e| e.progress)), (Some(5), Some(4)));
    let end = anilist::SeasonEnd { at: 4_004_233_600, sure: false };
    assert_eq!(m.coming.map(|c| (c.next.episode, c.total, c.end)), Some((5, Some(12), Some(end))));
    assert_eq!(c.following(101).await.unwrap(), anilist::FollowingPage::default());
}

#[tokio::test]
async fn discover_knows_what_is_on_myanimelist() {
    let (mal, _) = site(&[(1, 12, entry("watching", 4, 6))]).await;
    let anilist = public_anilist(&[]).await;
    let c = client(&anilist, &mal);
    let all = c.browse(&Browse::default(), 1, 50).await.unwrap().found;
    let marks: Vec<_> = all.iter().map(|f| f.media_list_entry.as_ref().and_then(|e| e.score)).collect();
    assert_eq!(marks, [Some(60), None, None]);
    assert!(all[0].media_list_entry.as_ref().is_some_and(|e| e.is_from_mal()));
    let new = c.browse(&Browse { unlisted: true, ..Browse::default() }, 1, 50).await.unwrap();
    assert_eq!(new.found.iter().map(|f| f.media.id).collect::<Vec<_>>(), [102, 103]);
    assert_eq!(c.anime_page(101).await.unwrap().found.media_list_entry.unwrap().progress, Some(4));
}

#[tokio::test]
async fn an_anime_only_myanimelist_has_gets_a_page() {
    let (mal, _) = site(&[(9, 24, entry("watching", 2, 0))]).await;
    let anilist = public_anilist(&[9]).await;
    let c = client(&anilist, &mal);
    let id = c.anime_list(0).await.unwrap()[0].media.id;
    let page = c.anime_page(id).await.unwrap();
    assert_eq!((page.description.as_str(), page.found.media_list_entry.unwrap().progress), ("About\nit — all.", Some(2)));
    assert_eq!((page.related[0].relation.as_str(), page.related[0].found.media.id), ("SIDE_STORY", 102));
    let asked = anilist.received_requests().await.unwrap().len();
    // AniList is never asked about it.
    c.set_progress(id, 3, None).await.unwrap();
    c.airing_schedule(&[id], 0, 1).await.unwrap();
    assert!(c.recommendations(&[id]).await.unwrap().is_empty());
    assert_eq!(c.media_list(&[id]).await.unwrap()[0].media_list_entry.as_ref().unwrap().progress, Some(3));
    assert_eq!(anilist.received_requests().await.unwrap().len(), asked);
}

/// The score of the work comes from AniList, and without it the kind still
/// from MyAnimeList.
#[tokio::test]
async fn what_an_anime_was_made_from() {
    let mal = MockServer::start().await;
    Mock::given(path("/v2/anime/1")).respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": 1, "title": "Mal 1", "source": "light_novel" }))).mount(&mal).await;
    let anilist = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(|r: &Request| {
            let node = json!({ "type": "MANGA", "format": "NOVEL", "averageScore": 85, "title": { "userPreferred": "The novel" } });
            if String::from_utf8_lossy(&r.body).contains("sources: relations") {
                let media = json!({ "id": 101, "source": "LIGHT_NOVEL", "sources": { "edges": [{ "relationType": "SOURCE", "node": node }] } });
                ResponseTemplate::new(200).set_body_json(json!({ "data": { "Media": media } }))
            } else {
                ResponseTemplate::new(200).set_body_json(json!({ "data": { "Page": { "media": [] } } }))
            }
        })
        .mount(&anilist)
        .await;
    let c = Client::public(&anilist.uri(), app()).with_mal(list_at(&mal, some_ids(), None));
    let media = c.media(101).await.unwrap();
    assert!(!media.source_missed && !media.not_on_mal);
    assert_eq!(media.source.unwrap().work.and_then(|w| w.score), Some(85));
    let media = c.media(777).await.unwrap();
    assert!(media.not_on_mal, "it is AniList's, which has no MyAnimeList id for it");
    anilist.reset().await;
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(503)).mount(&anilist).await;
    let media = c.media(101).await.unwrap();
    assert!(media.source_missed);
    let source = media.source.unwrap();
    assert_eq!((source.kind.as_str(), source.work), ("LIGHT_NOVEL", None));
}

/// AniList signed in as user 1 with one entry, and MyAnimeList beside it.
#[tokio::test]
async fn anilist_goes_first_and_what_only_myanimelist_has_is_added() {
    let (mal, site) = site(&[(1, 12, entry("dropped", 1, 7)), (2, 12, entry("watching", 6, 9))]).await;
    let anilist = MockServer::start().await;
    Mock::given(method("POST"))
        .and(header("authorization", "Bearer a.b.c"))
        .respond_with(|r: &Request| {
            let q = String::from_utf8_lossy(&r.body).into_owned();
            let e = json!({ "id": 5, "mediaId": 101, "status": "CURRENT", "progress": 4, "score": 0, "media": { "id": 101, "title": {} } });
            let data = if q.contains("SaveMediaListEntry") {
                json!({ "SaveMediaListEntry": e })
            } else if q.contains("Viewer") {
                json!({ "Viewer": { "id": 1, "name": "ani" } })
            } else if q.contains("MediaListCollection") {
                json!({ "MediaListCollection": { "lists": [{ "entries": [e] }] } })
            } else if q.contains("id_in") {
                json!({ "Page": { "media": [{ "id": 102, "episodes": 12, "nextAiringEpisode": { "episode": 7, "airingAt": 4_000_000_000_i64 } }] } })
            } else {
                json!({ "Media": { "id": 101, "episodes": 12, "mediaListEntry": e } })
            };
            ResponseTemplate::new(200).set_body_json(json!({ "data": data }))
        })
        .mount(&anilist)
        .await;
    let c = Client::with_options("a.b.c", &anilist.uri(), app()).with_mal(list_at(&mal, some_ids(), None));
    assert!(!c.is_mal());
    let mut list = c.anime_list(1).await.unwrap();
    list.sort_by_key(|e| e.media.id);
    assert_eq!(
        list.iter().map(|e| (e.media.id, e.status, e.progress, e.score)).collect::<Vec<_>>(),
        [(101, Some(ListStatus::Current), Some(4), Some(70)), (102, Some(ListStatus::Current), Some(6), Some(90))]
    );
    let followed = c.followed().await.unwrap();
    assert_eq!(followed.iter().map(|f| (f.media_id, f.progress, f.next.map(|n| n.episode))).collect::<Vec<_>>(), [(101, 4, None), (102, 6, Some(7))]);
    // Changes go to AniList alone.
    c.set_progress(101, 5, None).await.unwrap();
    assert_eq!(site.lock().unwrap().entries[&1]["num_episodes_watched"], json!(1));
    // Without MyAnimeList, AniList's list is still there.
    mal.reset().await;
    c.refresh(anilist::Refresh::Own);
    assert_eq!(c.anime_list(1).await.unwrap().len(), 2);
}

#[derive(Default)]
struct Memory(Mutex<BTreeMap<String, Vec<u8>>>);

impl Shelf for Memory {
    fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(key).cloned()
    }
    fn put(&self, key: &str, bytes: &[u8]) {
        self.0.lock().unwrap().insert(key.into(), bytes.into());
    }
    fn remove(&self, key: &str) {
        self.0.lock().unwrap().remove(key);
    }
    fn clear(&self, prefix: &str, but: Option<&str>) {
        self.0.lock().unwrap().retain(|k, _| !k.starts_with(prefix) || but.is_some_and(|b| k.starts_with(b)));
    }
}

#[tokio::test]
async fn the_list_shows_at_once_after_a_restart_and_goes_with_the_sign_in() {
    let (mal, _) = site(&[(1, 12, entry("watching", 4, 0))]).await;
    let anilist = public_anilist(&[]).await;
    let shelf = Arc::new(Memory::default());
    let start = || Client::public(&anilist.uri(), app()).with_mal(list_at(&mal, some_ids(), Some(shelf.clone()))).saving_on(shelf.clone());
    start().anime_list(0).await.unwrap();
    let c = start();
    assert_eq!(c.last_known().anime_list(0).await.unwrap().len(), 1);
    // Another AniList account signing in leaves it alone.
    let _other = Client::with_options("a.b.c", &anilist.uri(), app()).saving_on(shelf.clone());
    assert_eq!(start().last_known().anime_list(0).await.unwrap().len(), 1);
    c.anime_page(101).await.unwrap();
    c.forget_saved();
    assert!(shelf.0.lock().unwrap().is_empty(), "{:?}", shelf.0.lock().unwrap().keys());
    c.anime_list(0).await.unwrap();
    assert!(shelf.0.lock().unwrap().is_empty());
}
