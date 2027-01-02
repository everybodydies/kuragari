//! Which episodes of a show are filler or only a recap. Lists that come with the
//! app say so ([`LISTS`]), so nobody is asked and nobody has to be signed in.
//! `scripts/filler-list.py` writes the one of FillerLists.
//!
//! The anime lists say which entry and number an episode of the library is
//! there, as for tracking, so seasons the server cuts differently still fit.
//!
//! Both apps show what is kept of a show at once ([`kept`]) and then
//! [`look`], which reads the show again when that is old or doesn't know an
//! episode.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::Context;
use jellyfin::{Client, Item, ItemKind};
use serde::{Deserialize, Serialize};

use crate::match_fixes::{self, Choice};
use crate::tracking::{self, Host};

/// What is kept of a show, by its id on the server.
const SHOW: &str = "filler:show:";
/// How long the marks of a show are taken as they are.
const SHOW_LASTS: Duration = Duration::from_secs(24 * 3600);

/// The numbers of the marked episodes of one anime.
#[derive(Debug, Clone, Default, Deserialize)]
struct Marked {
    #[serde(default)]
    filler: Vec<u32>,
    #[serde(default)]
    recap: Vec<u32>,
}

/// A list's file. It also names its source and license.
#[derive(Default, Deserialize)]
struct List {
    /// By the anime's id on AniList.
    anime: HashMap<u64, Marked>,
    /// The shows those are of, on TheTVDB and TMDB.
    tvdb: HashSet<u64>,
    tmdb: HashSet<u64>,
}

/// The lists, the most trusted first: an anime goes by the first that has it.
/// Each stays a file of its own, under its own license.
const LISTS: [&str; 1] = [include_str!("filler/fillerlists.json")];

fn list() -> &'static List {
    static LIST: OnceLock<List> = OnceLock::new();
    LIST.get_or_init(|| joined(&LISTS))
}

fn joined(files: &[&str]) -> List {
    let mut all = List::default();
    for file in files {
        let file: List = serde_json::from_str(file).expect("a filler list can be read");
        for (id, marked) in file.anime {
            all.anime.entry(id).or_insert(marked);
        }
        all.tvdb.extend(file.tvdb);
        all.tmdb.extend(file.tmdb);
    }
    all
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Filler,
    Recap,
}

impl Kind {
    /// What the label says.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Filler => "Filler",
            Kind::Recap => "Recap",
        }
    }
}

/// The episodes of a show by their id on the server, also the unmarked ones.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marks(HashMap<String, Option<Kind>>);

impl Marks {
    pub fn of(&self, id: &str) -> Option<Kind> {
        self.0.get(id).copied().flatten()
    }

    /// The label of the episode `id`, or "".
    pub fn label(&self, id: &str) -> &'static str {
        self.of(id).map_or("", Kind::label)
    }

    /// Every marked episode with its label.
    pub fn labels(&self) -> impl Iterator<Item = (&str, &'static str)> {
        self.0.iter().filter_map(|(id, kind)| Some((id.as_str(), (*kind)?.label())))
    }
}

/// A show's corrected matches, by season.
type Fixed = BTreeMap<u32, Choice>;

fn fixed(series: &str) -> Fixed {
    match_fixes::with(|f| f.anilist_of(series))
}

/// The marks of a show as they are kept.
#[derive(Serialize, Deserialize)]
struct Kept {
    marks: Marks,
    /// They only count as long as its matches are these.
    fixed: Fixed,
}

fn read_kept(store: &store::Store, series: &str) -> Option<(Marks, Duration)> {
    let (kept, age): (Kept, _) = read(store, &format!("{SHOW}{series}"))?;
    (kept.fixed == fixed(series)).then_some((kept.marks, age))
}

/// What is known of a show, also without a connection.
pub fn kept(store: &store::Store, series: &str) -> Marks {
    read_kept(store, series).map(|(marks, _)| marks).unwrap_or_default()
}

/// The marks of the show `series`: what is kept if they can't be looked up, so none
/// from before its match was corrected. `ids`: the episodes on the screen.
pub async fn look(app: &Arc<impl Host>, client: &Client, series: &str, ids: &[String]) -> Marks {
    let store = app.store();
    let is_known = || read_kept(store, series).is_some_and(|(marks, age)| age < SHOW_LASTS && ids.iter().all(|id| marks.0.contains_key(id)));
    if is_known() {
        return kept(store, series);
    }
    // One at a time: a season picked meanwhile finds what this one kept.
    let _turn = turn().lock().await;
    while !is_known() {
        let fixed = fixed(series);
        match marks_of(list(), store, client, tracking::anime_mapper(app), series, ids).await {
            Ok(marks) => {
                let matches = self::fixed(series) == fixed;
                write(store, &format!("{SHOW}{series}"), &Kept { marks: marks.clone(), fixed });
                // Otherwise one was corrected meanwhile: once more.
                if matches {
                    return marks;
                }
            }
            Err(e) => {
                log::info!("filler episodes of {series}: {e}");
                break;
            }
        }
    }
    kept(store, series)
}

/// `mapper` is only asked for where it is needed: it can be a download of megabytes.
async fn marks_of(
    list: &List,
    store: &store::Store,
    client: &Client,
    mapper: impl Future<Output = Option<animemap::Mapper>>,
    series: &str,
    ids: &[String],
) -> anyhow::Result<Marks> {
    let mut old = kept(store, series);
    let show = client.item(series).await?;
    let new = if may_have(list, &show) {
        let mapper = mapper.await.context("no anime lists")?;
        let episodes = client.episodes(series, None).await?;
        marks(&places(&mapper, &show, &episodes), list)
    } else {
        // It may have been taken for another show.
        old.0.clear();
        Marks::default()
    };
    Ok(with_others(new, old, ids))
}

/// `new` with the marks of downloads that the server no longer lists, and the ones on
/// the screen (`ids`) as read, so they aren't asked for again.
fn with_others(mut new: Marks, old: Marks, ids: &[String]) -> Marks {
    for (id, kind) in old.0 {
        new.0.entry(id).or_insert(kind);
    }
    for id in ids {
        new.0.entry(id.clone()).or_insert(None);
    }
    new
}

/// Whether the list may have some of a show: only then the anime lists are needed.
fn may_have(list: &List, show: &Item) -> bool {
    let id = |name: &str| show.provider_id(name).and_then(|id| id.trim().parse::<u64>().ok());
    let (tvdb, tmdb) = (id("Tvdb"), id("Tmdb"));
    !fixed(&show.id).is_empty()
        || id("AniList").is_some_and(|id| list.anime.contains_key(&id))
        || tvdb.is_some_and(|id| list.tvdb.contains(&id))
        || tmdb.is_some_and(|id| list.tmdb.contains(&id))
        || tvdb.is_none() && tmdb.is_none() && show.provider_id("Imdb").is_some()
}

/// Where episodes are on AniList: the entry and the numbers there.
/// Without one, nothing is known of them.
type Places = HashMap<String, Vec<(u64, u32)>>;

fn places(mapper: &animemap::Mapper, show: &Item, episodes: &[Item]) -> Places {
    let seasons: HashSet<i32> = episodes.iter().filter_map(|e| e.parent_index_number).collect();
    // Two libraries that a number counted through the seasons differs in.
    let first = Item { kind: ItemKind::Episode, parent_index_number: Some(1), index_number: Some(1), ..Item::default() };
    let place = |e: &Item| {
        let is_after_a_gap = e.parent_index_number.is_some_and(|season| (1..season).any(|s| !seasons.contains(&s)));
        let number = |n: i32| {
            let one = Item { index_number: Some(n), index_number_end: None, ..e.clone() };
            let among = |episodes: &[Item]| tracking::anilist_place(mapper, &one, show, episodes, |_| true);
            if !is_after_a_gap {
                return among(episodes);
            }
            // Without an earlier season, counting through gives a wrong number.
            let at = among(&[])?;
            (among(std::slice::from_ref(&first)) == Some(at)).then_some(at)
        };
        // A file that says it holds more than is believed isn't judged by some of them.
        let is_whole = |last: u32| e.index_number_end.is_none_or(|end| end <= last as i32);
        let held = tracking::episode_span(e).filter(|(_, last)| is_whole(*last)).map(|(first, last)| first as i32..=last as i32);
        // One of a file's that can't be told leaves the whole file unmarked.
        held.and_then(|held| held.map(number).collect()).unwrap_or_default()
    };
    episodes.iter().filter(|e| e.kind == ItemKind::Episode).map(|e| (e.id.clone(), place(e))).collect()
}

/// A file with several episodes is only filler if all of them are.
fn marks(places: &Places, list: &List) -> Marks {
    let kind = |at: &(u64, u32)| {
        let marked = list.anime.get(&at.0)?;
        if marked.filler.contains(&at.1) {
            Some(Kind::Filler)
        } else {
            marked.recap.contains(&at.1).then_some(Kind::Recap)
        }
    };
    let of_file = |at: &[(u64, u32)]| {
        let kinds: HashSet<Option<Kind>> = at.iter().map(kind).collect();
        if kinds.len() == 1 { kinds.into_iter().next().flatten() } else { None }
    };
    Marks(places.iter().map(|(id, at)| (id.clone(), of_file(at))).collect())
}

fn turn() -> &'static tokio::sync::Mutex<()> {
    static TURN: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    TURN.get_or_init(Default::default)
}

fn read<T: serde::de::DeserializeOwned>(store: &store::Store, key: &str) -> Option<(T, Duration)> {
    let (bytes, age) = store.cache_get_with_age(key).inspect_err(|e| log::warn!("reading {key}: {e}")).ok()??;
    Some((serde_json::from_slice(&bytes).ok()?, age))
}

fn write(store: &store::Store, key: &str, value: &impl Serialize) {
    let kept = serde_json::to_vec(value).map_err(|e| e.to_string()).and_then(|bytes| store.cache_put(key, &bytes).map_err(|e| e.to_string()));
    if let Err(e) = kept {
        log::warn!("keeping {key}: {e}");
    }
}

#[cfg(test)]
mod tests;
