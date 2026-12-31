//! What became known of a title while the app runs (it was requested, it is on
//! another list, it has another score), told to every place that shows it. A
//! new place that keeps titles is added here, once.
//!
//! Each place changes its cards where they are, so nothing on screen loads
//! again.

use kuragari_core::lists::Of;
use slint::ComponentHandle;

use crate::app::{AppRef, update_rows};
use crate::lists::{EntryId, OnList};
use crate::tracking::{Service, StatusLine};
use crate::{AppState, AppWindow};

/// Which seasons of a show changed. An anime has a title for each on its
/// lists, and a request for one says nothing of the others.
pub enum Seasons<'a> {
    /// These were asked for, or with `undone` no longer are, from the title
    /// `from`.
    These { seasons: &'a [u32], from: Option<EntryId>, undone: bool },
    /// How all of them stand.
    All(&'a [seerr::SeasonInfo]),
}

impl Seasons<'_> {
    /// How the card of `entry` stands then, when its show is `card`. `None`:
    /// as before.
    pub fn status(&self, entry: EntryId, of: Of, card: &'static str) -> Option<&'static str> {
        match self {
            Seasons::These { seasons, from, undone } => {
                // Which season it is isn't known, but this was asked for there.
                let is_it = of.is_in(seasons) || of == Of::Unclear && *from == Some(entry);
                // What the show was before can be for its other seasons.
                is_it.then_some(if *undone && of != Of::Show { "missing" } else { card })
            }
            Seasons::All(all) => match of {
                Of::Show => Some(card),
                Of::Season(n) => all.iter().find(|s| s.season_number == n).map(|s| if s.is_requestable() { "missing" } else { "requested" }),
                Of::NotListed => None,
                // Marked for a request that is gone, if any was.
                Of::Unclear => (!all.iter().any(is_asked)).then_some("missing"),
            },
        }
    }
}

fn is_asked(s: &seerr::SeasonInfo) -> bool {
    use seerr::MediaStatus::{Available, PartiallyAvailable};
    !s.is_requestable() && !matches!(s.status, Available | PartiallyAvailable)
}

/// Seerr has `tmdb_id` as `status` now ("missing", "requested", "partial" and
/// so on; `label` is what a search result says of it).
pub fn requested(w: &AppWindow, tmdb_id: i32, media_type: &str, status: &str, label: &str, seasons: &Seasons) {
    let card = kuragari_core::requests::card_status(status);
    // A show's page lists its missing seasons, which are asked for again.
    if media_type == "movie" {
        crate::extras::set_request_state(w, tmdb_id, card);
    }
    crate::lists::set_request_state(w, tmdb_id, media_type, |entry, of| seasons.status(entry, of, card));
    crate::discover::set_request_state(w, tmdb_id, media_type, card);
    crate::person::set_request_state(w, tmdb_id, media_type, card);
    crate::titles::set_request_state(w, tmdb_id, media_type, card, status == "processing", seasons);
    update_rows(
        &w.global::<AppState>().get_search_seerr(),
        |r| r.tmdb_id == tmdb_id && r.media_type == media_type,
        |r| {
            r.status = status.into();
            r.status_label = label.into();
        },
    );
}

/// `entry` stands where `now` says, `None` when it was taken off its service's
/// lists. `line`: how the pills say that, with the user's new score if that
/// changed. False when the lists aren't loaded yet: they load when opened.
pub fn listed(app: &AppRef, w: &AppWindow, entry: EntryId, now: Option<OnList>, line: &StatusLine) -> bool {
    let set = || crate::lists::set_listed(app, w, entry, now, line.score);
    match entry {
        // The page of an anime writes its own pill first, which only knows the
        // list: `line` also tells rewatching.
        EntryId::AniList(_) => {
            let loaded = set();
            standing(w, entry, line);
            loaded
        }
        // That page has a pill of Simkl's too, and there its own words stay.
        EntryId::Simkl(..) => {
            standing(w, entry, line);
            set()
        }
    }
}

/// Only how the pills say where `entry` stands: the pages of titles say it too.
/// AniList and MyAnimeList each have a pill for an anime: `line` says whose.
pub fn standing(w: &AppWindow, entry: EntryId, line: &StatusLine) {
    let on = if line.service.is_empty() { entry.named_on().name() } else { line.service };
    let about = |l: &str| entry.is_card(l) && (matches!(entry, EntryId::Simkl(..)) || entry.edited_on(l).name() == on);
    crate::extras::update_pills(w, about, line.state, &line.label, line.score);
    match entry {
        EntryId::Simkl(..) => crate::titles::standing_changed(w, entry, line),
        // Its page keeps that apart from where it stands on AniList.
        EntryId::AniList(id) if on == Service::MyAnimeList.name() => crate::lists::set_mal(id, line),
        EntryId::AniList(_) => {}
    }
}

/// The Rate button gave `entry` another score. It changes the pills itself,
/// as it also knows titles that only the library has.
pub fn scored(app: &AppRef, w: &AppWindow, entry: EntryId, score: Option<u8>) {
    if let EntryId::Simkl(_, id) = entry {
        crate::titles::scored(id, score);
    }
    crate::lists::scored(app, w, entry, score);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_marks_only_its_seasons() {
        let (first, second, new) = (EntryId::AniList(1), EntryId::AniList(2), EntryId::AniList(3));
        let asked = Seasons::These { seasons: &[1], from: Some(new), undone: false };
        assert_eq!(asked.status(first, Of::Season(1), "requested"), Some("requested"));
        assert_eq!(asked.status(second, Of::Season(2), "requested"), None);
        assert_eq!(asked.status(new, Of::Unclear, "requested"), Some("requested"), "asked for from there");
        assert_eq!(asked.status(second, Of::Unclear, "requested"), None);
        assert_eq!(asked.status(second, Of::Show, "requested"), Some("requested"));
        assert_eq!(asked.status(new, Of::Season(2), "requested"), None, "another season was picked there");
        assert_eq!(asked.status(new, Of::NotListed, "requested"), None);
        // The show is still requested, for another season.
        let undone = Seasons::These { seasons: &[2], from: Some(second), undone: true };
        assert_eq!(undone.status(second, Of::Season(2), "requested"), Some("missing"));
        assert_eq!(undone.status(first, Of::Season(1), "requested"), None);
    }

    #[test]
    fn a_deleted_request_frees_its_titles() {
        let season = |season_number, requested| seerr::SeasonInfo {
            season_number,
            name: String::new(),
            episode_count: 12,
            air_date: None,
            poster_path: None,
            status: seerr::MediaStatus::Unknown,
            status_4k: seerr::MediaStatus::Unknown,
            requested,
            failed: false,
        };
        let entry = EntryId::AniList(1);
        let (one, none) = ([season(1, true), season(2, false)], [season(1, false), season(2, false)]);
        let status = |all, of| Seasons::All(all).status(entry, of, "missing");
        assert_eq!((status(&one, Of::Season(1)), status(&one, Of::Season(2))), (Some("requested"), Some("missing")));
        assert_eq!((status(&one, Of::Unclear), status(&none, Of::Unclear)), (None, Some("missing")));
    }
}
