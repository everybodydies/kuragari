//! The page of a movie or show the library lacks, on the Details screen:
//! what a cover from Seerr opens. It is the page My list has for the title,
//! so where anime shows from follows the same setting (`lists::anime_on`):
//!
//! - **AniList** opens the AniList page (`lists::open_anime`), for anime.
//! - **Simkl** fills the page made here, for anything in its catalog.
//! - What neither has, or neither is connected for, is filled with what
//!   Seerr itself knows, so a cover always opens something in the app.
//!
//! A page is named by its card's id: `movie:<tmdb>` or `tv:<tmdb>` from
//! Seerr, `sk:<catalog>:<simkl>` for a title on a Simkl page. The last few
//! are kept, so Back is instant, and a request reaches all of them.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kuragari_core::again::{keep, note, noting, said};
use kuragari_core::away::server_away;
use kuragari_core::based_on::{self, BasedOn};
use kuragari_core::request_list::seasons_text;
use kuragari_core::lists::about::{self, day, dots, facts, kind_name, minutes, overview, plural, relation_name, relation_rank, stars};
use seerr::{MediaStatus, MediaType, MovieDetails, SeasonInfo, TvDetails};
use slint::{ComponentHandle, Model, ModelRc};
use trackers::Ids;
use trackers::simkl::{self, Catalog, Linked, LookupKind, TitlePage};

use crate::again::{self, Part};
use crate::app::{AppRef, Route, model, update_rows};
use crate::late;
use crate::library::{CardData, THIS_DEVICE, ToCard, load_card_images, load_details_image};
use crate::everywhere::Seasons;
use crate::extras::Face;
use crate::hop::ToAniList;
use crate::lists::{InLibrary, Library, LoadedAnime};
use crate::tracking::StatusLine;
pub(crate) use crate::tracking::{simkl_id, simkl_page_id};
use kuragari_core::lists::{EntryId, Of, Target as On, Wanted, request_target};
use kuragari_core::my_list::AnimeOn;
use crate::{Anime, AnimeLink, AppState, AppWindow, Card};

/// How long a kept page is shown before it is read again.
const TTL: Duration = Duration::from_secs(30 * 60);
const KEPT: usize = 8;
/// People in Cast & crew.
const CAST: usize = 20;
/// Starts the id of a season's card, before its show's id on TMDB and its
/// number.
const SEASON: &str = "season:";
/// Cards in More like this.
const MORE: usize = 20;
const POSTER_W: u32 = 500;
const BACKDROP_W: u32 = 1280;
const FACE_W: u32 = 185;

/// Bumped by every page that starts to load.
static GEN: AtomicU64 = AtomicU64::new(0);
/// Bumped when what fills a page changed: a service came or went, or where
/// anime shows from did.
static SOURCES: AtomicU64 = AtomicU64::new(0);
/// The pages opened last, newest at the end.
static PAGES: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
/// What was requested (or taken back) here, and when. Seerr isn't asked about
/// the cards on a page, and may answer for the page just before a request
/// reaches it.
static REQUESTS: Mutex<Vec<Asked>> = Mutex::new(Vec::new());

/// The anime of Simkl's that a request sheet was open for. Requests are for a
/// show's seasons, and each of them is one.
static SEASONS: LazyLock<Mutex<HashMap<EntryId, Season>>> = LazyLock::new(Mutex::default);

/// An anime that is a season of the show `tmdb`. `requested`: here.
struct Season {
    tmdb: i32,
    of: Of,
    requested: bool,
}

fn seasons() -> MutexGuard<'static, HashMap<EntryId, Season>> {
    SEASONS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The request sheet of the show `tmdb` opened for `entry`, and maybe found out
/// which season it is.
pub(crate) fn placed(entry: EntryId, tmdb: i32, of: Option<Of>) {
    if let EntryId::Simkl(Catalog::Anime, _) = entry {
        let mut all = seasons();
        let season = all.entry(entry).or_insert(Season { tmdb, of: Of::Unclear, requested: false });
        season.tmdb = tmdb;
        season.of = of.unwrap_or(season.of);
    }
}

/// Whether `entry` was requested here.
fn season_requested(entry: EntryId) -> bool {
    seasons().get(&entry).is_some_and(|s| s.requested)
}

// ----- Model ---------------------------------------------------------------------------

/// Which title a page is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Tmdb(Target),
    Simkl(Catalog, u64),
}

/// A title as Seerr takes requests for it; `media` is "movie" or "tv".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Target {
    media: &'static str,
    tmdb: i32,
}

impl Target {
    fn is_movie(self) -> bool {
        self.media == "movie"
    }

    fn id(self) -> u64 {
        u64::try_from(self.tmdb).unwrap_or_default()
    }

    fn held(self) -> bool {
        crate::requests::is_held(self.tmdb, self.media)
    }
}

impl Key {
    fn parse(id: &str) -> Option<Key> {
        if let Some((media, tmdb)) = crate::discover::parse_id(id) {
            return Some(Key::Tmdb(Target { media, tmdb }));
        }
        simkl_id(id).map(|(catalog, id)| Key::Simkl(catalog, id))
    }

    fn id(self) -> String {
        match self {
            Key::Tmdb(t) => format!("{}:{}", t.media, t.tmdb),
            Key::Simkl(catalog, id) => simkl_page_id(catalog, id),
        }
    }
}

/// One title: the page's own, or a card on it.
#[derive(Debug, Clone, PartialEq)]
struct Title {
    /// Page and card id.
    id: String,
    title: String,
    subtitle: String,
    cover: Option<String>,
    target: Option<Target>,
    /// Nothing keeps it from being requested, as far as is known.
    offered: bool,
    requested: bool,
    hit: Option<InLibrary>,
}

impl Title {
    /// Its entry on Simkl, for an anime that is a season of its show.
    fn season(&self) -> Option<EntryId> {
        let (catalog, id) = simkl_id(&self.id)?;
        (catalog == Catalog::Anime && !self.target.is_some_and(Target::is_movie)).then_some(EntryId::Simkl(catalog, id))
    }

    /// `Card.status`, and what the page's Request button says.
    fn status(&self, seerr: bool) -> &'static str {
        if self.hit.is_some() {
            "in-library"
        } else if self.requested {
            "requested"
        } else if self.offered && self.target.is_some() && seerr {
            "missing"
        } else {
            "absent"
        }
    }

    fn card_data(&self) -> CardData {
        let (id, kind, image_url) = match &self.hit {
            Some(h) => (h.id.clone(), h.kind, h.poster.clone()),
            None => (self.id.clone(), "request", self.cover.clone()),
        };
        CardData {
            id,
            kind,
            title: self.title.clone(),
            subtitle: self.subtitle.clone(),
            image_url,
            favourite: self.hit.as_ref().is_some_and(|h| h.favourite),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone)]
struct Asked {
    target: Target,
    requested: bool,
    at: Instant,
    /// A show's seasons that were asked for, or no longer are, and when.
    seasons: Vec<(u32, Ask, Instant)>,
}

struct Kept {
    at: Instant,
    /// Everything answered, and nothing that fills the page changed since.
    fresh: bool,
    main: Title,
    related: Vec<Title>,
    more: Vec<Title>,
    info: Info,
    /// Its entry on AniList, for an anime of Simkl's.
    hop: Option<ToAniList>,
    /// Where it stands on Seerr, when that answered.
    on_seerr: Option<OnSeerr>,
    /// Being put on Planning.
    planning: bool,
    /// Its year and whether it is a film, to find it on Seerr by name.
    year: Option<i32>,
    movie: bool,
}

/// Whether a season was asked for, and whether that failed.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ask {
    requested: bool,
    failed: bool,
}

impl Ask {
    /// Just requested here, or that was undone.
    fn now(requested: bool) -> Ask {
        Ask { requested, failed: false }
    }

    fn of(s: &SeasonInfo) -> Ask {
        Ask { requested: s.requested, failed: s.failed }
    }
}

/// What Seerr says of the page's title.
#[derive(Debug, Clone, Default)]
struct OnSeerr {
    on_its_way: bool,
    /// Those a request can be for, of a show that isn't one season itself.
    seasons: Vec<SeasonInfo>,
    faces: Vec<Face>,
    /// Where it streams in the user's country, and the page that says so.
    streams: Vec<String>,
    watch_page: String,
}

/// Where a season stands, as its card's status.
fn season_status(s: &SeasonInfo) -> &'static str {
    match s.status {
        _ if s.is_requestable() => "missing",
        MediaStatus::Available => "in-library",
        MediaStatus::PartiallyAvailable => "partial",
        MediaStatus::Processing => "on-its-way",
        _ if s.failed => "failed",
        _ => "requested",
    }
}

/// One that failed is in the way of another request like any other.
fn is_asked(s: &SeasonInfo) -> bool {
    matches!(season_status(s), "requested" | "on-its-way" | "failed")
}

impl OnSeerr {
    fn new(from: &FromSeerr, target: Target, one_season: bool) -> OnSeerr {
        let (status, _) = from.standing();
        let (cast, streams, seasons) = match from {
            FromSeerr::Movie(m) => (&m.cast, &m.streams, &[][..]),
            FromSeerr::Tv(t) => (&t.cast, &t.streams, t.seasons.as_slice()),
        };
        let country = country();
        let mut seasons: Vec<_> = seasons.iter().filter(|s| s.season_number > 0 && !one_season).cloned().collect();
        // Seerr doesn't know of a request yet that can still be undone.
        crate::requests::with_held(|h| mark(&mut seasons, h.seasons(target.tmdb), Ask::now(true)));
        OnSeerr {
            on_its_way: status == MediaStatus::Processing,
            seasons,
            faces: cast
                .iter()
                .take(CAST)
                .map(|c| Face { name: c.name.clone(), role: c.role.clone(), image: c.photo_path.as_deref().map(|p| seerr::poster_url(p, FACE_W)) })
                .collect(),
            streams: streams.iter().find(|s| s.country == country).map(|s| s.names.clone()).unwrap_or_default(),
            watch_page: format!("https://www.themoviedb.org/{}/{}/watch?locale={country}", target.media, target.tmdb),
        }
    }

    fn set_seasons(&mut self, now: &Seasons) {
        match now {
            Seasons::These { seasons, undone, .. } => mark(&mut self.seasons, seasons, Ask::now(!undone)),
            Seasons::All(all) => {
                for s in &mut self.seasons {
                    if let Some(now) = all.iter().find(|n| n.season_number == s.season_number) {
                        *s = now.clone();
                    }
                }
            }
        }
    }

    /// "Season 3 requested", for a show of which more can be requested.
    fn stand(&self) -> String {
        let those = |failed| -> Vec<u32> { self.seasons.iter().filter(|s| is_asked(s) && s.failed == failed).map(|s| s.season_number).collect() };
        match (those(false).as_slice(), those(true).as_slice()) {
            ([], []) => "Partly in library".into(),
            ([], failed) => format!("{} failed", seasons_text(failed)),
            (asked, _) => format!("{} requested", seasons_text(asked)),
        }
    }
}

/// Seasons `which` stand like that now.
fn mark(seasons: &mut [SeasonInfo], which: &[u32], ask: Ask) {
    seasons.iter_mut().filter(|s| which.contains(&s.season_number)).for_each(|s| (s.requested, s.failed) = (ask.requested, ask.failed));
}

/// The user's country as this computer has it, "DE". Empty when it doesn't say.
fn country() -> String {
    static COUNTRY: LazyLock<String> = LazyLock::new(|| country_of(&sys_locale::get_locale().unwrap_or_default()));
    COUNTRY.clone()
}

/// Of a locale such as "de-DE" or "zh-Hant-TW".
fn country_of(locale: &str) -> String {
    let place = locale.split(['-', '_', '.', '@']).skip(1).find(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic()));
    place.map(str::to_uppercase).unwrap_or_default()
}

/// The page's own text and links, ready to show.
#[derive(Debug, Clone, Default, PartialEq)]
struct Info {
    /// Whose page it is ("Simkl", "Seerr"), and where that is on the web.
    service: &'static str,
    url: String,
    meta: String,
    overview: String,
    banner: Option<String>,
    facts: Vec<(String, String)>,
    /// Genres that open Browse, and which of Simkl's kinds they are in.
    genres: Vec<String>,
    genre_key: &'static str,
    trailer: String,
    standing: Option<StatusLine>,
    based_on: Option<BasedOn>,
}

impl Kept {
    /// What its main button is about: `Title::status`, or of a show, for what
    /// of it there is: "more" when some of it can still be requested,
    /// "on-its-way", and "refused" when the account can't request it.
    fn request(&self, seerr: bool, may: bool) -> &'static str {
        let known = self.main.status(seerr);
        let Some(on) = self.on_seerr.as_ref().filter(|_| seerr) else { return known };
        // Seerr says that of the whole show, not of the anime's season.
        let asked = if on.on_its_way && self.main.season().is_none() { "on-its-way" } else { "requested" };
        let open = on.seasons.iter().any(SeasonInfo::is_requestable);
        let status = match known {
            _ if open && !on.seasons.iter().all(SeasonInfo::is_requestable) => "more",
            // Requested, but Seerr has every season free: it doesn't say which.
            _ if on.seasons.iter().any(is_asked) => asked,
            "requested" => asked,
            other => other,
        };
        if !may && matches!(status, "missing" | "more") { if self.main.hit.is_some() { "in-library" } else { "refused" } } else { status }
    }

    /// The seasons as cards. One's poster, or the show's.
    fn seasons(&self) -> Vec<(CardData, &'static str)> {
        let Some(on) = &self.on_seerr else { return Vec::new() };
        let rows = kuragari_core::requests::season_rows(&on.seasons, 3, "");
        on.seasons
            .iter()
            .zip(rows)
            .map(|(s, row)| {
                let data = CardData {
                    id: format!("{SEASON}{}:{}", self.main.target.map_or(0, |t| t.tmdb), s.season_number),
                    kind: "request",
                    title: row.name,
                    subtitle: row.detail,
                    image_url: s.poster_path.as_deref().map(|p| seerr::poster_url(p, POSTER_W)).or_else(|| self.main.cover.clone()),
                    ..Default::default()
                };
                (data, season_status(s))
            })
            .collect()
    }
}

impl Info {
    /// Says what it was made from, as far as `seerr` knows.
    fn based_on(mut self, seerr: Option<&FromSeerr>) -> Info {
        self.based_on = seerr.and_then(FromSeerr::based_on);
        based_on::place(&mut self.facts, |f| &f.0, self.based_on.as_ref().map(|b| (based_on::BASED_ON.to_owned(), b.fact())));
        self
    }
}

fn with_kept<T>(id: &str, f: impl FnOnce(&mut Kept) -> T) -> Option<T> {
    PAGES.lock().ok()?.iter_mut().find(|p| p.main.id == id).map(f)
}

fn store(page: Kept) {
    if let Ok(mut pages) = PAGES.lock() {
        pages.retain(|p| p.main.id != page.main.id);
        if pages.len() >= KEPT {
            pages.remove(0);
        }
        pages.push(page);
    }
}

/// Whether `id` names one of these pages (Jellyfin's ids never do).
pub fn is_page(id: &str) -> bool {
    Key::parse(id).is_some()
}

/// Whether `id`'s page can be shown again as it was left.
pub fn kept(id: &str) -> bool {
    with_kept(id, |k| k.fresh) == Some(true)
}

/// The entry on AniList of the title with page `id`, which may have been
/// opened from Seerr's cover of it.
pub(crate) fn hop(id: &str) -> Option<ToAniList> {
    let pages = PAGES.lock().ok()?;
    if let Some(own) = pages.iter().find(|p| p.main.id == id) {
        return own.hop;
    }
    // The newest one: a match may have been corrected since the others.
    pages.iter().rev().find_map(|p| p.hop.filter(|h| simkl_page_id(h.from.0, h.from.1) == id))
}

/// The page on screen, if it is one of these.
fn shown(w: &AppWindow) -> Option<String> {
    let id = w.global::<AppState>().get_details().id.to_string();
    is_page(&id).then_some(id)
}

/// The page's rows; none while the Details screen shows something else.
fn models(w: &AppWindow) -> Vec<ModelRc<Card>> {
    if shown(w).is_none() {
        return Vec::new();
    }
    let st = w.global::<AppState>();
    vec![st.get_title_seasons(), st.get_collection(), st.get_similar()]
}

/// How Seerr knows a title of Simkl's.
fn target_of(catalog: Catalog, anime_type: Option<&str>, ids: &Ids) -> Option<Target> {
    request_target(catalog, anime_type, ids).map(|(media, tmdb)| Target { media, tmdb })
}

// ----- What Simkl says -------------------------------------------------------------------

fn simkl_info(p: &TitlePage, standing: Option<StatusLine>, next: Option<String>) -> Info {
    let (kind, genre_key) = match p.catalog {
        Catalog::Movie => (0, "movies:genre:"),
        Catalog::Tv => (1, "shows:genre:"),
        Catalog::Anime => (2, "anime:genre:"),
    };
    // All of them, or they stay a line of the facts.
    let browsable = p.genres.iter().all(|g| crate::filters::simkl_genre(kind, g).is_some());
    let a = about::of_simkl(p, next, browsable);
    Info { service: a.service, url: a.url, meta: a.meta, overview: a.overview, banner: a.banner, facts: a.facts, genres: a.genres, genre_key, trailer: a.trailer, standing, based_on: a.based_on }
}

/// A card for a title the page names. Whether Seerr has a request for it
/// isn't asked, as with AniList's cards.
fn linked(l: Linked, library: Option<&Library>) -> Title {
    let kind = l.anime_type.as_deref();
    let target = target_of(l.catalog, kind, &l.ids);
    let lead = l.relation.as_deref().map(|r| relation_name(&about::simkl_relation(r)));
    Title {
        id: Key::Simkl(l.catalog, l.id).id(),
        subtitle: dots([lead, l.year.map(|y| y.to_string()), Some(kind_name(l.catalog, kind))]),
        cover: l.poster_url(),
        title: l.title,
        target,
        offered: library.is_some(),
        requested: target.is_some_and(Target::held),
        hit: library.and_then(|lib| find(lib, target, &l.ids)),
    }
}

fn find(library: &Library, target: Option<Target>, ids: &Ids) -> Option<InLibrary> {
    library.find(target.map(Target::is_movie), ids)
}

// ----- What Seerr says -------------------------------------------------------------------

enum FromSeerr {
    Movie(MovieDetails),
    Tv(TvDetails),
}

impl FromSeerr {
    async fn read(c: &seerr::Client, t: Target, library: Option<jellyfin::Client>) -> Result<FromSeerr, seerr::Error> {
        Ok(if t.is_movie() { FromSeerr::Movie(c.movie_details(t.id()).await?) } else { FromSeerr::Tv(crate::lists::tv_with_library(c, t.id(), library, None).await?) })
    }

    fn standing(&self) -> (MediaStatus, bool) {
        match self {
            FromSeerr::Movie(m) => (m.status, m.requested),
            FromSeerr::Tv(t) => (t.status, t.requested),
        }
    }

    fn title(&self) -> &str {
        match self {
            FromSeerr::Movie(m) => &m.title,
            FromSeerr::Tv(t) => &t.name,
        }
    }

    fn poster(&self) -> Option<String> {
        let (FromSeerr::Movie(MovieDetails { poster_path, .. }) | FromSeerr::Tv(TvDetails { poster_path, .. })) = self;
        poster_path.as_deref().map(|p| seerr::poster_url(p, POSTER_W))
    }

    fn banner(&self) -> Option<String> {
        let (FromSeerr::Movie(MovieDetails { backdrop_path, .. }) | FromSeerr::Tv(TvDetails { backdrop_path, .. })) = self;
        backdrop_path.as_deref().map(|p| seerr::poster_url(p, BACKDROP_W))
    }

    fn ids(&self) -> Ids {
        match self {
            FromSeerr::Movie(m) => Ids { tmdb: Some(m.tmdb_id), imdb: m.imdb_id.clone(), ..Ids::default() },
            FromSeerr::Tv(t) => Ids { tmdb: Some(t.tmdb_id), tvdb: t.tvdb_id, ..Ids::default() },
        }
    }

    fn next(&self) -> Option<String> {
        match self {
            FromSeerr::Movie(_) => None,
            FromSeerr::Tv(t) => crate::extras::next_episode_text(t, kuragari_core::dates::today(), !crate::prefs::get().hide_spoilers),
        }
    }

    /// Simkl's page doesn't say it.
    fn based_on(&self) -> Option<BasedOn> {
        let (FromSeerr::Movie(MovieDetails { keywords, .. }) | FromSeerr::Tv(TvDetails { keywords, .. })) = self;
        BasedOn::of_keywords(keywords)
    }

    fn info(&self, url: String) -> Info {
        let (meta, text, rows) = match self {
            FromSeerr::Movie(m) => {
                let (length, score) = (minutes(m.runtime_minutes), stars(m.vote_average));
                (
                    dots([m.year.map(|y| y.to_string()), Some("Movie".into()), length, score.clone()]),
                    &m.overview,
                    facts([
                        ("Released", day(m.release_date.as_deref())),
                        ("Genres", Some(m.genres.join(", "))),
                        ("Score on TMDB", score),
                    ]),
                )
            }
            FromSeerr::Tv(t) => {
                let score = stars(t.vote_average);
                let seasons = t.number_of_seasons.filter(|n| *n > 0).map(|n| plural(n, "season"));
                let episodes = t.number_of_episodes.filter(|n| *n > 0).map(|n| plural(n, "episode"));
                (
                    dots([t.year.map(|y| y.to_string()), Some("Series".into()), seasons.clone(), score.clone()]),
                    &t.overview,
                    facts([
                        ("Network", Some(t.networks.iter().take(2).cloned().collect::<Vec<_>>().join(", "))),
                        ("First aired", day(t.first_air_date.as_deref())),
                        ("Next episode", self.next()),
                        ("Episodes", Some(dots([seasons, episodes]))),
                        ("Genres", Some(t.genres.join(", "))),
                        ("Score on TMDB", score),
                    ]),
                )
            }
        };
        Info { service: "Seerr", url, meta, overview: overview(text), banner: self.banner(), facts: rows, ..Default::default() }.based_on(Some(self))
    }
}

// ----- Loading -------------------------------------------------------------------------

/// What a click opens.
enum Opens {
    /// AniList has it: its page there, `None` when that is still kept, and for
    /// a title of Simkl's its entry and the line on the page (see
    /// [`crate::hop`]).
    AniList(u64, Option<Box<LoadedAnime>>, Option<((Catalog, u64), &'static str)>),
    Page(Box<Kept>),
}

/// The AniList entry of a title, its first season's for a show. `None` when
/// it isn't anime, or AniList isn't connected to show it.
async fn on_anilist(app: &AppRef, t: Target) -> Option<u64> {
    crate::tracking::anilist_client()?;
    let mapper = crate::tracking::anime_mapper(app).await?;
    kuragari_core::anime_match::on_anilist(&mapper, u32::try_from(t.tmdb).ok()?, t.is_movie())
}

/// The AniList page of a title; `None` as for [`on_anilist`], an error when
/// AniList doesn't answer.
async fn anilist_page_of(app: &AppRef, t: Target) -> Result<Option<Opens>, String> {
    match on_anilist(app, t).await {
        Some(id) => anilist_page(app, id).await.map(Some),
        None => Ok(None),
    }
}

async fn anilist_page(app: &AppRef, id: u64) -> Result<Opens, String> {
    let loaded = if crate::lists::anime_ready(id) { None } else { Some(Box::new(crate::lists::read_anime(app, id).await?)) };
    Ok(Opens::AniList(id, loaded, None))
}

/// With whether AniList was there to name an anime Simkl doesn't.
type FromSimkl = (TitlePage, Option<StatusLine>, bool);

/// A title's page on Simkl and where it stands on the user's lists.
async fn simkl_page(c: &simkl::Client, movie: bool, catalog: Catalog, id: u64) -> trackers::Result<FromSimkl> {
    let (page, standing) = tokio::join!(c.title_page(catalog, id), crate::tracking::simkl_standing(movie, catalog, id));
    let mut page = page?;
    let mut asked = true;
    if catalog == Catalog::Anime {
        match kuragari_core::my_list::on_anilist(crate::tracking::anilist_client().as_ref(), &page.ids).await {
            Ok(id) => page.ids.anilist = id,
            Err(e) => {
                log::warn!("couldn't ask AniList for an anime of Simkl's: {e}");
                note(&e);
                asked = false;
            }
        }
    }
    Ok((page, standing, asked))
}

/// Simkl's page for `t`; `None` when Simkl doesn't have it or isn't
/// connected, an error when it might.
async fn on_simkl(t: Target) -> trackers::Result<Option<FromSimkl>> {
    let Some(c) = crate::tracking::simkl_client() else { return Ok(None) };
    let kind = if t.is_movie() { LookupKind::Movie } else { LookupKind::Show };
    let Some((catalog, id)) = c.find_tmdb(kind, t.id()).await? else { return Ok(None) };
    match simkl_page(&c, t.is_movie(), catalog, id).await {
        Ok(p) => Ok(Some(p)),
        Err(trackers::Error::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

async fn on_seerr(t: Option<Target>, library: Option<jellyfin::Client>) -> Option<Result<FromSeerr, seerr::Error>> {
    let c = crate::requests::seerr_client()?;
    Some(FromSeerr::read(&c, t?, library).await)
}

fn simkl_error(e: &trackers::Error) -> String {
    match e {
        trackers::Error::NotFound(_) => "Simkl no longer has this title.".into(),
        e => kuragari_core::lists::tracker_error(kuragari_core::tracking::Service::Simkl, e, THIS_DEVICE),
    }
}

fn seerr_error(e: &seerr::Error) -> String {
    note(e);
    match e {
        e if e.is_away() => return server_away("Seerr", e.by_proxy(), THIS_DEVICE),
        seerr::Error::Unauthorized(_) | seerr::Error::InvalidApiKey => "Seerr rejected the API key. Reconnect it in Settings > Seerr.",
        _ => "Seerr couldn't find this title. Try again in a moment.",
    }
    .into()
}

async fn read(app: &AppRef, key: Key, anime: AnimeOn, stays: bool) -> Result<Opens, String> {
    match key {
        Key::Tmdb(t) => read_tmdb(app, t, anime, stays).await,
        Key::Simkl(catalog, id) => {
            let c = crate::tracking::simkl_client().ok_or("Connect Simkl in Settings > Tracking to see this page.")?;
            let (page, mut library) = tokio::join!(simkl_page(&c, catalog == Catalog::Movie, catalog, id), crate::lists::library(app));
            let page = page.map_err(|e| {
                log::warn!("simkl title page: {e}");
                simkl_error(&e)
            })?;
            // An anime has one page, AniList's. This one is for when that
            // doesn't answer, or anime is only on Simkl.
            let anilist = hop_of(&page.0).filter(|_| anime.on_anime_list() && crate::tracking::anilist_client().is_some());
            if let Some(hop) = anilist.filter(|_| !stays) {
                match noting(crate::hop::read_anilist(app, hop)).await {
                    (Ok((id, loaded, note)), _) => return Ok(Opens::AniList(id, loaded.map(Box::new), Some((hop.from, note)))),
                    (Err(e), _) => log::warn!("the AniList page of a title of Simkl's: {e}"),
                }
            }
            let target = target_of(page.0.catalog, page.0.anime_type.as_deref(), &page.0.ids);
            let (seerr, ()) = tokio::join!(on_seerr(target, app.jf()), tell_seasons(app, &page, &mut library));
            let mut kept = build(key, target, Some(page), seerr, library)?;
            // The next time it is opened AniList is asked again.
            kept.fresh &= anilist.is_none();
            Ok(Opens::Page(Box::new(kept)))
        }
    }
}

/// The page My list has for it: AniList's for `anime` that shows from there,
/// else Simkl's. Then the other service, then Seerr. One that doesn't answer
/// is passed over, and asked again next time.
///
/// `stays`: a page of it shows already and only gets what was missing, so
/// AniList's can't take its place.
async fn read_tmdb(app: &AppRef, t: Target, anime: AnimeOn, stays: bool) -> Result<Opens, String> {
    let mut refused = None;
    if anime.on_anime_list() {
        // AniList's page would take the place of the one that shows instead,
        // so it is only asked again by itself when none does.
        match noting(anilist_page_of(app, t)).await {
            (Ok(Some(page)), _) => return Ok(page),
            (Ok(None), _) => {}
            (Err(e), missed) => refused = Some((e, missed)),
        }
    }
    let (page, seerr, mut library) = tokio::join!(on_simkl(t), on_seerr(Some(t), app.jf()), crate::lists::library(app));
    let missed = page.is_err();
    let page = page.unwrap_or_else(|e| {
        log::warn!("simkl title page: {e}");
        note(&e);
        None
    });
    // AniList, when only Simkl knows the title for the anime it is, or Simkl
    // doesn't have it.
    let other = match &page {
        Some((p, ..)) if anime.on_anime_list() && refused.is_none() => anilist_entry(p),
        None if !anime.on_anime_list() => on_anilist(app, t).await,
        _ => None,
    };
    // Simkl's fills what shows; the next time it is opened it is AniList's.
    let put_off = stays && page.is_some() && other.is_some();
    if let Some(id) = other.filter(|_| !put_off) {
        match noting(anilist_page(app, id)).await {
            (Ok(page), _) => return Ok(page),
            (Err(e), missed) => refused = Some((e, missed)),
        }
    }
    if let Some(page) = &page {
        tell_seasons(app, page, &mut library).await;
    }
    let mut kept = build(Key::Tmdb(t), Some(t), page, seerr, library).map_err(|e| match &refused {
        Some((why, missed)) => {
            keep(*missed);
            why.clone()
        }
        None => e,
    })?;
    kept.fresh &= !missed && refused.is_none() && !put_off;
    Ok(Opens::Page(Box::new(kept)))
}

/// An anime's page is of one season, and so are the cards on it.
async fn tell_seasons(app: &AppRef, page: &FromSimkl, library: &mut Option<Library>) {
    if let Some(library) = library.as_mut().filter(|_| page.0.catalog == Catalog::Anime) {
        library.tell_seasons(app).await;
    }
}

/// The entry of a title of Simkl's on AniList, for an anime.
fn hop_of(p: &TitlePage) -> Option<ToAniList> {
    let movie = p.anime_type.as_deref() == Some("movie");
    (p.catalog == Catalog::Anime).then(|| crate::hop::to_anilist((p.catalog, p.id), movie, p.ids.anilist, p.episodes))?
}

/// As [`hop_of`]; `None` when AniList isn't connected to show it.
fn anilist_entry(p: &TitlePage) -> Option<u64> {
    crate::tracking::anilist_client()?;
    hop_of(p).map(|h| h.to)
}

/// Puts a page together. Seerr says whether the title can be requested, and
/// fills the page when Simkl doesn't.
fn build(
    key: Key,
    target: Option<Target>,
    page: Option<FromSimkl>,
    seerr: Option<Result<FromSeerr, seerr::Error>>,
    library: Option<Library>,
) -> Result<Kept, String> {
    let (seerr, failed) = match seerr {
        Some(Ok(s)) => (Some(s), None),
        Some(Err(e)) => {
            log::warn!("seerr title details: {e}");
            (None, Some(seerr_error(&e)))
        }
        None => (None, None),
    };
    // Simkl's page without where it stands there, or its score, isn't all of it.
    let whole = page.as_ref().is_none_or(|(_, standing, asked)| *asked && standing.as_ref().is_some_and(|s| s.score.is_some()));
    let anime = page.as_ref().is_some_and(|(p, ..)| p.catalog == Catalog::Anime);
    let fresh = library.as_ref().is_some_and(|l| l.is_complete(anime)) && failed.is_none() && whole;
    let mut ids = seerr.as_ref().map(FromSeerr::ids).unwrap_or_default();
    let hop = page.as_ref().and_then(|(p, ..)| hop_of(p));
    let year = page.as_ref().and_then(|(p, ..)| p.year?.try_into().ok());
    let movie = page.as_ref().is_some_and(|(p, ..)| p.catalog == Catalog::Movie || p.anime_type.as_deref() == Some("movie"));
    let (title, cover, info, mut related, more) = match (page, &seerr) {
        (Some((mut p, standing, _)), s) => {
            ids = Ids { tvdb: ids.tvdb.or(p.ids.tvdb), imdb: ids.imdb.or(p.ids.imdb.take()), tmdb: ids.tmdb.or(p.ids.tmdb), ..p.ids };
            let mut info = simkl_info(&p, standing, s.as_ref().and_then(FromSeerr::next)).based_on(s.as_ref());
            info.banner = info.banner.or_else(|| s.as_ref().and_then(FromSeerr::banner));
            let cover = p.poster_url().or_else(|| s.as_ref().and_then(FromSeerr::poster));
            (p.title, cover, info, p.relations, p.more)
        }
        (None, Some(s)) => {
            let url = target.zip(crate::requests::seerr_client()).map(|(t, c)| c.title_page(t.media, t.tmdb)).unwrap_or_default();
            (s.title().to_owned(), s.poster(), s.info(url), Vec::new(), Vec::new())
        }
        (None, None) => return Err(failed.unwrap_or_else(|| "Connect Simkl (Settings > Tracking) or Seerr (Settings > Seerr) to see this page.".into())),
    };
    let hit = library.as_ref().and_then(|l| match key {
        // Seerr and TMDB know a show as a whole.
        Key::Tmdb(_) => l.find_whole(target.map(Target::is_movie), &ids),
        Key::Simkl(..) => find(l, target, &ids),
    });
    let (offered, requested) = match &seerr {
        Some(s) => {
            let (status, asked) = s.standing();
            let media = if target.is_some_and(Target::is_movie) { MediaType::Movie } else { MediaType::Tv };
            let tmdb = target.map(Target::id).unwrap_or_default();
            (status != MediaStatus::Available, crate::discover::asked_for(status, asked, tmdb, media))
        }
        // Seerr didn't answer: a card of its own can still be requested, one
        // of Simkl's if the library was checked.
        None => (matches!(key, Key::Tmdb(_)) || library.is_some(), target.is_some_and(Target::held)),
    };
    let main = Title { id: key.id(), title, subtitle: String::new(), cover, target, offered, requested, hit };
    let on_seerr = seerr.as_ref().zip(target).map(|(s, t)| OnSeerr::new(s, t, main.season().is_some()));
    related.sort_by_key(|r| relation_rank(&about::simkl_relation(r.relation.as_deref().unwrap_or_default())));
    let cards = |from: Vec<Linked>, most: usize| from.into_iter().take(most).map(|l| linked(l, library.as_ref())).collect::<Vec<_>>();
    let (related, more) = (cards(related, usize::MAX), cards(more, MORE));
    Ok(Kept {
        at: Instant::now(),
        fresh,
        main,
        related,
        more,
        info,
        hop,
        on_seerr,
        planning: false,
        year,
        movie,
    })
}

// ----- Showing -------------------------------------------------------------------------

/// Add to Planning, for a title of Simkl's on no list.
fn plan_of(k: &Kept) -> &'static str {
    match &k.info.standing {
        _ if k.planning => "adding",
        Some(s) if s.service == "Simkl" && s.state == "none" && simkl_id(&s.entry).is_some() => "add",
        _ => "",
    }
}

fn request_of(k: &Kept, seerr: bool) -> &'static str {
    let movie = k.main.target.is_some_and(Target::is_movie);
    k.request(seerr, crate::requests::may_request(movie))
}

fn streams(k: &Kept) -> Vec<AnimeLink> {
    let link = |on: &OnSeerr, name: &String| AnimeLink { name: name.as_str().into(), url: on.watch_page.as_str().into() };
    k.on_seerr.iter().flat_map(|on| on.streams.iter().map(|name| link(on, name))).collect()
}

fn season_cards(k: &Kept) -> (Vec<Card>, Vec<CardData>) {
    k.seasons()
        .into_iter()
        .map(|(data, status)| (Card { status: status.into(), ..data.to_card() }, data))
        .unzip()
}

fn head(k: &Kept, seerr: bool) -> Anime {
    let (library_id, library_kind) = k.main.hit.as_ref().map(|h| (h.id.as_str(), h.kind)).unwrap_or_default();
    let mut a = Anime {
        id: k.main.id.as_str().into(),
        service: k.info.service.into(),
        request: request_of(k, seerr).into(),
        stand: k.on_seerr.as_ref().map(OnSeerr::stand).unwrap_or_default().into(),
        trailer: k.info.trailer.as_str().into(),
        url: k.info.url.as_str().into(),
        library_id: library_id.into(),
        library_kind: library_kind.into(),
        genres: model(k.info.genres.iter().map(|g| g.as_str().into()).collect()),
        genre_key: k.info.genre_key.into(),
        plan: plan_of(k).into(),
        streams: model(streams(k)),
        ..Default::default()
    };
    link(&mut a, k);
    a
}

fn cards(app: &AppRef, titles: &[Title], seerr: bool) -> (Vec<Card>, Vec<CardData>) {
    titles
        .iter()
        .map(|t| {
            let data = t.card_data();
            let mut card = data.to_card();
            card.status = t.status(seerr).into();
            if simkl_id(&t.id).is_some() {
                card.list_id = t.id.as_str().into();
                card.score = crate::lists::bubble("Simkl", crate::lists::simkl_score(app, &t.id)).into();
            }
            (card, data)
        })
        .unzip()
}

/// Fills the Details screen, already blanked for this page.
///
/// `again`: it is there and gets what was missing, in place.
fn render(app: &AppRef, w: &AppWindow, id: &str, again: bool) {
    let st = w.global::<AppState>();
    let seerr = st.get_seerr_enabled();
    let filled = with_kept(id, |k| {
        let mut d = st.get_details();
        d.kind = "title".into();
        d.title = k.main.title.as_str().into();
        d.meta = k.info.meta.as_str().into();
        d.overview = k.info.overview.as_str().into();
        st.set_details(d);
        st.set_anime(head(k, seerr));
        st.set_tracker_lines(model(k.info.standing.iter().map(crate::extras::tracker_row).collect()));
        st.set_facts(model(crate::extras::to_facts(k.info.facts.clone())));
        st.set_based_on(crate::extras::to_based_on(k.info.based_on.clone()));
        let (seasons, mut datas) = if seerr { season_cards(k) } else { Default::default() };
        let (related, images) = cards(app, &k.related, seerr);
        datas.extend(images);
        let (more, images) = cards(app, &k.more, seerr);
        datas.extend(images);
        st.set_collection_name("Related".into());
        if again {
            crate::lists::set_cards(&st.get_title_seasons(), seasons, |m| st.set_title_seasons(m));
            crate::lists::set_cards(&st.get_collection(), related, |m| st.set_collection(m));
            crate::lists::set_cards(&st.get_similar(), more, |m| st.set_similar(m));
        } else {
            st.set_title_seasons(model(seasons));
            st.set_collection(model(related));
            st.set_similar(model(more));
        }
        let faces = k.on_seerr.as_ref().map(|on| on.faces.clone()).unwrap_or_default();
        (datas, k.main.cover.clone(), k.info.banner.clone(), faces)
    });
    let Some((datas, cover, banner, faces)) = filled else { return };
    st.set_details_loading(false);
    // The ones that are there keep their photos.
    if !again || st.get_cast().row_count() != faces.len() {
        crate::extras::show_faces(app, w, id, faces);
    }
    load_details_image(app, id.to_owned(), cover, true);
    load_details_image(app, id.to_owned(), banner, false);
    load_card_images(app, &datas, models);
    let shown: Vec<String> = models(w).iter().flat_map(|m| m.iter()).map(|c| c.list_id.into()).collect();
    crate::lists::want_simkl_scores(app, shown.iter().map(String::as_str));
}

/// Opens the page of a title the library lacks, by its card's id: an
/// anime's on AniList (`al:<id>`), or one of these.
pub fn open(app: &AppRef, w: &AppWindow, id: &str) {
    if let Some(id) = crate::lists::anilist_id(id) {
        crate::lists::open_anime(app, w, id);
    } else if is_page(id) {
        app.push(w, Route::Title { id: id.to_owned() });
        let id = id.to_owned();
        crate::library::after_leaving(app, w, move |app, w| {
            start(app, w, &id);
            crate::library::note_opened(w);
        });
    }
}

/// Puts the link to an anime's entry on AniList in `a`.
fn link(a: &mut Anime, k: &Kept) {
    a.anilist_id = k.hop.map(|h| format!("al:{}", h.to)).unwrap_or_default().into();
    let hop = k.hop.filter(|_| crate::tracking::anilist_client().is_some());
    a.other = if hop.is_some() { crate::tracking::anime_service().name() } else { "" }.into();
    a.other_url = hop.map(|h| crate::lists::EntryId::AniList(h.to).url_on(crate::tracking::anime_service())).unwrap_or_default().into();
}

/// Shows or hides that link, after a service came or went.
pub(crate) fn show_link(w: &AppWindow) {
    let st = w.global::<AppState>();
    if let Some(id) = shown(w).filter(|_| !st.get_details_loading()) {
        let mut a = st.get_anime();
        if with_kept(&id, |k| link(&mut a, k)).is_some() {
            st.set_anime(a);
        }
    }
}

/// Add to Planning on the page on screen. False when it isn't one of
/// these, or doesn't offer it.
pub(crate) fn plan(app: &AppRef, w: &AppWindow, id: &str) -> bool {
    // The page left last is still in the details.
    let on_screen = w.global::<AppState>().get_screen() == crate::Screen::Details;
    let Some(page) = shown(w).filter(|p| on_screen && p == id) else { return false };
    let entry = with_kept(&page, |k| {
        let entry = k.info.standing.as_ref().map(|s| s.entry.clone()).filter(|_| plan_of(k) == "add")?;
        k.planning = true;
        Some((crate::lists::EntryId::parse(&entry)?, k.main.title.clone()))
    });
    let Some((entry, title)) = entry.flatten() else { return false };
    show_plan(w, &page);
    crate::lists::plan_simkl(app, entry, title, move |w| {
        with_kept(&page, |k| k.planning = false);
        show_plan(w, &page);
    });
    true
}

/// Whether the page on screen, of a title the library lacks, is a film's.
pub(crate) fn is_film(st: &AppState) -> bool {
    let id = st.get_details().id;
    match crate::lists::anilist_id(&id) {
        Some(anilist) => crate::lists::is_film(anilist),
        None => with_kept(&id, |k| k.movie || k.main.target.is_some_and(Target::is_movie)) == Some(true),
    }
}

/// Sets the button of `page`, if it is on screen.
fn show_plan(w: &AppWindow, page: &str) {
    if shown(w).as_deref() != Some(page) || w.global::<AppState>().get_details_loading() {
        return;
    }
    if let Some(plan) = with_kept(page, |k| plan_of(k)) {
        let st = w.global::<AppState>();
        let mut a = st.get_anime();
        a.plan = plan.into();
        st.set_anime(a);
    }
}

/// Loads the page of `id` on the Details screen (again, on Try again or
/// Back). A page opened a moment ago shows at once.
pub fn start(app: &AppRef, w: &AppWindow, id: &str) {
    let Some(key) = Key::parse(id) else { return };
    let generation = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let by_itself = again::begin(app, Part::Title);
    if !by_itself {
        crate::library::take_details(w, id);
        if with_kept(id, |k| k.fresh && k.at.elapsed() < TTL) == Some(true) {
            again::done(Part::Title);
            render(app, w, id, false);
            return;
        }
    }
    let sources = SOURCES.load(Ordering::SeqCst);
    let asked_at = Instant::now();
    let held = matches!(key, Key::Tmdb(t) if t.held());
    let anime = crate::lists::anime_on();
    let stays = by_itself && w.global::<AppState>().get_details_error().is_empty();
    let (app2, app3) = (app.clone(), app.clone());
    let id = id.to_owned();
    app.spawn(noting(async move { read(&app2, key, anime, stays).await }), move |w, (result, missed)| {
        // Another page opened since, here or on the server's side.
        if GEN.load(Ordering::SeqCst) != generation || shown(w).as_deref() != Some(&id) {
            return;
        }
        let page = id.clone();
        again::settle(&app3, Part::Title, missed, move |app, w| {
            if GEN.load(Ordering::SeqCst) == generation && shown(w).as_deref() == Some(&page) {
                start(app, w, &page);
            }
        });
        let st = w.global::<AppState>();
        // Something of it shows already.
        let there = by_itself && st.get_details_error().is_empty();
        match result {
            // The page that is being read stays.
            Ok(Opens::AniList(..)) if there => {}
            Ok(Opens::AniList(anilist, loaded, found)) => {
                let page = crate::lists::EntryId::AniList(anilist).card_id();
                match found {
                    Some((simkl, note)) => crate::hop::opened_as(page, simkl, note),
                    None => crate::hop::opened(&page),
                }
                // Left meanwhile, the page starts over when it is come back to.
                if app3.replace(w, &Route::Title { id }, Route::Anime { id: anilist }) {
                    match loaded {
                        Some(page) => crate::lists::show_anime(&app3, w, *page),
                        None => crate::lists::start_anime(&app3, w, anilist),
                    }
                }
            }
            // Simkl's page says more than Seerr's.
            Ok(Opens::Page(page)) if there && page.info.service != "Simkl" && with_kept(&id, |k| k.info.service == "Simkl") == Some(true) => {}
            Ok(Opens::Page(mut page)) => {
                crate::lists::show_details_error(&st, "");
                page.fresh &= SOURCES.load(Ordering::SeqCst) == sources;
                carry_over(&mut page, asked_at, held);
                store(*page);
                render(&app3, w, &id, there);
            }
            Err(e) if there => {
                log::info!("the rest of a title's page: {e}");
                late::page_failed(&app3, w, &said(&e, missed));
            }
            Err(e) => {
                st.set_details_loading(false);
                crate::lists::show_details_error(&st, &said(&e, missed));
            }
        }
    });
}

/// Reads the page `id` on Simkl for one that AniList didn't answer for. Once
/// it is there, `instead` puts it in that one's place, or says no when
/// another page is open by now. Without it, `failed` runs.
pub(crate) fn stand_in(
    app: &AppRef,
    id: String,
    instead: impl FnOnce(&AppWindow, &str) -> bool + Send + 'static,
    failed: impl FnOnce(&AppWindow) + Send + 'static,
) {
    let Some(key) = Key::parse(&id) else { return };
    let sources = SOURCES.load(Ordering::SeqCst);
    let asked_at = Instant::now();
    let (app2, app3) = (app.clone(), app.clone());
    // As one that stays: AniList was just asked.
    let read = async move { read(&app2, key, crate::lists::anime_on(), true).await };
    app.spawn(read, move |w, result| match result {
        Ok(Opens::Page(mut page)) => {
            if instead(w, &id) {
                GEN.fetch_add(1, Ordering::SeqCst);
                crate::library::take_details(w, &id);
                page.fresh &= SOURCES.load(Ordering::SeqCst) == sources;
                carry_over(&mut page, asked_at, false);
                store(*page);
                render(&app3, w, &id, false);
            }
        }
        Ok(Opens::AniList(..)) => failed(w),
        Err(e) => {
            log::info!("Simkl's page in place of AniList's: {e}");
            failed(w);
        }
    });
}

// ----- What changes meanwhile ------------------------------------------------------------

/// Where anime shows from changed, or a service came or went: pages are
/// read again when next opened.
pub fn expire() {
    SOURCES.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut pages) = PAGES.lock() {
        pages.iter_mut().for_each(|p| p.fresh = false);
    }
}

/// The list editor changed where a title of Simkl's stands: the pages kept
/// of it say so too.
pub(crate) fn standing_changed(w: &AppWindow, id: crate::lists::EntryId, line: &StatusLine) {
    if let Ok(mut pages) = PAGES.lock() {
        for s in pages.iter_mut().filter_map(|p| p.info.standing.as_mut()).filter(|s| id.is_card(&s.entry)) {
            *s = StatusLine { score: line.score.or(s.score), ..line.clone() };
        }
    }
    if let Some(page) = shown(w) {
        show_plan(w, &page);
    }
}

/// A title was given another score with the Rate button: the pages kept of
/// it say so too.
pub(crate) fn scored(simkl: u64, score: Option<u8>) {
    if let Ok(mut pages) = PAGES.lock() {
        set_score(pages.iter_mut().filter_map(|p| p.info.standing.as_mut()), simkl, score);
    }
}

fn set_score<'a>(standings: impl Iterator<Item = &'a mut StatusLine>, simkl: u64, score: Option<u8>) {
    for s in standings.filter(|s| simkl_id(&s.entry).is_some_and(|e| e.1 == simkl)) {
        s.score = Some(score);
    }
}

/// Asks Simkl again where a title stands, for the pages kept of it:
/// episodes can have moved it to another list.
pub(crate) fn ask_standing(app: &AppRef, id: crate::lists::EntryId) {
    let about = |s: &StatusLine| id.is_card(&s.entry);
    let card = PAGES.lock().ok().and_then(|p| p.iter().filter_map(|p| p.info.standing.as_ref()).find(|s| about(s)).map(|s| s.entry.clone()));
    let Some((catalog, simkl)) = card.as_deref().and_then(simkl_id) else { return };
    app.spawn(crate::tracking::simkl_standing(catalog == Catalog::Movie, catalog, simkl), move |w, line| {
        let Some(line) = line else { return };
        crate::everywhere::standing(w, id, &line);
    });
}

/// Signed out: another account may come next.
pub fn clear() {
    GEN.fetch_add(1, Ordering::SeqCst);
    again::done(Part::Title);
    if let Ok(mut p) = PAGES.lock() {
        p.clear();
    }
    if let Ok(mut r) = REQUESTS.lock() {
        r.clear();
    }
    seasons().clear();
}

/// The Request button of the page on screen or a card on it. False when
/// `id` isn't there, so the caller can look elsewhere.
pub fn request(app: &AppRef, w: &AppWindow, id: &str) -> bool {
    let Some(page) = shown(w) else { return false };
    if let Some(season) = id.strip_prefix(SEASON) {
        let Some(season) = season.split_once(':').and_then(|(_, n)| n.parse::<u32>().ok()) else { return true };
        let show = with_kept(&page, |k| {
            let free = k.on_seerr.iter().flat_map(|on| &on.seasons).any(|s| s.season_number == season && s.is_requestable());
            k.main.target.map(|t| (t.tmdb, k.main.title.clone(), free))
        });
        match show.flatten() {
            Some((.., true)) if !crate::requests::may_request(false) => app.toast("Your Seerr account can't request series", true),
            Some((tmdb, title, _)) => crate::requests::open_season(app, tmdb, title, season),
            None => {}
        }
        return true;
    }
    if id == page {
        let main = with_kept(&page, |k| Some((k.main.target?, k.main.title.clone(), k.main.requested, wish_for(k, &k.main)))).flatten();
        match main {
            Some((.., Some(wanted))) => crate::requests::open_entry(app, wanted, None, true),
            Some((t, title, asked, None)) => crate::requests::open_from_page(app, t.tmdb, t.media, title, asked),
            None => {}
        }
        return true;
    }
    let title = with_kept(&page, |k| each(k).find(|t| t.id == id && t.hit.is_none()).cloned()).flatten();
    let Some(title) = title else { return false };
    if let (Some(t), false) = (title.target, title.requested) {
        match with_kept(&page, |k| wish_for(k, &title)).flatten() {
            Some(wanted) => crate::requests::open_entry(app, wanted, None, false),
            None => crate::requests::open_request(app, t.tmdb, t.media, title.title, crate::requests::year_of(&title.subtitle), None),
        }
    }
    true
}

/// What Seerr is asked of `title`, a season of its show on the page `k`.
fn wish_for(k: &Kept, title: &Title) -> Option<Wanted> {
    let entry = title.season()?;
    let is_main = title.id == k.main.id;
    let of = seasons().get(&entry).map_or(Of::Unclear, |s| s.of);
    Some(Wanted {
        entry: Some(entry),
        anilist: k.hop.as_ref().filter(|_| is_main).map(|h| h.to),
        target: title.target.map_or(On::Search, |t| On::Tmdb { media_type: t.media, id: t.tmdb, of }),
        title: title.title.clone(),
        also: Vec::new(),
        year: k.year.filter(|_| is_main),
        movie: false,
    })
}

/// What Seerr is asked, to open the page `id` there.
pub(crate) fn wanted(id: &str) -> Option<Wanted> {
    let whole = |k: &Kept| Wanted {
        entry: None,
        anilist: None,
        target: k.main.target.map_or(On::Search, |t| On::Tmdb { media_type: t.media, id: t.tmdb, of: Of::Show }),
        title: k.main.title.clone(),
        also: Vec::new(),
        year: k.year,
        movie: k.movie,
    };
    with_kept(id, |k| wish_for(k, &k.main).filter(|_| !k.movie).unwrap_or_else(|| whole(k)))
}

fn each(k: &mut Kept) -> impl Iterator<Item = &mut Title> {
    std::iter::once(&mut k.main).chain(&mut k.related).chain(&mut k.more)
}

/// Brings what was requested here onto a page that just loaded: `since` is
/// when it was asked for, and `held` whether its own request was still
/// waiting to be sent then.
fn carry_over(page: &mut Kept, since: Instant, held: bool) {
    for t in each(page) {
        if let Some(entry) = t.season() {
            // What Seerr said is of the whole show.
            t.requested = season_requested(entry);
        }
    }
    let Ok(asked) = REQUESTS.lock() else { return };
    let known = |t: &Title| asked.iter().find(|a| Some(a.target) == t.target && t.season().is_none());
    // Seerr answered for the page itself, unless the request came later.
    if let Some(a) = known(&page.main).filter(|a| held || a.at >= since) {
        page.main.requested = a.requested;
        if let Some(on) = &mut page.on_seerr {
            for &(n, ask, _) in a.seasons.iter().filter(|(.., at)| held || *at >= since) {
                mark(&mut on.seasons, &[n], ask);
            }
        }
    }
    for t in page.related.iter_mut().chain(&mut page.more) {
        if let Some(a) = known(t) {
            t.requested = a.requested;
        }
    }
}

/// Mirrors a request's progress onto every page that has the title. `status`:
/// "missing" or "requested", and `on_its_way` of the latter. `seasons`: which
/// changed.
pub fn set_request_state(w: &AppWindow, tmdb: i32, media: &str, status: &'static str, on_its_way: bool, seasons_now: &Seasons) {
    if let Ok(mut asked) = REQUESTS.lock() {
        let target = Target { media: if media == "movie" { "movie" } else { "tv" }, tmdb };
        let at = Instant::now();
        let before = asked.iter().position(|a| a.target == target).map(|i| asked.remove(i));
        let mut seasons = before.map(|a| a.seasons).unwrap_or_default();
        match seasons_now {
            Seasons::These { seasons: which, undone, .. } => {
                seasons.retain(|(n, ..)| !which.contains(n));
                seasons.extend(which.iter().map(|&n| (n, Ask::now(!undone), at)));
            }
            Seasons::All(all) => seasons = all.iter().map(|s| (s.season_number, Ask::of(s), at)).collect(),
        }
        asked.push(Asked { target, requested: status != "missing", at, seasons });
    }
    if media != "movie" {
        // Also those whose page isn't kept, for when it opens again.
        for (entry, s) in seasons().iter_mut().filter(|(_, s)| s.tmdb == tmdb) {
            if let Some(status) = seasons_now.status(*entry, s.of, status) {
                s.requested = status != "missing";
            }
        }
    }
    if let Ok(mut pages) = PAGES.lock() {
        let about = |k: &&mut Kept| k.main.target.is_some_and(|t| t.tmdb == tmdb && t.media == media);
        for on in pages.iter_mut().filter(about).filter_map(|k| k.on_seerr.as_mut()) {
            on.on_its_way = on_its_way;
            on.set_seasons(seasons_now);
        }
        for t in pages.iter_mut().flat_map(each).filter(|t| t.target.is_some_and(|t| t.tmdb == tmdb && t.media == media)) {
            t.requested = t.season().map_or(status != "missing", season_requested);
        }
    }
    refresh_requests(w);
}

/// Sets the Request buttons on screen again, after a request or after Seerr
/// came or went.
pub fn refresh_requests(w: &AppWindow) {
    let st = w.global::<AppState>();
    let Some(id) = shown(w).filter(|_| !st.get_details_loading()) else { return };
    let seerr = st.get_seerr_enabled();
    let now = with_kept(&id, |k| {
        let (main, seasons) = (head(k, seerr), k.seasons());
        let seasons = seasons.into_iter().map(|(data, status)| (data.id, status));
        (main, seasons.chain(each(k).filter(|t| t.hit.is_none()).map(|t| (t.id.clone(), t.status(seerr)))).collect::<Vec<_>>())
    });
    let Some((main, cards)) = now else { return };
    let mut a = st.get_anime();
    (a.request, a.stand) = (main.request, main.stand);
    st.set_anime(a);
    for m in models(w) {
        for (id, status) in &cards {
            update_rows(&m, |c| c.id == id.as_str() && c.status != *status, |c| c.status = (*status).into());
        }
    }
}

#[cfg(test)]
mod in_parts;

#[cfg(test)]
mod tests {
    use super::*;

    fn target(media: &'static str, tmdb: i32) -> Target {
        Target { media, tmdb }
    }

    fn show(status: MediaStatus) -> TvDetails {
        TvDetails {
            tmdb_id: 95479,
            name: "Jujutsu Kaisen".into(),
            year: Some(2020),
            first_air_date: Some("2020-10-03".into()),
            overview: "A boy swallows\n\na talisman.".into(),
            number_of_seasons: Some(1),
            number_of_episodes: Some(24),
            vote_average: Some(8.55),
            status,
            ..Default::default()
        }
    }

    fn page() -> TitlePage {
        TitlePage {
            id: 1211265,
            catalog: Catalog::Anime,
            title: "Jujutsu Kaisen".into(),
            year: Some(2020),
            anime_type: Some("tv".into()),
            ids: Ids { tmdb: Some(95479), ..Ids::default() },
            poster: None,
            fanart: None,
            overview: String::new(),
            released: Some("2020-10-03".into()),
            last_aired: Some("2021-03-27".into()),
            status: Some("ended".into()),
            episodes: Some(24),
            runtime: Some(24),
            genres: vec!["Action".into(), "Fantasy".into()],
            network: None,
            studios: vec!["MAPPA".into()],
            director: None,
            certification: None,
            season: None,
            other_titles: Vec::new(),
            rating: Some((8.72, 1850)),
            trailer: Some("abc".into()),
            relations: Vec::new(),
            more: Vec::new(),
        }
    }

    fn link(id: u64, anime_type: &str, relation: Option<&str>) -> Linked {
        Linked {
            id,
            catalog: Catalog::Anime,
            title: format!("T{id}"),
            year: Some(2021),
            anime_type: Some(anime_type.into()),
            ids: Ids { tmdb: Some(id), ..Ids::default() },
            poster: None,
            relation: relation.map(str::to_owned),
        }
    }

    fn standing() -> StatusLine {
        StatusLine { service: "Simkl", state: "none", label: "Not on your list".into(), entry: String::new(), url: String::new(), scope: String::new(), score: Some(None), average: None, based_on: None }
    }

    fn built(page: Option<TitlePage>, seerr: Option<Result<FromSeerr, seerr::Error>>) -> Result<Kept, String> {
        let t = target("tv", 95479);
        build(Key::Tmdb(t), Some(t), page.map(|p| (p, Some(standing()), true)), seerr, Some(Library::complete()))
    }

    #[test]
    fn page_ids_go_there_and_back() {
        for key in [
            Key::Tmdb(target("movie", 438631)),
            Key::Tmdb(target("tv", 1)),
            Key::Simkl(Catalog::Movie, 5),
            Key::Simkl(Catalog::Tv, 6),
            Key::Simkl(Catalog::Anime, 1211265),
        ] {
            assert_eq!(Key::parse(&key.id()), Some(key));
        }
        // AniList's and Jellyfin's are other pages.
        for id in ["", "al:1", "sk:anime:", "sk:games:1", "sk:1", "movie:", "person:1", "0a1b2c3d4e5f60718293a4b5c6d7e8f9"] {
            assert!(!is_page(id), "{id}");
        }
    }

    #[test]
    fn what_can_be_requested() {
        let ids = Ids { tmdb: Some(7), ..Ids::default() };
        assert_eq!(target_of(Catalog::Movie, None, &ids), Some(target("movie", 7)));
        assert_eq!(target_of(Catalog::Anime, Some("movie"), &ids), Some(target("movie", 7)));
        assert_eq!(target_of(Catalog::Anime, Some("tv"), &ids), Some(target("tv", 7)));
        assert_eq!(target_of(Catalog::Anime, Some("ova"), &ids), None);
        assert_eq!(target_of(Catalog::Tv, None, &Ids::default()), None);
    }

    #[test]
    fn simkl_fills_the_page_and_seerr_says_what_was_requested() {
        let mut p = page();
        p.relations = vec![link(1, "special", Some("side story")), link(2, "tv", Some("sequel"))];
        p.more = (10..50).map(|i| link(i, "tv", None)).collect();
        let k = built(Some(p), Some(Ok(FromSeerr::Tv(show(MediaStatus::Pending))))).unwrap();
        assert_eq!((k.info.service, k.info.url.as_str()), ("Simkl", "https://simkl.com/anime/1211265"));
        assert_eq!(k.info.meta, "2020 · TV · 24 episodes · ★ 8.7");
        assert_eq!(k.info.trailer, "https://www.youtube.com/watch?v=abc");
        let fact = |l: &str| k.info.facts.iter().find(|f| f.0 == l).map(|f| f.1.as_str());
        assert_eq!(fact("Aired"), Some("3 Oct 2020 to 27 Mar 2021"));
        assert_eq!(fact("Score on Simkl"), Some("★ 8.7 · 1,850 votes"));
        assert_eq!((fact("Director"), fact("Network")), (None, None));
        assert!(k.fresh);
        assert_eq!(k.main.status(true), "requested");
        // The story's own order; a special has nothing to request.
        let related: Vec<_> = k.related.iter().map(|t| (t.id.as_str(), t.subtitle.as_str(), t.status(true), t.status(false))).collect();
        assert_eq!(related, [("sk:anime:2", "Sequel · 2021 · TV", "missing", "absent"), ("sk:anime:1", "Side story · 2021 · Special", "absent", "absent")]);
        assert_eq!(k.more.len(), MORE);
    }

    #[test]
    fn seerr_fills_the_page_when_simkl_does_not() {
        let k = built(None, Some(Ok(FromSeerr::Tv(show(MediaStatus::Unknown))))).unwrap();
        assert_eq!((k.info.service, k.info.meta.as_str()), ("Seerr", "2020 · Series · 1 season · ★ 8.6"));
        assert_eq!(k.info.overview, "A boy swallows\na talisman.");
        assert_eq!(k.main.status(true), "missing");
        // Some seasons are there: the rest can still be asked for.
        let k = built(None, Some(Ok(FromSeerr::Tv(show(MediaStatus::PartiallyAvailable))))).unwrap();
        assert_eq!(k.main.status(true), "missing");
        // On a server this Jellyfin isn't: nothing to ask for or open.
        let k = built(None, Some(Ok(FromSeerr::Tv(show(MediaStatus::Available))))).unwrap();
        assert_eq!(k.main.status(true), "absent");
    }

    #[test]
    fn a_new_score_reaches_the_page_of_that_title() {
        let on = |id| StatusLine { entry: simkl_page_id(Catalog::Anime, id), ..standing() };
        let mut lines = [on(5), on(6), standing()];
        set_score(lines.iter_mut(), 5, Some(80));
        assert_eq!(lines.each_ref().map(|l| l.score), [Some(Some(80)), Some(None), Some(None)]);
        set_score(lines.iter_mut(), 5, None);
        assert_eq!(lines[0].score, Some(None), "taken back");
    }

    #[test]
    fn a_page_from_seerrs_cover_is_found_by_its_simkl_entry() {
        let entry = simkl_page_id(Catalog::Anime, 1211265);
        let mut p = page();
        p.ids.anilist = Some(113415);
        store(built(Some(p), None).unwrap());
        // The list editor asks with the entry it opens.
        assert_eq!(hop(&entry).map(|h| h.to), Some(113415));
        assert_eq!(hop("tv:95479").map(|h| h.to), Some(113415));
        assert_eq!(hop("sk:anime:1"), None);
        // Corrected since: the page read last knows.
        let mut p = page();
        p.ids.anilist = Some(7);
        let mut later = built(Some(p), None).unwrap();
        later.main.id = "tv:1".into();
        store(later);
        assert_eq!(hop(&entry).map(|h| h.to), Some(7));
        PAGES.lock().unwrap().retain(|p| !["tv:95479", "tv:1"].contains(&p.main.id.as_str()));
    }

    #[test]
    fn a_source_that_fails() {
        let down = || Some(Err(seerr::Error::InvalidApiKey));
        // Simkl's page still shows, and is read again next time.
        let k = built(Some(page()), down()).unwrap();
        assert_eq!((k.main.status(true), k.fresh), ("missing", false));
        // So is one that came without where it stands on Simkl.
        let t = target("tv", 95479);
        let k = build(Key::Tmdb(t), Some(t), Some((page(), None, true)), None, Some(Library::complete())).unwrap();
        assert!(!k.fresh);
        // Or without the user's score there.
        let unscored = StatusLine { score: None, ..standing() };
        let k = build(Key::Tmdb(t), Some(t), Some((page(), Some(unscored), true)), None, Some(Library::complete())).unwrap();
        assert!(!k.fresh);
        // Or when the seasons of anime couldn't be told apart.
        let k = build(Key::Tmdb(t), Some(t), Some((page(), Some(standing()), true)), None, Some(Library::default())).unwrap();
        assert!(!k.fresh);
        // Or when AniList couldn't be asked which anime it is.
        let k = build(Key::Tmdb(t), Some(t), Some((page(), Some(standing()), false)), None, Some(Library::complete())).unwrap();
        assert!(!k.fresh);
        assert!(built(None, down()).is_err_and(|e| e.contains("API key")));
        assert!(built(None, None).is_err());
    }

    /// Tests that fill `REQUESTS` take turns.
    static TURN: Mutex<()> = Mutex::new(());

    #[test]
    fn requests_made_here_reach_a_page_that_loads_later() {
        let _turn = TURN.lock();
        let started = Instant::now();
        let ask = |requested| {
            *REQUESTS.lock().unwrap() =
                [95479, 2].map(|tmdb| Asked { target: target("tv", tmdb), requested, at: started, seasons: Vec::new() }).to_vec();
        };
        let load = |since, held| {
            let mut p = page();
            p.relations = vec![link(2, "tv", Some("sequel")), link(3, "tv", Some("sequel"))];
            let mut k = built(Some(p), Some(Ok(FromSeerr::Tv(show(MediaStatus::Unknown))))).unwrap();
            carry_over(&mut k, since, held);
            (k.main.requested, k.related.iter().map(|t| t.requested).collect::<Vec<_>>())
        };
        ask(true);
        let later = started + Duration::from_secs(1);
        // Long sent: Seerr knows better about the page's own title. An anime
        // is a season, and only the show is known to be requested.
        assert_eq!(load(later, false), (false, vec![false, false]));
        seasons().insert(EntryId::Simkl(Catalog::Anime, 2), Season { tmdb: 1, of: Of::Season(2), requested: true });
        assert_eq!(load(later, false), (false, vec![true, false]));
        seasons().clear();
        // Still held when the page was asked for, or made since.
        assert!(load(later, true).0);
        assert!(load(started, false).0);
        // Undone.
        ask(false);
        assert_eq!(load(started, true), (false, vec![false, false]));
        REQUESTS.lock().unwrap().clear();
    }

    /// Seasons 1 and up, each requestable unless said otherwise.
    fn seasons_of(statuses: &[(MediaStatus, bool)]) -> TvDetails {
        let season = |(n, (status, requested)): (u32, &(MediaStatus, bool))| SeasonInfo {
            season_number: n,
            name: format!("Season {n}"),
            episode_count: 8,
            air_date: None,
            poster_path: None,
            status: *status,
            status_4k: MediaStatus::Unknown,
            requested: *requested,
            failed: false,
        };
        TvDetails { seasons: (0..).zip(statuses).map(season).collect(), ..show(MediaStatus::Unknown) }
    }

    fn of_show(statuses: &[(MediaStatus, bool)]) -> Kept {
        built(None, Some(Ok(FromSeerr::Tv(seasons_of(statuses))))).unwrap()
    }

    #[test]
    fn the_main_button_goes_by_the_seasons() {
        use MediaStatus::*;
        let free = (Unknown, false);
        // Specials don't count: the first is season 0.
        let on = |s: &[(MediaStatus, bool)]| of_show(&[&[free], s].concat());
        let request = |s: &[(MediaStatus, bool)]| on(s).request(true, true);
        assert_eq!(request(&[free, free]), "missing");
        assert_eq!(request(&[(Unknown, true), free]), "more");
        assert_eq!(request(&[(Available, false), free]), "more");
        assert_eq!(request(&[(Unknown, true), (Pending, false)]), "requested");
        // Without Seerr, or when the account can't request it.
        assert_eq!(on(&[free]).request(false, true), "absent");
        assert_eq!(on(&[free]).request(true, false), "refused");
        assert_eq!(on(&[(Unknown, true)]).request(true, false), "requested");
        // The rest can be requested next to "Season 1 requested".
        let k = on(&[(Unknown, true), free]);
        assert_eq!(k.on_seerr.as_ref().unwrap().stand(), "Season 1 requested");
        assert_eq!(on(&[(Available, false), free]).on_seerr.unwrap().stand(), "Partly in library");
        let cards: Vec<_> = k.seasons().into_iter().map(|(c, status)| (c.id, status)).collect();
        assert_eq!(cards, [("season:95479:1".to_owned(), "requested"), ("season:95479:2".to_owned(), "missing")]);
    }

    #[test]
    fn a_season_whose_request_failed_says_so() {
        let free = (MediaStatus::Unknown, false);
        let mut show = seasons_of(&[free, (MediaStatus::Unknown, true), free]);
        show.seasons[1].failed = true;
        let mut k = built(None, Some(Ok(FromSeerr::Tv(show)))).unwrap();
        assert_eq!((k.request(true, true), k.seasons()[0].1), ("more", "failed"));
        let on = k.on_seerr.as_mut().unwrap();
        assert_eq!(on.stand(), "Season 1 failed");
        // Sent again.
        on.set_seasons(&Seasons::These { seasons: &[1], from: None, undone: false });
        assert_eq!(on.stand(), "Season 1 requested");
    }

    #[test]
    fn a_request_and_its_undo_reach_the_seasons() {
        let free = (MediaStatus::Unknown, false);
        let mut k = of_show(&[free, free, free]);
        let mut set = |undone| {
            k.on_seerr.as_mut().unwrap().set_seasons(&Seasons::These { seasons: &[2], from: None, undone });
            k.request(true, true)
        };
        assert_eq!((set(false), set(true)), ("more", "missing"));
        let all = seasons_of(&[free, (MediaStatus::Processing, false), (MediaStatus::Unknown, true)]).seasons;
        let on = k.on_seerr.as_mut().unwrap();
        on.set_seasons(&Seasons::All(&all));
        on.on_its_way = true;
        assert_eq!(k.request(true, true), "on-its-way");
    }

    #[test]
    fn a_request_sent_while_the_page_loads_reaches_its_seasons() {
        let _turn = TURN.lock();
        let free = (MediaStatus::Unknown, false);
        let started = Instant::now();
        let mut k = of_show(&[free, free, free]);
        *REQUESTS.lock().unwrap() = vec![Asked { target: target("tv", 95479), requested: true, at: started, seasons: vec![(1, Ask::now(true), started)] }];
        carry_over(&mut k, started + Duration::from_secs(1), false);
        assert_eq!(k.request(true, true), "missing", "Seerr answered after it");
        carry_over(&mut k, started, false);
        assert_eq!(k.request(true, true), "more");
        assert_eq!(k.on_seerr.as_ref().unwrap().stand(), "Season 1 requested");
        REQUESTS.lock().unwrap()[0].seasons[0].1.failed = true;
        carry_over(&mut k, started, false);
        assert_eq!(k.on_seerr.unwrap().stand(), "Season 1 failed", "all of Seerr's seasons came meanwhile");
        REQUESTS.lock().unwrap().clear();
    }

    #[test]
    fn the_country_of_a_locale() {
        for (locale, country) in [("de-DE", "DE"), ("en_us.UTF-8", "US"), ("zh-Hant-TW", "TW"), ("ca-ES-valencia", "ES"), ("de", ""), ("C.UTF-8", ""), ("es-419", ""), ("", "")] {
            assert_eq!(country_of(locale), country, "{locale}");
        }
    }
}
