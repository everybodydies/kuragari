//! Titles with more than one file ("versions"). To Jellyfin each is an item of
//! its own, with its own id (also its media source id), resume point and
//! markers. One of them stands for the title in lists; the others turn up by
//! themselves in Continue Watching and Next Up. [`settle`] makes one item of
//! them: the title's id, with the chosen version first in `media_sources`,
//! which is what the rest of the app reads.
//!
//! The pick is kept per movie or show in the store. A show's holds for all its
//! episodes: the version with the same name, else the same resolution.

use jellyfin::{Client, Item, ItemKind, ItemsQuery, MediaSource, UserData, ticks_to_secs};
use serde::{Deserialize, Serialize};
use store::Store;

use crate::downloads::format_bytes;
use crate::facts;

const KEY_PREFIX: &str = "version.";

/// Versions whose lengths differ by less are the same cut, so a resume point
/// in one is good for the other.
const SAME_CUT_SECS: f64 = 10.0;
/// Versions of one title looked up at most.
pub const MOST: usize = 12;

/// Whether the server has more than one file for `item`.
pub fn has_versions(item: &Item) -> bool {
    item.media_sources.len() > 1 || item.media_source_count.is_some_and(|n| n > 1)
}

/// The id to ask for what belongs to one file rather than the title: its
/// original for a download, its intro and credits markers.
pub fn file_id<'a>(item: &'a Item, source_id: &'a str) -> &'a str {
    if has_versions(item) && !source_id.is_empty() { source_id } else { &item.id }
}

/// The version `data` is about. Some servers send an id of only zeros.
pub fn kept_at(data: &UserData) -> Option<&str> {
    data.item_id.as_deref().filter(|id| id.chars().any(|c| c != '0' && c != '-'))
}

/// Whether a place in the file `a` is the same place in the file `b`.
pub fn same_cut(sources: &[MediaSource], a: &str, b: &str) -> bool {
    let source = |id: &str| sources.iter().find(|s| s.id == id);
    a == b || source(a).zip(source(b)).is_some_and(|(a, b)| same_length(a, b))
}

/// Whether two files are about as long as each other.
pub fn same_length(a: &MediaSource, b: &MediaSource) -> bool {
    let secs = |s: &MediaSource| s.run_time_ticks.map(ticks_to_secs);
    secs(a).zip(secs(b)).is_some_and(|(a, b)| (a - b).abs() < SAME_CUT_SECS)
}

/// Where the resume point of `item` is kept, when it has versions.
pub fn place(item: &Item) -> Option<String> {
    if !has_versions(item) {
        return None;
    }
    Some(item.user_data.as_ref().and_then(kept_at).unwrap_or(&item.id).to_owned())
}

/// Puts back a resume point and watched mark. `place`: from [`place`].
pub async fn put_back(
    client: &Client,
    id: &str,
    place: Option<&str>,
    ticks: i64,
    played: bool,
    last_played: Option<&str>,
) -> jellyfin::Result<()> {
    let at = place.unwrap_or(id);
    if played {
        // One watched version makes the title watched.
        client.update_user_data(at, ticks, Some(true), last_played).await
    } else {
        client.unwatch(at, ticks, last_played).await
    }
}

/// The episodes of a show or season, each with its resume point whichever
/// version that is kept with.
pub async fn episodes(client: &Client, series: &str, season: Option<&str>) -> jellyfin::Result<Vec<Item>> {
    let mut episodes = client.episodes(series, season).await?;
    if episodes.iter().any(has_versions) {
        match client.resume_items_in(series).await {
            Ok(resumed) => place_resume_points(&mut episodes, &resumed),
            Err(e) => log::info!("resume points of {series}: {e}"),
        }
    }
    Ok(episodes)
}

/// Gives episodes the resume points that are kept with another version than
/// the one that stands for the episode. `resumed`: what the server would
/// resume of the show, the last watched first.
fn place_resume_points(episodes: &mut [Item], resumed: &[Item]) {
    let number = |e: &Item| Some((e.season_id.clone()?, e.index_number?));
    let mut placed = Vec::new();
    for r in resumed {
        // The newest of an episode counts, be it the episode's own.
        let Some(n) = number(r).filter(|n| !placed.contains(n)) else { continue };
        placed.push(n.clone());
        let Some(ep) = episodes.iter_mut().find(|e| has_versions(e) && number(e).as_ref() == Some(&n)) else { continue };
        if r.id == ep.id || r.resume_position_ticks() == 0 || ep.played() {
            continue;
        }
        let Some(theirs) = &r.user_data else { continue };
        let data = ep.user_data.get_or_insert_with(Default::default);
        data.playback_position_ticks = theirs.playback_position_ticks;
        data.played_percentage = theirs.played_percentage;
        data.last_played_date = theirs.last_played_date.clone();
        data.item_id = Some(r.id.clone());
    }
}

/// The resume points of a title, for Undo: each version has its own.
#[derive(Debug, Clone, Default)]
pub struct ResumePoints(Vec<(String, UserData)>);

impl ResumePoints {
    /// Those of `item`, as the server has it now. A version that can't be
    /// read is left out.
    pub async fn of(client: &Client, item: &Item) -> Self {
        let (points, failed) = Self::read(client, item).await;
        if let Some(e) = failed {
            log::info!("a version of {}: {e}", item.id);
        }
        points
    }

    /// The same, but an error when one can't be read.
    pub async fn all_of(client: &Client, item: &Item) -> jellyfin::Result<Self> {
        match Self::read(client, item).await {
            (points, None) => Ok(points),
            (_, Some(e)) => Err(e),
        }
    }

    /// With the first error, if a version couldn't be read.
    async fn read(client: &Client, item: &Item) -> (Self, Option<jellyfin::Error>) {
        let own = item.user_data.clone().map(|u| (item.id.clone(), u));
        let others = item.media_sources.iter().filter(|s| has_versions(item) && s.id != item.id && !s.id.is_empty()).take(MOST).map(|s| {
            let (client, id) = (client.clone(), s.id.clone());
            async move {
                match client.item(&id).await {
                    Ok(v) => Ok(v.user_data.map(|u| (id, u))),
                    // One that is gone was left nowhere.
                    Err(jellyfin::Error::NotFound(_)) => Ok(None),
                    Err(e) => Err(e),
                }
            }
        });
        let mut failed = None;
        let mut points: Vec<_> = own.into_iter().collect();
        for one in crate::marking::join_all(others.collect()).await {
            match one {
                Ok(point) => points.extend(point),
                Err(e) => failed = failed.or(Some(e)),
            }
        }
        points.retain(|(_, u)| u.playback_position_ticks > 0);
        (Self(points), failed)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Takes the title out of Continue Watching. What was cleared comes back
    /// when one fails.
    pub async fn clear(&self, client: &Client) -> jellyfin::Result<()> {
        for (id, _) in &self.0 {
            if let Err(e) = client.update_user_data(id, 0, None, None).await {
                if let Err(e) = self.restore(client).await {
                    log::warn!("couldn't put back a resume point: {e}");
                }
                return Err(e);
            }
        }
        Ok(())
    }

    pub async fn restore(&self, client: &Client) -> jellyfin::Result<()> {
        for (id, u) in &self.0 {
            // The date tells which of several was watched last.
            let date = u.last_played_date.as_deref().filter(|_| self.0.len() > 1);
            client.update_user_data(id, u.playback_position_ticks, None, date).await?;
        }
        Ok(())
    }
}

// ----- Which one plays ------------------------------------------------------------

/// The version picked for a movie or a show.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Pick {
    id: String,
    label: String,
    /// "4K", "1080p"...
    resolution: String,
}

/// Which version of a title to take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which<'a> {
    /// The one picked, else the server's default.
    Picked,
    /// The one that stands for the title, whatever was picked: the same for
    /// everyone in a Watch Together group.
    Main,
    /// This file (its media source id), or the picked one if it's gone.
    File(&'a str),
}

/// Letters and digits only, in lower case: how a file name and a title compare.
fn plain(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn resolution(source: &MediaSource) -> &'static str {
    facts::video_stream(&source.media_streams).and_then(facts::resolution).unwrap_or_default()
}

/// A short name for each version. Jellyfin names them by what comes after the
/// title in the file name ("2160p"); where it gives whole file names, the part
/// they share is left out if that is the title.
fn labels(sources: &[MediaSource], title: &str) -> Vec<String> {
    let names: Vec<&str> = sources.iter().map(|s| s.name.as_deref().unwrap_or("").trim()).collect();
    let shared = shared_start(&names);
    let title = plain(title);
    let cut = if !title.is_empty() && names.first().is_some_and(|n| plain(&n[..shared]).starts_with(&title)) { shared } else { 0 };
    let trim = |c: char| c.is_whitespace() || matches!(c, '-' | '_' | '.' | '[' | ']' | '(' | ')');
    names
        .iter()
        .zip(sources)
        .enumerate()
        .map(|(i, (name, source))| {
            let short = if cut > 0 { name[cut..].trim_matches(trim) } else { name };
            if !short.is_empty() {
                short.to_owned()
            } else if !resolution(source).is_empty() {
                resolution(source).to_owned()
            } else {
                format!("Version {}", i + 1)
            }
        })
        .collect()
}

/// How many bytes all of `names` start with alike, up to the end of a word.
fn shared_start(names: &[&str]) -> usize {
    let Some((first, rest)) = names.split_first() else { return 0 };
    let mut end = 0;
    let mut word_end = 0;
    for (i, c) in first.char_indices() {
        if !rest.iter().all(|n| n.get(i..).is_some_and(|n| n.starts_with(c))) {
            return word_end;
        }
        end = i + c.len_utf8();
        if !c.is_alphanumeric() {
            word_end = end;
        }
    }
    // One name is the start of the others.
    if rest.iter().all(|n| n[end..].chars().next().is_none_or(|c| !c.is_alphanumeric())) { end } else { word_end }
}

/// The version `pick` means among `sources`. An episode of a show may have the
/// same version under a slightly different name: then the resolution decides.
fn find(pick: &Pick, sources: &[MediaSource], title: &str, show: bool) -> Option<usize> {
    sources
        .iter()
        .position(|s| s.id == pick.id)
        .or_else(|| labels(sources, title).iter().position(|l| !pick.label.is_empty() && l.eq_ignore_ascii_case(&pick.label)))
        .or_else(|| {
            let mut alike = sources.iter().enumerate().filter(|(_, s)| !pick.resolution.is_empty() && resolution(s) == pick.resolution);
            alike.next().filter(|_| show).map(|(i, _)| i)
        })
}

/// What the names of `item`'s versions may start with.
fn title_of(item: &Item) -> &str {
    item.series_name.as_deref().filter(|_| item.kind == ItemKind::Episode).unwrap_or(&item.name)
}

/// The data of the version to resume from: the one watched last among those
/// of the same cut as `chosen` that have a resume point.
fn resume_from<'a>(chosen: &MediaSource, versions: &'a [Item], sources: &[MediaSource]) -> Option<&'a Item> {
    let watched_at = |i: &Item| {
        let date = i.user_data.as_ref()?.last_played_date.as_deref()?;
        crate::dates::moment(date)
    };
    versions
        .iter()
        .filter(|v| v.resume_position_ticks() > 0 && same_cut(sources, &v.id, &chosen.id))
        // The chosen one where the dates don't tell.
        .max_by_key(|v| (watched_at(v), v.id == chosen.id))
}

/// One item for the title: see the top of the file. `versions` are its items
/// (all of them, or those that answered), `main` the id that stands for it.
fn arrange(asked: Item, versions: &[Item], main: &str, chosen: usize) -> Item {
    let mut sources = asked.media_sources.clone();
    if chosen < sources.len() {
        let first = sources.remove(chosen);
        sources.insert(0, first);
    }
    let mut item = versions.iter().find(|v| v.id == main).unwrap_or(&asked).clone();
    let Some(source) = sources.first().cloned() else { return item };
    for v in versions {
        for (id, set) in &v.trickplay {
            item.trickplay.entry(id.clone()).or_insert_with(|| set.clone());
        }
    }
    item.run_time_ticks = source.run_time_ticks.or(item.run_time_ticks);
    if !source.media_streams.is_empty() {
        item.media_streams = source.media_streams.clone();
    }
    let from = resume_from(&source, versions, &sources);
    let ticks = from.map_or(0, Item::resume_position_ticks);
    let kept_at = from.map_or_else(|| source.id.clone(), |v| v.id.clone());
    let total = item.run_time_ticks.filter(|t| *t > 0);
    let mut data: UserData = item.user_data.take().unwrap_or_default();
    data.playback_position_ticks = ticks;
    data.played_percentage = total.filter(|_| ticks > 0).map(|t| ticks as f64 / t as f64 * 100.0);
    if let Some(date) = from.and_then(|v| v.user_data.as_ref()).and_then(|u| u.last_played_date.clone()) {
        data.last_played_date = Some(date);
    }
    data.item_id = Some(kept_at);
    item.user_data = Some(data);
    item.media_sources = sources;
    item
}

fn show_of(item: &Item) -> Option<&str> {
    item.series_id.as_deref().filter(|id| item.kind == ItemKind::Episode && !id.is_empty())
}

fn saved(store: &Store, item: &Item) -> Option<Pick> {
    let key = format!("{KEY_PREFIX}{}", show_of(item).unwrap_or(&item.id));
    store.get(&key).inspect_err(|e| log::warn!("couldn't read the picked version: {e}")).ok()?
}

fn picked(store: &Store, item: &Item) -> Option<usize> {
    find(&saved(store, item)?, &item.media_sources, title_of(item), show_of(item).is_some())
}

fn save(store: &Store, item: &Item, pick: &Pick) -> store::Result<()> {
    if let Some(show) = show_of(item) {
        return store.set(&format!("{KEY_PREFIX}{show}"), pick);
    }
    // A movie can be opened by the id of any of its versions.
    for s in &item.media_sources {
        store.set(&format!("{KEY_PREFIX}{}", s.id), pick)?;
    }
    Ok(())
}

/// Whether a download of `item` with the file `source_id` is surely the
/// version to play while the server can be reached too. `item` is from when
/// it was downloaded: the server may have more files by now.
pub fn is_wanted(store: &Store, item: &Item, source_id: &str, which: Which<'_>) -> bool {
    match which {
        Which::Main => !has_versions(item) || source_id == item.id,
        Which::File(id) => source_id == id,
        Which::Picked => saved(store, item).is_none_or(|pick| {
            pick.id == source_id
                || find(&pick, &item.media_sources, title_of(item), show_of(item).is_some())
                    .is_some_and(|i| item.media_sources[i].id == source_id)
        }),
    }
}

/// `item` as its chosen version: see the top of the file. Asks the server
/// nothing for a title with one file. What fails is left as it was.
pub async fn settle(store: &Store, client: &Client, item: Item, which: Which<'_>) -> Item {
    if !has_versions(&item) {
        return item;
    }
    let item = if item.media_sources.len() > 1 {
        item
    } else {
        // From a list, which leaves the files out.
        match client.item(&item.id).await {
            Ok(full) if full.media_sources.len() > 1 => full,
            Ok(_) => return item,
            Err(e) => {
                log::info!("versions of {}: {e}", item.id);
                return item;
            }
        }
    };
    let ids: Vec<String> = item.media_sources.iter().map(|s| s.id.clone()).filter(|id| !id.is_empty()).take(MOST).collect();
    let calls = ids
        .iter()
        .filter(|id| **id != item.id)
        .map(|id| {
            let (client, id) = (client.clone(), id.clone());
            async move { client.item(&id).await.inspect_err(|e| log::info!("version {id}: {e}")).ok() }
        })
        .collect();
    // Lists have only the version that stands for the title.
    let query = ItemsQuery::new().ids(ids);
    let (listed, others) = tokio::join!(client.items(&query), crate::marking::join_all(calls));
    let main = match listed {
        Ok(page) => match page.items.as_slice() {
            [only] => only.id.clone(),
            _ => item.id.clone(),
        },
        Err(e) => {
            log::info!("versions of {}: {e}", item.id);
            item.id.clone()
        }
    };
    let mut versions: Vec<Item> = others.into_iter().flatten().collect();
    versions.push(item.clone());
    let chosen = match which {
        Which::Picked => picked(store, &item),
        Which::File(id) => item.media_sources.iter().position(|s| s.id == id).or_else(|| picked(store, &item)),
        Which::Main => item.media_sources.iter().position(|s| s.id == main),
    };
    arrange(item, &versions, &main, chosen.unwrap_or(0))
}

// ----- To choose from -------------------------------------------------------------

/// What the menu says about one version.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Its file (media source) id.
    pub id: String,
    /// "2160p", "Director's Cut".
    pub name: String,
    /// "4K · HDR10 · 62.0 GB · Downloaded".
    pub detail: String,
}

/// The versions of a title to choose from.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    /// The title, or the episode Play starts.
    pub item: Item,
    /// The largest picture first.
    pub rows: Vec<Row>,
    /// The one that plays, an index into `rows`.
    pub chosen: usize,
    /// What choosing does.
    pub heading: String,
}

impl Offer {
    /// For `item`, as [`settle`] left it. `downloaded`: the file of its
    /// download. `None` for a title with one file.
    pub fn new(item: &Item, downloaded: Option<&str>) -> Option<Self> {
        if item.media_sources.len() < 2 {
            return None;
        }
        let sources = listed(&item.media_sources);
        let rows = sources.iter().zip(labels(&sources, title_of(item)));
        let rows = rows.map(|(s, name)| Row { id: s.id.clone(), detail: detail(s, &name, downloaded == Some(s.id.as_str())), name });
        let chosen = sources.iter().position(|s| s.id == item.media_sources[0].id).unwrap_or(0);
        Some(Self { rows: rows.collect(), chosen, heading: heading(item, downloaded.is_some()), item: item.clone() })
    }

    /// Whether the pick holds for the other episodes too.
    pub fn is_episode(&self) -> bool {
        show_of(&self.item).is_some()
    }
}

/// Keeps `source_id` as the version of `item` to play and download. Does
/// nothing if it isn't one of its files.
pub fn choose(store: &Store, item: &Item, source_id: &str) -> store::Result<()> {
    let sources = listed(&item.media_sources);
    let Some(i) = sources.iter().position(|s| s.id == source_id) else { return Ok(()) };
    let label = labels(&sources, title_of(item)).swap_remove(i);
    save(store, item, &Pick { id: source_id.to_owned(), label, resolution: resolution(&sources[i]).to_owned() })
}

/// Largest picture first. The server's own order follows what was watched
/// last, and a menu shouldn't.
fn listed(sources: &[MediaSource]) -> Vec<MediaSource> {
    let pixels = |s: &MediaSource| {
        facts::video_stream(&s.media_streams).map_or(0, |v| u64::from(v.width.unwrap_or(0)) * u64::from(v.height.unwrap_or(0)))
    };
    let mut sources = sources.to_vec();
    sources.sort_by(|a, b| pixels(b).cmp(&pixels(a)).then_with(|| a.name.cmp(&b.name)).then_with(|| a.id.cmp(&b.id)));
    sources
}

/// "4K · HDR10 · 62.0 GB", without a resolution the name already says.
fn detail(source: &MediaSource, label: &str, downloaded: bool) -> String {
    let video = facts::video_stream(&source.media_streams);
    let shown = resolution(source);
    crate::cards::join(&[
        if label.eq_ignore_ascii_case(shown) { String::new() } else { shown.to_owned() },
        video.and_then(facts::dynamic_range).unwrap_or_default().to_owned(),
        source.size.filter(|s| *s > 0).map(format_bytes).unwrap_or_default(),
        if downloaded { "Downloaded".into() } else { String::new() },
    ])
}

fn heading(item: &Item, other_downloaded: bool) -> String {
    let mut text = String::from("Plays and downloads this version");
    if show_of(item).is_some() {
        text.push_str(", in every episode that has it");
    }
    text.push('.');
    if other_downloaded {
        text.push_str(" To download another one, delete the download first.");
    }
    text
}

#[cfg(test)]
mod tests {
    use jellyfin::ItemKind;

    use super::*;

    fn source(id: &str, secs: Option<i64>) -> MediaSource {
        MediaSource { id: id.into(), run_time_ticks: secs.map(|s| s * 10_000_000), ..MediaSource::default() }
    }

    #[test]
    fn only_titles_with_versions_are_asked_for_by_file() {
        let one = Item { id: "a".into(), media_sources: vec![source("x", None)], ..Item::default() };
        assert_eq!((has_versions(&one), file_id(&one, "x")), (false, "a"));
        // A list only says how many there are.
        let listed = Item { id: "a".into(), media_source_count: Some(2), ..Item::default() };
        assert_eq!((has_versions(&listed), file_id(&listed, "b"), file_id(&listed, "")), (true, "b", "a"));
        assert!(!has_versions(&Item { media_source_count: Some(1), ..listed }));
    }

    #[test]
    fn a_place_holds_for_files_of_the_same_length() {
        let sources = [source("a", Some(7200)), source("b", Some(7209)), source("long", Some(7210)), source("odd", None)];
        for (other, same) in [("a", true), ("b", true), ("long", false), ("odd", false), ("gone", false)] {
            assert_eq!(same_cut(&sources, "a", other), same, "{other}");
        }
    }

    #[test]
    fn an_id_of_zeros_names_no_version() {
        for (id, kept) in [("00000000-0000", None), ("a0", Some("a0"))] {
            let data = UserData { item_id: Some(id.into()), ..UserData::default() };
            assert_eq!(kept_at(&data), kept, "{id}");
        }
    }

    #[test]
    fn episodes_get_the_resume_point_of_their_other_version() {
        let ep = |id: &str, n: i32, count: Option<u32>, ticks: i64| Item {
            id: id.into(),
            kind: ItemKind::Episode,
            season_id: Some("s1".into()),
            index_number: Some(n),
            media_source_count: count,
            user_data: Some(UserData { playback_position_ticks: ticks, ..Default::default() }),
            ..Default::default()
        };
        let mut eps = [ep("1a", 1, Some(2), 0), ep("2a", 2, None, 0), ep("3a", 3, Some(2), 0)];
        eps[2].user_data.as_mut().unwrap().played = true;
        // The newest first, as the server lists them.
        place_resume_points(&mut eps, &[ep("1b", 1, None, 50), ep("1c", 1, None, 20), ep("2b", 2, None, 70), ep("3b", 3, None, 80)]);
        // Its own is the newer one.
        let mut own = [ep("4a", 4, Some(2), 40)];
        place_resume_points(&mut own, &[ep("4a", 4, None, 40), ep("4b", 4, None, 10)]);
        assert_eq!(own[0].resume_position_ticks(), 40);
        let at: Vec<_> = eps.iter().map(|e| (e.resume_position_ticks(), place(e))).collect();
        assert_eq!(at, [(50, Some("1b".into())), (0, None), (0, Some("3a".into()))]);
    }
}

#[cfg(test)]
mod pick_tests {
    use super::*;
    use jellyfin::{MediaStream, StreamKind};

    fn source(id: &str, name: &str, width: u32, secs: i64) -> MediaSource {
        MediaSource {
            id: id.into(),
            name: Some(name.into()),
            run_time_ticks: Some(secs * 10_000_000),
            media_streams: vec![MediaStream { kind: StreamKind::Video, width: Some(width), ..Default::default() }],
            ..Default::default()
        }
    }

    fn film() -> Vec<MediaSource> {
        vec![source("a", "2160p HDR", 3840, 7200), source("b", "1080p", 1920, 7203), source("c", "Director's Cut", 1920, 8000)]
    }

    /// A version's own item, left at `secs`, last watched on 1 December at `hour`.
    fn version(id: &str, secs: i64, hour: u32) -> Item {
        Item {
            id: id.into(),
            name: "Two Cuts".into(),
            kind: ItemKind::Movie,
            media_sources: film(),
            user_data: Some(UserData {
                playback_position_ticks: secs * 10_000_000,
                last_played_date: (hour > 0).then(|| format!("2026-12-01T{hour:02}:00:00.0000000Z")),
                item_id: Some(id.into()),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn named(names: &[&str]) -> Vec<MediaSource> {
        names.iter().enumerate().map(|(i, n)| source(&i.to_string(), n, 1920, 60)).collect()
    }

    #[test]
    fn versions_are_named_by_what_tells_them_apart() {
        for (names, title, expected) in [
            // Jellyfin 12.
            (vec!["2160p", "720p"], "Twin Files", vec!["2160p", "720p"]),
            (vec!["1080p", "1080p HEVC"], "Two Cuts", vec!["1080p", "1080p HEVC"]),
            // Whole file names.
            (vec!["Twin Files S01E01 - 2160p", "Twin Files S01E01 - 720p"], "Twin Files", vec!["2160p", "720p"]),
            (vec!["Two.Cuts.2020.1080p.WEB", "Two.Cuts.2020.1080p.BluRay"], "Two Cuts", vec!["WEB", "BluRay"]),
            // The one without a suffix goes by its resolution.
            (vec!["Two Cuts (2020)", "Two Cuts (2020) - 4K"], "Two Cuts", vec!["1080p", "4K"]),
            (vec!["Zeichen 7", "Zeichen 77"], "Zeichen", vec!["7", "77"]),
            (vec!["君の名は 完全版", "君の名は 通常版"], "君の名は", vec!["完全版", "通常版"]),
            (vec!["", "Workprint"], "Two Cuts", vec!["1080p", "Workprint"]),
            // Cut after a space of more than one byte.
            (vec!["名\u{3000}長い版", "名\u{3000}短い版"], "名", vec!["長い版", "短い版"]),
        ] {
            assert_eq!(labels(&named(&names), title), expected, "{names:?}");
        }
        let unknown = MediaSource::default();
        assert_eq!(labels(&[unknown.clone(), unknown], "x"), ["Version 1", "Version 2"]);
    }

    #[test]
    fn a_shows_pick_holds_for_its_other_episodes() {
        let pick = Pick { id: "b".into(), label: "1080p".into(), resolution: "1080p".into() };
        let find = |names: &[(&str, u32)], show| {
            let s: Vec<_> = names.iter().enumerate().map(|(i, (n, w))| source(&format!("other{i}"), n, *w, 60)).collect();
            super::find(&pick, &s, "Twin Files", show)
        };
        assert_eq!(super::find(&pick, &film(), "Two Cuts", false), Some(1), "by id");
        assert_eq!(find(&[("2160p", 3840), ("1080P", 1920)], true), Some(1), "by name");
        assert_eq!(find(&[("2160p", 3840), ("BluRay", 1920)], true), Some(1), "by resolution");
        assert_eq!(find(&[("2160p", 3840), ("BluRay", 1920)], false), None, "another film file isn't the picked one");
        assert_eq!(find(&[("2160p", 3840), ("720p", 1280)], true), None, "gone: the default plays");
    }

    #[test]
    fn the_title_keeps_its_id_and_plays_the_chosen_version() {
        // Opened from Continue Watching, as its 1080p version.
        let versions = [version("a", 0, 0), version("b", 2400, 9), version("c", 0, 0)];
        let item = arrange(versions[1].clone(), &versions, "a", 1);
        assert_eq!(item.id, "a");
        assert_eq!(item.media_sources.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["b", "a", "c"]);
        assert_eq!(item.resume_position_ticks(), 24_000_000_000);
        assert_eq!(place(&item).as_deref(), Some("b"));
        assert_eq!(item.run_time_ticks, Some(7203 * 10_000_000));
    }

    #[test]
    fn a_resume_point_carries_over_only_to_the_same_cut() {
        let secs = |chosen: usize, versions: &[Item]| {
            let item = arrange(versions[0].clone(), versions, "a", chosen);
            (item.resume_position_ticks() / 10_000_000, place(&item).unwrap_or_default())
        };
        let left_in_b = [version("a", 0, 0), version("b", 2400, 9), version("c", 0, 0)];
        assert_eq!(secs(0, &left_in_b), (2400, "b".into()), "4K goes on where 1080p stopped");
        assert_eq!(secs(2, &left_in_b), (0, "c".into()), "the longer cut doesn't");
        let both = [version("a", 600, 10), version("b", 2400, 9), version("c", 0, 0)];
        assert_eq!(secs(0, &both), (600, "a".into()), "the one watched last");
        assert_eq!(secs(1, &both), (600, "a".into()));
        let undated = [version("a", 600, 0), version("b", 2400, 0), version("c", 0, 0)];
        assert_eq!(secs(1, &undated), (2400, "b".into()), "its own without dates");
    }

    #[test]
    fn details_leave_out_what_the_name_says() {
        let s = MediaSource { size: Some(8_100_000_000), ..source("b", "1080p", 1920, 60) };
        assert_eq!(detail(&s, "1080p", false), "7.5 GB");
        assert_eq!(detail(&s, "Director's Cut", true), "1080p · 7.5 GB · Downloaded");
        assert_eq!(detail(&MediaSource::default(), "x", false), "");
    }

    #[test]
    fn a_pick_is_kept_for_the_title_and_offered_as_chosen() {
        let store = Store::open_in_memory().unwrap();
        let film = version("a", 0, 0);
        let offer = Offer::new(&film, Some("b")).unwrap();
        assert_eq!(offer.rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["1080p", "2160p HDR", "Director's Cut"]);
        assert_eq!((offer.chosen, offer.is_episode()), (1, false));
        assert_eq!(offer.rows[0].detail, "Downloaded");
        assert!(offer.heading.ends_with("delete the download first."), "{}", offer.heading);

        choose(&store, &film, "gone").unwrap();
        assert_eq!(picked(&store, &film), None);
        choose(&store, &film, "b").unwrap();
        // Also when it is opened as another version of itself.
        let other = version("c", 0, 0);
        assert_eq!(picked(&store, &other), Some(1));
        assert!(is_wanted(&store, &other, "b", Which::Picked) && !is_wanted(&store, &other, "a", Which::Picked));
        assert!(is_wanted(&store, &other, "a", Which::File("a")));

        let one = Item { media_sources: film.media_sources[..1].to_vec(), ..film };
        assert_eq!(Offer::new(&one, None), None);
    }

    #[test]
    fn only_an_episode_is_named_and_kept_by_its_show() {
        let store = Store::open_in_memory().unwrap();
        // A film in a boxed set: it says whose it is, but is no episode.
        let film = Item { series_id: Some("show".into()), series_name: Some("The Set".into()), ..version("a", 0, 0) };
        let episode = Item { kind: ItemKind::Episode, ..film.clone() };
        assert_eq!((title_of(&film), title_of(&episode)), ("Two Cuts", "The Set"));
        assert_eq!((show_of(&film), show_of(&episode)), (None, Some("show")));
        assert_eq!(show_of(&Item { series_id: Some(String::new()), ..episode.clone() }), None);
        choose(&store, &film, "b").unwrap();
        assert_eq!((picked(&store, &film), picked(&store, &episode)), (Some(1), None));
    }

    #[test]
    fn how_far_a_version_was_watched_is_of_its_own_length() {
        let left = |ticks| {
            let mut v = version("a", 0, 0);
            v.media_sources.truncate(1);
            v.user_data.as_mut().unwrap().playback_position_ticks = ticks;
            arrange(v.clone(), &[v], "a", 0).user_data.unwrap().played_percentage
        };
        assert_eq!(left(1800 * 10_000_000), Some(25.0));
        assert_eq!(left(0), None);
    }

    #[test]
    fn without_a_pick_the_main_file_is_the_wanted_one() {
        let store = Store::open_in_memory().unwrap();
        let film = version("a", 0, 0);
        assert!(is_wanted(&store, &film, "a", Which::Main) && !is_wanted(&store, &film, "b", Which::Main));
        let one = Item { media_sources: film.media_sources[1..2].to_vec(), ..film };
        assert!(is_wanted(&store, &one, "b", Which::Main), "it has only this one");
    }
}
