//! The user's list on MyAnimeList, in AniList's words.
//!
//! Both sites cut anime up the same way, so an entry there stands for one
//! here. What MyAnimeList knows of an anime is little next to AniList, and it
//! has no airing times, while AniList answers without an account too. So one
//! [`Client`] can go by both:
//!
//! - Without an AniList token, the list is the one on MyAnimeList: it is read
//!   and changed there, and everything else is asked of AniList.
//! - With one, changes go to AniList only. Where the list is read, anime that
//!   are only on MyAnimeList's are added, and scores AniList lacks.
//!
//! An anime AniList doesn't have gets an id of its own, see [`mal_only`].

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::watch;

use super::saved::{Kind, Shelf, now};
use super::{
    AnimePage, Client, Coming, CoverImage, Entry, EntryEdit, EntryMedia, Followed, Found, ListEntry, ListMedia, ListRef, ListStatus, Media,
    MediaListEntry, NextAiring, PAGE_MAX, Related, SaveVars, Source, Title, Viewer, typed,
};
use crate::mal::{self, Anime, Listed, Status};
use crate::{Error, Result};

/// Added to the MyAnimeList id of an anime AniList doesn't have. AniList's own
/// ids are far below, and the sum still fits 32 bits.
const ONLY: u64 = 1_000_000_000;
/// Added to it for the id of an entry, which MyAnimeList doesn't number.
const ENTRY: u64 = 1_500_000_000;

/// The MyAnimeList id behind the id of an anime that only MyAnimeList has.
pub fn mal_only(media_id: u64) -> Option<u64> {
    (ONLY..ENTRY).contains(&media_id).then(|| media_id - ONLY)
}

/// The page of an anime on the web.
pub fn website(media_id: u64) -> String {
    match mal_only(media_id) {
        Some(mal) => mal::website(mal),
        None => format!("https://anilist.co/anime/{media_id}"),
    }
}

/// How long the list is taken as current where all of it is shown.
const FRESH: i64 = 60_000;
/// The same where it only marks what is on it.
const STANDING: i64 = 30 * 60_000;
/// How long AniList's part goes on without asking again after the list
/// couldn't be read.
const FAILED: i64 = 60_000;
/// How long to wait for the ids both sites have for an anime.
const IDS_WAIT: Duration = Duration::from_secs(10);
/// Where the list is kept. What starts with "anilist:" goes when another
/// AniList account signs in.
const PREFIX: &str = "mal:1:";

/// Which AniList id belongs to which MyAnimeList id, from a list that may
/// still be loading. What it lacks is asked of AniList.
pub struct MalIds {
    pairs: OnceLock<(HashMap<u64, u64>, HashMap<u64, u64>)>,
    settled: watch::Sender<bool>,
}

impl Default for MalIds {
    fn default() -> Self {
        MalIds { pairs: OnceLock::new(), settled: watch::Sender::new(false) }
    }
}

impl MalIds {
    /// The list is there, as pairs of an AniList and a MyAnimeList id.
    pub fn load(&self, pairs: impl Iterator<Item = (u64, u64)>) {
        self.pairs.get_or_init(|| {
            let (mut to_mal, mut to_anilist) = (HashMap::new(), HashMap::new());
            for (anilist, mal) in pairs {
                to_mal.entry(anilist).or_insert(mal);
                to_anilist.entry(mal).or_insert(anilist);
            }
            (to_mal, to_anilist)
        });
        self.settle();
    }

    /// It is there, or won't be for now.
    pub fn settle(&self) {
        self.settled.send_replace(true);
    }

    async fn wait(&self) {
        let mut settled = self.settled.subscribe();
        let _ = tokio::time::timeout(IDS_WAIT, settled.wait_for(|s| *s)).await;
    }

    /// The MyAnimeList id, if the list has it.
    pub fn mal(&self, anilist: u64) -> Option<u64> {
        self.pairs.get()?.0.get(&anilist).copied()
    }

    fn anilist(&self, mal: u64) -> Option<u64> {
        self.pairs.get()?.1.get(&mal).copied()
    }
}

/// An entry of the list, with the id the app knows its anime by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Placed {
    media_id: u64,
    listed: Listed,
}

#[derive(Default)]
struct State {
    /// When it was asked for (ms), 0 for never.
    at: i64,
    entries: Arc<Vec<Placed>>,
    /// The last time something was changed from here.
    changed: i64,
    /// Asked to be read anew.
    refreshed: i64,
    /// The last time it couldn't be read, 0 once it could.
    failed: i64,
    closed: bool,
}

/// The list on MyAnimeList, shared by every client that goes by it.
pub struct MalList {
    client: mal::Client,
    ids: Arc<MalIds>,
    shelf: Option<Arc<dyn Shelf>>,
    state: Mutex<State>,
    reading: tokio::sync::Mutex<()>,
}

impl MalList {
    /// `shelf`: where the list is kept across restarts.
    pub fn new(client: mal::Client, ids: Arc<MalIds>, shelf: Option<Arc<dyn Shelf>>) -> Self {
        let kept = shelf.as_ref().and_then(|s| s.get(&format!("{PREFIX}list")));
        let entries = kept.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        MalList { client, ids, shelf, state: Mutex::new(State { entries: Arc::new(entries), ..State::default() }), reading: tokio::sync::Mutex::default() }
    }

    pub(super) fn reach(&self) -> &reach::Reach {
        self.client.reach()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What is known of the list, however old.
    fn known(&self) -> Arc<Vec<Placed>> {
        self.state().entries.clone()
    }

    fn just_failed(&self) -> bool {
        let s = self.state();
        s.failed > s.refreshed && (0..FAILED).contains(&(now() - s.failed))
    }

    fn current(&self, most: i64) -> Option<Arc<Vec<Placed>>> {
        let s = self.state();
        let good = s.at > s.refreshed && (0..most).contains(&(now() - s.at));
        good.then(|| s.entries.clone())
    }

    fn put(&self, s: &State) {
        if let Some(shelf) = self.shelf.as_ref().filter(|_| !s.closed)
            && let Ok(bytes) = serde_json::to_vec(&*s.entries)
        {
            shelf.put(&format!("{PREFIX}list"), &bytes);
        }
    }

    pub(super) fn refresh(&self) {
        self.state().refreshed = now();
    }

    /// Signed out: nothing of the list stays.
    pub(super) fn close(&self) {
        let mut s = self.state();
        *s = State { closed: true, ..State::default() };
        if let Some(shelf) = &self.shelf {
            shelf.clear(PREFIX, None);
        }
    }

    /// `entry` is on the list now, or `None` when it was taken off.
    fn changed(&self, media_id: u64, entry: Option<mal::Entry>) {
        let mut s = self.state();
        s.changed = now();
        let entries = Arc::make_mut(&mut s.entries);
        let at = entries.iter().position(|p| p.media_id == media_id);
        match (at, entry) {
            (Some(i), Some(entry)) => {
                let mut p = entries.remove(i);
                p.listed.list_status = entry;
                entries.insert(0, p);
            }
            (Some(i), None) => drop(entries.remove(i)),
            // Only MyAnimeList has all that the list shows of a new one.
            (None, Some(_)) => s.refreshed = s.changed,
            (None, None) => {}
        }
        self.put(&s);
    }
}

fn status_of(e: &mal::Entry) -> Option<ListStatus> {
    if e.is_rewatching {
        return Some(ListStatus::Repeating);
    }
    Some(match e.status? {
        Status::Watching => ListStatus::Current,
        Status::Completed => ListStatus::Completed,
        Status::OnHold => ListStatus::Paused,
        Status::Dropped => ListStatus::Dropped,
        Status::PlanToWatch => ListStatus::Planning,
    })
}

/// MyAnimeList has no list for what is watched again: it is a mark on what is
/// completed.
fn to_status(s: ListStatus) -> (Status, bool) {
    match s {
        ListStatus::Current => (Status::Watching, false),
        ListStatus::Completed => (Status::Completed, false),
        ListStatus::Repeating => (Status::Completed, true),
        ListStatus::Paused => (Status::OnHold, false),
        ListStatus::Dropped => (Status::Dropped, false),
        ListStatus::Planning => (Status::PlanToWatch, false),
    }
}

/// 1 to 100 out of 1 to 10, `None` when not rated.
fn score_of(e: &mal::Entry) -> Option<u32> {
    (e.score > 0).then(|| u32::from(e.score) * 10)
}

/// Whole points of 1 to 10 for 1 to 100, 0 for no score.
pub(super) fn to_score(s: u32) -> u8 {
    if s == 0 { 0 } else { u8::try_from((s + 5) / 10).unwrap_or(10).clamp(1, 10) }
}

fn format_of(a: &Anime) -> Option<String> {
    Some(
        match a.media_type.as_deref()? {
            "tv" => "TV",
            "movie" => "MOVIE",
            "ova" => "OVA",
            "ona" => "ONA",
            "music" => "MUSIC",
            "special" | "tv_special" | "pv" | "cm" => "SPECIAL",
            _ => return None,
        }
        .to_owned(),
    )
}

fn air_status_of(a: &Anime) -> Option<String> {
    Some(
        match a.status.as_deref()? {
            "finished_airing" => "FINISHED",
            "currently_airing" => "RELEASING",
            "not_yet_aired" => "NOT_YET_RELEASED",
            _ => return None,
        }
        .to_owned(),
    )
}

fn title_of(a: &Anime) -> Title {
    let filled = |t: Option<&String>| t.filter(|t| !t.is_empty()).cloned();
    let other = a.alternative_titles.as_ref();
    Title {
        romaji: filled(Some(&a.title)),
        english: filled(other.and_then(|t| t.en.as_ref())),
        native: filled(other.and_then(|t| t.ja.as_ref())),
        user_preferred: filled(Some(&a.title)),
    }
}

fn mean_of(a: &Anime) -> Option<u32> {
    a.mean.filter(|m| *m > 0.0 && *m <= 10.0).map(|m| (m * 10.0).round() as u32)
}

/// MyAnimeList names no work.
fn source_of(a: &Anime) -> Option<Source> {
    a.source.as_ref().map(|s| Source { kind: s.to_ascii_uppercase(), work: None })
}

fn media_of(media_id: u64, a: &Anime) -> ListMedia {
    let picture = a.main_picture.clone().unwrap_or_default();
    ListMedia {
        id: media_id,
        episodes: Some(a.num_episodes).filter(|n| *n > 0),
        format: format_of(a),
        status: air_status_of(a),
        season_year: a.start_season.as_ref().map(|s| s.year),
        start_date: a.start_date.as_deref().and_then(mal::read_date),
        average_score: mean_of(a),
        title: title_of(a),
        cover_image: CoverImage { large: picture.medium.clone().or(picture.large.clone()), extra_large: picture.large },
    }
}

fn whole_entry(mal: u64, e: &mal::Entry) -> Entry {
    Entry {
        id: ENTRY + mal,
        status: status_of(e),
        progress: Some(e.num_episodes_watched),
        repeat: Some(e.num_times_rewatched),
        score: score_of(e),
        notes: Some(e.comments.clone()).filter(|c| !c.is_empty()),
        started_at: e.start_date.as_deref().and_then(mal::read_date),
        completed_at: e.finish_date.as_deref().and_then(mal::read_date),
    }
}

/// Everything about an anime, as far as MyAnimeList knows it.
fn media_with(media_id: u64, mal: u64, a: &Anime) -> Media {
    let m = media_of(media_id, a);
    Media {
        id: media_id,
        episodes: m.episodes,
        format: m.format,
        average_score: m.average_score,
        title: m.title,
        media_list_entry: a.my_list_status.as_ref().map(|e| whole_entry(mal, e).summary(media_id)),
        next_airing_episode: None,
        coming: None,
        source: source_of(a),
        source_missed: false,
        not_on_mal: false,
    }
}

impl Placed {
    fn mal(&self) -> u64 {
        self.listed.node.id
    }

    fn entry(&self) -> ListEntry {
        let e = &self.listed.list_status;
        ListEntry {
            id: ENTRY + self.mal(),
            status: status_of(e),
            progress: Some(e.num_episodes_watched),
            updated_at: e.updated(),
            score: score_of(e),
            media: media_of(self.media_id, &self.listed.node),
        }
    }

    fn standing(&self) -> ListRef {
        let e = &self.listed.list_status;
        ListRef { id: ENTRY + self.mal(), status: status_of(e), progress: Some(e.num_episodes_watched), score: score_of(e) }
    }
}

impl ListEntry {
    /// It is the one on MyAnimeList's list.
    pub fn is_from_mal(&self) -> bool {
        self.id >= ENTRY
    }
}

impl ListRef {
    /// See [`ListEntry::is_from_mal`].
    pub fn is_from_mal(&self) -> bool {
        self.id >= ENTRY
    }
}

/// Whose lists a [`Client`] reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Lists {
    pub anilist: bool,
    pub mal: bool,
}

impl Client {
    pub fn lists(&self) -> Lists {
        Lists { anilist: self.token.is_some(), mal: self.mal.is_some() }
    }

    /// Goes by the user's list on MyAnimeList too, or, without a token, by
    /// that one alone.
    pub fn with_mal(mut self, list: Arc<MalList>) -> Self {
        self.mal = Some(list);
        self
    }

    /// The same with the list that `mal` goes by.
    pub fn along_with(mut self, mal: &Client) -> Self {
        self.mal.clone_from(&mal.mal);
        self
    }

    /// The list to change is the one on MyAnimeList.
    pub fn is_mal(&self) -> bool {
        self.own_mal().is_some()
    }

    pub(super) fn own_mal(&self) -> Option<&MalList> {
        self.mal.as_deref().filter(|_| self.token.is_none())
    }

    fn mal_missing(media_id: u64) -> Error {
        Error::NotFound(format!("MyAnimeList has no anime for {media_id}"))
    }

    /// The MyAnimeList id of `media_id`, or [`Error::NotFound`].
    async fn needs_mal(&self, list: &MalList, media_id: u64) -> Result<u64> {
        if let Some(mal) = mal_only(media_id) {
            return Ok(mal);
        }
        list.ids.wait().await;
        match list.ids.mal(media_id) {
            Some(mal) => Ok(mal),
            None => self.mal_id(media_id).await?.ok_or_else(|| Self::mal_missing(media_id)),
        }
    }

    /// The ids the app knows these anime of MyAnimeList by.
    async fn place(&self, list: &MalList, mal: &[u64]) -> HashMap<u64, u64> {
        list.ids.wait().await;
        let mut out: HashMap<u64, u64> = mal.iter().filter_map(|m| Some((*m, list.ids.anilist(*m)?))).collect();
        let unknown: Vec<u64> = mal.iter().copied().filter(|m| !out.contains_key(m)).collect();
        // Without an answer they keep their own id until the next reading.
        if let Ok(found) = self.by_mal_ids(&unknown).await {
            out.extend(found);
        }
        for m in unknown {
            out.entry(m).or_insert(ONLY + m);
        }
        out
    }

    /// The list on MyAnimeList, at most `most` ms old.
    async fn mal_entries(&self, list: &MalList, most: i64) -> Result<Arc<Vec<Placed>>> {
        if self.offline {
            return Ok(list.known());
        }
        if let Some(good) = list.current(most) {
            return Ok(good);
        }
        let _one = list.reading.lock().await;
        if let Some(good) = list.current(most) {
            return Ok(good);
        }
        let at = now();
        let read = list.client.list().await;
        list.state().failed = if read.is_err() { at } else { 0 };
        let listed = read?;
        let ids: Vec<u64> = listed.iter().map(|l| l.node.id).collect();
        let placed = self.place(list, &ids).await;
        let mut seen = HashSet::new();
        let mut entries: Vec<Placed> = listed
            .into_iter()
            .map(|listed| Placed { media_id: placed[&listed.node.id], listed })
            .filter(|p| seen.insert(p.media_id))
            .collect();
        entries.sort_by_key(|p| std::cmp::Reverse(p.listed.list_status.updated()));
        let entries = Arc::new(entries);
        let mut s = list.state();
        // One asked for before a change may not have it.
        if !s.closed && s.changed < at {
            s.at = at;
            s.entries = entries.clone();
            list.put(&s);
        }
        Ok(entries)
    }

    /// The same where it is only added to what AniList has: when MyAnimeList
    /// doesn't answer, what was known of it has to do, and AniList's part
    /// doesn't wait for it again right away.
    async fn mal_besides(&self, most: i64) -> Arc<Vec<Placed>> {
        let Some(list) = self.mal.as_deref() else { return Arc::default() };
        if list.just_failed() {
            return list.known();
        }
        match self.mal_entries(list, most).await {
            Ok(entries) => entries,
            Err(_) => list.known(),
        }
    }

    pub(super) async fn mal_viewer(&self, list: &MalList) -> Result<Viewer> {
        let user = list.client.user().await?;
        Ok(Viewer { id: user.id, name: user.name })
    }

    pub(super) async fn mal_anime_list(&self, list: &MalList) -> Result<Vec<ListEntry>> {
        Ok(self.mal_entries(list, FRESH).await?.iter().map(Placed::entry).collect())
    }

    /// Adds what is only on MyAnimeList's list to `entries`, AniList's, and
    /// the scores those lack.
    pub(super) async fn with_mal_entries(&self, entries: impl Future<Output = Result<Vec<ListEntry>>>) -> Result<Vec<ListEntry>> {
        let (entries, mal) = tokio::join!(entries, self.mal_besides(FRESH));
        let mut entries = entries?;
        if mal.is_empty() {
            return Ok(entries);
        }
        let by_id: HashMap<u64, &Placed> = mal.iter().map(|p| (p.media_id, p)).collect();
        for e in entries.iter_mut().filter(|e| e.score.is_none()) {
            e.score = by_id.get(&e.media.id).and_then(|p| score_of(&p.listed.list_status));
        }
        let have: HashSet<u64> = entries.iter().map(|e| e.media.id).collect();
        entries.extend(mal.iter().filter(|p| !have.contains(&p.media_id)).map(Placed::entry));
        entries.sort_by_key(|e| std::cmp::Reverse(e.updated_at));
        Ok(entries)
    }

    /// Says where the user stands on MyAnimeList with what AniList has no
    /// entry for.
    pub(super) async fn mark<'a>(&self, found: impl Iterator<Item = &'a mut Found>) {
        if self.mal.is_none() {
            return;
        }
        let mal = self.mal_besides(STANDING).await;
        let by_id: HashMap<u64, &Placed> = mal.iter().map(|p| (p.media_id, p)).collect();
        for f in found.filter(|f| f.media_list_entry.is_none()) {
            f.media_list_entry = by_id.get(&f.media.id).map(|p| p.standing());
        }
    }

    /// What of the list on MyAnimeList is being followed, with the next
    /// episodes from AniList.
    pub(super) async fn mal_followed(&self, entries: &[ListEntry]) -> Result<Vec<Followed>> {
        let running = |e: &&ListEntry| matches!(e.status, Some(ListStatus::Current | ListStatus::Planning | ListStatus::Repeating));
        let running: Vec<&ListEntry> = entries.iter().filter(running).collect();
        // What has ended has no next episode to ask for.
        let mut airing: Vec<u64> =
            running.iter().filter(|e| e.media.status.as_deref() != Some("FINISHED")).map(|e| e.media.id).filter(|id| mal_only(*id).is_none()).collect();
        airing.sort_unstable();
        let next = self.next_episodes(&airing).await?;
        Ok(running
            .into_iter()
            .map(|e| {
                let next = next.get(&e.media.id);
                let total = next.and_then(|n| n.1).or(e.media.episodes);
                let next = next.map(|n| n.0);
                Followed {
                    media_id: e.media.id,
                    status: e.status,
                    progress: e.progress.unwrap_or(0),
                    title: e.media.title.clone(),
                    next,
                    last: next.is_some_and(|n| super::airing::is_last(n.episode, total)),
                }
            })
            .collect())
    }

    /// The entries that are only on MyAnimeList, besides AniList's `own`.
    pub(super) async fn only_on_mal(&self, own: impl Future<Output = Result<Vec<ListEntry>>>) -> Result<Vec<ListEntry>> {
        let (own, mal) = tokio::join!(own, self.mal_besides(FRESH));
        let have: HashSet<u64> = own?.iter().map(|e| e.media.id).collect();
        Ok(mal.iter().filter(|p| !have.contains(&p.media_id)).map(Placed::entry).collect())
    }

    /// The next episode of each of `ids` that has one, with how many there
    /// will be.
    async fn next_episodes(&self, ids: &[u64]) -> Result<HashMap<u64, (NextAiring, Option<u32>)>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct M {
            id: u64,
            episodes: Option<u32>,
            next_airing_episode: Option<NextAiring>,
        }
        #[derive(Deserialize)]
        struct P {
            #[serde(default)]
            media: Vec<Option<M>>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Data {
            page: Option<P>,
        }
        const QUERY: &str = "query ($ids: [Int]) { Page(page: 1, perPage: 50) { media(id_in: $ids, type: ANIME) { \
id episodes nextAiringEpisode { episode airingAt } } } }";
        let mut out = HashMap::new();
        for ids in ids.chunks(PAGE_MAX) {
            let vars = json!({ "ids": ids });
            let d: Data = typed(self.ask(Kind::NextEpisodes, &format!("next:{vars}"), QUERY, vars).await?)?;
            let media = d.page.into_iter().flat_map(|p| p.media).flatten();
            out.extend(media.filter_map(|m| Some((m.id, (m.next_airing_episode?, m.episodes)))));
        }
        Ok(out)
    }

    /// The next episode of one anime, and how far its season goes.
    async fn coming(&self, media_id: u64) -> Result<Option<Coming>> {
        let query = format!(
            "query ($id: Int) {{ Media(id: $id, type: ANIME) {{ \
id episodes endDate {{ year month day }} nextAiringEpisode {{ episode airingAt }} }} {} }}",
            super::airing::LAST_SCHEDULED
        );
        let d = self.ask(Kind::NextEpisodes, &format!("coming:{media_id}"), &query, json!({ "id": media_id })).await?;
        Ok(d.get("Media").and_then(|m| Coming::read(m, &d)))
    }

    /// `media_id` as MyAnimeList has it, for changing its entry. Nothing is
    /// asked of AniList for it.
    pub(super) async fn mal_media(&self, list: &MalList, media_id: u64) -> Result<Media> {
        let mal = self.needs_mal(list, media_id).await?;
        Ok(media_with(media_id, mal, &list.client.anime(mal).await?))
    }

    /// The same for showing it: with the next episode, and also when only
    /// AniList has the anime.
    pub(super) async fn mal_media_to_show(&self, list: &MalList, media_id: u64) -> Result<Media> {
        if mal_only(media_id).is_some() {
            return self.mal_media(list, media_id).await;
        }
        let (media, coming, source) = tokio::join!(self.mal_media(list, media_id), self.coming(media_id), self.source_of(media_id));
        let mut media = match media {
            Err(Error::NotFound(_)) => return Ok(Media { not_on_mal: true, ..self.anilist_media(media_id).await? }),
            r => r?,
        };
        // Without AniList, what MyAnimeList says of it stays.
        media.source_missed = source.as_ref().is_err_and(Error::is_retryable);
        media.source = source.ok().flatten().or(media.source);
        media.coming = coming.ok().flatten();
        media.next_airing_episode = media.coming.map(|c| c.next);
        Ok(media)
    }

    /// Gives `media`, from AniList without a sign-in, the entries on
    /// MyAnimeList.
    pub(super) async fn with_mal_standings(&self, list: &MalList, ids: &[u64], mut media: Vec<Media>) -> Result<Vec<Media>> {
        let entries = self.mal_entries(list, FRESH).await?;
        let by_id: HashMap<u64, &Placed> = entries.iter().map(|p| (p.media_id, p)).collect();
        for m in &mut media {
            m.media_list_entry = by_id.get(&m.id).map(|p| whole_entry(p.mal(), &p.listed.list_status).summary(m.id));
        }
        for id in ids.iter().filter(|id| mal_only(**id).is_some()) {
            if let Some(p) = by_id.get(id) {
                let a = Anime { my_list_status: Some(p.listed.list_status.clone()), ..p.listed.node.clone() };
                media.push(media_with(*id, p.mal(), &a));
            }
        }
        Ok(media)
    }

    async fn mal_edit(&self, list: &MalList, media_id: u64, edit: &mal::Edit) -> Result<Entry> {
        let mal = self.needs_mal(list, media_id).await?;
        match list.client.save(mal, edit).await {
            Ok(e) => {
                list.changed(media_id, Some(e.clone()));
                Ok(whole_entry(mal, &e))
            }
            Err(e) => {
                // It may have arrived all the same.
                list.refresh();
                Err(e)
            }
        }
    }

    pub(super) async fn mal_save(&self, list: &MalList, v: &SaveVars) -> Result<MediaListEntry> {
        let (status, again) = to_status(v.status);
        let edit = mal::Edit {
            status: Some(status),
            is_rewatching: Some(again),
            num_watched_episodes: Some(v.progress),
            num_times_rewatched: v.repeat,
            start_date: v.started_at,
            finish_date: v.completed_at,
            ..mal::Edit::default()
        };
        Ok(self.mal_edit(list, v.media_id, &edit).await?.summary(v.media_id))
    }

    /// `new`: for an entry that is new, its status and how many episodes there
    /// are. A completed one has seen them all: MyAnimeList says it changes
    /// only what it is sent.
    pub(super) async fn mal_score(&self, list: &MalList, media_id: u64, score: u32, new: Option<(ListStatus, Option<u32>)>) -> Result<MediaListEntry> {
        let status = new.map(|n| to_status(n.0));
        let edit = mal::Edit {
            status: status.map(|s| s.0),
            is_rewatching: status.map(|s| s.1),
            num_watched_episodes: new.filter(|n| n.0 == ListStatus::Completed).and_then(|n| n.1),
            score: Some(to_score(score)),
            ..mal::Edit::default()
        };
        Ok(self.mal_edit(list, media_id, &edit).await?.summary(media_id))
    }

    pub(super) async fn mal_save_entry(&self, list: &MalList, media_id: u64, e: &EntryEdit) -> Result<Entry> {
        let status = e.status.map(to_status);
        let edit = mal::Edit {
            status: status.map(|s| s.0),
            is_rewatching: status.map(|s| s.1),
            num_watched_episodes: e.progress,
            num_times_rewatched: e.repeat,
            score: e.score.map(|s| to_score(s.into())),
            comments: e.notes.clone(),
            start_date: e.started_at,
            finish_date: e.completed_at,
        };
        self.mal_edit(list, media_id, &edit).await
    }

    pub(super) async fn mal_entry(&self, list: &MalList, media_id: u64) -> Result<EntryMedia> {
        let mal = self.needs_mal(list, media_id).await?;
        let a = list.client.anime(mal).await?;
        let m = media_of(media_id, &a);
        Ok(EntryMedia { id: media_id, episodes: m.episodes, format: m.format, title: m.title, entry: a.my_list_status.as_ref().map(|e| whole_entry(mal, e)) })
    }

    pub(super) async fn mal_delete(&self, list: &MalList, entry_id: u64) -> Result<()> {
        let mal = entry_id.checked_sub(ENTRY).ok_or_else(|| Error::InvalidInput("not an entry on MyAnimeList".into()))?;
        let r = list.client.delete(mal).await;
        let media_id = list.known().iter().find(|p| p.mal() == mal).map(|p| p.media_id);
        match (&r, media_id) {
            (Ok(()), Some(id)) => list.changed(id, None),
            _ => list.refresh(),
        }
        r
    }

    /// The page of an anime that only MyAnimeList has.
    pub(super) async fn mal_page(&self, list: &MalList, mal: u64) -> Result<AnimePage> {
        if self.offline {
            return Err(Error::InvalidInput("nothing is kept of that".into()));
        }
        let a = list.client.page(mal).await?;
        let others: Vec<u64> = a.related_anime.iter().map(|r| r.node.id).chain(a.recommendations.iter().map(|r| r.node.id)).collect();
        let placed = self.place(list, &others).await;
        let found = |a: &Anime| {
            let media = media_of(placed[&a.id], a);
            Some(Found { media, media_list_entry: None, is_adult: false }).filter(|_| a.nsfw.as_deref() != Some("black"))
        };
        Ok(AnimePage {
            found: Found { media: media_of(ONLY + mal, &a), media_list_entry: None, is_adult: false },
            description: a.synopsis.clone().unwrap_or_default(),
            banner: None,
            genres: a.genres.iter().map(|g| g.name.clone()).collect(),
            tags: Vec::new(),
            popularity: a.num_list_users,
            duration: Some(a.average_episode_duration.div_ceil(60)).filter(|m| *m > 0),
            source: source_of(&a),
            season: a.start_season.as_ref().map(|s| s.season.to_ascii_uppercase()),
            end_date: a.end_date.as_deref().and_then(mal::read_date),
            studios: a.studios.iter().map(|s| s.name.clone()).collect(),
            trailer: None,
            next: None,
            streams: Vec::new(),
            characters: Vec::new(),
            related: a
                .related_anime
                .iter()
                .filter_map(|r| Some(Related { relation: r.relation_type.to_ascii_uppercase(), found: found(&r.node)? }))
                .collect(),
            recommended: a.recommendations.iter().filter_map(|r| found(&r.node)).collect(),
        })
    }
}
