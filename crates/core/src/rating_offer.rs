//! Offering to rate what was just finished: a film, or a season whose last
//! episode was watched.

use std::sync::Arc;

use crate::dates::Date;
use jellyfin::{Item, ItemKind};

use crate::tracking::{self, Host, RatingTarget, Season, Services};

/// A season's newest episode this recent may not be its last, when the
/// show goes on and nothing says when the next one airs.
const MAY_GO_ON_DAYS: i64 = 10;

/// A title to rate now.
pub struct Offer {
    /// The film or series.
    pub title: Item,
    /// The season that was finished.
    pub season_id: Option<String>,
    pub targets: Vec<RatingTarget>,
    /// "You finished season 2"
    pub what: String,
}

pub fn unrated(targets: &[RatingTarget]) -> bool {
    targets.iter().any(RatingTarget::unrated)
}

/// What to ask about after `item` (a film or episode) was watched to the end:
/// the film, or the season that this finished, if a service that tracks it has
/// no score for it.
pub async fn find(app: &Arc<impl Host>, item: Item) -> Option<Offer> {
    let on = tracking::tracked_by(app, &item, &app.rules(), Services::ALL).await;
    if !on.any() {
        return None;
    }
    // Not where its library isn't tracked.
    let wanted = |mut targets: Vec<RatingTarget>| {
        targets.retain(|t| t.is_among(on));
        targets
    };
    let (title, targets, season_id, what) = match item.kind {
        ItemKind::Movie => {
            let targets = wanted(tracking::rating_targets(app, &item, None, Season::Going).await);
            (item, targets, None, "You finished the movie".to_string())
        }
        ItemKind::Episode => {
            let number = item.parent_index_number.filter(|n| *n > 0)?;
            let (series_id, season_id) = (item.series_id.clone()?, item.season_id.clone()?);
            let jf = app.jf()?;
            let season = jf
                .episodes(&series_id, Some(&season_id))
                .await
                .map_err(|e| log::info!("episodes for the rating offer: {e}"))
                .ok()?;
            if !finishes_season(&item, &season) {
                return None;
            }
            let (series, seasons) = tokio::join!(jf.item(&series_id), jf.seasons(&series_id));
            let series = series.map_err(|e| log::info!("series for the rating offer: {e}")).ok()?;
            // By the episode just seen: a season can be two AniList entries,
            // and this one names the part that ended.
            let first = Season::first_of(&season).unwrap_or(&item);
            let seen = Season::through(first, newest(&item, &season));
            let mut targets = wanted(tracking::rating_targets(app, &series, Some(&item), seen).await);
            if !unrated(&targets) {
                return None;
            }
            let later = seasons.is_ok_and(|s| s.iter().any(|s| on_server(s) && s.index_number.is_some_and(|n| n > number)));
            let entry_goes_on = tracking::anilist_goes_on(app, newest(&item, &season), &series).await;
            if entry_goes_on == Some(true) && later {
                drop_unfinished(&mut targets);
            }
            let more = !later && entry_goes_on.unwrap_or_else(|| may_go_on(&series, &season, crate::dates::today()));
            if more {
                log::debug!("no rating offer for {}: season {number} is still airing", series.name);
                return None;
            }
            (series, targets, Some(season_id), format!("You finished season {number}"))
        }
        _ => return None,
    };
    unrated(&targets).then_some(Offer { title, season_id, targets, what })
}

/// One entry on AniList and MyAnimeList stands for several seasons: too early
/// to rate it there, but Simkl can still be asked about.
fn drop_unfinished(targets: &mut Vec<RatingTarget>) {
    targets.retain(|t| t.anilist_media().is_none());
}

/// Not just listed from metadata (a missing or unaired episode).
fn on_server(item: &Item) -> bool {
    item.location_type.as_deref() != Some("Virtual")
}

/// The last episode of `ep`'s season that is on the server.
fn newest<'a>(ep: &'a Item, season: &'a [Item]) -> &'a Item {
    season
        .iter()
        .filter(|e| on_server(e) && e.parent_index_number == ep.parent_index_number)
        .max_by_key(|e| e.index_number)
        .unwrap_or(ep)
}

/// Whether watching `ep` finished its season: every other episode on the
/// server is watched, and `ep` is the last one or was the one left to see.
/// (Not for an earlier episode of a season seen before.)
fn finishes_season(ep: &Item, season: &[Item]) -> bool {
    let mut others = season
        .iter()
        .filter(|e| e.id != ep.id && on_server(e) && e.parent_index_number == ep.parent_index_number)
        .peekable();
    let last = others.clone().all(|e| e.index_number <= ep.index_number);
    // One episode alone on the server says nothing about the season.
    others.peek().is_some() && others.all(Item::played) && (last || !ep.played())
}

/// Whether the season may still get episodes, for shows AniList can't tell
/// about and that have no later season: the show goes on, and the newest
/// episode is recent or has no date.
fn may_go_on(series: &Item, season: &[Item], today: Date) -> bool {
    if series.status.as_deref() != Some("Continuing") {
        return false;
    }
    season
        .iter()
        .filter_map(|e| crate::dates::day_of(e.premiere_date.as_deref()?))
        .max()
        .is_none_or(|newest| crate::dates::days_between(newest, today) < MAY_GO_ON_DAYS)
}

#[cfg(test)]
mod tests {
    use super::*;

    use jellyfin::UserData;

    use crate::tracking::Service;

    fn ep(n: i32, played: bool) -> Item {
        Item {
            id: format!("e{n}"),
            kind: ItemKind::Episode,
            index_number: Some(n),
            parent_index_number: Some(1),
            premiere_date: Some(format!("2026-12-{:02}T00:00:00Z", n)),
            user_data: Some(UserData { played, ..Default::default() }),
            ..Default::default()
        }
    }

    #[test]
    fn the_last_episode_finishes_a_watched_season() {
        // The server may not have the last one as watched yet.
        let season = [ep(1, true), ep(2, true), ep(3, false)];
        assert!(finishes_season(&season[2], &season));
        assert!(!finishes_season(&ep(3, false), &[ep(1, true), ep(2, false), ep(3, false)]), "one was skipped");
        assert!(!finishes_season(&ep(1, false), &[ep(1, false)]), "one episode alone");
    }

    #[test]
    fn the_one_left_to_see_finishes_it_but_a_rewatch_only_at_its_end() {
        let season = [ep(1, true), ep(2, true), ep(3, true)];
        assert!(finishes_season(&ep(2, false), &season));
        assert!(!finishes_season(&ep(2, true), &season));
        assert!(finishes_season(&ep(3, true), &season));
    }

    #[test]
    fn specials_and_missing_episodes_dont_count() {
        let special = Item { id: "s".into(), parent_index_number: Some(0), ..ep(9, false) };
        let missing = Item { location_type: Some("Virtual".into()), ..ep(4, false) };
        let season = [ep(2, true), ep(3, false), missing, special];
        assert!(finishes_season(&season[1], &season));
        assert_eq!(newest(&season[0], &season).id, "e3");
    }

    #[test]
    fn an_entry_that_goes_on_is_not_rated_on_any_anime_list() {
        let mut targets: Vec<_> = Service::ALL.map(RatingTarget::made_up).into();
        drop_unfinished(&mut targets);
        assert_eq!(targets.iter().map(|t| t.service).collect::<Vec<_>>(), ["Simkl"]);
    }

    #[test]
    fn a_running_show_may_go_on() {
        let day = |d| crate::dates::date(2026, 12, d).unwrap();
        let season = [ep(1, true), ep(8, true)];
        let show = |status: &str| Item { status: Some(status.into()), ..Default::default() };
        assert!(may_go_on(&show("Continuing"), &season, day(9)));
        assert!(!may_go_on(&show("Continuing"), &season, day(18)), "quiet for long enough");
        assert!(!may_go_on(&show("Ended"), &season, day(9)));
        let undated = [Item { premiere_date: None, ..ep(4, true) }];
        assert!(may_go_on(&show("Continuing"), &undated, day(18)), "no date says nothing");
    }
}
