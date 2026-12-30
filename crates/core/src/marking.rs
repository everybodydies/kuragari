//! Marking several episodes of a show watched or unwatched at once.
//!
//! Each episode is marked on its own rather than through its season: what
//! it was before is known, so Undo puts back every watched mark and resume
//! point, and the ones already right are left alone.

use jellyfin::{Item, ItemKind};
use serde::{Deserialize, Serialize};

pub mod change;
pub mod later;

use crate::play::has_file;
use crate::versions;

/// Requests at the same time.
pub const AT_ONCE: usize = 8;

/// What to mark.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Scope {
    /// Specials aside.
    All,
    Season { id: String, name: String, special: bool },
    /// Every episode, Specials too: what a show's card stands for.
    Show,
    /// This episode and the ones before it (of the Specials, when it is one).
    UpTo(String),
    /// These episodes, picked one by one, Specials too.
    Picked(Vec<String>),
}

/// Whether marking what is up to a later episode of this season would mark
/// `e`: not a special among regular episodes, nor one without a file.
pub fn left_to_mark(e: &Item, specials: bool) -> bool {
    markable(e) && !e.played() && is_special(e) == specials
}

pub fn is_special(e: &Item) -> bool {
    e.parent_index_number == Some(0)
}

fn markable(e: &Item) -> bool {
    e.kind == ItemKind::Episode && has_file(e)
}

/// How an episode was before it was marked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Was {
    pub id: String,
    pub played: bool,
    pub ticks: i64,
    pub last_played: Option<String>,
    /// Where its resume point is kept ([`versions::place`]).
    pub place: Option<String>,
}

/// The episodes of `scope`.
pub fn in_scope(mut episodes: Vec<Item>, scope: &Scope) -> Vec<Item> {
    let specials = match scope {
        Scope::Show | Scope::All | Scope::Picked(_) => false,
        Scope::Season { special, .. } => *special,
        Scope::UpTo(id) => episodes.iter().any(|e| e.id == *id && is_special(e)),
    };
    if let Scope::Picked(ids) = scope {
        episodes.retain(|e| ids.contains(&e.id));
    } else if *scope != Scope::Show {
        episodes.retain(|e| is_special(e) == specials);
    }
    if let Scope::UpTo(id) = scope {
        // By number where every episode has one; else the server's order.
        let number = |e: &Item| Some((e.parent_index_number?, e.index_number?));
        if episodes.iter().all(|e| number(e).is_some()) {
            episodes.sort_by_key(number);
        }
        let upto = episodes.iter().position(|e| e.id == *id).map_or(0, |i| i + 1);
        episodes.truncate(upto);
    }
    episodes
}

/// The episodes to pick those of `scope` from ([`in_scope`]). The name of a
/// season comes with them.
async fn episodes_for(client: &jellyfin::Client, series: &str, scope: &mut Scope) -> jellyfin::Result<Vec<Item>> {
    let season = match scope {
        Scope::Season { id, .. } => Some(id.as_str()),
        Scope::Show | Scope::All | Scope::UpTo(_) | Scope::Picked(_) => None,
    };
    let list = versions::episodes(client, series, season).await?;
    settle_season(scope, &list);
    Ok(list)
}

/// Fills in what `list`, the episodes of the season `scope` is about, says of
/// it.
fn settle_season(scope: &mut Scope, list: &[Item]) {
    if let Scope::Season { name, special, .. } = scope {
        // Also has the specials that belong between its episodes.
        *special = list.iter().all(is_special);
        if name.is_empty() {
            let of_it = list.iter().find(|e| is_special(e) == *special);
            *name = of_it.and_then(|e| e.season_name.clone()).unwrap_or_else(|| "the season".into());
        }
    }
}

/// Those of `episodes` that aren't marked so yet, as they are now.
pub fn to_change(episodes: Vec<Item>, played: bool) -> Vec<Was> {
    episodes
        .into_iter()
        .filter(|e| markable(e) && e.played() != played)
        .map(Was::from)
        .collect()
}

impl From<Item> for Was {
    fn from(e: Item) -> Self {
        let place = versions::place(&e);
        let u = e.user_data.unwrap_or_default();
        Was { place, id: e.id, played: u.played, ticks: u.playback_position_ticks, last_played: u.last_played_date }
    }
}

/// Why [`apply`] failed.
pub struct Failed {
    pub error: jellyfin::Error,
    /// The episodes that may have changed and couldn't be put back.
    /// As they were.
    pub left: Vec<Was>,
}

impl From<jellyfin::Error> for Failed {
    fn from(error: jellyfin::Error) -> Self {
        Failed { error, left: Vec::new() }
    }
}

/// Marks the episodes. When one fails, those already changed are put back.
pub async fn apply(client: &jellyfin::Client, episodes: &[Was], played: bool) -> Result<(), Failed> {
    let mut tried = 0;
    for chunk in episodes.chunks(AT_ONCE) {
        tried += chunk.len();
        let calls = chunk
            .iter()
            .map(|e| {
                let (client, id, date) = (client.clone(), e.id.clone(), e.last_played.clone());
                async move {
                    if played {
                        // Counts as a play today, as marking one episode does.
                        client.mark_played(&id).await.map(|_| ())
                    } else {
                        // Keeps the play count and date. Without the date
                        // Jellyfin drops both for some.
                        client.unwatch(&id, 0, date.as_deref()).await
                    }
                }
            })
            .collect();
        if let Some(error) = join_all(calls).await.into_iter().find_map(Result::err) {
            let left = restore(client, &episodes[..tried]).await;
            for (_, e) in &left {
                log::warn!("couldn't put back a watched mark: {e}");
            }
            let is_left = |e: &&Was| left.iter().any(|(id, _)| *id == e.id);
            return Err(Failed { error, left: episodes.iter().filter(is_left).cloned().collect() });
        }
    }
    Ok(())
}

/// Marks one title unwatched. A film or an episode keeps its play count and
/// date, as in [`apply`]. Whether it was watched, and not only begun.
pub async fn unmark(client: &jellyfin::Client, id: &str) -> Result<bool, jellyfin::Error> {
    let item = client.item(id).await?;
    if !matches!(item.kind, ItemKind::Movie | ItemKind::Episode | ItemKind::Video | ItemKind::MusicVideo) {
        // The server goes through what is in it.
        return client.mark_unplayed(id).await.map(|_| item.played());
    }
    let played = item.played();
    let date = item.user_data.and_then(|u| u.last_played_date);
    client.unwatch(id, 0, date.as_deref()).await.map(|()| played)
}

/// Makes a title unwatched that was never played before it was marked: only
/// this clears the play count and date that the mark gave it.
pub(crate) async fn never_played(client: &jellyfin::Client, id: &str) -> Result<(), jellyfin::Error> {
    // Still watched by another of its versions.
    if client.mark_unplayed(id).await?.played {
        return client.unwatch(id, 0, None).await;
    }
    Ok(())
}

/// Puts every episode back as it was; tries them all, and returns the ones
/// that failed.
pub async fn restore(client: &jellyfin::Client, episodes: &[Was]) -> Vec<(String, jellyfin::Error)> {
    let mut failed = Vec::new();
    for chunk in episodes.chunks(AT_ONCE) {
        let calls = chunk
            .iter()
            .cloned()
            .map(|e| {
                let client = client.clone();
                async move {
                    if !e.played && e.last_played.is_none() {
                        never_played(&client, &e.id).await?;
                        if e.ticks == 0 {
                            return Ok(());
                        }
                    }
                    versions::put_back(&client, &e.id, e.place.as_deref(), e.ticks, e.played, e.last_played.as_deref()).await
                }
            })
            .collect();
        let results = join_all(calls).await;
        failed.extend(chunk.iter().zip(results).filter_map(|(e, r)| Some((e.id.clone(), r.err()?))));
    }
    failed
}

/// "Marked Season 2 as watched", "Marked 14 episodes as watched, up to S2 · E4".
pub fn message(scope: &Scope, title: &str, code: &str, n: usize, played: bool) -> String {
    let state = if played { "watched" } else { "unwatched" };
    match scope {
        Scope::Show | Scope::All => format!("Marked {title} as {state}"),
        Scope::Season { name, .. } => format!("Marked {name} as {state}"),
        Scope::UpTo(_) => {
            let upto = if code.is_empty() { String::new() } else { format!(", up to {code}") };
            format!("Marked {n} episode{} as {state}{upto}", if n == 1 { "" } else { "s" })
        }
        Scope::Picked(_) => format!("Marked {n} episode{} as {state}", if n == 1 { "" } else { "s" }),
    }
}

/// "Marked Dune as watched", for a title.
pub fn marked(title: &str, played: bool) -> String {
    let state = if played { "watched" } else { "unwatched" };
    if title.is_empty() { format!("Marked as {state}") } else { format!("Marked {title} as {state}") }
}

/// Runs futures concurrently, keeping their order.
pub async fn join_all<T: Send + 'static>(
    futs: Vec<impl std::future::Future<Output = T> + Send + 'static>,
) -> Vec<T> {
    let handles: Vec<_> = futs.into_iter().map(tokio::spawn).collect();
    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        match h.await {
            Ok(v) => out.push(v),
            Err(e) => std::panic::resume_unwind(e.into_panic()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellyfin::UserData;

    fn client(srv: &wiremock::MockServer) -> jellyfin::Client {
        let device = jellyfin::DeviceInfo {
            client: "test".into(),
            device: "test".into(),
            device_id: "test".into(),
            version: "1".into(),
        };
        jellyfin::Client::new(&srv.uri(), device).unwrap().with_session(jellyfin::Session {
            access_token: "t".into(),
            user_id: "u".into(),
            user_name: "u".into(),
            server_id: "s".into(),
        })
    }

    fn ep(season: i32, number: i32, played: bool) -> Item {
        Item {
            id: format!("{season}-{number}"),
            kind: ItemKind::Episode,
            parent_index_number: Some(season),
            index_number: Some(number),
            user_data: Some(UserData { played, ..Default::default() }),
            ..Default::default()
        }
    }

    fn ids(list: &[Was]) -> Vec<&str> {
        list.iter().map(|e| e.id.as_str()).collect()
    }

    /// What marking `scope` changes.
    fn pick(episodes: Vec<Item>, scope: &Scope, played: bool) -> Vec<Was> {
        to_change(in_scope(episodes, scope), played)
    }

    #[test]
    fn up_to_an_episode() {
        // The server may list Specials first, or between the others.
        let list = vec![ep(0, 1, false), ep(1, 1, true), ep(1, 2, false), ep(0, 2, false), ep(2, 2, false), ep(2, 1, false), ep(2, 3, false)];
        let upto = |id: &str| pick(list.clone(), &Scope::UpTo(id.into()), true);
        assert_eq!(ids(&upto("2-2")), ["1-2", "2-1", "2-2"], "itself too, without the watched one or Specials");
        assert_eq!(ids(&upto("0-2")), ["0-1", "0-2"], "a special: only Specials");
        assert!(upto("gone").is_empty());
        // Without a number they stay as the server has them.
        let mut list = vec![ep(1, 2, false), ep(1, 1, false), ep(1, 3, false)];
        list[1].index_number = None;
        assert_eq!(ids(&pick(list, &Scope::UpTo("1-1".into()), true)), ["1-2", "1-1"]);
    }

    #[test]
    fn those_picked() {
        let list = vec![ep(0, 1, false), ep(1, 1, true), ep(1, 2, false), ep(1, 3, false)];
        let picked = Scope::Picked(vec!["1-1".into(), "1-2".into(), "0-1".into(), "gone".into()]);
        assert_eq!(ids(&pick(list.clone(), &picked, true)), ["0-1", "1-2"], "a special too, not the watched one");
        assert_eq!(ids(&pick(list, &picked, false)), ["1-1"]);
    }

    #[test]
    fn only_what_changes_and_has_a_file() {
        let mut missing = ep(1, 3, false);
        missing.location_type = Some("Virtual".into());
        let mut started = ep(1, 2, false);
        if let Some(u) = &mut started.user_data {
            u.playback_position_ticks = 77;
        }
        let list = vec![ep(1, 1, true), started, missing, ep(0, 1, false)];
        let picked = pick(list.clone(), &Scope::All, true);
        assert_eq!(picked, [Was { id: "1-2".into(), place: None, played: false, ticks: 77, last_played: None }]);
        assert_eq!(ids(&pick(list.clone(), &Scope::All, false)), ["1-1"]);
        // A show's card stands for all of it.
        assert!(ids(&pick(list.clone(), &Scope::Show, true)).contains(&"0-1"));
        let specials = Scope::Season { id: "s0".into(), name: "Specials".into(), special: true };
        assert_eq!(ids(&pick(list, &specials, true)), ["0-1"]);
    }

    #[test]
    fn what_up_to_here_leaves_out() {
        let mut missing = ep(1, 3, false);
        missing.location_type = Some("Virtual".into());
        assert!(left_to_mark(&ep(1, 2, false), false) && left_to_mark(&ep(0, 2, false), true));
        assert!(!left_to_mark(&ep(1, 2, true), false) && !left_to_mark(&missing, false));
        assert!(!left_to_mark(&ep(0, 2, false), false), "a special inside a season");
    }

    #[test]
    fn messages() {
        let m = |scope: Scope, n, played| message(&scope, "Meridian", "S2 · E4", n, played);
        let two = Scope::Season { id: "s2".into(), name: "Season 2".into(), special: false };
        assert_eq!(m(two, 4, true), "Marked Season 2 as watched");
        assert_eq!(m(Scope::All, 20, false), "Marked Meridian as unwatched");
        assert_eq!(m(Scope::UpTo("x".into()), 14, true), "Marked 14 episodes as watched, up to S2 · E4");
        assert_eq!(m(Scope::UpTo("x".into()), 1, true), "Marked 1 episode as watched, up to S2 · E4");
        assert_eq!(m(Scope::Picked(vec![]), 1, true), "Marked 1 episode as watched");
        assert_eq!(m(Scope::Picked(vec![]), 3, false), "Marked 3 episodes as unwatched");
        assert_eq!([marked("Dune", true), marked("", false)], ["Marked Dune as watched", "Marked as unwatched"]);
    }

    /// The last episode is refused: all of them go back to what they were,
    /// resume point and date included.
    #[tokio::test]
    async fn a_failed_mark_puts_everything_back() {
        use serde_json::json;
        use wiremock::matchers::{body_json, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let srv = MockServer::start().await;
        let list: Vec<Was> = (1..=AT_ONCE as i64 + 2)
            .map(|n| Was { id: format!("e{n}"), place: None, played: false, ticks: n * 100, last_played: Some(format!("2026-01-{n:02}")) })
            .collect();
        for (i, e) in list.iter().enumerate() {
            let marked = if i + 1 == list.len() {
                ResponseTemplate::new(403)
            } else {
                ResponseTemplate::new(200).set_body_json(json!({ "Played": true }))
            };
            Mock::given(method("POST"))
                .and(path(format!("/UserPlayedItems/{}", e.id)))
                .respond_with(marked)
                .expect(1)
                .mount(&srv)
                .await;
            Mock::given(method("POST"))
                .and(path(format!("/UserItems/{}/UserData", e.id)))
                .and(body_json(json!({ "PlaybackPositionTicks": e.ticks, "Played": false, "LastPlayedDate": e.last_played })))
                .respond_with(ResponseTemplate::new(204))
                .expect(1)
                .mount(&srv)
                .await;
        }
        let client = client(&srv);
        assert!(apply(&client, &list, true).await.is_err_and(|f| f.left.is_empty()));
        srv.verify().await;
    }

    /// Undo of a mark on something never played clears the play count and
    /// date too; one that fails doesn't keep the others from going back.
    #[tokio::test]
    async fn undo_leaves_no_trace_of_a_play() {
        use serde_json::json;
        use wiremock::matchers::{body_json, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let srv = MockServer::start().await;
        let was = |id: &str, ticks| Was { id: id.into(), place: None, played: false, ticks, last_played: None };
        for (id, status) in [("bad", 403), ("new", 200), ("begun", 200)] {
            Mock::given(method("DELETE"))
                .and(path(format!("/UserPlayedItems/{id}")))
                .respond_with(ResponseTemplate::new(status).set_body_json(json!({ "Played": false })))
                .expect(1)
                .mount(&srv)
                .await;
        }
        Mock::given(method("POST"))
            .and(path("/UserItems/begun/UserData"))
            .and(body_json(json!({ "PlaybackPositionTicks": 77, "Played": false })))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&srv)
            .await;
        let client = client(&srv);
        let failed = restore(&client, &[was("bad", 0), was("new", 0), was("begun", 77)]).await;
        assert_eq!(failed.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["bad"]);
        srv.verify().await;
    }

    /// A film keeps its play date; a show is left to the server.
    #[tokio::test]
    async fn one_film_marked_unwatched_keeps_its_plays() {
        use serde_json::json;
        use wiremock::matchers::{body_json, method, path_regex};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let srv = MockServer::start().await;
        let data = json!({ "Played": true, "PlayCount": 3, "LastPlayedDate": "2026-01-02" });
        for (id, kind) in [("film", "Movie"), ("show", "Series")] {
            Mock::given(method("GET"))
                .and(path_regex(id))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Id": id, "Type": kind, "UserData": data })))
                .mount(&srv)
                .await;
        }
        Mock::given(method("POST"))
            .and(path_regex("^/UserItems/film/UserData"))
            .and(body_json(json!({ "PlaybackPositionTicks": 0, "Played": false, "LastPlayedDate": "2026-01-02" })))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&srv)
            .await;
        Mock::given(method("DELETE"))
            .and(path_regex("^/UserPlayedItems/show"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Played": false })))
            .expect(1)
            .mount(&srv)
            .await;
        let client = client(&srv);
        unmark(&client, "film").await.unwrap();
        unmark(&client, "show").await.unwrap();
        srv.verify().await;
    }
}
