//! When the season of a running show ends, for the details on its page:
//! "S4 · E12 · Tue 12 Jan". Simkl says which episode is the last one. An
//! anime's page has it from AniList instead, see [`crate::airing`].

use std::collections::BTreeSet;
use std::time::Duration;

use jellyfin::{Item, ItemKind};
use seerr::EpisodeInfo;
use trackers::simkl::{Airs, Finale};

use crate::again::note;
use crate::calendar::{self, Months, month_after};
use crate::dates::{self, Date};
use crate::facts::{NEXT_EPISODE, day_text};
use crate::people::tmdb_of;

/// What the line is called.
pub const SEASON_ENDS: &str = "Season ends";
/// Simkl has files for this month and so many after it.
const MONTHS_AHEAD: usize = 3;
/// They are large: on a slow connection they can take this long.
const WAIT: Duration = Duration::from_secs(20);

/// When the season of `show` ends. `None` when it isn't running, or Simkl
/// isn't connected or doesn't know. With Seerr the day is TMDB's, as for
/// the next episode.
pub async fn of_show(show: &Item, seerr: Option<&seerr::Client>) -> Option<String> {
    if show.kind != ItemKind::Series || show.status.as_deref() != Some("Continuing") {
        return None;
    }
    let tmdb = tmdb_of(show)?;
    crate::tracking::simkl_client()?;
    let today = dates::today();
    calendar::ask_months(months(today), WAIT).await;
    let finales = finales(&calendar::ended(), tmdb, today);
    let (last, day) = first_to_come(finales, seerr, today).await?;
    Some(text(last, day, today))
}

/// The first of `finales` that hasn't aired before `today`, and its day.
async fn first_to_come(finales: Vec<(Finale, Date)>, seerr: Option<&seerr::Client>, today: Date) -> Option<(Finale, Date)> {
    for (last, airs) in finales {
        let day = match seerr {
            Some(seerr) => match seerr.season_episodes(last.show, last.season).await {
                Ok(listed) => match day_on_tmdb(&listed, last.episode, airs) {
                    Some(day) => day,
                    // Yesterday's is only asked about in case it is today's.
                    None if airs < today => continue,
                    None => return None,
                },
                Err(e) => {
                    log::info!("seerr: when a season ends: {e}");
                    note(&e);
                    airs
                }
            },
            None => airs,
        };
        if day >= today {
            return Some((last, day));
        }
    }
    None
}

/// Puts the line among a show's details, in place of an older one. `label`: a
/// line's name.
pub fn place<T>(facts: &mut Vec<T>, label: impl Fn(&T) -> &str, line: Option<T>) {
    facts.retain(|f| label(f) != SEASON_ENDS);
    if let Some(line) = line {
        let at = facts.iter().rposition(|f| ["Status", NEXT_EPISODE].contains(&label(f))).map_or(0, |i| i + 1);
        facts.insert(at, line);
    }
}

fn text(last: Finale, day: Date, today: Date) -> String {
    format!("{} · {}", crate::cards::code(last.season, last.episode), day_text(day, today))
}

/// The one of yesterday too, as Simkl's day can be the one before.
fn months(today: Date) -> BTreeSet<(i32, u32)> {
    let month = |day| {
        let (year, month, _) = dates::parts(day);
        (year, month)
    };
    let ahead = std::iter::successors(Some(month(today)), |m| Some(month_after(*m))).take(MONTHS_AHEAD + 1);
    ahead.chain([month(dates::plus_days(today, -1))]).collect()
}

/// The episodes of a show that end a season, with their days here, soonest
/// first. Yesterday's are among them: on TMDB it can be today's.
fn finales(months: &Months, show: u64, today: Date) -> Vec<(Finale, Date)> {
    let from = dates::plus_days(today, -1);
    let day = |airs: &Airs| match airs {
        Airs::At(at) => dates::at(*at).map(|t| t.date()),
        Airs::On(day) => Some(*day),
    };
    let all = months.values().flat_map(|m| &m.ends).filter(|(f, _)| f.show == show);
    let coming = all.filter_map(|(f, airs)| Some((*f, day(airs)?))).filter(|(f, day)| *day >= from && calendar::ends(months, f));
    let mut coming: Vec<_> = coming.collect();
    coming.sort_by_key(|(f, day)| (*day, f.season));
    coming
}

/// The day TMDB has for the last episode, or `airs` when it has none. `None`
/// when TMDB knows of later ones: then the season goes on.
fn day_on_tmdb(listed: &[EpisodeInfo], last: u32, airs: Date) -> Option<Date> {
    if listed.iter().any(|e| e.number > last) {
        return None;
    }
    let day = listed.iter().find(|e| e.number == last).and_then(|e| dates::day_of(e.air_date.as_deref()?));
    Some(day.unwrap_or(airs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use trackers::simkl::SeasonEnds;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn d(year: i32, month: u32, day: u32) -> Date {
        dates::date(year, month, day).unwrap()
    }

    #[test]
    fn the_months_simkl_has() {
        assert_eq!(Vec::from_iter(months(d(2026, 11, 30))), [(2026, 11), (2026, 12), (2027, 1), (2027, 2)]);
        assert_eq!(months(d(2027, 1, 1)).first(), Some(&(2026, 12)));
    }

    #[test]
    fn the_first_season_end_still_to_come() {
        let ends = |season, episode| Finale { show: 7, season, episode };
        let file = |ends: &[(Finale, Date)]| SeasonEnds {
            ends: ends.iter().map(|(f, day)| (*f, Airs::On(*day))).collect(),
            latest: ends.iter().map(|(f, _)| ((f.show, f.season), f.episode)).collect(),
        };
        let other = Finale { show: 8, season: 1, episode: 3 };
        let mut months = Months::from([
            ((2027, 1), file(&[(ends(3, 8), d(2027, 1, 2)), (ends(4, 12), d(2027, 1, 26)), (other, d(2027, 1, 20))])),
            ((2027, 2), file(&[])),
        ]);
        let (third, fourth) = ((ends(3, 8), d(2027, 1, 2)), (ends(4, 12), d(2027, 1, 26)));
        assert_eq!(finales(&months, 7, d(2027, 1, 2)), [third, fourth]);
        assert_eq!(finales(&months, 7, d(2027, 1, 3)), [third, fourth], "TMDB may have it a day later");
        assert_eq!(finales(&months, 7, d(2027, 1, 4)), [fourth]);
        assert_eq!(finales(&months, 7, d(2027, 1, 28)), []);
        // February has more of it.
        months.insert((2027, 2), SeasonEnds { latest: [((7, 4), 13)].into(), ..Default::default() });
        assert_eq!(finales(&months, 7, d(2027, 1, 4)), []);
    }

    #[test]
    fn tmdb_has_the_last_word_on_the_day() {
        let listed = |days: &[Option<&str>]| -> Vec<EpisodeInfo> {
            (1..).zip(days).map(|(number, day)| EpisodeInfo { number, air_date: day.map(Into::into) }).collect()
        };
        let simkl = d(2027, 1, 13);
        assert_eq!(day_on_tmdb(&listed(&[None, Some("2027-01-12")]), 2, simkl), Some(d(2027, 1, 12)));
        assert_eq!(day_on_tmdb(&listed(&[None, None]), 2, simkl), Some(simkl));
        assert_eq!(day_on_tmdb(&listed(&[]), 2, simkl), Some(simkl));
        assert_eq!(day_on_tmdb(&listed(&[None, Some("2027-01-12"), None]), 2, simkl), None, "it goes on");
    }

    #[tokio::test]
    async fn the_last_day_still_has_its_line() {
        let server = MockServer::start().await;
        let season = |n: u32, day: &str| {
            let body = json!({ "episodes": [{ "episodeNumber": 1, "airDate": day }] });
            Mock::given(path(format!("/api/v1/tv/7/season/{n}"))).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(&server)
        };
        season(3, "2027-01-02").await;
        season(4, "2027-01-26").await;
        let c = seerr::Client::new(&server.uri(), "k").unwrap();
        // Simkl has both a day early.
        let of = |season, day| (Finale { show: 7, season, episode: 1 }, day);
        let simkl = || vec![of(3, d(2027, 1, 1)), of(4, d(2027, 1, 25))];
        assert_eq!(first_to_come(simkl(), Some(&c), d(2027, 1, 2)).await, Some(of(3, d(2027, 1, 2))));
        assert_eq!(first_to_come(simkl(), Some(&c), d(2027, 1, 3)).await, Some(of(4, d(2027, 1, 26))));
        assert_eq!(first_to_come(simkl(), None, d(2027, 1, 2)).await, Some(of(4, d(2027, 1, 25))), "only Simkl's day");
        // On TMDB the fifth has one more.
        let body = json!({ "episodes": [{ "episodeNumber": 1, "airDate": "2027-01-01" }, { "episodeNumber": 2, "airDate": "2027-01-08" }] });
        Mock::given(path("/api/v1/tv/7/season/5")).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(&server).await;
        let simkl = || vec![of(5, d(2027, 1, 1)), of(4, d(2027, 1, 25))];
        assert_eq!(first_to_come(simkl(), Some(&c), d(2027, 1, 2)).await, Some(of(4, d(2027, 1, 26))));
        assert_eq!(first_to_come(simkl(), Some(&c), d(2027, 1, 1)).await, None, "it goes on");
    }

    #[test]
    fn the_line_and_its_place() {
        let last = Finale { show: 7, season: 4, episode: 12 };
        assert_eq!(text(last, d(2027, 1, 12), d(2027, 1, 1)), "S4 · E12 · Tue 12 Jan");
        assert_eq!(text(last, d(2027, 1, 12), d(2027, 1, 12)), "S4 · E12 · today");
        let put = |mut facts: Vec<&'static str>, line| {
            place(&mut facts, |f| f, line);
            facts
        };
        assert_eq!(put(vec!["Status", "Next episode", "Episodes"], Some(SEASON_ENDS)), ["Status", "Next episode", SEASON_ENDS, "Episodes"]);
        assert_eq!(put(vec!["Status", SEASON_ENDS, "Episodes"], Some(SEASON_ENDS)), ["Status", SEASON_ENDS, "Episodes"]);
        assert_eq!(put(vec!["Status", SEASON_ENDS, "Episodes"], None), ["Status", "Episodes"]);
    }
}
