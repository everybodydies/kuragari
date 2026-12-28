//! The anime followed on AniList and MyAnimeList with their next episodes, kept for a while.
//! Home, a title's page, the Calendar and automatic downloads share the list.
//!
//! Also what Home needs of Simkl: the user's lists there, and the episodes
//! that air ([`simkl_items`], [`simkl_schedule`]).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use trackers::anilist::{Followed, ListStatus, Lists, MediaListEntry};
use trackers::simkl::{self, Catalog, ListItem, Scheduled};

use crate::downloads::Whole;
use crate::reuse::Reuse;
use crate::tracking::{Host, Service, anilist_client, anime_service, until_aired};

/// How long the list is reused.
const FRESH_FOR: Duration = Duration::from_secs(10 * 60);

/// The same for Simkl's schedule, a file that is made anew a few times a day.
const SCHEDULE_FRESH_FOR: Duration = Duration::from_secs(3 * 3600);

static SIMKL: LazyLock<Reuse<(), Arc<Vec<ListItem>>>> = LazyLock::new(Reuse::default);
static SCHEDULE: LazyLock<Reuse<Catalog, Arc<Vec<Scheduled>>>> = LazyLock::new(Reuse::default);

/// By whose lists: AniList's, MyAnimeList's, or both in one.
static FOLLOWED: LazyLock<Reuse<Lists, Arc<Vec<Followed>>>> = LazyLock::new(Reuse::default);
const LISTS: [Lists; 3] =
    [Lists { anilist: true, mal: false }, Lists { anilist: false, mal: true }, Lists { anilist: true, mal: true }];

/// Those with the entries of `service` in them.
fn lists_with(service: Service) -> impl Iterator<Item = &'static Lists> {
    LISTS.iter().filter(move |l| if service == Service::MyAnimeList { l.mal } else { l.anilist })
}

/// Whose entry of `media_id` the lists show.
fn shown_of(media_id: u64) -> Service {
    if trackers::anilist::mal_only(media_id).is_some() { Service::MyAnimeList } else { anime_service() }
}

/// Where the user is with an anime on AniList.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    pub status: Option<ListStatus>,
    pub progress: u32,
    /// How many it has, where that is known.
    pub episodes: Option<u32>,
}

/// By AniList id. Without a status it isn't on any of the user's lists.
pub type Standings = HashMap<u64, Standing>;

static STANDINGS: LazyLock<Reuse<(Lists, Vec<u64>), Arc<Standings>>> = LazyLock::new(Reuse::default);

/// Where the user is with these anime, also those on none of the lists of
/// [`followed`]; reused for a while. `None` if AniList didn't answer.
pub async fn standings(c: &trackers::anilist::Client, mut ids: Vec<u64>) -> Option<Arc<Standings>> {
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Some(Arc::default());
    }
    let read = async {
        let media = c.media_list(&ids).await?;
        let standing = |m: trackers::anilist::Media| {
            let entry = m.media_list_entry;
            let progress = entry.as_ref().and_then(|e| e.progress).unwrap_or(0);
            (m.id, Standing { status: entry.and_then(|e| e.status), progress, episodes: m.episodes })
        };
        Ok(Arc::new(media.into_iter().map(standing).collect()))
    };
    let got = STANDINGS.get((c.lists(), ids.clone()), |_| FRESH_FOR, read).await;
    got.inspect_err(|e| log::info!("anilist standings: {e}")).ok()
}

/// The anime on the user's Watching, Planning and Rewatching lists with
/// their next episodes, reused for a while.
pub async fn followed(c: &trackers::anilist::Client) -> Result<Arc<Vec<Followed>>, Arc<trackers::Error>> {
    let keep = |list: &Arc<Vec<Followed>>| {
        let now = store::unix_now();
        let soonest = list.iter().filter_map(|e| e.next).filter(|n| n.airing_at > now).min_by_key(|n| n.airing_at);
        until_aired(soonest, FRESH_FOR)
    };
    FOLLOWED.get(c.lists(), keep, async { c.followed().await.map(Arc::new) }).await
}

/// Drops the kept list (AniList connected, disconnected or switched account,
/// or the user refreshed by hand).
pub fn forget() {
    STANDINGS.clear();
    FOLLOWED.clear();
}

/// Everything on the user's Simkl lists, reused for a while.
pub async fn simkl_items(app: &Arc<impl Host>, c: &simkl::Client) -> Result<Arc<Vec<ListItem>>, Arc<trackers::Error>> {
    let read = async { crate::lists::simkl::items(app.store(), c, anilist_client().as_ref()).await.map(Arc::new) };
    SIMKL.get((), |_| FRESH_FOR, read).await
}

/// The episodes of a show that were watched on Simkl.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Episodes {
    /// Season and number.
    pub watched: HashSet<(u32, u32)>,
    /// The same counted through all seasons, without specials.
    pub flat: HashSet<u32>,
}

impl Episodes {
    /// `all`: in order.
    fn of(all: &[simkl::EpisodeState]) -> Self {
        let regular = all.iter().filter(|e| e.season > 0).zip(1..);
        Episodes {
            watched: all.iter().filter(|e| e.watched).map(|e| (e.season, e.number)).collect(),
            flat: regular.filter(|(e, _)| e.watched).map(|(_, n)| n).collect(),
        }
    }
}

/// By what [`Whole`](crate::downloads::Whole) says of a show: the same means
/// nothing changed there.
static EPISODES: LazyLock<Mutex<HashMap<Whole, Episodes>>> = LazyLock::new(Mutex::default);

/// Which episodes of these shows were watched on Simkl, by its id. One is asked
/// about again only once more was watched. Those without an answer are missing.
pub async fn simkl_episodes(c: &simkl::Client, shows: &[Whole]) -> HashMap<u64, Episodes> {
    let kept = || EPISODES.lock().unwrap_or_else(|e| e.into_inner());
    let ask: Vec<u64> = {
        let kept = kept();
        shows.iter().filter(|s| !kept.contains_key(s)).map(|s| s.id).collect()
    };
    if !ask.is_empty() {
        match c.progress_of(&ask).await {
            Ok(got) => {
                let mut kept = kept();
                kept.retain(|k, _| !got.contains_key(&k.id));
                for s in shows {
                    if let Some(p) = got.get(&s.id) {
                        kept.insert(s.clone(), Episodes::of(&p.episodes));
                    }
                }
            }
            Err(e) => log::info!("simkl episodes: {e}"),
        }
    }
    let kept = kept();
    shows.iter().filter_map(|s| Some((s.id, kept.get(s)?.clone()))).collect()
}

/// The episodes of all shows, or all anime, that air in the next weeks.
pub async fn simkl_schedule(c: &simkl::Client, catalog: Catalog) -> Result<Arc<Vec<Scheduled>>, Arc<trackers::Error>> {
    SCHEDULE.get(catalog, |_| SCHEDULE_FRESH_FOR, async { c.schedule(catalog).await.map(Arc::new) }).await
}

/// Drops the kept Simkl lists: something on them changed, or whose they are.
pub fn forget_simkl() {
    EPISODES.lock().unwrap_or_else(|e| e.into_inner()).clear();
    SIMKL.clear();
}

/// The same for a refresh by hand: also what is kept between starts.
pub fn ask_again() {
    forget_simkl();
    SCHEDULE.clear();
    crate::tracking::refresh_anilist(trackers::anilist::Refresh::Airing);
    forget();
}

/// The first service saved `entry`: keeps the list in step without asking again. A
/// title new to it does need asking, for its next episode. Says whether
/// titles came or went.
pub fn entry_saved(entry: &MediaListEntry) -> bool {
    saved_on(shown_of(entry.media_id), entry)
}

fn saved_on(service: Service, entry: &MediaListEntry) -> bool {
    STANDINGS.clear();
    let on = |list: &[Followed]| list.iter().any(|e| e.media_id == entry.media_id);
    let (mut known, mut same) = (false, true);
    for lists in lists_with(service) {
        FOLLOWED.change(lists, |list| {
            let was = on(&list);
            let list = with_saved(list, entry);
            known = true;
            same &= list.as_ref().is_some_and(|l| on(l) == was);
            list
        });
    }
    !known || !same
}

/// `media_id` was taken off the list.
pub fn entry_removed(media_id: u64) {
    STANDINGS.clear();
    for lists in lists_with(shown_of(media_id)) {
        FOLLOWED.change(lists, |mut list| {
            if list.iter().any(|e| e.media_id == media_id) {
                Arc::make_mut(&mut list).retain(|e| e.media_id != media_id);
            }
            Some(list)
        });
    }
}

fn with_saved(list: Arc<Vec<Followed>>, entry: &MediaListEntry) -> Option<Arc<Vec<Followed>>> {
    let follows = matches!(entry.status, Some(ListStatus::Current | ListStatus::Planning | ListStatus::Repeating));
    let at = list.iter().position(|e| e.media_id == entry.media_id);
    let mut list = list;
    match at {
        Some(i) if follows => {
            let e = &mut Arc::make_mut(&mut list)[i];
            e.status = entry.status;
            e.progress = entry.progress.unwrap_or(e.progress);
        }
        Some(i) => {
            Arc::make_mut(&mut list).remove(i);
        }
        None if follows => return None,
        None => {}
    }
    Some(list)
}

#[cfg(test)]
mod tests {
    use trackers::anilist::NextAiring;

    use super::*;

    fn in_secs(episode: u32, secs: i64) -> NextAiring {
        NextAiring { episode, airing_at: store::unix_now() + secs }
    }

    #[test]
    fn answers_last_until_the_next_episode() {
        let most = Duration::from_secs(600);
        assert_eq!(until_aired(None, most), most);
        assert_eq!(until_aired(Some(in_secs(2, 3600)), most), most);
        assert!(until_aired(Some(in_secs(2, 60)), most) <= Duration::from_secs(60));
        // Aired already (AniList is behind): no asking over and over.
        assert_eq!(until_aired(Some(in_secs(2, -60)), most), most);
    }

    #[test]
    fn a_change_reaches_only_the_lists_with_that_services_entries() {
        let with = |s| lists_with(s).map(|l| (l.anilist, l.mal)).collect::<Vec<_>>();
        assert_eq!(with(Service::AniList), [(true, false), (true, true)]);
        assert_eq!(with(Service::MyAnimeList), [(false, true), (true, true)]);
        assert_eq!(shown_of(1_000_000_009), Service::MyAnimeList);
    }

    #[test]
    fn a_saved_entry_updates_the_lists() {
        let show = |id: u64| Followed { media_id: id, status: Some(ListStatus::Current), progress: 3, title: Default::default(), next: None, last: false };
        let saved = |id: u64, status: ListStatus| MediaListEntry { id: 1, media_id: id, status: Some(status), progress: Some(4), repeat: None, score: None, started_at: None, completed_at: None, created_at: None };
        let list = Arc::new(vec![show(1), show(2)]);
        let after = with_saved(list.clone(), &saved(1, ListStatus::Current)).unwrap();
        assert_eq!((after[0].progress, after[1].progress), (4, 3));
        let after = with_saved(list.clone(), &saved(1, ListStatus::Completed)).unwrap();
        assert_eq!(after.iter().map(|e| e.media_id).collect::<Vec<_>>(), [2]);
        // Not on them before: ask again if it is now.
        assert_eq!(with_saved(list.clone(), &saved(9, ListStatus::Planning)), None);
        assert_eq!(with_saved(list.clone(), &saved(9, ListStatus::Dropped)), Some(list));
    }
}
