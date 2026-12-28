//! The people in a title's cast and crew, and what else they are in: the
//! library's titles and those Seerr can get.

use std::collections::{HashMap, HashSet};

use crate::dates::{Date, long};
use jellyfin::{Client, Item, ItemKind};
use seerr::{CastRef, Credit, MediaStatus, MediaType, SearchResult};

use crate::again::note;
use crate::cards::{CardData, join, poster_card};

const CAST_MAX: usize = 24;
const POSTER_W: u32 = 342;
/// Titles to request at most: the best known ones.
pub const MISSING_MAX: usize = 60;
/// TMDB genres that are appearances rather than work: talk shows and news.
const APPEARANCE_GENRES: [u32; 2] = [10767, 10763];
/// Crew jobs worth listing beside someone's parts.
const JOBS: [&str; 4] = ["Director", "Creator", "Writer", "Screenplay"];

/// A title with this person, by TMDB id: finds them on Seerr.
pub type Via = (MediaType, u64);

fn is_cast(p: &jellyfin::Person) -> bool {
    matches!(p.kind.as_deref(), Some("Actor") | Some("GuestStar"))
}

/// "Denis Villeneuve", "Jon Spaihts, Denis Villeneuve": directors and
/// writers, each named once.
pub fn crew(item: &Item) -> (String, String) {
    let names = |kind: &str| {
        let mut out: Vec<&str> = Vec::new();
        for p in item.people.iter().filter(|p| p.kind.as_deref() == Some(kind)) {
            if !p.name.is_empty() && !out.contains(&p.name.as_str()) {
                out.push(&p.name);
            }
        }
        out.truncate(4);
        out.join(", ")
    };
    (names("Director"), names("Writer"))
}

pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let first = words.first().and_then(|w| w.chars().next());
    let last = if words.len() > 1 { words.last().and_then(|w| w.chars().next()) } else { None };
    first.into_iter().chain(last).flat_map(char::to_uppercase).collect()
}

pub fn cast_of(item: &Item) -> impl Iterator<Item = &jellyfin::Person> {
    item.people.iter().filter(|p| is_cast(p)).take(CAST_MAX)
}

/// The part someone plays, "Guest star" or "".
pub fn role_of(p: &jellyfin::Person) -> &str {
    match (p.role.as_deref().map(str::trim).filter(|r| !r.is_empty()), p.kind.as_deref()) {
        (Some(r), _) => r,
        (None, Some("GuestStar")) => "Guest star",
        _ => "",
    }
}

pub fn tmdb_of(item: &Item) -> Option<u64> {
    item.provider_id("Tmdb").and_then(|t| t.trim().parse().ok())
}

// ----- Life --------------------------------------------------------------------

fn day(iso: Option<&str>) -> Option<Date> {
    crate::dates::day_of(iso?).filter(|d| d.year() > 1)
}

/// The age at `to` of someone born at `from`.
fn years_between(from: Date, to: Date) -> i16 {
    to.year() - from.year() - i16::from((to.month(), to.day()) < (from.month(), from.day()))
}

/// "Born 14 Mar 1979 (47) · Lisbon, Portugal", or "12 Jan 1932 to 5 Mar 2011
/// (79) · …". Jellyfin keeps a person's birth as the premiere date.
pub fn life(p: &Item, today: Date) -> String {
    let age = |from: Date, to: Date| match years_between(from, to) {
        ..0 => String::new(),
        years => format!(" ({years})"),
    };
    let when = match (day(p.premiere_date.as_deref()), day(p.end_date.as_deref())) {
        (Some(b), Some(d)) => format!("{} to {}{}", long(b), long(d), age(b, d)),
        (Some(b), None) => format!("Born {}{}", long(b), age(b, today)),
        (None, Some(d)) => format!("Died {}", long(d)),
        (None, None) => String::new(),
    };
    let place = p.production_locations.first().map(|s| s.trim().to_owned()).unwrap_or_default();
    join(&[when, place])
}

// ----- Seerr -----------------------------------------------------------------

/// What Seerr knows: the person's titles, and those of them that turned out
/// to be in the library.
pub struct Found {
    pub tmdb: u64,
    pub credits: Vec<Credit>,
    /// `None` when the server couldn't be asked.
    pub owned: Option<Vec<Item>>,
}

/// `None` when Seerr has nobody this can only be. `tmdb`: their id there, if
/// known; else they are looked for in the cast of `via`.
pub async fn find_credits(
    seerr: &seerr::Client,
    jf: &Client,
    name: &str,
    tmdb: Option<u64>,
    via: Option<Via>,
    library: &[Item],
) -> seerr::Result<Option<Found>> {
    let tmdb = match (tmdb, via) {
        (Some(id), _) => id,
        (None, Some((kind, title))) => match find_person(&seerr.title_cast(kind, title).await.inspect_err(note)?, name) {
            Some(id) => id,
            None => return Ok(None),
        },
        (None, None) => return Ok(None),
    };
    let credits = worth_listing(seerr.person_credits(tmdb).await.inspect_err(note)?);
    let owned = owned_elsewhere(jf, &credits, library).await;
    Ok(Some(Found { tmdb, credits, owned }))
}

/// Titles Seerr says are on the server but the library didn't list: it
/// credits only the first names of a cast. Only those this user can see.
async fn owned_elsewhere(jf: &Client, credits: &[Credit], library: &[Item]) -> Option<Vec<Item>> {
    let known: HashSet<&str> = library.iter().map(|i| i.id.as_str()).collect();
    let ids: Vec<String> = credits
        .iter()
        .filter(|c| matches!(c.title.status, MediaStatus::Available | MediaStatus::PartiallyAvailable))
        .filter_map(|c| c.title.jellyfin_id.as_deref().map(plain_id))
        .filter(|id| !known.contains(id.as_str()))
        .collect();
    items_by_id(jf, &ids).await
}

/// These items, as far as this user can see them; `None` if the server
/// couldn't be asked.
pub async fn items_by_id(jf: &Client, ids: &[String]) -> Option<Vec<Item>> {
    let mut found = Vec::new();
    for ids in ids.chunks(50) {
        match jf.items(&jellyfin::ItemsQuery::new().ids(ids).recursive(true)).await {
            Ok(page) => found.extend(page.items),
            Err(e) => {
                log::warn!("checking a person's titles in the library: {e}");
                note(&e);
                return None;
            }
        }
    }
    Some(found)
}

/// Seerr may write an id with dashes where the library doesn't.
fn plain_id(id: &str) -> String {
    id.replace('-', "").to_lowercase()
}

/// A name's words in lower case, sorted: "Kaji Yuki" is "Yuki Kaji".
fn name_key(name: &str) -> Vec<String> {
    let mut words: Vec<String> = name.split_whitespace().map(str::to_lowercase).collect();
    words.sort_unstable();
    words
}

/// The one person of `cast` with this name.
fn find_person(cast: &[CastRef], name: &str) -> Option<u64> {
    let key = name_key(name);
    let mut ids = cast.iter().filter(|c| name_key(&c.name) == key).map(|c| c.id);
    let first = ids.next()?;
    ids.all(|id| id == first).then_some(first)
}

/// One credit per title (a part before a job), without appearances as
/// themselves, minor crew jobs and adult titles; best known first.
fn worth_listing(credits: Vec<Credit>) -> Vec<Credit> {
    let mut seen = HashSet::new();
    let mut out: Vec<Credit> = credits
        .into_iter()
        .filter(|c| !c.adult && !c.title.title.is_empty())
        .filter(|c| !c.genre_ids.iter().any(|g| APPEARANCE_GENRES.contains(g)))
        .filter(|c| if c.cast { !as_themselves(&c.role) } else { JOBS.contains(&c.role.as_str()) })
        .filter(|c| seen.insert((c.title.media_type, c.title.tmdb_id)))
        .collect();
    out.sort_by_key(|c| std::cmp::Reverse((c.votes, c.title.year)));
    out
}

fn as_themselves(role: &str) -> bool {
    let first = role.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
    ["self", "himself", "herself", "themselves", "themself"].contains(&first.to_lowercase().as_str())
}

// ----- Cards -----------------------------------------------------------------

/// A film or show by its TMDB id.
pub fn key_of(item: &Item) -> Option<Via> {
    let kind = if item.kind == ItemKind::Series { MediaType::Tv } else { MediaType::Movie };
    Some((kind, tmdb_of(item)?))
}

/// "Levi (voice)" is "Levi": the room on a card is short.
fn part(role: &str) -> String {
    role.trim().trim_end_matches("(voice)").trim().to_owned()
}

/// The library's titles, newest first, with the part they play if known.
pub fn library_cards(client: &Client, library: &[Item], credits: &[Credit]) -> Vec<CardData> {
    let roles: HashMap<Via, &str> =
        credits.iter().map(|c| ((c.title.media_type, c.title.tmdb_id), c.role.as_str())).collect();
    let mut items: Vec<&Item> = library.iter().collect();
    items.sort_by(|a, b| b.production_year.cmp(&a.production_year).then_with(|| a.name.cmp(&b.name)));
    items
        .into_iter()
        .map(|i| {
            let mut card = poster_card(client, i);
            let role = key_of(i).and_then(|k| roles.get(&k)).map(|r| part(r)).unwrap_or_default();
            card.subtitle = join(&[card.subtitle, role]);
            card
        })
        .collect()
}

/// The titles the library lacks, with each card's status.
pub fn missing_cards(library: &[Item], credits: &[Credit], standing: impl Fn(&SearchResult) -> &'static str) -> Vec<(CardData, &'static str)> {
    let have: HashSet<Via> = library.iter().filter_map(key_of).collect();
    // A title without a TMDB id is still known by its own.
    let ids: HashSet<&str> = library.iter().map(|i| i.id.as_str()).collect();
    credits
        .iter()
        // Available but not found here: nothing to open or request.
        .filter(|c| c.title.status != MediaStatus::Available && !have.contains(&(c.title.media_type, c.title.tmdb_id)))
        .filter(|c| c.title.jellyfin_id.as_deref().is_none_or(|id| !ids.contains(plain_id(id).as_str())))
        .filter_map(|c| {
            let tmdb = i32::try_from(c.title.tmdb_id).ok()?;
            let (media, word) = match c.title.media_type {
                MediaType::Movie => ("movie", "Movie"),
                MediaType::Tv => ("tv", "Series"),
            };
            let role = Some(part(&c.role)).filter(|r| !r.is_empty()).unwrap_or_else(|| word.to_owned());
            let card = CardData {
                id: format!("{media}:{tmdb}"),
                kind: "request",
                title: c.title.title.clone(),
                subtitle: join(&[c.title.year.map(|y| y.to_string()).unwrap_or_default(), role]),
                image_url: c.title.poster_path.as_deref().map(|p| seerr::poster_url(p, POSTER_W)),
                ..Default::default()
            };
            Some((card, standing(&c.title)))
        })
        .take(MISSING_MAX)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellyfin::Person;

    fn missing(library: &[Item], credits: &[Credit]) -> Vec<(CardData, &'static str)> {
        missing_cards(library, credits, |r| crate::requests::standing(r, &crate::requests::Held::new()))
    }

    fn credit(kind: MediaType, id: u64, role: &str, votes: u32) -> Credit {
        Credit {
            title: SearchResult {
                media_type: kind,
                tmdb_id: id,
                title: format!("T{id}"),
                year: Some(2020),
                release_date: None,
                overview: String::new(),
                poster_path: None,
                backdrop_path: None,
                vote_average: None,
                status: MediaStatus::Unknown,
                requested: false,
                jellyfin_id: None,
            },
            role: role.into(),
            cast: true,
            votes,
            genre_ids: Vec::new(),
            adult: false,
        }
    }

    fn item(kind: ItemKind, tmdb: &str) -> Item {
        Item { kind, provider_ids: [("Tmdb".to_string(), tmdb.to_string())].into(), ..Default::default() }
    }

    #[test]
    fn people_by_name() {
        let c = |id, name: &str| CastRef { id, name: name.into(), role: String::new(), photo_path: None };
        let cast = [c(1, "Yuki Kaji"), c(2, "Ann Lee"), c(3, "Ann Lee"), c(4, "Bo"), c(4, "Bo")];
        assert_eq!(find_person(&cast, "kaji  Yuki"), Some(1));
        // Two people, one name: better no list than someone else's.
        assert_eq!(find_person(&cast, "Ann Lee"), None);
        assert_eq!(find_person(&cast, "Bo"), Some(4));
        assert_eq!(find_person(&cast, "Yuki"), None);
    }

    #[test]
    fn credits_worth_listing() {
        use MediaType::{Movie, Tv};
        let mut talk = credit(Tv, 3, "", 999);
        talk.genre_ids = vec![10767];
        let job = |id, role: &str| Credit { cast: false, ..credit(Movie, id, role, 5) };
        let list = worth_listing(vec![
            credit(Movie, 1, "Elena", 10),
            credit(Movie, 1, "Young Elena", 10),
            credit(Tv, 1, "Selfish Giant", 50),
            credit(Movie, 2, "Self - Guest", 900),
            credit(Movie, 4, "Himself", 900),
            talk,
            job(1, "Director"),
            job(5, "Director"),
            job(6, "Thanks"),
        ]);
        let got: Vec<_> = list.iter().map(|c| (c.title.media_type, c.title.tmdb_id, c.role.as_str())).collect();
        assert_eq!(got, [(Tv, 1, "Selfish Giant"), (Movie, 1, "Elena"), (Movie, 5, "Director")]);
    }

    #[test]
    fn missing_leaves_out_what_the_library_has() {
        use MediaType::{Movie, Tv};
        let mut there = credit(Movie, 3, "", 1);
        there.title.status = MediaStatus::Available;
        let mut asked = credit(Movie, 4, "", 1);
        asked.title.status = MediaStatus::Pending;
        // A movie and a show can share a TMDB id.
        let credits = [credit(Movie, 1, "A", 1), credit(Tv, 1, "Levi (voice)", 1), there, asked];
        let cards = missing(&[item(ItemKind::Movie, "1")], &credits);
        let got: Vec<_> = cards.iter().map(|(c, s)| (c.id.as_str(), c.subtitle.as_str(), *s)).collect();
        assert_eq!(got, [("tv:1", "2020 · Levi", "missing"), ("movie:4", "2020 · Movie", "requested")]);
    }

    #[test]
    fn missing_leaves_out_a_show_known_only_by_its_own_id() {
        let mut partly = credit(MediaType::Tv, 7, "", 1);
        partly.title.status = MediaStatus::PartiallyAvailable;
        partly.title.jellyfin_id = Some("0A1B-2C".into());
        let show = Item { id: "0a1b2c".into(), kind: ItemKind::Series, ..Default::default() };
        assert!(missing(&[show], &[partly.clone()]).is_empty());
        assert_eq!(missing(&[], &[partly]).len(), 1);
    }

    #[test]
    fn missing_is_capped() {
        let credits: Vec<Credit> = (1..200).map(|i| credit(MediaType::Movie, i, "", 1)).collect();
        assert_eq!(missing(&[], &credits).len(), MISSING_MAX);
    }

    #[test]
    fn crew_and_initials() {
        let p = |name: &str, kind: &str| Person { name: name.into(), kind: Some(kind.into()), ..Default::default() };
        let item = Item {
            people: vec![
                p("Denis Villeneuve", "Director"),
                p("Jon Spaihts", "Writer"),
                p("Denis Villeneuve", "Writer"),
                p("Denis Villeneuve", "Writer"),
                p("Timothée Chalamet", "Actor"),
            ],
            ..Default::default()
        };
        assert_eq!(crew(&item), ("Denis Villeneuve".into(), "Jon Spaihts, Denis Villeneuve".into()));
        assert_eq!(initials("Timothée Chalamet"), "TC");
        assert_eq!(initials("Zendaya"), "Z");
        assert_eq!(initials("Rebecca  de  Mornay"), "RM");
        assert_eq!(initials(""), "");
    }

    #[test]
    fn life_lines() {
        let today = crate::dates::date(2026, 12, 22).unwrap();
        let p = |born: Option<&str>, died: Option<&str>, place: &str| Item {
            premiere_date: born.map(str::to_owned),
            end_date: died.map(str::to_owned),
            production_locations: if place.is_empty() { vec![] } else { vec![place.into()] },
            ..Default::default()
        };
        let b = Some("1979-12-23T00:00:00.0000000Z");
        assert_eq!(life(&p(b, None, "Lisbon, Portugal"), today), "Born 23 Dec 1979 (46) · Lisbon, Portugal");
        assert_eq!(life(&p(b, Some("2011-03-05"), ""), today), "23 Dec 1979 to 5 Mar 2011 (31)");
        assert_eq!(life(&p(None, None, "Oslo"), today), "Oslo");
        // .NET's "no date".
        assert_eq!(life(&p(Some("0001-01-01T00:00:00Z"), None, ""), today), "");
    }
}
