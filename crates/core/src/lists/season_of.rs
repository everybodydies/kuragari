//! Which season of its show an entry of AniList's or Simkl's is.
//!
//! They have an entry for each season or cour, and Seerr has shows with
//! seasons. The anime lists say which is which for most. New ones they lack:
//! then the name does ("Cour 2", "2nd Season"), and the day it starts, which
//! TMDB has for each episode. What none of them tell is left to the user.

use std::time::Duration;

use jellyfin::ItemKind;
use jiff::civil::Date;
use seerr::{EpisodeInfo, SeasonInfo, TvDetails};
use trackers::anilist::{self, AnimePage};

use super::library::{library_index, numbers_of, read_episodes};
use super::{EntryId, Row, Target, picks::Pick};
use crate::title_search::fold;
use crate::tracking::{self, Host, anime_mapper};
use crate::dates;

/// How long what tells the seasons gets to answer. The rest does without it.
const WAIT: Duration = Duration::from_secs(5);
/// Services don't agree on the day to the day: it airs at night, or early on
/// one of them.
const DAYS_OFF: i64 = 3;
/// The days of the first episodes of a part, before another can begin.
const FIRST_WEEKS: i64 = 28;

/// What an entry is of its show on TMDB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Of {
    /// All of it, or a film.
    Show,
    Season(u32),
    /// A season that Seerr doesn't list yet.
    NotListed,
    /// It isn't known which season or part.
    Unclear,
}

impl Of {
    /// Whether a request for `seasons` of its show asks for it.
    pub fn is_in(self, seasons: &[u32]) -> bool {
        match self {
            Of::Show => true,
            Of::Season(n) => seasons.contains(&n),
            Of::NotListed | Of::Unclear => false,
        }
    }
}

/// What the season of an entry comes to in the request sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wish {
    /// It is where the show starts, so there is nothing to say.
    First,
    /// It is this season, or `part` of it ("Cour 2"). `there`: whether the
    /// library has its episodes, as far as that is known.
    Season { number: u32, part: Option<String>, there: Option<bool> },
    /// Seerr doesn't have it yet: "Season 2".
    NotYet(String),
    Unclear,
}

impl Wish {
    pub fn of(&self) -> Of {
        match self {
            Wish::First => Of::Season(1),
            Wish::Season { number, .. } => Of::Season(*number),
            Wish::NotYet(_) => Of::NotListed,
            Wish::Unclear => Of::Unclear,
        }
    }
}

// ----- What a name says ----------------------------------------------------

/// The end of a name that says which season or part of a show it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Ending {
    /// The name without it.
    pub base: String,
    pub season: Option<u32>,
    pub part: Option<u32>,
    /// "The Final Season"
    is_final: bool,
    /// How the part is named: "Cour 2", "Part 2".
    part_label: String,
}

impl Ending {
    /// `None` when the name says nothing of the kind.
    pub fn of(name: &str) -> Option<Ending> {
        let mut words: Vec<&str> = name.split_whitespace().collect();
        let mut end = Ending::default();
        while end.take(&mut words) {}
        // Neither a name of nothing else.
        if words.is_empty() || end.season.is_none() && end.part.is_none() && !end.is_final {
            return None;
        }
        end.base = words.join(" ").trim_end_matches([':', '-', '–', '—', ',', '(', '[', '~', ' ']).to_owned();
        (!fold(&end.base).is_empty()).then_some(end)
    }

    /// Takes what is at the end of `words`. False when that is part of the name.
    fn take(&mut self, words: &mut Vec<&str>) -> bool {
        let (last, before) = match words.as_slice() {
            [.., before, last] => (fold(last), fold(before)),
            _ => return false,
        };
        if let Some(kind) = Kind::of(&before)
            && let Some(n) = number(&last).or_else(|| roman(&last))
        {
            return self.note(kind, n, words);
        }
        if let Some(kind) = Kind::of(&last) {
            if before == "final" && matches!(kind, Kind::Season) {
                words.truncate(words.len() - 2);
                if words.last().is_some_and(|w| fold(w) == "the") {
                    words.pop();
                }
                self.is_final = true;
                return true;
            }
            return ordinal(&before).is_some_and(|n| self.note(kind, n, words));
        }
        // "S2", and what a sequel is often called: "II", "2".
        let short = last.strip_prefix('s').and_then(number);
        let bare = || number(&last).filter(|n| (2..=9).contains(n)).or_else(|| roman(&last).filter(|_| last.len() > 1));
        match short.or_else(|| if self.season.is_none() { bare() } else { None }) {
            Some(n) if self.season.is_none() => {
                words.pop();
                self.season = Some(n);
                true
            }
            _ => false,
        }
    }

    fn note(&mut self, kind: Kind, n: u32, words: &mut Vec<&str>) -> bool {
        match kind {
            Kind::Season if self.season.is_none() => self.season = Some(n),
            Kind::Cour | Kind::Part if self.part.is_none() => {
                self.part = Some(n);
                self.part_label = format!("{} {n}", if matches!(kind, Kind::Cour) { "Cour" } else { "Part" });
            }
            _ => return false,
        }
        words.truncate(words.len() - 2);
        true
    }

    /// Whether it isn't where its show starts.
    pub fn is_later(&self) -> bool {
        self.is_final || self.season.is_some_and(|n| n > 1) || self.is_later_part()
    }

    fn is_later_part(&self) -> bool {
        self.part.is_some_and(|n| n > 1)
    }

    /// "Season 2", "Cour 2" or "The final season"
    fn label(&self) -> String {
        match (self.season, self.part_label.as_str()) {
            (Some(n), _) if !self.is_later_part() => format!("Season {n}"),
            (Some(n), part) => format!("Season {n} {part}"),
            (None, "") => "The final season".into(),
            (None, part) => part.into(),
        }
    }
}

enum Kind {
    Season,
    Cour,
    Part,
}

impl Kind {
    fn of(word: &str) -> Option<Kind> {
        Some(match word {
            "season" => Kind::Season,
            "cour" => Kind::Cour,
            "part" => Kind::Part,
            _ => return None,
        })
    }
}

fn number(word: &str) -> Option<u32> {
    (word.len() <= 2 && word.bytes().all(|b| b.is_ascii_digit())).then(|| word.parse().ok()).flatten().filter(|n| *n > 0)
}

fn roman(word: &str) -> Option<u32> {
    Some(["i", "ii", "iii", "iv", "v", "vi", "vii", "viii"].iter().position(|r| *r == word)? as u32 + 1)
}

/// "2nd" or "second"
fn ordinal(word: &str) -> Option<u32> {
    let named = ["first", "second", "third", "fourth", "fifth", "sixth"].iter().position(|w| *w == word).map(|i| i as u32 + 1);
    named.or_else(|| ["st", "nd", "rd", "th"].iter().find_map(|end| number(word.strip_suffix(end)?)))
}

/// What the first name that tells says of a later season or part.
fn later<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<Ending> {
    names.into_iter().filter_map(Ending::of).find(Ending::is_later)
}

/// `text` without the season or cour at its end, if there is one: "Frieren"
/// for "Frieren 2nd Season Part 2".
pub fn plain_name(text: &str) -> Option<String> {
    Ending::of(text).map(|e| e.base)
}

/// What an anime is of its show `tmdb`, by the anime lists. The request sheet
/// finds out more, also by its name and day.
pub(super) fn of_anime(mapper: Option<&animemap::Mapper>, anilist: Option<u64>, tmdb: u32) -> Of {
    let id = anilist.and_then(|id| u32::try_from(id).ok());
    if let Some(place) = id.zip(mapper).and_then(|(id, m)| m.tmdb_place(id)).filter(|p| p.show == tmdb) {
        return Of::Season(place.season);
    }
    Of::Unclear
}

// ----- An entry to request -------------------------------------------------

/// An entry of AniList's or Simkl's that Seerr is asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    pub entry: Option<EntryId>,
    /// Its entry on AniList, for one of Simkl's as far as Simkl says.
    pub anilist: Option<u64>,
    pub target: Target,
    pub title: String,
    /// Its names in other languages.
    pub also: Vec<String>,
    pub year: Option<i32>,
    pub movie: bool,
}

impl From<&Row> for Wanted {
    fn from(r: &Row) -> Wanted {
        Wanted {
            entry: Some(r.entry),
            anilist: r.entry.anilist().or(r.anilist),
            target: r.target.clone(),
            title: r.title.clone(),
            also: r.also.clone(),
            year: r.year,
            movie: r.movie,
        }
    }
}

impl From<&Pick> for Wanted {
    fn from(p: &Pick) -> Wanted {
        Wanted {
            entry: Some(p.entry),
            anilist: p.entry.anilist().or(p.ids.anilist),
            target: p.target.clone(),
            title: p.title.clone(),
            also: p.also.clone(),
            year: p.year,
            movie: p.movie,
        }
    }
}

impl Wanted {
    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.title).chain(&self.also).map(String::as_str)
    }

    /// Whether it can be one season of a show: Simkl has a show as a whole.
    pub(super) fn is_anime(&self) -> bool {
        !self.movie && self.entry.is_some_and(EntryId::is_anime)
    }

    pub(super) fn later(&self) -> Option<Ending> {
        later(self.names())
    }

    /// Seerr's `name` is one of its own, and it started when that did.
    pub(super) fn is_called(&self, name: &str, year: Option<i32>) -> bool {
        let name = fold(name);
        self.names().any(|n| fold(n) == name) && self.year.zip(year).is_some_and(|(a, b)| a.abs_diff(b) <= 1)
    }
}

/// What is asked about an entry, beside Seerr.
#[derive(Clone)]
pub struct Sources {
    pub seerr: seerr::Client,
    pub anilist: Option<anilist::Client>,
    pub mapper: Option<animemap::Mapper>,
    pub jf: Option<jellyfin::Client>,
}

impl Sources {
    pub async fn of(app: &std::sync::Arc<impl Host>, seerr: seerr::Client) -> Sources {
        let mapper = tokio::time::timeout(WAIT, anime_mapper(app)).await.ok().flatten();
        Sources { seerr, anilist: tracking::anilist_client(), mapper, jf: app.jf() }
    }

    /// Only Seerr.
    pub fn just(seerr: seerr::Client) -> Sources {
        Sources { seerr, anilist: None, mapper: None, jf: None }
    }

    pub(super) async fn page(&self, anilist: u64) -> Option<AnimePage> {
        let client = self.anilist.as_ref()?;
        let page = tokio::time::timeout(WAIT, client.anime_page(anilist)).await.ok()?;
        page.inspect_err(|e| log::info!("AniList's page of an anime to request: {e}")).ok()
    }

    /// Which season of the show `tv` an entry is, for the request sheet.
    /// `None`: it is all of it, or nothing says that it is a later one.
    pub async fn wish(&self, wanted: &Wanted, tv: &TvDetails) -> Option<Wish> {
        if !wanted.is_anime() {
            return None;
        }
        let small = wanted.anilist.and_then(|id| u32::try_from(id).ok());
        let place = small.zip(self.mapper.as_ref()).and_then(|(id, m)| m.tmdb_place(id)).filter(|p| u64::from(p.show) == tv.tmdb_id);
        let ending = wanted.later();
        if let Some(p) = place {
            if (p.season, p.first_episode) == (1, 1) {
                return Some(Wish::First);
            }
            if !tv.seasons.iter().any(|s| s.season_number == p.season) {
                return Some(Wish::NotYet(format!("Season {}", p.season)));
            }
            return Some(self.season(wanted, tv, p.season, Some(p.first_episode), ending.as_ref(), None).await);
        }
        if ending.is_none() && wanted.is_called(&tv.name, tv.year) {
            return Some(Wish::First);
        }
        let start = match wanted.anilist {
            Some(id) => self.page(id).await.and_then(|p| start_of(&p)),
            None => None,
        };
        let by_day = match start {
            Some(day) => self.by_day(tv, day).await,
            None => ByDay::Unknown,
        };
        if let ByDay::Is(season, first) = by_day {
            if (season, first) == (1, 1) {
                return Some(Wish::First);
            }
            return Some(self.season(wanted, tv, season, Some(first), ending.as_ref(), start).await);
        }
        let Some(ending) = ending else {
            if by_day == ByDay::NotListed {
                return Some(Wish::NotYet("This season".into()));
            }
            let starts = tv.first_air_date.as_deref().and_then(dates::day_of);
            let (own, show) = start.zip(starts)?;
            let starts_with_it = dates::days_between(show, own).abs() <= DAYS_OFF;
            return Some(if starts_with_it { Wish::First } else { Wish::Unclear });
        };
        Some(match by_name(&ending, start.map(|d| dates::parts(d).0).or(wanted.year), &tv.seasons, by_day == ByDay::NotListed) {
            Wish::Season { number, .. } => self.season(wanted, tv, number, None, Some(&ending), start).await,
            other => other,
        })
    }

    /// `first`: the episode it starts with, `None` when only its name says
    /// where it is.
    async fn season(&self, wanted: &Wanted, tv: &TvDetails, number: u32, first: Option<u32>, ending: Option<&Ending>, start: Option<Date>) -> Wish {
        let is_part = first.map_or_else(|| ending.is_some_and(Ending::is_later_part), |n| n > 1);
        let named = |e: &&Ending| e.is_later_part();
        let part = is_part.then(|| ending.filter(named).map_or_else(|| "This part".into(), |e| e.part_label.clone()));
        let locked = tv.seasons.iter().any(|s| s.season_number == number && !s.is_requestable());
        let there = if is_part && locked { self.has_episodes(wanted, tv, number, first, start).await } else { None };
        Wish::Season { number, part, there }
    }

    /// Whether the library has episodes of a part of a season.
    async fn has_episodes(&self, wanted: &Wanted, tv: &TvDetails, season: u32, first: Option<u32>, start: Option<Date>) -> Option<bool> {
        let jf = self.jf.as_ref()?;
        let tmdb = u32::try_from(tv.tmdb_id).ok()?;
        let look = async {
            let library = library_index(jf, false, |h| h.favourite).await.ok()?;
            let show = library.hit(library.by_tmdb_tv.get(&tmdb))?.id;
            let (tvdb, _) = library.shows.get(&show).copied().unwrap_or_default();
            let episodes = read_episodes(jf.clone(), show).await.ok()?;
            Some((tvdb, episodes))
        };
        let (tvdb, episodes) = tokio::time::timeout(WAIT, look).await.ok()??;
        // The server may count as TVDB does, which the anime lists know.
        if let (Some(id), Some(m), Some(numbers)) = (wanted.anilist.and_then(|id| u32::try_from(id).ok()), &self.mapper, numbers_of(&episodes)) {
            let held = m.held(tvdb, Some(tmdb), &numbers);
            if held.there.contains(&id) || held.missing.contains(&id) {
                return Some(held.there.contains(&id));
            }
        }
        if first.is_none() && start.is_none() {
            return None;
        }
        // Later parts and seasons can be there without it, so only its first
        // episodes tell.
        let near = |start: Date, day: Date| (-DAYS_OFF..=FIRST_WEEKS).contains(&dates::days_between(start, day));
        Some(episodes.iter().filter(|e| e.kind == ItemKind::Episode && e.parent_index_number != Some(0)).any(|e| {
            let aired = e.premiere_date.as_deref().and_then(dates::day_of);
            let by_day = start.zip(aired).map(|(start, day)| near(start, day));
            let by_number = || {
                let number = u32::try_from(e.index_number?).ok()?;
                let first = first?;
                Some(e.parent_index_number == i32::try_from(season).ok() && (first..first + 4).contains(&number))
            };
            by_day.or_else(by_number).unwrap_or(false)
        }))
    }

    /// The season with an episode that aired on the day an entry started.
    async fn by_day(&self, tv: &TvDetails, day: Date) -> ByDay {
        let Some(season) = season_on(&tv.seasons, day) else { return ByDay::Unknown };
        let read = tokio::time::timeout(WAIT, self.seerr.season_episodes(tv.tmdb_id, season)).await;
        let Ok(Ok(episodes)) = read.inspect(|r| _ = r.as_ref().inspect_err(|e| log::info!("seerr: the episodes of a season: {e}"))) else {
            return ByDay::Unknown;
        };
        let starts = tv.seasons.iter().find(|s| s.season_number == season).and_then(|s| self::day(s.air_date.as_deref()));
        match episode_on(&episodes, day) {
            Some(n) => ByDay::Is(season, n),
            // Its episodes aren't listed yet.
            None if starts.is_some_and(|s| dates::days_between(s, day).abs() <= DAYS_OFF) => ByDay::Is(season, 1),
            None if is_after_all(&tv.seasons, season, &episodes, day) => ByDay::NotListed,
            None => ByDay::Unknown,
        }
    }
}

fn start_of(page: &AnimePage) -> Option<Date> {
    let d = page.found.media.start_date?;
    dates::date(d.year?, d.month?, d.day?)
}

/// What the day an entry starts says of its season.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ByDay {
    /// The season, and the episode it starts with.
    Is(u32, u32),
    /// It starts after every episode that TMDB lists.
    NotListed,
    Unknown,
}

fn day(text: Option<&str>) -> Option<Date> {
    dates::day_of(text?)
}

/// The last season that had started by `at`.
pub(crate) fn season_on(seasons: &[SeasonInfo], at: Date) -> Option<u32> {
    let started = seasons.iter().filter(|s| s.season_number > 0).filter_map(|s| Some((day(s.air_date.as_deref())?, s.season_number)));
    started.filter(|(d, _)| dates::days_between(at, *d) <= DAYS_OFF).max().map(|(_, n)| n)
}

/// The episode of the day `at`, the first of several.
fn episode_on(episodes: &[EpisodeInfo], at: Date) -> Option<u32> {
    let near = episodes.iter().filter_map(|e| Some((dates::days_between(at, day(e.air_date.as_deref())?).abs(), e.number)));
    near.filter(|(off, _)| *off <= DAYS_OFF).min().map(|(_, n)| n)
}

/// Whether what starts on `at` comes after everything that is listed.
/// `episodes`: those of `season`.
fn is_after_all(seasons: &[SeasonInfo], season: u32, episodes: &[EpisodeInfo], at: Date) -> bool {
    // One without a day can be it.
    !seasons.iter().any(|s| s.season_number > season)
        && episodes.iter().all(|e| day(e.air_date.as_deref()).is_some_and(|d| dates::days_between(d, at) > 0))
}

/// Where an entry is that only its name tells of. `after_all`: it starts after
/// everything that Seerr lists.
fn by_name(ending: &Ending, year: Option<i32>, seasons: &[SeasonInfo], after_all: bool) -> Wish {
    let Some(n) = ending.season else {
        return if after_all { Wish::NotYet(ending.label()) } else { Wish::Unclear };
    };
    let Some(season) = seasons.iter().find(|s| s.season_number == n) else { return Wish::NotYet(format!("Season {n}")) };
    let aired = day(season.air_date.as_deref()).map(|d| dates::parts(d).0);
    // TMDB may count them otherwise. A later part can be of the year after.
    let fits = year.zip(aired).is_none_or(|(a, b)| (-1..=1).contains(&(a - b)));
    if fits { Wish::Season { number: n, part: None, there: None } } else { Wish::Unclear }
}

#[cfg(test)]
mod tests {
    use seerr::MediaStatus;
    use serde_json::json;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    #[test]
    fn names_tell_later_seasons() {
        let read = |name| Ending::of(name).map(|e| (e.base.clone(), e.label(), e.is_later()));
        let is = |base: &str, label: &str, later| Some((base.to_string(), label.to_string(), later));
        for (name, told) in [
            ("Dusk Cour 2", is("Dusk", "Cour 2", true)),
            ("Dusk 2nd Cour", is("Dusk", "Cour 2", true)),
            ("Dusk: Part II", is("Dusk", "Part 2", true)),
            ("Dusk Season 2", is("Dusk", "Season 2", true)),
            ("Dusk 2nd Season Part 2", is("Dusk", "Season 2 Part 2", true)),
            ("Dusk (Second Season)", is("Dusk", "Season 2", true)),
            ("Dusk - Season 3: Part 1", is("Dusk", "Season 3", true)),
            ("Dusk: The Final Season", is("Dusk", "The final season", true)),
            ("Dusk The Final Season Part 2", is("Dusk", "Part 2", true)),
            ("Dusk S2", is("Dusk", "Season 2", true)),
            ("Dusk II", is("Dusk", "Season 2", true)),
            ("Dusk 3", is("Dusk", "Season 3", true)),
            ("Dusk Part 1", is("Dusk", "Part 1", false)),
            ("Dusk Season 1", is("Dusk", "Season 1", false)),
            ("Dusk 100", None),
            ("Dusk 0", None),
            ("Hunter x Hunter", None),
            ("Vitamin I", None),
            ("Season 2", None),
            ("The Final Season", None),
            ("Part 2", None),
            ("Dusk", None),
            ("2", None),
            ("", None),
            ("第2期 夕暮れ", None),
        ] {
            assert_eq!(read(name), told, "{name:?}");
        }
        assert_eq!(plain_name("Dusk - Cour 2").as_deref(), Some("Dusk"));
    }

    const FRIBB: &str = r#"[{"type":"TV","anidb_id":1,"anilist_id":101},{"type":"TV","anidb_id":2,"anilist_id":102},{"type":"TV","anidb_id":3,"anilist_id":103}]"#;
    const LISTS: &str = r#"<anime-list>
  <anime anidbid="1" tvdbid="1000" defaulttvdbseason="1" tmdbtv="50" tmdbseason="1"/>
  <anime anidbid="2" tvdbid="1000" defaulttvdbseason="1" episodeoffset="12" tmdbtv="50" tmdbseason="1" tmdboffset="12"/>
  <anime anidbid="3" tvdbid="1000" defaulttvdbseason="2" tmdbtv="50" tmdbseason="2"/>
</anime-list>"#;

    fn mapper() -> animemap::Mapper {
        animemap::Mapper::from_slices(FRIBB.as_bytes(), LISTS.as_bytes()).unwrap()
    }

    #[test]
    fn an_entry_is_a_season_of_its_show() {
        let m = mapper();
        let of = |id| of_anime(Some(&m), id, 50);
        assert_eq!(of(Some(101)), Of::Season(1));
        assert_eq!(of(Some(102)), Of::Season(1), "its second cour");
        assert_eq!(of(Some(103)), Of::Season(2));
        assert_eq!((of(Some(104)), of(None), of_anime(None, Some(101), 50)), (Of::Unclear, Of::Unclear, Of::Unclear));
    }

    fn season(season_number: u32, air_date: Option<&str>) -> SeasonInfo {
        SeasonInfo {
            season_number,
            name: format!("Season {season_number}"),
            episode_count: 0,
            air_date: air_date.map(Into::into),
            poster_path: None,
            status: MediaStatus::Unknown,
            status_4k: MediaStatus::Unknown,
            requested: false,
            failed: false,
        }
    }

    fn show(seasons: Vec<SeasonInfo>) -> TvDetails {
        TvDetails { tmdb_id: 50, name: "Dusk".into(), year: Some(2024), first_air_date: Some("2024-10-04".into()), seasons, ..Default::default() }
    }

    fn entry(id: u64, title: &str, year: i32) -> Wanted {
        Wanted { entry: Some(EntryId::AniList(id)), anilist: Some(id), target: Target::tv(50, Of::Unclear), title: title.into(), also: Vec::new(), year: Some(year), movie: false }
    }

    #[tokio::test]
    async fn the_anime_lists_tell_the_season() {
        let from = Sources { mapper: Some(mapper()), ..Sources::just(seerr::Client::new("http://127.0.0.1:9", "k").unwrap()) };
        let tv = show(vec![season(0, None), season(1, Some("2024-10-04"))]);
        assert_eq!(from.wish(&entry(101, "Dusk", 2024), &tv).await, Some(Wish::First), "where it starts");
        let part = Wish::Season { number: 1, part: Some("Cour 2".into()), there: None };
        assert_eq!(from.wish(&entry(102, "Dusk Cour 2", 2025), &tv).await, Some(part));
        assert_eq!(from.wish(&entry(103, "Dusk Again", 2026), &tv).await, Some(Wish::NotYet("Season 2".into())));
        // Simkl has a show as a whole.
        let whole = Wanted { entry: Some(EntryId::Simkl(trackers::simkl::Catalog::Tv, 3)), ..entry(103, "Dusk Season 2", 2026) };
        assert_eq!(from.wish(&whole, &tv).await, None);
    }

    #[tokio::test]
    async fn only_the_name_tells_the_season() {
        let from = Sources::just(seerr::Client::new("http://127.0.0.1:9", "k").unwrap());
        let tv = show(vec![season(1, Some("2024-10-04")), season(2, Some("2026-01-08"))]);
        let wish = async |title, year| from.wish(&entry(9, title, year), &tv).await;
        let whole = |number| Some(Wish::Season { number, part: None, there: None });
        assert_eq!(wish("Dusk Season 2", 2026).await, whole(2));
        assert_eq!(wish("Dusk Season 2 Part 2", 2026).await, Some(Wish::Season { number: 2, part: Some("Part 2".into()), there: None }));
        assert_eq!(wish("Dusk Season 3", 2027).await, Some(Wish::NotYet("Season 3".into())));
        // TMDB counts its seasons otherwise, or a cour can be of any.
        assert_eq!(wish("Dusk Season 2", 2029).await, Some(Wish::Unclear));
        assert_eq!(wish("Dusk Cour 2", 2025).await, Some(Wish::Unclear));
        assert_eq!(wish("Dusk", 2024).await, Some(Wish::First));
        assert_eq!(wish("Dawn", 2026).await, None, "nothing is known of it");
    }

    #[test]
    fn days_tell_the_season() {
        let d = |text| dates::day_of(text).unwrap();
        let seasons = [season(0, Some("2024-01-01")), season(1, Some("2024-10-04")), season(2, Some("2026-01-08")), season(3, None)];
        assert_eq!(season_on(&seasons, d("2024-10-03")), Some(1), "a day early");
        assert_eq!(season_on(&seasons, d("2025-04-04")), Some(1));
        assert_eq!(season_on(&seasons, d("2026-01-08")), Some(2));
        assert_eq!(season_on(&seasons, d("2020-01-01")), None);
        let episode = |number, day: Option<&str>| EpisodeInfo { number, air_date: day.map(Into::into) };
        let listed = [episode(12, Some("2024-12-20")), episode(13, Some("2025-04-04")), episode(14, Some("2025-04-04")), episode(15, Some("2025-04-11"))];
        assert_eq!(episode_on(&listed, d("2025-04-05")), Some(13), "the first of two on a day");
        assert_eq!(episode_on(&listed, d("2025-07-01")), None);
        assert!(is_after_all(&seasons[..2], 1, &listed, d("2025-07-01")));
        assert!(!is_after_all(&seasons, 1, &listed, d("2025-07-01")), "season 3 can be it");
        assert!(!is_after_all(&seasons[..2], 1, &[episode(1, None)], d("2025-07-01")));
    }

    #[tokio::test]
    async fn the_day_it_starts_tells_a_cour() {
        let server = MockServer::start().await;
        let episodes = json!({ "episodes": [
            { "episodeNumber": 1, "airDate": "2024-10-04" },
            { "episodeNumber": 13, "airDate": "2025-04-04" }
        ]});
        Mock::given(path("/api/v1/tv/50/season/1")).respond_with(ResponseTemplate::new(200).set_body_json(episodes)).mount(&server).await;
        let from = Sources::just(seerr::Client::new(&server.uri(), "k").unwrap());
        let tv = show(vec![season(1, Some("2024-10-04"))]);
        let on = async |text| from.by_day(&tv, dates::day_of(text).unwrap()).await;
        assert_eq!(on("2025-04-05").await, ByDay::Is(1, 13));
        assert_eq!(on("2025-10-04").await, ByDay::NotListed);
        assert_eq!(on("2025-01-15").await, ByDay::Unknown);
        // Without its episodes nothing is said.
        let other = TvDetails { tmdb_id: 51, ..tv.clone() };
        assert_eq!(from.by_day(&other, dates::day_of("2025-04-05").unwrap()).await, ByDay::Unknown);
    }
}
