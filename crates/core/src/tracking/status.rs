//! The tracker status lines on the details page.

use futures_util::future::join_all;

use super::*;
use crate::again::{Again, keep, note, noting};
use crate::based_on::BasedOn;
use crate::list_entry::simkl::list_of;
use crate::list_entry::{ListChange, parse_count};
use crate::lists::{EntryId, standing_of};

/// Where a title stands on one tracker, for the line under the details head.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusLine {
    pub service: &'static str,
    /// "watching" | "completed" | "planned" | "paused" | "dropped" | "none"
    pub state: &'static str,
    pub label: String,
    /// The entry the list editor opens (`al:<id>`, `mal:<AniList's id>`,
    /// `sk:tv:<id>`), or "".
    pub entry: String,
    /// The title's page there, "" when it can't be told.
    pub url: String,
    /// What of a series the line is about ("Season 2", "Whole show"), ""
    /// when not known.
    pub scope: String,
    /// The user's own score there, 1 to 100 (`Some(None)`: not rated).
    /// `None` when that can't be told now.
    pub score: Option<Option<u8>>,
    /// Everyone's average there, 1 to 100. Simkl's is on a page of its own:
    /// [`simkl_average`].
    pub average: Option<u32>,
    /// What an anime was made from.
    pub based_on: Option<BasedOn>,
}

/// What came of asking a service where a title stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stand {
    pub service: &'static str,
    /// The entry it was asked about, or "" when that isn't known yet.
    pub entry: String,
    /// `None` when it doesn't know the title, or is `silent`.
    pub line: Option<StatusLine>,
    /// It gave no answer. A `line` then has only a change that waits for it.
    pub silent: bool,
    /// While it is silent: the user's own score that waits for it.
    pub rated: Option<Option<u8>>,
}

impl Stand {
    pub fn said(service: &'static str, line: Option<StatusLine>) -> Self {
        Stand { service, entry: String::new(), line, silent: false, rated: None }
    }

    /// `line`: what is known all the same.
    pub fn silent(service: &'static str, entry: String, line: Option<StatusLine>) -> Self {
        Stand { service, entry, line, silent: true, rated: None }
    }

    /// For an error that `service` answered with: it doesn't have the title.
    /// Otherwise it is silent.
    fn failed(e: &trackers::Error, service: &'static str, entry: String, line: Option<StatusLine>, rated: Option<Option<u8>>) -> Self {
        let silent = !matches!(e, trackers::Error::NotFound(_));
        Stand { service, entry, line, silent, rated }
    }

    /// Whether what a page shows for `service`, about `entry` (or ""), still
    /// goes: there was no answer that could take its place.
    pub fn keeps(&self, service: &str, entry: &str) -> bool {
        self.silent && self.service == service && (self.entry.is_empty() || entry.is_empty() || self.entry == entry)
    }
}

/// "Season 2 · Watching": which season AniList's line is about, once it is
/// on a list.
pub fn scoped(scope: &str, state: &str, label: &str) -> String {
    if scope.is_empty() || state == "none" { label.to_owned() } else { format!("{scope} · {label}") }
}

/// "5 of 12", or "5 watched" when the total isn't known.
fn of_total(done: Option<u32>, total: Option<u32>) -> Option<String> {
    match (done?, total) {
        (0, _) => None,
        (d, Some(t)) if t > 0 => Some(format!("{d} of {t}")),
        (d, _) => Some(format!("{d} watched")),
    }
}

/// Where a title is after the list editor changed it. `out`: how many
/// episodes can have been watched. `score`: the new one, if that changed.
pub fn simkl_line_for(catalog: simkl::Catalog, id: u64, list: Option<simkl::ListName>, watched: Option<u32>, out: Option<u32>, score: Option<Option<u8>>) -> StatusLine {
    use simkl::ListName;
    let kind = if catalog == simkl::Catalog::Movie { simkl::LookupKind::Movie } else { simkl::LookupKind::Show };
    let list = list.map(|l| match l {
        ListName::Watching => "watching",
        ListName::PlanToWatch => "plantowatch",
        ListName::Completed => "completed",
        ListName::Hold => "hold",
        ListName::Dropped => "dropped",
    });
    let w = simkl::WatchState { list: list.map(str::to_owned), episodes_watched: watched, episodes_aired: out, ..Default::default() };
    StatusLine { entry: simkl_page_id(catalog, id), score, ..simkl_line(kind, &w) }
}

fn simkl_line(kind: simkl::LookupKind, w: &simkl::WatchState) -> StatusLine {
    let (state, name) = match w.list.as_deref() {
        Some("watching") => ("watching", "Watching"),
        Some("completed") => ("completed", "Completed"),
        Some("plantowatch") => ("planned", "Planning"),
        Some("hold") => ("paused", "On hold"),
        Some("dropped") => ("dropped", "Dropped"),
        _ if w.watched => ("completed", "Watched"),
        _ => ("none", "Not on your list"),
    };
    let count = if kind == simkl::LookupKind::Show && matches!(state, "watching" | "paused" | "dropped") {
        of_total(w.episodes_watched, w.episodes_aired.or(w.episodes_total))
    } else {
        None
    };
    StatusLine {
        service: "Simkl",
        state,
        label: match count {
            Some(c) => format!("{name} · {c}"),
            None => name.to_owned(),
        },
        // Its lookup doesn't tell anime from other shows; the editor does.
        entry: w.simkl.map(|id| simkl_page_id(if kind == simkl::LookupKind::Movie { simkl::Catalog::Movie } else { simkl::Catalog::Tv }, id)).unwrap_or_default(),
        url: String::new(),
        scope: String::new(),
        score: None,
        average: None,
        based_on: None,
    }
}

/// Where the title with this Simkl id stands on the user's Simkl lists.
/// `None` when that can't be told now.
pub async fn simkl_standing(movie: bool, catalog: simkl::Catalog, id: u64) -> Option<StatusLine> {
    let (t, c) = (TRACKER.get()?, simkl_client()?);
    let w = simkl_state(t.clone(), c.clone(), movie, id).await?;
    Some(simkl_scored(t, &c, movie, catalog, id, &w).await)
}

async fn simkl_state(t: Arc<Tracker>, c: simkl::Client, movie: bool, id: u64) -> Option<simkl::WatchState> {
    let asked = t.simkl_watch(&c, simkl_kind(movie), &Ids { simkl: Some(id), ..Ids::default() }).await;
    asked.inspect_err(|e| {
        log::warn!("simkl status of a title: {e}");
        note(e);
    }).ok()
}

async fn simkl_scored(t: &Arc<Tracker>, c: &simkl::Client, movie: bool, catalog: simkl::Catalog, id: u64, w: &simkl::WatchState) -> StatusLine {
    let kind = simkl_kind(movie);
    let score = simkl_score_soon(SCORE_WAIT, t, c, kind, Some(id), &Ids { simkl: Some(id), ..Ids::default() }).await;
    StatusLine { entry: simkl_page_id(catalog, id), score, ..simkl_line(kind, w) }
}

fn simkl_kind(movie: bool) -> simkl::LookupKind {
    if movie { simkl::LookupKind::Movie } else { simkl::LookupKind::Show }
}

/// Where a title that isn't in the library stands, by its entries, worded as
/// [`status_lines`] does for one that is. AniList's is a show's first season.
/// Services that fail or take too long are silent. A change that waits for
/// its service counts as made. One that isn't connected isn't there.
/// An anime has a line for AniList and one for MyAnimeList.
pub async fn entry_lines(app: &Arc<impl Host>, entries: &[EntryId], movie: bool) -> Vec<Stand> {
    let asked = entries.iter().flat_map(|e| match e {
        EntryId::AniList(_) => anime_services().into_iter().map(|s| (*e, s)).collect(),
        EntryId::Simkl(..) => vec![(*e, Service::Simkl)],
    });
    join_all(asked.map(|(e, on)| entry_line(app, e, on, movie))).await.into_iter().flatten().collect()
}

/// Whether an anime of AniList's has a line of its own for MyAnimeList.
pub fn is_on_mal_too(entry: EntryId) -> bool {
    matches!(entry, EntryId::AniList(_)) && entry.named_on() == Service::AniList && anime_services().contains(&Service::MyAnimeList)
}

/// Where AniList's `media_id` stands on MyAnimeList, for the page of that very
/// entry. `None` when MyAnimeList isn't connected.
pub async fn mal_line(app: &Arc<impl Host>, media_id: u64, movie: bool) -> Option<Stand> {
    let mut stand = entry_line(app, EntryId::AniList(media_id), Service::MyAnimeList, movie).await?;
    stand.line = stand.line.map(StatusLine::on_its_page);
    Some(stand)
}

/// How long one service may keep the other's line from showing.
const ENTRY_WAIT: Duration = Duration::from_secs(6);

/// What `ask` finds, or `None`, to be asked again, when it takes too long. It
/// goes on to its end then, so the next time has the answer.
async fn soon<T: Send + 'static>(ask: impl Future<Output = Option<T>> + Send + 'static) -> Option<T> {
    let Ok(ended) = tokio::time::timeout(ENTRY_WAIT, tokio::spawn(noting(ask))).await else {
        keep(Some(Again::server()));
        return None;
    };
    let (found, missed) = ended.ok()?;
    keep(missed);
    found
}

async fn entry_line(app: &Arc<impl Host>, entry: EntryId, on: Service, movie: bool) -> Option<Stand> {
    let t = TRACKER.get()?;
    let (line, silent) = match entry {
        EntryId::AniList(id) => {
            let (t, c) = (t.clone(), t.anime_client(on)?);
            let media = soon(async move {
                match t.anilist_media(on, &c, id).await {
                    // Nothing can be kept about it there. Alone it still has the
                    // one line of the title.
                    Ok(m) if m.not_on_mal && is_on_mal_too(entry) => Some(None),
                    Ok(m) => {
                        if m.source_missed {
                            keep(Some(Again::service()));
                        }
                        Some(Some(m))
                    }
                    // An answer too: it doesn't have the title.
                    Err(e) if matches!(*e, trackers::Error::NotFound(_)) => Some(None),
                    Err(e) => {
                        log::warn!("{} status of a title: {e}", on.name());
                        note(&e);
                        None
                    }
                }
            })
            .await;
            let silent = media.is_none();
            let media = media.flatten();
            let episodes = media.as_ref().and_then(|m| m.episodes);
            let there = media.map(|m| {
                let line = anilist_line(on, &m);
                // For the star, while the service can't be reached.
                keep_score(app.store(), &anilist_rate_key(on, id), line.score.flatten());
                StatusLine { score: Some(current_score(app.store(), &anilist_rate_key(on, id), line.score)), ..line }
            });
            let waits = waiting_anilist_change(app.store(), on, id).map(|change| anilist_waiting(on, id, &change, episodes));
            (waiting_over(waits, there), silent)
        }
        EntryId::Simkl(catalog, id) => {
            let c = simkl_client()?;
            let state = soon(simkl_state(t.clone(), c.clone(), movie, id)).await;
            let out = state.as_ref().and_then(|w| w.episodes_aired.or(w.episodes_total));
            let mut there = match &state {
                Some(w) => Some(simkl_scored(t, &c, movie, catalog, id, w).await),
                None => None,
            };
            if let Some(line) = &mut there {
                let key = simkl_entry_rate_key(catalog, id);
                if let Some(score) = line.score {
                    keep_score(app.store(), &key, score);
                }
                // One given on the title's page that isn't sent yet.
                line.score = queued_score_in(app.store(), &key).or(line.score);
            }
            // The scores are still being read: they are there the next time.
            if there.as_ref().is_some_and(|l| l.score.is_none()) {
                keep(Some(Again::server()));
            }
            let waits = waiting_simkl_change(app.store(), catalog, id).map(|change| simkl_waiting(catalog, id, &change, out));
            (waiting_over(waits, there), state.is_none())
        }
    };
    let line = line.map(|line| {
        let scope = match entry {
            _ if movie || line.state == "none" => String::new(),
            EntryId::AniList(_) => season_name(1),
            // An anime has an entry for each season there.
            EntryId::Simkl(simkl::Catalog::Anime, _) => String::new(),
            EntryId::Simkl(..) => WHOLE_SHOW.into(),
        };
        StatusLine { url: entry.page_on(on), scope, ..line }
    });
    let rated = match entry {
        EntryId::AniList(id) => queued_score_in(app.store(), &anilist_rate_key(on, id)),
        EntryId::Simkl(catalog, id) => queued_score_in(app.store(), &simkl_entry_rate_key(catalog, id)),
    };
    Some(Stand { service: on.name(), entry: entry.card_id_on(on), line, silent, rated })
}

/// A change that waits, over what the service says. Either may be missing.
fn waiting_over(waits: Option<StatusLine>, there: Option<StatusLine>) -> Option<StatusLine> {
    match (waits, there) {
        (Some(waits), Some(there)) => Some(waits.over(there)),
        (waits, there) => waits.or(there),
    }
}

/// What Simkl's line about a series is about: it tracks all of it.
const WHOLE_SHOW: &str = "Whole series";

/// How long the pills wait for the scores on Simkl. They are lists of their
/// own there, and where the title stands is worth showing without them.
const SCORE_WAIT: Duration = Duration::from_secs(3);

/// [`simkl_score`], or `None` when it takes longer than `wait`. The lists are still read to
/// the end then, so the next look at a title has them.
pub(super) async fn simkl_score_soon(wait: Duration, t: &Arc<Tracker>, c: &simkl::Client, kind: simkl::LookupKind, simkl: Option<u64>, ids: &Ids) -> Option<Option<u8>> {
    let (t, c, ids) = (t.clone(), c.clone(), ids.clone());
    let score = tokio::spawn(noting(async move { simkl_score(&t, &c, kind, simkl, &ids).await }));
    let (score, missed) = tokio::time::timeout(wait, score).await.ok()?.ok()?;
    keep(missed);
    score
}

/// Everyone's average on Simkl of the title a line has as its entry, 1 to 100.
/// `None` when nobody rated it, or Simkl doesn't say.
pub async fn simkl_average(app: &Arc<impl Host>, entry: &str) -> Option<u32> {
    let (catalog, id) = simkl_id(entry)?;
    crate::lists::scores::average(app.store(), &simkl_client()?, catalog, id).await
}

/// "Don't track" was picked in Fix match.
fn untracked_line(service: &'static str) -> StatusLine {
    StatusLine { service, state: "none", label: "Not tracked".into(), entry: String::new(), url: String::new(), scope: String::new(), score: Some(None), average: None, based_on: None }
}

/// A score of 0 to 100 as `service` writes it: 85 is "85" on AniList and
/// "8.5" on Simkl and MyAnimeList, 80 is "80" and "8".
pub fn score_text(service: &str, score: u32) -> String {
    if service == "AniList" {
        score.to_string()
    } else if score.is_multiple_of(10) {
        (score / 10).to_string()
    } else {
        format!("{}.{}", score / 10, score % 10)
    }
}

/// The score that [`score_text`] wrote, 1 to 100.
pub fn score_of_text(service: &str, text: &str) -> Option<u8> {
    let score: f32 = text.parse().ok()?;
    let score = if service == "AniList" { score } else { score * 10.0 }.round();
    (1.0..=100.0).contains(&score).then_some(score as u8)
}

/// The page and card id of a title of Simkl's.
pub fn simkl_page_id(catalog: simkl::Catalog, id: u64) -> String {
    let catalog = match catalog {
        simkl::Catalog::Movie => "movie",
        simkl::Catalog::Tv => "tv",
        simkl::Catalog::Anime => "anime",
    };
    format!("sk:{catalog}:{id}")
}

/// The title a [`simkl_page_id`] names.
pub fn simkl_id(id: &str) -> Option<(simkl::Catalog, u64)> {
    let (catalog, id) = id.strip_prefix("sk:")?.split_once(':')?;
    let catalog = match catalog {
        "movie" => simkl::Catalog::Movie,
        "tv" => simkl::Catalog::Tv,
        "anime" => simkl::Catalog::Anime,
        _ => return None,
    };
    Some((catalog, id.parse().ok()?))
}

/// "Season 2", or "Specials".
pub fn season_name(n: u32) -> String {
    if n == 0 { "Specials".into() } else { format!("Season {n}") }
}

fn anilist_line(on: Service, media: &anilist::Media) -> StatusLine {
    let (state, label) = match &media.media_list_entry {
        Some(e) => anilist_standing(Some(e.status), e.progress, media.episodes),
        None => anilist_standing(None, None, None),
    };
    StatusLine { service: on.name(), state, label, entry: EntryId::AniList(media.id).card_id_on(on), url: EntryId::AniList(media.id).page_on(on), scope: String::new(), score: Some(anilist_score(media)), average: media.average_score, based_on: media.source.as_ref().and_then(BasedOn::of_anime) }
}

/// The state and wording of an AniList entry: `status` is `None` for a
/// title on no list, `Some(None)` for one AniList gives no status.
pub fn anilist_standing(status: Option<Option<ListStatus>>, progress: Option<u32>, episodes: Option<u32>) -> (&'static str, String) {
    let Some(status) = status else {
        return ("none", "Not on your list".into());
    };
    let (state, name) = match status {
        Some(ListStatus::Current) => ("watching", "Watching"),
        Some(ListStatus::Repeating) => ("watching", "Rewatching"),
        Some(ListStatus::Completed) => ("completed", "Completed"),
        Some(ListStatus::Planning) => ("planned", "Planning"),
        Some(ListStatus::Paused) => ("paused", "Paused"),
        Some(ListStatus::Dropped) => ("dropped", "Dropped"),
        None => ("none", "On your list"),
    };
    // Movies are one "episode": the count only helps shows.
    let count = if episodes.unwrap_or(0) > 1 && matches!(state, "watching" | "paused" | "dropped") {
        of_total(progress, episodes)
    } else {
        None
    };
    let label = match count {
        Some(c) => format!("{name} · {c}"),
        None => name.to_owned(),
    };
    (state, label)
}

/// Someone followed on AniList, as the title's page shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Friend {
    pub name: String,
    pub avatar: Option<String>,
    /// Their profile, "" when not known.
    pub url: String,
    /// "Watching", and on a second line "5 of 12".
    pub standing: String,
    /// Out of 100 ("85"), "" when not rated.
    pub score: String,
}

/// The people followed on AniList who have a title on a list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Friends {
    pub people: Vec<Friend>,
    /// These are only the latest of them.
    pub more: bool,
}

impl Friends {
    /// "On AniList", "Season 2 on AniList · the latest 50". `scope`: the
    /// season they are about, or "".
    pub fn note(&self, scope: &str) -> String {
        let mut note = if scope.is_empty() { "On AniList".to_owned() } else { format!("{scope} on AniList") };
        if self.more {
            note.push_str(&format!(" · the latest {}", self.people.len()));
        }
        note
    }

    /// While they are the same people as `shown`, they stay in its order:
    /// AniList puts whoever watched something last first, and a row on screen
    /// shouldn't shuffle for that.
    pub fn keep_order(&mut self, shown: &[&str]) {
        let place = |p: &Friend| shown.iter().position(|name| *name == p.name);
        if self.people.len() == shown.len() && self.people.iter().all(|p| place(p).is_some()) {
            self.people.sort_by_key(place);
        }
    }
}

fn friends(page: &anilist::FollowingPage) -> Friends {
    let mut people: Vec<&anilist::Following> = page.people.iter().collect();
    // Who only plans to watch it has nothing to say about it yet.
    people.sort_by_key(|p| p.status == ListStatus::Planning);
    let people = people.into_iter().map(|p| {
        let (state, name) = anilist_standing(Some(Some(p.status)), None, None);
        // A movie is one "episode". With the total not known (a show that
        // runs on) the count says all the more.
        let count = if page.episodes != Some(1) && matches!(state, "watching" | "paused" | "dropped") {
            of_total(Some(p.progress), page.episodes)
        } else {
            None
        };
        Friend {
            name: p.name.clone(),
            avatar: p.avatar.clone(),
            url: p.url.clone().unwrap_or_default(),
            standing: count.map_or(name.clone(), |c| format!("{name}\n{c}")),
            score: p.score.map(|s| score_text("AniList", s)).unwrap_or_default(),
        }
    });
    Friends { people: people.collect(), more: page.more }
}

/// The people followed on AniList who have `media_id` on a list, planners
/// last. `None` when AniList can't be asked now.
pub async fn anilist_friends(media_id: u64) -> Option<Friends> {
    // Only an account there follows anyone.
    let t = TRACKER.get()?;
    let c = t.anime_client(Service::AniList)?;
    match t.anilist_following(&c, media_id).await {
        Ok(page) => Some(friends(&page)),
        Err(e) => {
            log::info!("anilist following of {media_id}: {e}");
            note(&e);
            None
        }
    }
}

/// The AniList entry a details page is about: a movie's own entry, or for a
/// series the entry of `episode` (the one Play starts), else its first
/// episode's. `None` when the title isn't anime (or not in the lists).
pub(super) async fn anilist_id_for(app: &Arc<impl Host>, t: &Tracker, item: &Item, episode: Option<&Item>) -> Option<u64> {
    anilist_id_matching(app, t, item, episode, true).await
}

/// Like [`anilist_id_for`]. With `allow_first` false, an episode the lists
/// can't place gives `None` instead of falling back to the first season's
/// entry, for decisions that must be about that exact season.
pub(super) async fn anilist_id_matching(
    app: &Arc<impl Host>,
    t: &Tracker,
    item: &Item,
    episode: Option<&Item>,
    allow_first: bool,
) -> Option<u64> {
    film_seen(app, item).await;
    match item.kind {
        ItemKind::Movie => {
            match anilist_fix(item, None) {
                Some(Choice::Use(p)) => return Some(p.id),
                Some(Choice::Skip) => return None,
                None => {}
            }
            if let Some(id) = ids_of(item).anilist {
                return Some(id);
            }
            let mapper = t.mapper(&anime_lists_dir(app)).await.ok()?;
            anilist_from_mapper(&mapper, item, None, None).map(|j| j.media_id)
        }
        ItemKind::Series => {
            let first = Item {
                kind: ItemKind::Episode,
                index_number: Some(1),
                parent_index_number: Some(1),
                ..Default::default()
            };
            let ep = episode.unwrap_or(&first);
            match anilist_fix(ep, Some(item)) {
                Some(Choice::Use(p)) => return Some(p.id),
                Some(Choice::Skip) => return None,
                None => {}
            }
            let provider = anilist_from_provider(ep, Some(item));
            if let Some(job) = provider.as_ref().filter(|_| ids_of(ep).anilist.is_some()) {
                return Some(job.media_id);
            }
            let Ok(mapper) = t.mapper(&anime_lists_dir(app)).await else { return provider.map(|j| j.media_id) };
            lists_or_series_id(&mapper, ep, Some(item), provider, anilist_from_mapper(&mapper, ep, Some(item), season_one_absolute(ep)))
                .map(|j| j.media_id)
                .or_else(|| {
                    if !allow_first {
                        return None;
                    }
                    match anilist_fix(&first, Some(item)) {
                        Some(Choice::Use(p)) => Some(p.id),
                        Some(Choice::Skip) => None,
                        None => anilist_from_mapper(&mapper, &first, Some(item), Some(1)).map(|j| j.media_id),
                    }
                })
        }
        _ => None,
    }
}

/// The connected services that can have `item` (a movie or series): not one
/// that anime isn't tracked on, if it is anime.
pub(super) async fn left_with(app: &Arc<impl Host>, t: &Arc<Tracker>, item: &Item, episode: Option<&Item>) -> Services {
    let connected = Services::connected(t);
    let anime = app.rules().anime.among(connected);
    let simkl = connected.simkl && (anime.simkl || !(says_anime(item) || anilist_id_for(app, t, item, episode).await.is_some()));
    Services { simkl, ..connected.and(anime.services()) }
}

/// How an entry on `on` stands once a change that waits is there. The score
/// is `None` when the change isn't about it.
fn anilist_waiting(on: Service, id: u64, change: &ListChange, episodes: Option<u32>) -> StatusLine {
    let now = change.now.as_ref().and_then(standing_of);
    let (state, label) = anilist_standing(now.map(|n| Some(n.0)), now.map(|n| n.1), episodes);
    StatusLine { service: on.name(), state, label, entry: EntryId::AniList(id).card_id_on(on), url: EntryId::AniList(id).page_on(on), scope: String::new(), score: new_score(change), average: None, based_on: None }
}

/// The same for a title on Simkl.
fn simkl_waiting(catalog: simkl::Catalog, id: u64, change: &ListChange, out: Option<u32>) -> StatusLine {
    let list = change.now.as_ref().and_then(|f| list_of(f.status));
    let watched = change.now.as_ref().and_then(|f| parse_count(&f.progress));
    simkl_line_for(catalog, id, list, watched, out, new_score(change))
}

fn new_score(change: &ListChange) -> Option<Option<u8>> {
    match change.now {
        None => Some(None),
        Some(_) => change.score(),
    }
}

impl StatusLine {
    /// For the page of this very entry: an anime's there is of one season, not
    /// a show's first.
    pub fn on_its_page(mut self) -> StatusLine {
        if self.service != Service::Simkl.name() {
            self.scope.clear();
        }
        self
    }

    /// `there` is what the service says, which knows more of the title.
    fn over(self, there: StatusLine) -> StatusLine {
        StatusLine { state: self.state, label: self.label, score: self.score.or(there.score), ..there }
    }
}

/// How long a page waits to hear whether a title can be on a tracker.
const MAY_STAND_WAIT: Duration = Duration::from_millis(150);

/// Whether a connected tracker can have a movie or a series, whose page opens
/// at `season`: whether to keep a place for where it stands. Asks neither
/// tracker, so `true` can turn out wrong, as it does when it takes too long.
pub async fn may_stand(app: &Arc<impl Host>, item: &Item, season: Option<i32>) -> bool {
    let Some(t) = TRACKER.get().cloned() else { return false };
    let looks = may_be_on(app, &t, item, season, Services::connected(&t));
    tokio::time::timeout(MAY_STAND_WAIT, looks).await.unwrap_or(true)
}

pub(super) async fn may_be_on(app: &Arc<impl Host>, t: &Tracker, item: &Item, season: Option<i32>, on: Services) -> bool {
    let show = match item.kind {
        ItemKind::Movie => false,
        ItemKind::Series => true,
        _ => return false,
    };
    let season = season.filter(|n| *n > 0).unwrap_or(1);
    let on_simkl = || match simkl_title(item, positive(Some(season))) {
        SimklTitle::Auto(ids) => !ids.is_empty(),
        SimklTitle::Off | SimklTitle::Fixed { .. } => true,
    };
    if on.simkl && on_simkl() {
        return true;
    }
    if !on.anime().and(app.rules().anime.shown(Services::connected(t)).services()).any() {
        return false;
    }
    let number = if show { season.unsigned_abs() } else { 0 };
    // One set to not tracked has a line that says so.
    if says_anime(item) || match_fixes::with(|f| f.anilist(&item.id, number)).is_some() {
        return true;
    }
    let first = Item { kind: ItemKind::Episode, parent_index_number: Some(season), index_number: Some(1), ..Default::default() };
    anilist_id_for(app, t, item, show.then_some(&first)).await.is_some()
}

/// The user's state on each connected tracker for a movie or series.
/// A change that waits for its service counts as made.
pub async fn status_lines(app: &Arc<impl Host>, item: &Item, episode: Option<&Item>) -> Vec<Stand> {
    let Some(t) = TRACKER.get().cloned() else {
        return Vec::new();
    };
    film_seen(app, item).await;
    let on = left_with(app, &t, item, episode).await;
    let kind = match item.kind {
        ItemKind::Movie => simkl::LookupKind::Movie,
        ItemKind::Series => simkl::LookupKind::Show,
        _ => return Vec::new(),
    };
    let simkl_task = async {
        let c = t.simkl().filter(|_| on.simkl)?;
        let (ids, season, fixed) = match simkl_title(item, episode.and_then(|e| positive(e.parent_index_number))) {
            SimklTitle::Off => return Some(Stand::said("Simkl", Some(untracked_line("Simkl")))),
            SimklTitle::Auto(ids) => (ids, None, None),
            SimklTitle::Fixed { ids, season, catalog, .. } => (ids, season, Some(catalog)),
        };
        if ids.is_empty() {
            return None;
        }
        match t.simkl_watch(&c, kind, &ids).await {
            Ok(w) if w.found => {
                let mut line = simkl_line(kind, &w);
                let simkl = ids.simkl.or(w.simkl);
                if let (Some(catalog), Some(id)) = (fixed, simkl) {
                    line.entry = simkl_page_id(catalog, id);
                }
                line.url = match (fixed, simkl) {
                    (Some(catalog), Some(id)) => simkl::web_url(catalog, id),
                    _ => c.page_link(kind, &Ids { simkl, ..ids.clone() }).unwrap_or_default(),
                };
                // On a series Simkl tracks the whole show while AniList
                // tracks a season: say so, so "14 of 36" beside "7 of 12"
                // doesn't read as a mistake.
                if kind == simkl::LookupKind::Show && line.state != "none" {
                    line.scope = season.map_or_else(|| WHOLE_SHOW.into(), season_name);
                }
                let rated = simkl_score_soon(SCORE_WAIT, &t, &c, kind, w.simkl, &ids).await;
                line.score = Some(current_score(app.store(), &simkl_rate_key(&item.id, &ids), rated));
                if let Some((catalog, id)) = simkl_id(&line.entry)
                    && let Some(change) = waiting_simkl_change(app.store(), catalog, id)
                {
                    line = simkl_waiting(catalog, id, &change, w.episodes_aired.or(w.episodes_total)).over(line);
                }
                Some(Stand::said("Simkl", Some(line)))
            }
            Ok(_) => None,
            Err(e) => {
                log::info!("simkl status of {}: {e}", item.name);
                note(&e);
                // What the user changed meanwhile is known all the same.
                let film = kind == simkl::LookupKind::Movie;
                let waits = waiting_changes(app.store(), Service::Simkl).into_iter().find_map(|(title, change)| match title {
                    ListTitle::Simkl { catalog, title } if title.is(film, &ids, season) => {
                        let url = simkl::web_url(catalog, title.simkl);
                        Some(StatusLine { url, ..simkl_waiting(catalog, title.simkl, &change, None) })
                    }
                    _ => None,
                });
                let entry = fixed.zip(ids.simkl).map(|(catalog, id)| simkl_page_id(catalog, id)).unwrap_or_default();
                Some(Stand::failed(&e, "Simkl", entry, waits, queued_score_in(app.store(), &simkl_rate_key(&item.id, &ids))))
            }
        }
    };
    let anime_task = async {
        if !on.anime().any() {
            return Vec::new();
        }
        // Not tracked by choice, for the movie or this season.
        let fixed = match (kind, episode) {
            (simkl::LookupKind::Movie, _) => match_fixes::with(|f| f.anilist(&item.id, 0)),
            (_, ep) => {
                let n = ep.and_then(|e| positive(e.parent_index_number)).unwrap_or(1);
                match_fixes::with(|f| f.anilist(&item.id, n))
            }
        };
        if fixed == Some(Choice::Skip) {
            let lines = Service::ANIME.into_iter().filter(|s| on.has(*s)).map(Service::name);
            return lines.map(|s| Stand::said(s, Some(untracked_line(s)))).collect();
        }
        // On a series they track one season. Name it only when the
        // lists place this exact season (no fallback to the first one).
        let exact = match (kind, episode) {
            (simkl::LookupKind::Show, Some(ep)) => anilist_id_matching(app, &t, item, Some(ep), false)
                .await
                .zip(positive(ep.parent_index_number).filter(|n| *n > 0)),
            _ => None,
        };
        let id = match exact {
            Some((id, _)) => id,
            None => match anilist_id_for(app, &t, item, episode).await {
                Some(id) => id,
                None => return Vec::new(),
            },
        };
        let scope = exact.map(|(_, n)| format!("Season {n}")).unwrap_or_default();
        let lines = Service::ANIME.into_iter().filter(|s| on.has(*s)).map(|s| anime_stand(app, &t, s, id, &scope, &item.name));
        join_all(lines).await.into_iter().flatten().collect()
    };
    let (a, b) = tokio::join!(simkl_task, anime_task);
    // In the order their scores have everywhere.
    b.into_iter().chain(a).collect()
}

/// Where the anime `id` stands on `s`, AniList or MyAnimeList. `scope`: what
/// of the series `name` it is.
async fn anime_stand(app: &Arc<impl Host>, t: &Tracker, s: Service, id: u64, scope: &str, name: &str) -> Option<Stand> {
    let c = t.anime_client(s)?;
    let key = anilist_rate_key(s, id);
    let waiting = waiting_anilist_change(app.store(), s, id);
    match t.anilist_media(s, &c, id).await {
        Ok(m) => {
            let mut line = StatusLine { scope: scope.to_owned(), ..anilist_line(s, &m) };
            line.score = Some(current_score(app.store(), &key, line.score));
            if let Some(change) = waiting {
                line = anilist_waiting(s, id, &change, m.episodes).over(line);
            }
            Some(Stand::said(s.name(), Some(line)))
        }
        Err(e) => {
            log::info!("{} status of {name}: {e}", s.name());
            note(&e);
            let waits = waiting.map(|change| StatusLine { scope: scope.to_owned(), ..anilist_waiting(s, id, &change, None) });
            Some(Stand::failed(&e, s.name(), EntryId::AniList(id).card_id_on(s), waits, queued_score_in(app.store(), &key)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standing(status: ListStatus, progress: u32, episodes: Option<u32>) -> String {
        let one = anilist::Following { name: "mika".into(), avatar: None, url: None, status, progress, score: None };
        friends(&anilist::FollowingPage { people: vec![one], more: false, episodes }).people.remove(0).standing
    }

    #[test]
    fn a_friends_episodes_show_where_they_say_something() {
        assert_eq!(standing(ListStatus::Current, 5, Some(12)), "Watching\n5 of 12");
        assert_eq!(standing(ListStatus::Repeating, 1071, None), "Rewatching\n1071 watched");
        assert_eq!(standing(ListStatus::Current, 0, Some(12)), "Watching", "not started");
        assert_eq!(standing(ListStatus::Completed, 12, Some(12)), "Completed");
        assert_eq!(standing(ListStatus::Paused, 1, Some(1)), "Paused", "a movie");
    }

    #[test]
    fn a_friends_note_says_what_it_is_about() {
        let one = Friend { name: "mika".into(), avatar: None, url: String::new(), standing: "Watching".into(), score: String::new() };
        let mut f = Friends { people: vec![one; 50], more: false };
        assert_eq!(f.note(""), "On AniList");
        f.more = true;
        assert_eq!(f.note("Season 2"), "Season 2 on AniList · the latest 50");
    }

    #[test]
    fn friends_on_screen_do_not_shuffle() {
        let after = |new: &[&str], shown: &[&str]| {
            let people = new.iter().map(|n| Friend { name: (*n).into(), avatar: None, url: String::new(), standing: String::new(), score: String::new() });
            let mut f = Friends { people: people.collect(), more: false };
            f.keep_order(shown);
            f.people.into_iter().map(|p| p.name).collect::<Vec<_>>()
        };
        assert_eq!(after(&["c", "a", "b"], &["a", "b", "c"]), ["a", "b", "c"]);
        assert_eq!(after(&["c", "a"], &["a", "b", "c"]), ["c", "a"], "someone went");
        assert_eq!(after(&["d", "a"], &["a", "b"]), ["d", "a"], "someone else came");
    }

    #[test]
    fn friends_who_only_plan_it_come_last() {
        let one = |name: &str, status, score| anilist::Following { name: name.into(), avatar: None, url: None, status, progress: 0, score };
        let people = vec![one("a", ListStatus::Planning, None), one("b", ListStatus::Completed, Some(85)), one("c", ListStatus::Dropped, Some(40))];
        let f = friends(&anilist::FollowingPage { people, more: true, episodes: Some(12) });
        assert_eq!(f.people.iter().map(|p| (p.name.as_str(), p.score.as_str())).collect::<Vec<_>>(), [("b", "85"), ("c", "40"), ("a", "")]);
        assert!(f.more);
    }
}
