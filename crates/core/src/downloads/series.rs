//! The series of downloaded episodes, kept so that their pages say the same
//! without the server: an episode only knows its show's name.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use jellyfin::{Client, Item, ItemKind};

use super::{Account, Downloads};
use crate::details::count_seasons;

/// Settings key of the series, by their ids. Only a copy of what the server
/// has: what is lost or unreadable is fetched again.
pub const SERIES_KEY: &str = "downloads.shows";

/// Settings key of when the server was last asked about each of them (unix
/// seconds). Without a time a series counts as not checked.
const CHECKED_KEY: &str = "downloads.shows.checked";

const HOUR: i64 = 3600;

/// How old a copy gets before the server is asked again.
const CHECK_AFTER: i64 = 24 * HOUR;

/// How long a copy is believed without the server: long enough for a trip.
const CURRENT_FOR: i64 = 7 * 24 * HOUR;

/// One change of the times after the other.
static CHECKED: Mutex<()> = Mutex::new(());

/// A series as it is kept, and when that was last what the server had.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptSeries {
    pub item: Item,
    pub checked: Option<i64>,
}

impl KeptSeries {
    pub fn new(store: &store::Store, item: Item) -> Self {
        let checked = times(store).get(&item.id).copied();
        KeptSeries { item, checked }
    }

    /// Whether the copy still counts as what the server has.
    pub fn is_current(&self, now: i64) -> bool {
        self.checked.is_some_and(|at| younger(at, CURRENT_FOR, now))
    }
}

/// A time ahead of the clock, which was put back since, says nothing.
fn younger(at: i64, than: i64, now: i64) -> bool {
    (0..than).contains(&now.saturating_sub(at))
}

fn times(store: &store::Store) -> HashMap<String, i64> {
    store.get(CHECKED_KEY).unwrap_or_else(|e| {
        log::warn!("when show details were checked is unreadable: {e}");
        None
    }).unwrap_or_default()
}

fn change_times(store: &store::Store, f: impl FnOnce(&mut HashMap<String, i64>) -> bool) {
    let _one = CHECKED.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = times(store);
    if f(&mut all)
        && let Err(e) = store.set(CHECKED_KEY, &all)
    {
        log::warn!("couldn't save when show details were checked: {e}");
    }
}

/// The server just said how series `id` is, and that is what is kept now.
pub fn series_checked(store: &store::Store, id: &str, now: i64) {
    change_times(store, |all| {
        // Each opening of its page says so again.
        let news = all.get(id).is_none_or(|at| !younger(*at, HOUR, now));
        if news {
            all.insert(id.to_owned(), now);
        }
        news
    });
}

/// The saved series, without those that can't be read.
pub fn parse_series(raw: HashMap<String, serde_json::Value>) -> HashMap<String, Item> {
    raw.into_iter().filter_map(|(id, v)| Some((id, serde_json::from_value(v).ok()?))).collect()
}

/// A series as it is kept.
pub async fn read_series(client: &Client, id: &str) -> jellyfin::Result<Item> {
    let mut item = client.item(id).await?;
    // Watched state lives on the downloads themselves.
    item.user_data = None;
    if item.kind == ItemKind::Series {
        match client.seasons(id).await {
            Ok(seasons) => count_seasons(&mut item, &seasons),
            // A copy with them may be there already.
            Err(e) if e.is_transient() && !is_about_one(&e) => return Err(e),
            Err(e) => log::debug!("seasons of {id}: {e}"),
        }
    }
    Ok(item)
}

/// Those of `wanted` ([`Downloads::series_ids`]) to ask this account's server
/// about: not kept yet, or not checked for a day. Forgets the times of others.
pub fn series_to_ask(store: &store::Store, wanted: &HashMap<String, bool>, kept: &HashMap<String, Item>, now: i64) -> Vec<String> {
    change_times(store, |all| {
        let before = all.len();
        all.retain(|id, _| wanted.contains_key(id));
        all.len() != before
    });
    let checked = times(store);
    let is_fresh = |id: &String| kept.contains_key(id) && checked.get(id).is_some_and(|at| younger(*at, CHECK_AFTER, now));
    wanted.iter().filter(|(id, mine)| **mine && !is_fresh(id)).map(|(id, _)| id.clone()).collect()
}

/// The series the server refused, and when, so it isn't asked for them all
/// the time. It may only have had their drive away.
#[derive(Default)]
pub struct Refused(Mutex<HashMap<String, Instant>>);

const ASK_REFUSED_AFTER: Duration = Duration::from_secs(3600);

impl Refused {
    fn lately(&self, id: &str) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).get(id).is_some_and(|at| at.elapsed() < ASK_REFUSED_AFTER)
    }

    fn note(&self, id: String) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(id, Instant::now());
    }
}

/// Whether the server fails at this one title: others may work.
fn is_about_one(e: &jellyfin::Error) -> bool {
    matches!(e, jellyfin::Error::Status { status, .. } if !matches!(status, 429 | 502..=504))
}

/// Asks the server for the series `ids` and hands each to `keep`.
pub async fn ask_for_series(client: &Client, ids: Vec<String>, refused: &Refused, keep: impl Fn(Item)) {
    for id in ids {
        if refused.lately(&id) {
            continue;
        }
        match read_series(client, &id).await {
            Ok(item) if item.kind == ItemKind::Series => keep(item),
            Ok(_) => refused.note(id),
            // Not now: the next round tries again.
            Err(e) if (e.is_transient() && !is_about_one(&e)) || matches!(e, jellyfin::Error::Unauthorized) => return,
            Err(e) => {
                log::info!("show details of {id}: {e}");
                refused.note(id);
            }
        }
    }
}

impl Downloads {
    /// The series of all episodes on the list or waiting for Undo, and whether
    /// `account` downloaded any of them. `None` when the list isn't complete.
    pub fn series_ids(&self, account: Option<&Account>) -> Option<HashMap<String, bool>> {
        if !self.all_readable() {
            return None;
        }
        // The list and the trash are read together, as when they are saved.
        self.with_entries(|es| {
            self.with_trash(|trash| {
                let waiting = trash.iter().flat_map(|b| b.entries.iter().map(|t| &t.entry));
                let mut ids: HashMap<String, bool> = HashMap::new();
                for e in es.iter().filter(|e| !e.removed).chain(waiting).filter(|e| e.item.kind == ItemKind::Episode) {
                    if let Some(id) = &e.item.series_id {
                        *ids.entry(id.clone()).or_default() |= account.is_some_and(|a| e.belongs_to(a));
                    }
                }
                ids
            })
        })
        .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    #[test]
    fn a_show_is_asked_about_when_it_is_missing_and_then_once_a_day() {
        let store = store::Store::open_in_memory().unwrap();
        // "c" is from another account's server.
        let wanted: HashMap<String, bool> = [("a".into(), true), ("b".into(), true), ("c".into(), false)].into();
        let kept: HashMap<String, Item> = [("a".to_string(), Item::default()), ("c".to_string(), Item::default())].into();
        let to_ask = |now| {
            let mut ids = series_to_ask(&store, &wanted, &kept, now);
            ids.sort();
            ids
        };
        // Kept by an older version, which didn't note when.
        assert_eq!(to_ask(NOW), ["a", "b"]);
        series_checked(&store, "a", NOW);
        assert_eq!(to_ask(NOW + 23 * HOUR), ["b"]);
        assert_eq!(to_ask(NOW + 25 * HOUR), ["a", "b"]);
        assert_eq!(to_ask(NOW - 48 * HOUR), ["a", "b"], "the clock was put back");
        // Lost, though it was checked.
        assert_eq!(series_to_ask(&store, &wanted, &HashMap::new(), NOW).len(), 2);
        // Its last download is gone, and with it the time.
        assert!(series_to_ask(&store, &HashMap::new(), &kept, NOW).is_empty());
        assert_eq!(to_ask(NOW), ["a", "b"]);
    }

    #[test]
    fn a_copy_is_believed_for_a_week() {
        let store = store::Store::open_in_memory().unwrap();
        let kept = || KeptSeries::new(&store, Item { id: "a".into(), ..Default::default() });
        assert!(!kept().is_current(NOW), "never checked");
        series_checked(&store, "a", NOW);
        assert!(kept().is_current(NOW));
        assert!(kept().is_current(NOW + 6 * 24 * HOUR));
        assert!(!kept().is_current(NOW + 8 * 24 * HOUR));
        assert!(!kept().is_current(NOW - HOUR), "the clock was put back");
        series_checked(&store, "a", NOW + 8 * 24 * HOUR);
        assert!(kept().is_current(NOW + 8 * 24 * HOUR));
    }

    #[test]
    fn a_kept_series_reads_back_the_same_and_a_broken_one_is_dropped() {
        let item = Item {
            id: "s1".into(),
            name: "Meridian".into(),
            kind: ItemKind::Series,
            overview: Some("Two sisters chart a coast that moves.".into()),
            community_rating: Some(8.4),
            provider_ids: [("Tvdb".to_string(), "77".to_string())].into(),
            ..Default::default()
        };
        let raw = [("s1".to_string(), serde_json::to_value(&item).unwrap()), ("s2".to_string(), serde_json::json!(3))];
        assert_eq!(parse_series(raw.into()), [("s1".to_string(), item)].into());
    }

    /// One show in trouble holds up no other, and isn't given up on.
    #[tokio::test]
    async fn a_show_the_server_fails_at_leaves_the_others_their_turn() {
        use wiremock::matchers::path;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let srv = MockServer::start().await;
        let answer = |at: &str, status: u16, body: serde_json::Value| Mock::given(path(at.to_owned())).respond_with(ResponseTemplate::new(status).set_body_json(body));
        let show = |id: &str| serde_json::json!({ "Id": id, "Name": id, "Type": "Series" });
        let seasons = serde_json::json!({ "Items": [], "TotalRecordCount": 0 });
        for (at, status, body) in [
            ("/Items/gone", 404, serde_json::json!({})),
            ("/Items/broken", 500, serde_json::json!({})),
            ("/Items/half", 200, show("half")),
            ("/Shows/half/Seasons", 500, serde_json::json!({})),
            ("/Items/fine", 200, show("fine")),
            ("/Shows/fine/Seasons", 200, seasons),
        ] {
            answer(at, status, body).mount(&srv).await;
        }
        let device = jellyfin::DeviceInfo { client: "test".into(), device: "test".into(), device_id: "test".into(), version: "1".into() };
        let client = |url: &str| Client::new(url, device.clone()).unwrap().with_session(jellyfin::Session { user_id: "u".into(), access_token: "t".into(), ..Default::default() });
        let kept = Mutex::new(Vec::new());
        let refused = Refused::default();
        let all = || ["gone", "broken", "half", "fine"].map(String::from).to_vec();
        ask_for_series(&client(&srv.uri()), all(), &refused, |i| kept.lock().unwrap().push(i.id)).await;
        assert_eq!(*kept.lock().unwrap(), ["half", "fine"]);
        assert!(refused.lately("gone") && refused.lately("broken") && !refused.lately("half"));
        // Away for all of them: nothing is held against any.
        let down = MockServer::start().await;
        Mock::given(wiremock::matchers::any()).respond_with(ResponseTemplate::new(503)).mount(&down).await;
        let refused = Refused::default();
        ask_for_series(&client(&down.uri()), all(), &refused, |_| panic!("there is none")).await;
        assert!(all().iter().all(|id| !refused.lately(id)));
        assert_eq!(down.received_requests().await.unwrap().len(), 1);
    }
}
