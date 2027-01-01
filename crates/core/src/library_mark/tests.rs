//! A made-up server whose library changes, and both kept libraries
//! (`anime_match.rs` and `lists/library.rs`) after each change.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use jellyfin::syncplay::{ServerTime, format_time, parse_time};
use proptest::prelude::*;
use serde_json::{Value, json};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate, matchers::any};

use super::*;
use crate::{anime_match, lists};

/// The kept libraries are shared by all tests.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Clone, Debug)]
struct Title {
    kind: &'static str,
    number: u32,
    of: Option<u32>,
    saved: i64,
}

#[derive(Default)]
struct World {
    titles: BTreeMap<u32, Title>,
    favourites: BTreeSet<u32>,
    watched: BTreeSet<u32>,
    /// The server's clock, in seconds.
    clock: i64,
    /// Shows with the same number are shown as one, the first.
    merges: bool,
    /// What it answers when asked what changed, other than 200. Jellyfin
    /// 10.10 fails with 500.
    fails: Option<u16>,
    /// How long counting takes it.
    count_takes: Option<Duration>,
    /// All does.
    hangs: bool,
    /// Films are shown as the collection they are in, and then it doesn't look
    /// at when something was saved.
    collections: bool,
    away: bool,
    asked: Vec<String>,
}

#[derive(Clone, Default)]
struct Server(Arc<Mutex<World>>);

impl World {
    fn put(&mut self, id: u32, kind: &'static str, number: u32, of: Option<u32>) {
        self.titles.insert(id, Title { kind, number, of, saved: self.clock });
        // A show has at least one file.
        if kind == "Series" {
            self.titles.insert(id + 100, Title { kind: "Episode", number: 1, of: Some(id), saved: self.clock });
        }
    }

    fn remove(&mut self, id: u32) -> Option<Title> {
        self.titles.retain(|_, t| t.of != Some(id));
        self.titles.remove(&id)
    }

    fn items(&self, get: impl Fn(&str) -> Option<String>) -> Value {
        let kinds = get("includeItemTypes").unwrap_or_default();
        let collapses = self.collections && get("collapseBoxSetItems").as_deref() != Some("false");
        let since = get("minDateLastSaved").filter(|_| !collapses).and_then(|d| parse_time(&d)).map(|t| t.as_second());
        let ids = get("ids");
        let only_favourites = get("filters").is_some_and(|f| f == "IsFavorite");
        let wanted = |id: &u32, t: &Title| {
            (kinds.is_empty() || kinds.split(',').any(|k| k == t.kind))
                && !(collapses && t.kind == "Movie")
                && since.is_none_or(|s| t.saved >= s)
                && ids.as_ref().is_none_or(|ids| ids.split(',').any(|i| i == format!("t{id}")))
                && (!only_favourites || self.favourites.contains(id))
                && !(self.merges && t.kind == "Series" && self.titles.range(..id).any(|(_, o)| o.kind == t.kind && o.number == t.number))
        };
        let all: Vec<_> = self.titles.iter().filter(|(id, t)| wanted(id, t)).collect();
        let number = |k: &str| get(k).and_then(|n| n.parse::<usize>().ok());
        let page = all.iter().skip(number("startIndex").unwrap_or(0)).take(number("limit").unwrap_or(usize::MAX));
        let items: Vec<Value> = page
            .map(|(id, t)| {
                let mut i = json!({ "Id": format!("t{id}"), "Name": format!("{} {}", t.kind, t.number), "Type": t.kind });
                match t.of {
                    Some(series) => {
                        i["SeriesId"] = json!(format!("t{series}"));
                        i["IndexNumber"] = json!(t.number);
                    }
                    None => i["ProviderIds"] = json!({ "Tmdb": t.number.to_string(), "Tvdb": t.number.to_string() }),
                }
                if get("enableUserData").as_deref() != Some("false") {
                    i["UserData"] = json!({ "IsFavorite": self.favourites.contains(id), "Played": self.watched.contains(id) });
                }
                i
            })
            .collect();
        json!({ "Items": items, "TotalRecordCount": all.len(), "StartIndex": 0 })
    }
}

impl Respond for Server {
    fn respond(&self, r: &Request) -> ResponseTemplate {
        let mut w = self.0.lock().unwrap();
        w.asked.push(r.url.to_string());
        if w.away {
            return ResponseTemplate::new(503);
        }
        if r.url.path() == "/GetUtcTime" {
            let now = format_time(ServerTime::from_second(w.clock).unwrap());
            return ResponseTemplate::new(200).set_body_json(json!({ "RequestReceptionTime": now, "ResponseTransmissionTime": now }));
        }
        if let Some(id) = r.url.path().strip_prefix("/Items/t").and_then(|id| id.parse().ok()) {
            let Some(t) = w.titles.get(&id).cloned() else { return ResponseTemplate::new(404) };
            if r.method.as_str() == "DELETE" {
                w.remove(id);
                return ResponseTemplate::new(204);
            }
            return ResponseTemplate::new(200).set_body_json(json!({ "Id": format!("t{id}"), "Name": "One", "Type": t.kind, "CanDelete": true }));
        }
        let get = |name: &str| r.url.query_pairs().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.into_owned());
        if let Some(status) = w.fails.filter(|_| get("minDateLastSaved").is_some()) {
            return ResponseTemplate::new(status).set_body_string("Error processing request.");
        }
        let counts = get("limit").as_deref() == Some("0");
        let wait = if w.hangs { PATIENCE * 10 } else { w.count_takes.filter(|_| counts).unwrap_or_default() };
        ResponseTemplate::new(200).set_body_json(w.items(get)).set_delay(wait)
    }
}

impl Server {
    /// With two films and two shows, on a server whose clock is years off.
    async fn start() -> (Server, Client, MockServer) {
        let (server, web) = (Server::default(), MockServer::start().await);
        // A server of another test may have had this address.
        *RESTING.lock().unwrap() = None;
        anime_match::forget();
        lists::forget_library();
        server.change(|w| {
            w.clock = 1_500_000_000;
            w.put(1, "Movie", 11, None);
            w.put(2, "Movie", 12, None);
            w.put(3, "Series", 13, None);
            w.put(4, "Series", 14, None);
            w.put(5, "Season", 1, Some(3));
            w.put(6, "Episode", 1, Some(3));
        });
        Mock::given(any()).respond_with(server.clone()).mount(&web).await;
        let device = jellyfin::DeviceInfo { client: "test".into(), device: "test".into(), device_id: "test".into(), version: "1".into() };
        let session = jellyfin::Session { access_token: "t".into(), user_id: "u".into(), user_name: "u".into(), server_id: "s".into() };
        let client = Client::new(&web.uri(), device).unwrap().with_session(session);
        (server, client, web)
    }

    /// Something happens, an hour after what was before.
    fn change(&self, what: impl FnOnce(&mut World)) {
        let mut w = self.0.lock().unwrap();
        w.clock += 3600;
        what(&mut w);
        w.clock += 3600;
    }

    /// Whether the titles themselves were read since this was asked last.
    fn were_read(&self) -> bool {
        let asked = std::mem::take(&mut self.0.lock().unwrap().asked);
        asked.iter().any(|a| a.contains("startIndex") && a.contains("Movie"))
    }
}

type Seen = (Vec<String>, Vec<String>);

/// What both kept libraries say, after they are old enough to be looked after.
async fn seen(client: &Client) -> jellyfin::Result<Seen> {
    anime_match::grow_old();
    lists::library::grow_old();
    let anime = anime_match::library(client).await?;
    let index = lists::library_index(client, false, |h| h.favourite).await?;
    Ok((anime.told(), index.told()))
}

/// The same when all is read anew.
async fn read_anew(client: &Client) -> Seen {
    anime_match::forget();
    lists::forget_library();
    seen(client).await.unwrap()
}

#[derive(Debug, Clone)]
enum Change {
    Nothing,
    Add(u32, u8, u32),
    Edit(u32, u32),
    Delete(u32),
    /// One goes and another comes: as many as before.
    Swap(u32, u32),
    Favourite(u32),
    Watch(u32),
    Scan,
    /// The server's clock is put back by this many hours.
    ClockBack(i64),
}

fn changes() -> impl Strategy<Value = Change> {
    let id = 1..12u32;
    // Few numbers, so that titles share them: then the order counts.
    let number = 11..16u32;
    prop_oneof![
        Just(Change::Nothing),
        (id.clone(), 0..4u8, number.clone()).prop_map(|(i, k, n)| Change::Add(i, k, n)),
        (id.clone(), number).prop_map(|(i, n)| Change::Edit(i, n)),
        id.clone().prop_map(Change::Delete),
        (id.clone(), 20..30u32).prop_map(|(a, b)| Change::Swap(a, b)),
        id.clone().prop_map(Change::Favourite),
        id.prop_map(Change::Watch),
        Just(Change::Scan),
        (1..100i64).prop_map(Change::ClockBack),
    ]
}

fn apply(w: &mut World, change: &Change) {
    let toggle = |set: &mut BTreeSet<u32>, id: u32| _ = !set.remove(&id) && set.insert(id);
    let clock = w.clock;
    match *change {
        Change::Nothing => {}
        Change::Add(id, kind, number) => match kind {
            0 => w.put(id, "Movie", number, None),
            1 => w.put(id, "Series", number, None),
            2 => w.put(id, "Season", number, Some(3)),
            _ => w.put(id, "Episode", number, Some(4)),
        },
        Change::Edit(id, number) => {
            if let Some(t) = w.titles.get_mut(&id) {
                (t.number, t.saved) = (number, clock);
            }
        }
        Change::Delete(id) => _ = w.remove(id),
        Change::Swap(gone, new) => {
            if let Some(t) = w.remove(gone) {
                w.put(new, t.kind, t.number, t.of);
            }
        }
        Change::Favourite(id) => toggle(&mut w.favourites, id),
        Change::Watch(id) => toggle(&mut w.watched, id),
        Change::Scan => w.titles.values_mut().for_each(|t| t.saved = clock),
        // Only what comes after is saved with the new time.
        Change::ClockBack(hours) => w.clock -= hours * 3600 + 7200,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn the_kept_library_is_always_what_a_full_read_finds(all in prop::collection::vec(changes(), 1..12), merges: bool) {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let _one = ONE_AT_A_TIME.lock().await;
            let (server, client, _web) = Server::start().await;
            server.change(|w| w.merges = merges);
            for change in &all {
                seen(&client).await.unwrap();
                server.change(|w| apply(w, change));
                let kept = seen(&client).await.unwrap();
                assert_eq!(kept, read_anew(&client).await, "after {change:?} of {all:?}");
            }
        });
    }
}

#[tokio::test]
async fn it_is_read_again_only_after_a_change() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (server, client, _web) = Server::start().await;
    seen(&client).await.unwrap();
    assert!(server.were_read());
    for (change, read) in [
        (Change::Nothing, false),
        (Change::Favourite(1), false),
        (Change::Watch(1), false),
        (Change::Nothing, false),
        (Change::Edit(2, 15), true),
        (Change::Nothing, false),
        (Change::Delete(1), true),
        (Change::Swap(2, 20), true),
        (Change::Add(9, 3, 7), true),
        (Change::Scan, true),
        (Change::Nothing, false),
        (Change::ClockBack(5), true),
        // Until the clock has caught up, a title seems to be just saved.
        (Change::Nothing, true),
        (Change::Nothing, true),
        (Change::Nothing, false),
    ] {
        server.change(|w| apply(w, &change));
        seen(&client).await.unwrap();
        assert_eq!(server.were_read(), read, "{change:?}");
    }
}

#[tokio::test]
async fn a_server_that_cannot_tell_is_read_each_time_and_asked_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (server, client, _web) = Server::start().await;
    server.change(|w| w.fails = Some(500));
    let mut failed = 0;
    for _ in 0..4 {
        seen(&client).await.unwrap();
        failed += server.0.lock().unwrap().asked.iter().filter(|a| a.contains("minDateLastSaved")).count();
        assert!(server.were_read());
    }
    assert_eq!(failed, 1);
}

/// Such as a proxy in front of it that has enough: it is asked again.
#[tokio::test]
async fn an_answer_that_fails_once_means_only_one_more_read() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (server, client, _web) = Server::start().await;
    seen(&client).await.unwrap();
    for (status, read) in [(Some(503), true), (None, false)] {
        server.were_read();
        server.change(|w| w.fails = status);
        seen(&client).await.unwrap();
        assert_eq!(server.were_read(), read, "{status:?}");
    }
}

#[tokio::test]
async fn a_server_that_is_slow_to_count_is_read_soon() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (server, client, _web) = Server::start().await;
    server.change(|w| w.count_takes = Some(PATIENCE * 10));
    let start = Instant::now();
    for _ in 0..3 {
        seen(&client).await.unwrap();
        assert!(server.were_read());
    }
    // One wait for all.
    assert!(start.elapsed() < PATIENCE * 2, "{:?}", start.elapsed());
}

#[tokio::test]
async fn films_in_a_collection_are_films_of_the_library() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (server, client, _web) = Server::start().await;
    let before = seen(&client).await.unwrap();
    server.change(|w| w.collections = true);
    server.were_read();
    assert_eq!(seen(&client).await.unwrap(), before);
    assert!(!server.were_read());
    assert_eq!(read_anew(&client).await, before);
}

#[tokio::test]
async fn a_merged_show_whose_first_folder_goes_is_noticed() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (server, client, _web) = Server::start().await;
    server.change(|w| {
        w.merges = true;
        w.put(9, "Series", 13, None);
    });
    let before = seen(&client).await.unwrap();
    server.change(|w| _ = w.remove(3));
    let after = seen(&client).await.unwrap();
    assert_ne!(after, before);
    assert_eq!(after, read_anew(&client).await);
}

/// Lists would offer to play it, and not to request it again.
#[tokio::test]
async fn a_title_deleted_here_is_gone_at_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (_server, client, _web) = Server::start().await;
    seen(&client).await.unwrap();
    let job = crate::server_delete::plan(&client, None, "t1").await.unwrap().choices.remove(0).job;
    crate::server_delete::carry_out(&client, None, &job).await.unwrap();
    let anime = anime_match::library(&client).await.unwrap();
    let index = lists::library_index(&client, false, |h| h.favourite).await.unwrap();
    assert_eq!((anime.told(), index.told()), read_anew(&client).await);
    assert!(anime.get("t1").is_none() && anime.get("t2").is_some());
}

/// The answer is from before the delete, and only comes after it.
#[tokio::test]
async fn a_look_that_began_before_a_delete_does_not_count() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (server, client, _web) = Server::start().await;
    seen(&client).await.unwrap();
    server.change(|w| w.count_takes = Some(PATIENCE / 2));
    let looks = tokio::spawn({
        let client = client.clone();
        async move { seen(&client).await.unwrap() }
    });
    tokio::time::sleep(PATIENCE / 5).await;
    server.change(|w| {
        w.remove(1);
        w.count_takes = None;
    });
    super::moved();
    looks.await.unwrap();
    let anime = anime_match::library(&client).await.unwrap();
    let index = lists::library_index(&client, false, |h| h.favourite).await.unwrap();
    assert!(anime.get("t1").is_none() && !index.hits.iter().any(|h| h.id == "t1"));
}

/// A look at whether the library is still right doesn't count as a read: what
/// a refresh brings that began before it is newer.
#[tokio::test]
async fn a_refresh_wins_over_a_look_that_began_later() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (server, client, _web) = Server::start().await;
    seen(&client).await.unwrap();
    // Nothing the server tells of: as if someone may see another title.
    server.change(|w| w.titles.get_mut(&1).unwrap().number = 15);
    lists::library::grow_old();
    let refresh = lists::library_index(&client, true, |h| h.favourite);
    let look = async {
        tokio::task::yield_now().await;
        lists::library_index(&client, false, |h| h.favourite).await
    };
    let (new, _) = tokio::join!(refresh, look);
    assert_eq!(new.unwrap().told(), read_anew(&client).await.1);
}

#[tokio::test]
async fn a_server_that_is_away_leaves_the_library_as_it_was() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (server, client, _web) = Server::start().await;
    let before = seen(&client).await.unwrap();
    server.change(|w| w.away = true);
    assert_eq!(seen(&client).await.unwrap(), before);
    anime_match::grow_old();
    assert!(anime_match::library_now(&client).await.is_err_and(|e| e.is_away()), "downloads don't go by it");
    server.were_read();
    server.change(|w| w.away = false);
    assert_eq!(seen(&client).await.unwrap(), before);
    assert!(!server.were_read(), "what was kept is still good");
}

#[tokio::test]
async fn a_server_that_was_never_read_is_an_error_while_it_is_away() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (server, client, _web) = Server::start().await;
    server.change(|w| w.away = true);
    assert!(anime_match::library(&client).await.is_err_and(|e| e.is_away()));
    assert!(lists::library_index(&client, false, |h| h.favourite).await.is_err_and(|e| e.is_away()));
}

#[tokio::test]
async fn a_heart_pressed_during_the_look_stays() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (server, client, _web) = Server::start().await;
    anime_match::library(&client).await.unwrap();
    for (on, press) in [(true, 0), (false, 0), (false, 5)] {
        // Pressed before the look: the server's word counts.
        if press > 0 {
            anime_match::set_favourite("t1", true);
        }
        anime_match::grow_old();
        let look = anime_match::library(&client);
        let pressed = async {
            tokio::task::yield_now().await;
            if press == 0 {
                anime_match::set_favourite("t1", on);
            }
        };
        let (index, ()) = tokio::join!(look, pressed);
        assert_eq!(crate::cards::is_favourite(index.unwrap().get("t1").unwrap()), on, "{press}");
    }
    assert!(!server.0.lock().unwrap().favourites.contains(&1));
}

/// A look that began before the heart was pressed ends after a newer one.
#[tokio::test]
async fn an_older_look_does_not_undo_a_newer_one() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (server, client, _web) = Server::start().await;
    anime_match::library(&client).await.unwrap();
    anime_match::grow_old();
    // It has the favourites from before, and waits for the count.
    server.change(|w| w.count_takes = Some(PATIENCE / 2));
    let older = tokio::spawn({
        let client = client.clone();
        async move { anime_match::library(&client).await.unwrap() }
    });
    tokio::time::sleep(PATIENCE / 5).await;
    anime_match::set_favourite("t1", true);
    server.change(|w| {
        w.favourites.insert(1);
        w.count_takes = None;
    });
    anime_match::library(&client).await.unwrap();
    let index = older.await.unwrap();
    assert!(crate::cards::is_favourite(index.get("t1").unwrap()));
}

/// The favourites hang as well, but nobody waits for them.
#[tokio::test]
async fn a_server_that_hangs_is_soon_given_up() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (server, client, _web) = Server::start().await;
    let mark = client.mark_library().await.unwrap();
    server.change(|w| w.hangs = true);
    let start = Instant::now();
    assert!(favourites_if_same(&client, &mark).await.is_none());
    assert!(start.elapsed() < PATIENCE * 2, "{:?}", start.elapsed());
}
