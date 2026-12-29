//! Which episodes were set back to unwatched, for auto-download: they come
//! again though a later one is watched.
//!
//! Marks made here are noted as they are made ([`marked`]). For those made in
//! another app, each look at a show ([`look`]) remembers which episodes the
//! server has as watched, and when they were played. One that isn't watched
//! any more was set back, unless it has a newer date: Jellyfin also calls an
//! episode unwatched as soon as somebody starts it again.
//!
//! What was played in the last minutes isn't remembered yet: a mark as watched
//! can still be undone, which nobody should take for one as unwatched.
//!
//! The first look at a show only remembers, and without an answer there is
//! none. Everything is kept by the Jellyfin user.

use std::collections::{HashMap, HashSet};

use jellyfin::{Client, Item};
use serde::{Deserialize, Serialize};

use crate::dates::unix;
use crate::rewatch::Host;
use crate::versions::has_versions;

/// Settings keys, before the user's id: the marks, and the shows
/// (`set_back.<user>.<series>`).
const MARKS: &str = "set_back.marks";
const SHOWS: &str = "set_back";
/// Marks of films, or of shows that don't auto-download, are never asked for.
const MARKS_MAX: usize = 500;

/// What is known of a show.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Show {
    /// The episodes the server had as watched, and when they were last played.
    watched: HashMap<String, Option<String>>,
    /// Those set back and not watched since.
    back: HashSet<String>,
}

/// Longer than Undo is offered.
const FRESH_SECS: i64 = 600;

/// Titles marked unwatched here since the last look, the newest last. A season
/// or show among them was watched as a whole.
type Marks = Vec<String>;

impl Show {
    /// Returns the marks that are used up.
    fn look(&mut self, marks: &Marks, episodes: &[Item], played_here: &HashSet<String>, rewatching: &HashSet<String>, now: i64) -> HashSet<String> {
        let mut used = HashSet::new();
        for e in episodes {
            let Some(data) = &e.user_data else { continue };
            // A download can go by the id of another version.
            let is_it = |id: &String| *id == e.id || has_versions(e) && e.media_sources.iter().any(|s| s.id == *id);
            let is_of = |id: &String| [&e.season_id, &e.series_id].into_iter().any(|of| of.as_ref() == Some(id));
            let mut about = marks.iter().filter(|id| is_it(id) || is_of(id)).cloned().peekable();
            let marked = about.peek().is_some();
            // A rewatch has an order of its own.
            if rewatching.contains(&e.id) {
                self.watched.remove(&e.id);
                self.back.remove(&e.id);
            } else if data.played {
                // Watched for good, or undone in a moment?
                if data.last_played_date.as_deref().and_then(unix).is_some_and(|at| now - at < FRESH_SECS) {
                    continue;
                }
                self.watched.insert(e.id.clone(), data.last_played_date.clone());
                self.back.remove(&e.id);
            } else if played_here.contains(&e.id) {
                // The server is about to hear of it, or of a mark.
                continue;
            } else {
                let before = self.watched.remove(&e.id);
                let date = data.last_played_date.as_deref();
                if marked || before.is_some_and(|at| date.is_none() || same_time(at.as_deref(), date)) {
                    self.back.insert(e.id.clone());
                }
            }
            used.extend(about);
        }
        if !episodes.is_empty() {
            let there: HashSet<&String> = episodes.iter().map(|e| &e.id).collect();
            self.watched.retain(|id, _| there.contains(id));
            self.back.retain(|id| there.contains(id));
        }
        used
    }
}

fn same_time(a: Option<&str>, b: Option<&str>) -> bool {
    a == b || a.and_then(unix).zip(b.and_then(unix)).is_some_and(|(a, b)| a == b)
}

/// Looks at what the server just said of a show for `user`, and returns the
/// episodes that were set back. `played_here`: watched here, not yet on the
/// server. `rewatching`: those of a rewatch, which don't count.
pub(crate) fn look(
    host: &impl Host,
    user: &str,
    series: &str,
    episodes: &[Item],
    played_here: &HashSet<String>,
    rewatching: &HashSet<String>,
) -> HashSet<String> {
    let _one = host.rewatches().set_back.lock();
    let (store, show_key, marks_key) = (host.store(), format!("{SHOWS}.{user}.{series}"), format!("{MARKS}.{user}"));
    let read = store.get::<Show>(&show_key).and_then(|show| Ok((show.unwrap_or_default(), store.get::<Marks>(&marks_key)?.unwrap_or_default())));
    let (before, marks) = match read {
        Ok(read) => read,
        Err(e) => {
            log::warn!("couldn't read which episodes of {series} were set back: {e}");
            return HashSet::new();
        }
    };
    let mut show = before.clone();
    let used = show.look(&marks, episodes, played_here, rewatching, store::unix_now());
    let left: Marks = marks.iter().filter(|id| !used.contains(*id)).cloned().collect();
    // The show first: a mark that is still there does no harm.
    let saved = if show == before { Ok(()) } else { store.set(&show_key, &show) };
    let saved = saved.and_then(|()| if left == marks { Ok(()) } else { store.set(&marks_key, &left) });
    if let Err(e) = saved {
        log::warn!("couldn't save which episodes of {series} were set back: {e}");
    }
    show.back
}

/// `client`'s user marked these unwatched here, and they were watched.
pub(crate) fn marked(host: &impl Host, client: &Client, ids: &[String]) {
    change(host, client, ids, true);
}

/// That was undone.
pub(crate) fn undone(host: &impl Host, client: &Client, ids: &[String]) {
    change(host, client, ids, false);
}

fn change(host: &impl Host, client: &Client, ids: &[String], marked: bool) {
    let Some(user) = client.session().map(|s| s.user_id).filter(|_| !ids.is_empty()) else { return };
    let _one = host.rewatches().set_back.lock();
    let key = format!("{MARKS}.{user}");
    let saved = host.store().get::<Marks>(&key).and_then(|marks| {
        let mut marks = marks.unwrap_or_default();
        marks.retain(|id| !ids.contains(id));
        if marked {
            add(&mut marks, ids);
        }
        host.store().set(&key, &marks)
    });
    if let Err(e) = saved {
        log::warn!("couldn't save what was set back: {e}");
    }
}

fn add(marks: &mut Marks, ids: &[String]) {
    marks.extend_from_slice(ids);
    // Never some of those just marked: the first ones are due first.
    marks.drain(..marks.len().saturating_sub(MARKS_MAX.max(ids.len())));
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellyfin::UserData;

    const DAY: &str = "2026-12-27T20:00:00Z";
    /// 2026-12-29T00:00:00Z.
    const NOW: i64 = 1_798_502_400;

    fn ep(id: &str, played: bool, at: Option<&str>) -> Item {
        let user_data = Some(UserData { played, last_played_date: at.map(Into::into), ..Default::default() });
        Item { id: id.into(), season_id: Some("season".into()), series_id: Some("show".into()), user_data, ..Default::default() }
    }

    fn set(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    /// A look with no marks made here.
    fn look(show: &mut Show, e: Item) -> bool {
        let id = e.id.clone();
        show.look(&Marks::new(), &[e], &set(&[]), &set(&[]), NOW);
        show.back.contains(&id)
    }

    #[test]
    fn the_first_look_only_remembers() {
        for e in [ep("e", false, None), ep("e", false, Some(DAY)), ep("e", true, Some(DAY))] {
            assert!(!look(&mut Show::default(), e));
        }
    }

    #[test]
    fn a_mark_from_another_app_is_noticed() {
        // Jellyfin's own mark clears the date, Kuragari's on another device keeps it.
        for after in [None, Some(DAY), Some("2026-12-27T20:00:00.0000000Z")] {
            let mut show = Show::default();
            look(&mut show, ep("e", true, Some(DAY)));
            assert!(look(&mut show, ep("e", false, after)), "{after:?}");
            // It stays one while it is watched, until that is done.
            assert!(look(&mut show, ep("e", false, Some("2026-12-28T20:00:00Z"))));
            assert!(!look(&mut show, ep("e", true, Some("2026-12-28T21:00:00Z"))));
        }
    }

    #[test]
    fn one_opened_for_a_moment_was_not_set_back() {
        let mut show = Show::default();
        // Never watched, and watched before.
        look(&mut show, ep("e", false, None));
        assert!(!look(&mut show, ep("e", false, Some(DAY))));
        look(&mut show, ep("e", true, Some(DAY)));
        assert!(!look(&mut show, ep("e", false, Some("2026-12-28T20:00:00Z"))));
        assert!(!look(&mut show, ep("e", false, Some("2026-12-28T20:00:00Z"))));
    }

    #[test]
    fn marks_made_here_count_at_once() {
        let of_version = |id: &str| jellyfin::MediaSource { id: id.into(), ..Default::default() };
        let unwatched = Item { media_sources: vec![of_version("e"), of_version("4k")], ..ep("e", false, None) };
        // By itself, by its other version, or with all of its season or show.
        for id in ["e", "4k", "season", "show"] {
            let mut show = Show::default();
            let used = show.look(&vec![id.into()], std::slice::from_ref(&unwatched), &set(&[]), &set(&[]), NOW);
            assert_eq!((show.back, used), (set(&["e"]), set(&[id])));
        }
    }

    #[test]
    fn undo_of_a_watched_mark_sets_nothing_back() {
        let just_now = crate::dates::text(NOW - 5);
        for back in [set(&[]), set(&["e"])] {
            let mut show = Show { back: back.clone(), ..Show::default() };
            look(&mut show, ep("e", true, just_now.as_deref()));
            look(&mut show, ep("e", false, None));
            assert_eq!(show.back, back, "as it was before the mark");
        }
    }

    #[test]
    fn a_mark_waits_until_it_can_be_used() {
        let marks = vec!["e".to_string()];
        let mut show = Show::default();
        let nothing_said = Item { user_data: None, ..ep("e", false, None) };
        assert!(show.look(&marks, &[nothing_said], &set(&[]), &set(&[]), NOW).is_empty());
        assert!(show.look(&marks, &[], &set(&[]), &set(&[]), NOW).is_empty());
        // Watched here a moment ago.
        assert!(show.look(&marks, &[ep("e", false, None)], &set(&["e"]), &set(&[]), NOW).is_empty());
        assert!(!show.look(&marks, &[ep("e", false, None)], &set(&[]), &set(&[]), NOW).is_empty());
        assert_eq!(show.back, set(&["e"]));
    }

    #[test]
    fn a_big_mark_is_kept_whole() {
        let many: Vec<String> = (0..MARKS_MAX + 9).map(|n| n.to_string()).collect();
        let mut marks = vec!["old".to_string()];
        add(&mut marks, &many);
        assert_eq!(marks, many);
        add(&mut marks, &["new".to_string()]);
        assert_eq!((marks.len(), marks.last().unwrap().as_str()), (MARKS_MAX, "new"));
    }

    #[test]
    fn what_is_watched_again_or_gone_is_forgotten() {
        let back = || Show { back: set(&["e"]), ..Show::default() };
        let unwatched = [ep("e", false, None)];
        let mut show = back();
        show.look(&Marks::new(), &unwatched, &set(&[]), &set(&["e"]), NOW);
        assert!(show.back.is_empty(), "a rewatch began");
        let mut show = back();
        show.look(&Marks::new(), &[], &set(&[]), &set(&[]), NOW);
        assert_eq!(show.back.len(), 1, "an empty answer says nothing");
        // Neither does one without the user's data.
        show.look(&Marks::new(), &[Item { user_data: None, ..ep("e", false, None) }], &set(&[]), &set(&[]), NOW);
        assert_eq!(show.back.len(), 1);
        look(&mut show, ep("other", false, None));
        assert!(show.back.is_empty());
    }
}
