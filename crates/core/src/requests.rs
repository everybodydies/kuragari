//! Seerr: what a search shows, where a title stands, what can be requested
//! and in which quality, and the requests on their way.
//!
//! The network calls take the caller's `seerr::Client`; the rest is plain
//! data the app keeps where it likes. Titles are told apart by TMDB id and
//! `"movie"` or `"tv"`: a movie and a show may share a number.


use std::collections::HashSet;
use std::time::Duration;

use seerr::{
    Client, Error, MediaStatus, MediaType, Quality, QualityChoices, SearchResult, SeasonInfo, Seasons, Status, TvDetails, User,
};

use crate::address::without_login;
use crate::away::{label, server_away};
use crate::lists::{LibHit, LibraryIndex, Target, Wish, library_for_search, plain_name, seasons_there};
use crate::title_search::fold;

/// Shorter searches aren't sent to Seerr.
pub const MIN_QUERY_CHARS: usize = 2;
/// Posters in search results and on cards, about 2x their size on screen.
pub const POSTER_WIDTH: u32 = 342;

pub fn media_type_str(t: MediaType) -> &'static str {
    match t {
        MediaType::Movie => "movie",
        MediaType::Tv => "tv",
    }
}

/// `"movie:550"` or `"tv:1399"`, the id of a card for a title the library
/// lacks, as media type and TMDB id.
pub fn parse_id(id: &str) -> Option<(&'static str, i32)> {
    let (media, tmdb) = id.split_once(':')?;
    let media = match media {
        "movie" => "movie",
        "tv" => "tv",
        _ => return None,
    };
    Some((media, tmdb.parse().ok()?))
}

// ----- Connection ----------------------------------------------------------

/// Status, then the API key: what connecting checks.
pub async fn check(c: &Client) -> Result<(Status, User), Error> {
    let status = c.status().await?;
    let user = c.me().await?;
    Ok((status, user))
}

/// What a failed [`check`] means for a connection that was saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreFailure {
    /// The key was rejected: turn Seerr off and show the error.
    Rejected,
    /// Probably temporary: keep the saved connection, with this label.
    KeepSaved(String),
}

pub fn restore_failure(e: &Error) -> RestoreFailure {
    match e {
        Error::Unauthorized(_) | Error::Forbidden(_) | Error::InvalidApiKey => RestoreFailure::Rejected,
        e if e.is_away() => RestoreFailure::KeepSaved(label("Seerr")),
        other => RestoreFailure::KeepSaved(format!("Saved ({other})")),
    }
}

/// "Connected to host as user · Seerr 2.1.0", plus a note if the user
/// can't request everything.
pub fn connected_label(base_url: &str, user: &User, version: &str) -> String {
    let mut label = format!("Connected to {} as {}", host_of(&without_login(base_url)), user.display_name);
    if !version.is_empty() {
        label.push_str(&format!(" · Seerr {version}"));
    }
    match (user.can_request_movies(), user.can_request_tv()) {
        (true, true) => {}
        (false, false) => label.push_str(" · This user can't make requests"),
        (true, false) => label.push_str(" · This user can't request series"),
        (false, true) => label.push_str(" · This user can't request movies"),
    }
    label
}

/// `https://host:5055/seerr` -> `host:5055`.
fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split('/').next().unwrap_or(rest);
    if host.is_empty() { url } else { host }
}

// ----- Requests on their way -----------------------------------------------

/// Requests made but not in Seerr yet: their Undo offer is still up, or
/// they are being sent. Lists that load meanwhile still show them as
/// requested, and the same request can't go out twice.
#[derive(Debug, Default)]
pub struct Held {
    on_their_way: Vec<HeldRequest>,
}

#[derive(Debug)]
struct HeldRequest {
    tmdb_id: i32,
    media_type: &'static str,
    /// Of a show, those it is for.
    seasons: Vec<u32>,
    /// The Undo offer ended: it is on its way to Seerr.
    sending: bool,
    /// The app's number for its Undo offer (0 until it is shown), so only
    /// that offer is ended for it.
    offer: u64,
}

impl Held {
    pub const fn new() -> Self {
        Held { on_their_way: Vec::new() }
    }

    /// None is on its way to Seerr.
    pub fn is_empty(&self) -> bool {
        self.on_their_way.is_empty()
    }

    fn find(&self, tmdb_id: i32, media_type: &str) -> Option<&HeldRequest> {
        self.on_their_way.iter().find(|h| h.tmdb_id == tmdb_id && h.media_type == media_type)
    }

    fn find_mut(&mut self, tmdb_id: i32, media_type: &str) -> Option<&mut HeldRequest> {
        self.on_their_way.iter_mut().find(|h| h.tmdb_id == tmdb_id && h.media_type == media_type)
    }

    /// `None` when the title has no held request, else whether it is being
    /// sent.
    pub fn sending(&self, tmdb_id: i32, media_type: &str) -> Option<bool> {
        self.find(tmdb_id, media_type).map(|h| h.sending)
    }

    /// Requested here, though Seerr may not know it yet.
    pub fn has(&self, tmdb_id: u64, media_type: MediaType) -> bool {
        i32::try_from(tmdb_id).is_ok_and(|id| self.shows_requested(id, media_type_str(media_type)))
    }

    /// As [`Held::has`], by the ids the requests use.
    pub fn shows_requested(&self, tmdb_id: i32, media_type: &str) -> bool {
        self.find(tmdb_id, media_type).is_some()
    }

    /// The seasons of a show that are requested here.
    pub fn seasons(&self, tmdb_id: i32) -> &[u32] {
        self.find(tmdb_id, "tv").map_or(&[], |h| &h.seasons)
    }

    /// Whether what a list has as `target` is requested here: a season only
    /// when the request is for it too.
    pub fn asks_for(&self, target: &Target) -> bool {
        let Target::Tmdb { media_type, id, of } = target else { return false };
        self.find(*id, media_type).is_some_and(|h| h.media_type == "movie" || of.is_in(&h.seasons))
    }

    /// Holds a request, or marks a held one as being sent or not.
    pub fn hold(&mut self, req: &Request, sending: bool) {
        let (tmdb_id, media_type) = (req.tmdb_id, req.media_type());
        let seasons = req.seasons.clone().unwrap_or_default();
        match self.find_mut(tmdb_id, media_type) {
            Some(h) => (h.sending, h.seasons) = (sending, seasons),
            None => self.on_their_way.push(HeldRequest { tmdb_id, media_type, seasons, sending, offer: 0 }),
        }
    }

    /// Seerr answered it, or it was undone.
    pub fn release(&mut self, tmdb_id: i32, media_type: &str) {
        self.on_their_way.retain(|h| h.tmdb_id != tmdb_id || h.media_type != media_type);
    }

    /// Records the Undo offer of a held request.
    pub fn set_offer(&mut self, tmdb_id: i32, media_type: &str, offer: u64) {
        if let Some(h) = self.find_mut(tmdb_id, media_type) {
            h.offer = offer;
        }
    }

    /// Marks a held request that isn't being sent yet as being sent. `Some`
    /// when there was one, with its Undo offer to end (0: none is up).
    pub fn send_now(&mut self, tmdb_id: i32, media_type: &str) -> Option<u64> {
        let h = self.find_mut(tmdb_id, media_type).filter(|h| !h.sending)?;
        h.sending = true;
        Some(h.offer)
    }

    /// The Undo offers that are still up.
    pub fn offers(&self) -> Vec<u64> {
        self.on_their_way.iter().filter(|h| !h.sending && h.offer > 0).map(|h| h.offer).collect()
    }
}

/// One request.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// The Seerr it was made for: it never goes to another one.
    pub base: String,
    pub tmdb_id: i32,
    pub title: String,
    /// `None` for a movie.
    pub seasons: Option<Vec<u32>>,
    /// `None`: Seerr's default.
    pub quality: Option<Quality>,
}

impl Request {
    pub fn media_type(&self) -> &'static str {
        if self.seasons.is_some() { "tv" } else { "movie" }
    }

    /// Asks `c` for it. The caller checks that `c` is the Seerr it was made
    /// for ([`Request::base`]).
    pub async fn send(&self, c: &Client) -> Result<(), Error> {
        let id = self.tmdb_id as u64;
        match &self.seasons {
            None => c.request_movie(id, self.quality).await,
            Some(seasons) => c.request_tv(id, Seasons::List(seasons.clone()), self.quality).await,
        }
        .map(|_| ())
    }
}

// ----- Where a title stands ------------------------------------------------

/// Where a title stands, as a code and its label. `"none"` means it can be
/// requested, and so can the missing seasons of a `"partial"` show.
pub fn status_of(status: MediaStatus, requested: bool) -> (&'static str, &'static str) {
    match status {
        MediaStatus::Available => ("available", "In library"),
        MediaStatus::PartiallyAvailable => ("partial", "Partly in library"),
        MediaStatus::Processing => ("processing", "On its way"),
        MediaStatus::Pending => REQUESTED,
        MediaStatus::Unknown | MediaStatus::Deleted if requested => REQUESTED,
        MediaStatus::Unknown | MediaStatus::Deleted => ("none", ""),
    }
}

/// [`status_of`] a title that was just requested.
pub const REQUESTED: (&str, &str) = ("pending", "Requested");

/// The status of a title's card, from the code [`status_of`] gives:
/// `"missing"` (it can be requested) or `"requested"`.
pub fn card_status(code: &str) -> &'static str {
    // A partly available show can still be requested (its missing seasons).
    if matches!(code, "none" | "partial") { "missing" } else { "requested" }
}

/// Already asked for (or on its way), from what Seerr says of a title.
/// Partly available shows stay requestable: the season picker shows which
/// seasons are missing.
pub fn asked_for(status: MediaStatus, requested: bool, tmdb_id: u64, media_type: MediaType, held: &Held) -> bool {
    (match status {
        MediaStatus::Pending | MediaStatus::Processing => true,
        MediaStatus::PartiallyAvailable | MediaStatus::Available => false,
        MediaStatus::Unknown | MediaStatus::Deleted => requested,
    })
    // Its Undo offer is still up: Seerr doesn't know it yet.
    || held.has(tmdb_id, media_type)
}

/// Where a title the library lacks stands, as its card's status:
/// `"on-its-way"`, `"requested"` or `"missing"`.
pub fn standing(r: &SearchResult, held: &Held) -> &'static str {
    match r.status {
        MediaStatus::Processing => "on-its-way",
        _ if asked_for(r.status, r.requested, r.tmdb_id, r.media_type, held) => "requested",
        _ => "missing",
    }
}

// ----- Search --------------------------------------------------------------

/// One search result.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchRow {
    pub tmdb_id: i32,
    pub media_type: &'static str,
    pub title: String,
    pub year: String,
    pub overview: String,
    pub poster_url: Option<String>,
    /// See [`status_of`].
    pub status: &'static str,
    pub status_label: &'static str,
    /// Its ids in the library, one for each copy.
    pub library_ids: Vec<String>,
}

/// What Seerr finds for `text`. A season or cour isn't there by its own name:
/// then also the show's, which is returned when only that found something.
pub async fn search(c: &Client, text: &str) -> Result<(Vec<SearchResult>, Option<String>), Error> {
    let mut results = c.search(text, 1).await?.results;
    let named = fold(text).split(' ').any(|w| matches!(w, "season" | "cour" | "part"));
    let Some(show) = plain_name(text).filter(|_| named || results.is_empty()) else { return Ok((results, None)) };
    let called = |r: &SearchResult| r.media_type == MediaType::Tv && fold(&r.title) == fold(&show);
    if results.iter().any(called) {
        return Ok((results, None));
    }
    let more = match c.search(&show, 1).await {
        Ok(page) => page.results,
        Err(e) if results.is_empty() => return Err(e),
        Err(e) => {
            log::warn!("seerr search for the show {show:?}: {e}");
            Vec::new()
        }
    };
    if results.is_empty() {
        let found = !more.is_empty();
        return Ok((more, found.then_some(show)));
    }
    results.extend(more.into_iter().filter(called));
    Ok((results, None))
}

/// Over what [`search`] found for the show `name` instead of for `text`.
pub fn instead_note(text: &str, name: &str) -> String {
    format!("Nothing on Seerr for “{}”. This is what it has for “{name}”.", text.trim())
}

/// What a search lists: of `movies` and `shows` those that are asked for.
/// `library`: what is on the server, where Seerr may be behind.
pub fn search_rows(results: &[SearchResult], movies: bool, shows: bool, library: Option<&LibraryIndex>, held: &Held) -> Vec<SearchRow> {
    results
        .iter()
        .filter(|r| match r.media_type {
            MediaType::Movie => movies,
            MediaType::Tv => shows,
        })
        .filter_map(|r| search_row(r, library, held))
        .collect()
}

impl SearchRow {
    /// Whether it shows only once asked for: there is nothing to request, and
    /// the library's own results have it. `shown`: their ids. A show with
    /// seasons to request always shows.
    pub fn is_hidden(&self, shown: &[impl AsRef<str>]) -> bool {
        self.status == "available" && self.library_ids.iter().any(|id| shown.iter().any(|s| s.as_ref() == id))
    }
}

/// "1 title hidden because it's in your library", empty for none. `shown`:
/// they show after all.
pub fn hidden_note(n: usize, shown: bool) -> String {
    match (n, shown) {
        (0, _) => String::new(),
        (1, false) => "1 title hidden because it's in your library".into(),
        (n, false) => format!("{n} titles hidden because they're in your library"),
        (1, true) => "1 title from your library".into(),
        (n, true) => format!("{n} titles from your library"),
    }
}

fn search_row(r: &SearchResult, library: Option<&LibraryIndex>, held: &Held) -> Option<SearchRow> {
    let tmdb_id = i32::try_from(r.tmdb_id).ok()?;
    let mut library_ids = library.map(|l| l.copies_of(r)).unwrap_or_default();
    library_ids.extend(r.jellyfin_id.clone().filter(|id| !library_ids.contains(id)));
    let is_there = library.is_some() && !library_ids.is_empty();
    let (status, status_label) = match status_of(r.status, r.requested) {
        _ if held.has(r.tmdb_id, r.media_type) => REQUESTED,
        // Seerr doesn't know of it. Which seasons there are, its page says.
        ("none", _) if is_there => (if r.media_type == MediaType::Movie { "available" } else { "partial" }, "In library"),
        known => known,
    };
    Some(SearchRow {
        tmdb_id,
        media_type: media_type_str(r.media_type),
        title: r.title.clone(),
        year: r.year.map(|y| y.to_string()).unwrap_or_default(),
        overview: r.overview.clone(),
        poster_url: r.poster_path.as_deref().filter(|p| !p.trim().is_empty()).map(|p| seerr::poster_url(p, POSTER_WIDTH)),
        status,
        status_label,
        library_ids,
    })
}

/// `name` as Seerr has it, or `title` if it has none.
pub fn seerr_name(name: &str, title: String) -> String {
    let name = name.trim();
    if name.is_empty() { title } else { name.to_string() }
}

// ----- Seasons to request --------------------------------------------------

/// How long a show on Seerr waits for the library to say what it has of it.
const LIBRARY_WAIT: Duration = Duration::from_secs(8);

/// A show on Seerr, with the seasons that `library` has as there, also when
/// Seerr hasn't found them yet: nobody is to request what they have.
/// `series`: its id in the library, where that is known. `favourite`: see
/// [`crate::lists::library_index`].
pub async fn tv_with_library(
    seerr: &Client,
    tmdb: u64,
    library: Option<jellyfin::Client>,
    series: Option<String>,
    favourite: impl Fn(&LibHit) -> bool + Send + 'static,
) -> Result<TvDetails, Error> {
    let mut tv = seerr.tv_details(tmdb).await?;
    if let Some(library) = library.filter(|_| !tv.requestable_seasons().is_empty()) {
        let read = seasons_in(&library, tmdb, series, favourite);
        match tokio::time::timeout(LIBRARY_WAIT, read).await {
            Ok(seasons) => mark_there(&mut tv, &seasons),
            Err(_) => log::info!("the library didn't say in time which seasons of {tmdb} it has"),
        }
    }
    Ok(tv)
}

/// The seasons of a show in the library, in any copy of it.
async fn seasons_in(library: &jellyfin::Client, tmdb: u64, series: Option<String>, favourite: impl Fn(&LibHit) -> bool + Send + 'static) -> HashSet<u32> {
    let mut ids = library_for_search(library.clone(), favourite).await.map(|index| index.ids_of_show(tmdb)).unwrap_or_default();
    ids.extend(series.filter(|id| !ids.contains(id)).into_iter().collect::<Vec<_>>());
    let mut seasons = HashSet::new();
    for id in ids {
        match seasons_there(library, id).await {
            Ok(there) => seasons.extend(there),
            Err(e) => log::warn!("seasons of a show on Seerr: {e}"),
        }
    }
    seasons
}

/// Seerr goes by the number too when it looks for a season in the library, and
/// takes no request either for one that is there in part.
fn mark_there(tv: &mut TvDetails, library: &HashSet<u32>) {
    let mut any = false;
    for s in tv.seasons.iter_mut().filter(|s| s.season_number > 0 && s.is_requestable() && library.contains(&s.season_number)) {
        s.status = MediaStatus::Available;
        any = true;
    }
    if any && matches!(tv.status, MediaStatus::Unknown | MediaStatus::Deleted | MediaStatus::PartiallyAvailable) {
        let all = tv.seasons.iter().filter(|s| s.season_number > 0).all(|s| s.status == MediaStatus::Available);
        tv.status = if all { MediaStatus::Available } else { MediaStatus::PartiallyAvailable };
    }
}

/// The button on a show's page that asks for its `n` missing seasons, empty
/// when there are none.
pub fn missing_label(n: usize) -> String {
    match n {
        0 => String::new(),
        1 => "Request 1 missing season".into(),
        n => format!("Request {n} missing seasons"),
    }
}

/// A season in the request sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeasonRow {
    pub number: i32,
    pub name: String,
    /// "10 episodes · 2011"
    pub detail: String,
    /// Why it can't be requested, empty when it can.
    pub status_label: &'static str,
    pub requestable: bool,
    pub selected: bool,
}

/// The seasons a request can be for (no specials), with those ticked that
/// Settings says to start with: `which` is 0 for all, 1 for the first
/// missing one, 2 for the newest, anything else for none. `today` is
/// `YYYY-MM-DD`.
pub fn season_rows(seasons: &[SeasonInfo], which: u8, today: &str) -> Vec<SeasonRow> {
    let mut rows: Vec<SeasonRow> = seasons.iter().filter(|s| s.season_number > 0).filter_map(season_row).collect();
    tick_at_first(&mut rows, seasons, which, today);
    rows
}

/// The rows of [`season_rows`] for an entry of AniList's or Simkl's, and what
/// to say about its season. Only that season is ticked, and none when it isn't
/// there or isn't certain. `wish` is `None` where nothing is known of it.
pub fn season_rows_for(seasons: &[SeasonInfo], which: u8, today: &str, wish: Option<&Wish>) -> (Vec<SeasonRow>, String) {
    let mut rows = season_rows(seasons, which, today);
    let Some(wish) = wish.filter(|w| **w != Wish::First) else { return (rows, String::new()) };
    let own = match wish {
        Wish::Season { number, .. } => i32::try_from(*number).ok(),
        Wish::First | Wish::NotYet(_) | Wish::Unclear => None,
    };
    for r in &mut rows {
        r.selected = r.requestable && own == Some(r.number);
    }
    let any = rows.iter().any(|r| r.requestable);
    let row = rows.iter().find(|r| own == Some(r.number));
    let stands = |r: &SeasonRow| match r.status_label {
        "In library" => "in your library",
        "Partly in library" => "partly in your library",
        "On its way" => "on its way",
        _ => "requested",
    };
    let note = match (wish, row) {
        (Wish::First, _) => String::new(),
        (Wish::NotYet(what), _) => format!("{what} isn't on Seerr yet."),
        (Wish::Unclear, _) if any => "It isn't certain which season this is, so none is ticked.".into(),
        (Wish::Unclear, _) => "It isn't certain which season this is. Every season on Seerr is requested or in your library.".into(),
        (Wish::Season { number, .. }, None) => format!("Season {number} isn't on Seerr yet."),
        (Wish::Season { part: None, .. }, Some(r)) if r.requestable => String::new(),
        (Wish::Season { part: None, .. }, Some(r)) => format!("{} is already {}.", r.name, stands(r)),
        (Wish::Season { part: Some(part), .. }, Some(r)) if r.requestable => {
            format!("{part} belongs to {} on Seerr, which can only be requested as a whole.", r.name)
        }
        (Wish::Season { part: Some(part), there, .. }, Some(r)) => {
            let episodes = match there {
                Some(true) => " Its episodes are there.",
                Some(false) => " Its episodes aren't in your library yet.",
                None => "",
            };
            format!("{part} belongs to {} on Seerr, which is already {}.{episodes}", r.name, stands(r))
        }
    };
    (rows, note)
}

/// Ticks the seasons to start with, of those that can be requested. The
/// first missing and the newest pass over seasons that haven't started,
/// while there are others.
fn tick_at_first(rows: &mut [SeasonRow], seasons: &[SeasonInfo], which: u8, today: &str) {
    let started = |r: &SeasonRow| {
        seasons.iter().any(|s| {
            i32::try_from(s.season_number) == Ok(r.number)
                && s.episode_count > 0
                && s.air_date.as_deref().is_some_and(|d| d <= today)
        })
    };
    let live = || rows.iter().filter(|r| r.requestable);
    let one = match which {
        1 => live().find(|r| started(r)).or_else(|| live().next()),
        2 => live().rfind(|r| started(r)).or_else(|| live().next_back()),
        _ => None,
    }
    .map(|r| r.number);
    for r in rows {
        r.selected = r.requestable && (which == 0 || one == Some(r.number));
    }
}

/// "10 episodes", empty for none.
pub(crate) fn episodes_text(n: u32) -> String {
    match n {
        0 => String::new(),
        1 => "1 episode".into(),
        n => format!("{} episodes", crate::lists::about::thousands(n)),
    }
}

fn season_row(s: &SeasonInfo) -> Option<SeasonRow> {
    let number = i32::try_from(s.season_number).ok()?;
    let name = if s.name.trim().is_empty() { format!("Season {}", s.season_number) } else { s.name.clone() };
    let mut detail = episodes_text(s.episode_count);
    if let Some(year) = s.air_date.as_deref().and_then(|d| d.get(..4)).filter(|y| y.chars().all(|c| c.is_ascii_digit())) {
        if !detail.is_empty() {
            detail.push_str(" · ");
        }
        detail.push_str(year);
    }
    let requestable = s.is_requestable();
    let status_label = if requestable {
        ""
    } else {
        match s.status {
            MediaStatus::Available => "In library",
            MediaStatus::PartiallyAvailable => "Partly in library",
            MediaStatus::Processing => "On its way",
            _ if s.failed => "Failed",
            _ => "Requested",
        }
    };
    Some(SeasonRow { number, name, detail, status_label, requestable, selected: requestable })
}

// ----- Quality -------------------------------------------------------------

/// The quality profiles of one media type. `None`: not loaded.
/// `Some(None)`: Seerr has no server for these.
pub type Loaded = Option<Option<QualityChoices>>;

/// The quality profiles last loaded, for movies and shows, so the request
/// sheet opens with them. To be forgotten when the connection changes.
#[derive(Debug, Default)]
pub struct Qualities {
    movie: Loaded,
    tv: Loaded,
}

impl Qualities {
    pub const fn new() -> Self {
        Qualities { movie: None, tv: None }
    }

    pub fn get(&self, media_type: MediaType) -> &Loaded {
        match media_type {
            MediaType::Movie => &self.movie,
            MediaType::Tv => &self.tv,
        }
    }

    /// Keeps `choices`. `true` when they are another server's than before:
    /// the same number then means another quality, so a pick no longer holds.
    pub fn set(&mut self, media_type: MediaType, choices: Option<QualityChoices>) -> bool {
        let server = |l: &Loaded| l.as_ref().and_then(|c| c.as_ref()).map(|c| c.server_id);
        let new = Some(choices);
        let moved = server(self.get(media_type)) != server(&new);
        match media_type {
            MediaType::Movie => self.movie = new,
            MediaType::Tv => self.tv = new,
        }
        moved
    }

    /// Whether there may be a quality to pick for a movie. Not when Seerr is
    /// known to have only one.
    pub fn movie_has_choice(&self) -> bool {
        match &self.movie {
            Some(Some(q)) => q.profiles.len() > 1,
            Some(None) => false,
            None => true,
        }
    }

    /// Name of a picked quality, while its server's profiles are loaded.
    pub fn name(&self, media_type: MediaType, quality: Quality) -> Option<&str> {
        let q = self.get(media_type).as_ref()?.as_ref().filter(|q| q.server_id == quality.server_id)?;
        q.profiles.iter().find(|p| p.id == quality.profile_id).map(|p| p.name.as_str())
    }

    /// The quality that [`QualityOption::value`] stands for, `None` for
    /// Seerr's default.
    pub fn picked(&self, media_type: MediaType, value: i32) -> Option<Quality> {
        let profile_id = u64::try_from(value).ok().filter(|id| *id > 0)?;
        let server_id = self.get(media_type).as_ref()?.as_ref()?.server_id;
        Some(Quality { server_id, profile_id })
    }
}

/// A choice in the request sheet's quality row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QualityOption {
    pub label: String,
    /// The profile's number, 0 for Seerr's default.
    pub value: i32,
}

/// The title a quality is picked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QualityFor {
    pub media_type: MediaType,
    /// Its default quality is the anime one.
    pub anime: bool,
    /// Seerr has seen the show in Sonarr, which keeps the quality it has there.
    pub in_sonarr: bool,
    /// The quality profiles didn't load.
    pub failed: bool,
}

/// The quality row's choices and the line under its title. With one choice
/// there is nothing to pick, and the row only says which one it is.
pub fn quality_options(loaded: &Loaded, title: QualityFor) -> (Vec<QualityOption>, String) {
    let default = QualityOption { label: "Seerr's default".into(), value: 0 };
    match loaded {
        None if title.failed => (vec![default], "Couldn't load the choices, so Seerr picks its default.".into()),
        None => (vec![default], "Loading the choices…".into()),
        Some(Some(q)) if q.profiles.len() > 1 => {
            let note = if title.in_sonarr {
                // Not certain: Seerr doesn't notice when a show with
                // episodes on the server is taken out of Sonarr.
                "If Sonarr still has this series, it keeps its quality.".into()
            } else {
                q.default_name(title.anime).map(|n| format!("Usually {n}.")).unwrap_or_default()
            };
            let picks = q
                .profiles
                .iter()
                .filter_map(|p| Some(QualityOption { label: p.name.clone(), value: i32::try_from(p.id).ok()? }));
            (std::iter::once(default).chain(picks).collect(), note)
        }
        // Asked for by default, so also with a server that has another one now.
        Some(Some(QualityChoices { profiles, .. })) if profiles.len() == 1 => {
            (vec![QualityOption { label: profiles[0].name.clone(), ..default }], String::new())
        }
        _ => (vec![default], String::new()),
    }
}

// ----- What went wrong -----------------------------------------------------

/// What went wrong, to end a sentence with.
pub fn problem(e: &Error) -> String {
    match e {
        e if e.is_away() => "it can't be reached".into(),
        Error::Unauthorized(_) | Error::InvalidApiKey => "Seerr rejected the API key. Reconnect in Settings".into(),
        Error::Api { status, .. } if *status >= 500 => format!("the server is having problems (HTTP {status})"),
        // Seerr's own words are a sentence already.
        other => other.to_string().trim_end_matches('.').into(),
    }
}

/// A failed season load, as one sentence in the sheet. `can_search`: the
/// sheet offers Search.
pub fn load_error_text(e: &Error, can_search: bool, device: &str) -> String {
    match e {
        e if e.is_away() => server_away("Seerr", e.by_proxy(), device),
        Error::Unauthorized(_) | Error::InvalidApiKey => "Seerr rejected the API key. Reconnect it in Settings.".into(),
        Error::Api { .. } if can_search => "Seerr couldn't find this series' seasons. Try again, or search for it by name.".into(),
        _ => "Seerr couldn't list the seasons. Try again in a moment.".into(),
    }
}

/// A show's last request isn't with Seerr yet, and another one can't go out.
pub fn still_sending(title: &str) -> String {
    format!("Your last request for {title} is still on its way to Seerr. Try again in a moment.")
}

pub fn request_error_text(title: &str, e: &Error) -> String {
    match e {
        Error::AlreadyRequested(_) => format!("{title} was already requested"),
        Error::NothingToRequest(_) => {
            format!("Nothing to request for {title}: every season is already requested or available")
        }
        Error::QuotaExceeded(m) => format!("Couldn't request {title}: you've reached your request quota ({m})"),
        e if e.is_blocklisted() => format!("{title} is on Seerr's blocklist, so it can't be requested"),
        Error::Forbidden(m) => format!("Couldn't request {title}: you don't have permission ({m})"),
        Error::Unauthorized(_) => "Seerr rejected the API key. Reconnect in Settings.".into(),
        e if e.may_have_arrived() => format!("Seerr didn't answer in time, so {title} may not be requested"),
        // Also when what stands in front of Seerr says that it is away.
        e if e.is_away() => {
            format!("Couldn't reach Seerr, so {title} wasn't requested")
        }
        // The detail goes to the log, not into the note.
        other => {
            log::warn!("seerr: request for {title}: {other}");
            format!("Seerr didn't take the request for {title}.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(status: MediaStatus, requested: bool) -> SearchResult {
        SearchResult {
            media_type: MediaType::Tv,
            tmdb_id: 1399,
            title: "Game".into(),
            year: Some(2011),
            overview: "o".into(),
            poster_path: Some("/p.jpg".into()),
            backdrop_path: None,
            vote_average: None,
            status,
            requested,
            release_date: None,
            jellyfin_id: None,
        }
    }

    #[test]
    fn ids() {
        assert_eq!(parse_id("movie:550"), Some(("movie", 550)));
        assert_eq!(parse_id("tv:1399"), Some(("tv", 1399)));
        assert_eq!(parse_id("550"), None);
        assert_eq!(parse_id("person:1"), None);
    }

    #[test]
    fn status_mapping() {
        assert_eq!(status_of(MediaStatus::Available, true), ("available", "In library"));
        assert_eq!(status_of(MediaStatus::PartiallyAvailable, false), ("partial", "Partly in library"));
        assert_eq!(status_of(MediaStatus::Processing, true), ("processing", "On its way"));
        assert_eq!(status_of(MediaStatus::Pending, false), ("pending", "Requested"));
        assert_eq!(status_of(MediaStatus::Unknown, true), ("pending", "Requested"));
        assert_eq!(status_of(MediaStatus::Unknown, false), ("none", ""));
        assert_eq!(status_of(MediaStatus::Deleted, false), ("none", ""));
    }

    #[test]
    fn cards_offer_what_is_missing() {
        assert_eq!(card_status("none"), "missing");
        assert_eq!(card_status("partial"), "missing");
        assert_eq!(card_status("pending"), "requested");
        assert_eq!(card_status("available"), "requested");
    }

    #[test]
    fn rows() {
        let r = search_row(&result(MediaStatus::Unknown, false), None, &Held::new()).unwrap();
        assert_eq!(r.tmdb_id, 1399);
        assert_eq!(r.media_type, "tv");
        assert_eq!(r.year, "2011");
        assert_eq!(r.status, "none");
        assert_eq!(r.poster_url.as_deref(), Some("https://image.tmdb.org/t/p/w342/p.jpg"));
        let mut big = result(MediaStatus::Available, false);
        big.tmdb_id = u64::MAX;
        assert!(search_row(&big, None, &Held::new()).is_none());
        let mut bare = result(MediaStatus::Available, false);
        bare.year = None;
        bare.poster_path = Some(" ".into());
        let r = search_row(&bare, None, &Held::new()).unwrap();
        assert_eq!((r.year.as_str(), r.poster_url), ("", None));
    }

    #[test]
    fn a_search_hides_only_what_the_library_shows() {
        use jellyfin::{Item, ItemKind};
        let titled = |title: &str, tmdb_id, media_type, status| SearchResult { title: title.into(), tmdb_id, year: Some(2021), media_type, ..result(status, false) };
        let results = [
            titled("Dune", 1, MediaType::Movie, MediaStatus::Available),
            // Another film of the same name, and one that Seerr hasn't seen in the library.
            titled("Dune", 2, MediaType::Movie, MediaStatus::Unknown),
            titled("Dune World", 3, MediaType::Movie, MediaStatus::Unknown),
            titled("Dune: Prophecy", 1, MediaType::Tv, MediaStatus::PartiallyAvailable),
            titled("Dune Tales", 4, MediaType::Tv, MediaStatus::Unknown),
            titled("Dune Quest", 5, MediaType::Tv, MediaStatus::Available),
        ];
        let item = |id: &str, kind, name: &str, tmdb: Option<&str>| Item {
            id: id.into(),
            kind,
            name: name.into(),
            production_year: Some(2021),
            provider_ids: tmdb.map(|t| ("Tmdb".to_string(), t.to_string())).into_iter().collect(),
            ..Default::default()
        };
        let library = LibraryIndex::build(
            &[
                item("dune", ItemKind::Movie, "Dune: Part One", Some("1")),
                item("world", ItemKind::Movie, "DUNE WORLD", None),
                item("prophecy", ItemKind::Series, "Dune: Prophecy", Some("1")),
                item("tales", ItemKind::Series, "Dune Tales", Some("4")),
                item("quest", ItemKind::Series, "Dune Quest", Some("5")),
            ],
            |_| None,
        );
        let rows = |library| search_rows(&results, true, true, library, &Held::new());
        let told: Vec<_> = rows(Some(&library)).iter().map(|r| (r.status, r.library_ids.join(","))).collect();
        let is = |status, id: &str| (status, id.to_string());
        assert_eq!(told, [is("available", "dune"), is("none", ""), is("available", "world"), is("partial", "prophecy"), is("partial", "tales"), is("available", "quest")]);
        // Shows with a season to request stay, also those Seerr doesn't know.
        let hidden = |rows: &[SearchRow], shown: &[&str]| rows.iter().filter(|r| r.is_hidden(shown)).map(|r| r.title.clone()).collect::<Vec<_>>();
        assert_eq!(hidden(&rows(Some(&library)), &["dune", "world", "prophecy", "tales", "quest"]), ["Dune", "Dune World", "Dune Quest"]);
        assert!(hidden(&rows(Some(&library)), &["other"]).is_empty(), "the library's results don't have them");
        assert!(hidden(&rows(None), &["dune"]).is_empty(), "nothing is known of the library");
        assert_eq!(search_rows(&results, true, false, None, &Held::new()).len(), 3);
        assert_eq!(search_rows(&results, false, true, None, &Held::new()).len(), 3);
        assert_eq!((hidden_note(0, false).as_str(), hidden_note(2, false).as_str()), ("", "2 titles hidden because they're in your library"));
    }

    #[tokio::test]
    async fn a_search_for_a_cour_finds_its_show() {
        use wiremock::matchers::{path, query_param};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let answer = |text: &'static str, names: &[&str]| {
            let results: Vec<_> = names.iter().zip(1..).map(|(n, id)| serde_json::json!({ "id": id, "mediaType": "tv", "name": n })).collect();
            let body = serde_json::json!({ "page": 1, "results": results });
            Mock::given(path("/api/v1/search")).and(query_param("query", text)).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(&server)
        };
        answer("Dusk Cour 2", &[]).await;
        answer("Dusk", &["Dusk", "Dusk Till Dawn"]).await;
        answer("Dawn Part 2", &["Dawn Part 2 Special"]).await;
        answer("Dawn", &["Dawn", "Dawn of Us"]).await;
        answer("Ocean 8", &["Ocean 8"]).await;
        answer("Nothing", &[]).await;
        let c = Client::new(&server.uri(), "k").unwrap();
        let found = async |text| {
            let (results, instead) = search(&c, text).await.unwrap();
            (results.into_iter().map(|r| r.title).collect::<Vec<_>>().join(", "), instead)
        };
        assert_eq!(found("Dusk Cour 2").await, ("Dusk, Dusk Till Dawn".into(), Some("Dusk".into())));
        assert_eq!(found("Dawn Part 2").await, ("Dawn Part 2 Special, Dawn".into(), None));
        assert_eq!(found("Ocean 8").await, ("Ocean 8".into(), None), "a number is only a season when nothing is called that");
        assert_eq!(found("Nothing").await, (String::new(), None));
    }

    #[test]
    fn an_entry_ticks_its_own_season() {
        let season = |season_number, status, requested| SeasonInfo {
            season_number,
            name: format!("Season {season_number}"),
            episode_count: 12,
            air_date: None,
            poster_path: None,
            status,
            status_4k: MediaStatus::Unknown,
            requested,
            failed: false,
        };
        let seasons = [season(1, MediaStatus::Available, false), season(2, MediaStatus::Unknown, true), season(3, MediaStatus::Unknown, false), season(4, MediaStatus::Unknown, false)];
        let sheet = |wish: Wish| {
            let (rows, note) = season_rows_for(&seasons, 0, "2026-12-28", Some(&wish));
            (rows.iter().filter(|r| r.selected).map(|r| r.number).collect::<Vec<_>>(), note)
        };
        let of = |number, part: Option<&str>, there| Wish::Season { number, part: part.map(Into::into), there };
        assert_eq!(season_rows_for(&seasons, 0, "2026-12-28", None), (season_rows(&seasons, 0, "2026-12-28"), String::new()));
        assert_eq!(sheet(of(3, None, None)), (vec![3], String::new()));
        assert_eq!(sheet(of(3, Some("Cour 2"), None)), (vec![3], "Cour 2 belongs to Season 3 on Seerr, which can only be requested as a whole.".into()));
        assert_eq!(sheet(of(2, None, None)), (vec![], "Season 2 is already requested.".into()));
        assert_eq!(sheet(of(1, Some("Cour 2"), Some(false))), (vec![], "Cour 2 belongs to Season 1 on Seerr, which is already in your library. Its episodes aren't in your library yet.".into()));
        assert_eq!(sheet(of(5, None, None)), (vec![], "Season 5 isn't on Seerr yet.".into()));
        assert_eq!(sheet(Wish::NotYet("Cour 2".into())), (vec![], "Cour 2 isn't on Seerr yet.".into()));
        assert_eq!(sheet(Wish::Unclear).0, Vec::<i32>::new());
    }

    #[test]
    fn a_held_request_is_for_its_seasons() {
        use crate::lists::Of;
        let mut held = Held::new();
        held.hold(&asked(9, Some(vec![1])), false);
        assert!(held.asks_for(&Target::tv(9, Of::Season(1))) && held.asks_for(&Target::tv(9, Of::Show)));
        assert!(!held.asks_for(&Target::tv(9, Of::Season(2))) && !held.asks_for(&Target::tv(9, Of::Unclear)));
        assert!(!held.asks_for(&Target::movie(9)) && !held.asks_for(&Target::Search));
        held.hold(&asked(9, None), false);
        assert!(held.asks_for(&Target::movie(9)));
    }

    fn asked(tmdb_id: i32, seasons: Option<Vec<u32>>) -> Request {
        Request { base: String::new(), tmdb_id, title: String::new(), seasons, quality: None }
    }

    fn user(permissions: u64) -> User {
        User { id: 1, display_name: "mia".into(), email: None, permissions }
    }

    #[test]
    fn labels() {
        assert_eq!(
            connected_label("https://req.example.com:5055/seerr", &user(2), "2.1.0"),
            "Connected to req.example.com:5055 as mia · Seerr 2.1.0"
        );
        assert_eq!(
            connected_label("http://h", &user(0), ""),
            "Connected to h as mia · This user can't make requests"
        );
        // A login for a proxy in the address isn't for the screen.
        assert_eq!(connected_label("https://jo:hunter2@h:5055/seerr", &user(2), ""), "Connected to h:5055 as mia");
        assert!(connected_label("http://h", &user(262_144), "1").ends_with("can't request series"));
        assert!(connected_label("http://h", &user(524_288), "1").ends_with("can't request movies"));
        assert_eq!(host_of("nohost"), "nohost");
    }

    #[test]
    fn restore_failures() {
        assert_eq!(restore_failure(&Error::Unauthorized("x".into())), RestoreFailure::Rejected);
        assert_eq!(
            restore_failure(&Error::Network("down".into())),
            RestoreFailure::KeepSaved("Seerr can't be reached right now".into())
        );
        assert!(matches!(restore_failure(&Error::NotFound("x".into())), RestoreFailure::KeepSaved(_)));
    }

    #[test]
    fn what_the_library_has_is_not_missing() {
        use MediaStatus::{Available, Deleted, PartiallyAvailable, Pending, Unknown};
        let after = |status, seasons: Vec<SeasonInfo>, library: &[u32]| {
            let mut tv = TvDetails { status, seasons, ..Default::default() };
            mark_there(&mut tv, &library.iter().copied().collect());
            (tv.status, tv.requestable_seasons())
        };
        let four = || (0..=4).map(|n| season(n, Unknown, false)).collect::<Vec<_>>();
        assert_eq!(after(Unknown, four(), &[0, 1, 2, 3, 4]), (Available, vec![]), "Seerr hasn't found the show");
        assert_eq!(after(Unknown, four(), &[1, 2]), (PartiallyAvailable, vec![3, 4]));
        assert_eq!(after(Unknown, four(), &[]), (Unknown, vec![1, 2, 3, 4]));
        assert_eq!(after(Unknown, four(), &[0]), (Unknown, vec![1, 2, 3, 4]), "only specials");
        assert_eq!(after(PartiallyAvailable, vec![season(1, Available, false), season(2, Unknown, false)], &[1, 2]), (Available, vec![]), "the rest came");
        assert_eq!(after(Deleted, vec![season(1, Deleted, false)], &[1]), (Available, vec![]), "it is back");
        assert_eq!(after(Pending, vec![season(1, Pending, true), season(2, Unknown, false)], &[1, 2]), (Pending, vec![]), "a request stands");
    }

    fn season(n: u32, status: MediaStatus, requested: bool) -> SeasonInfo {
        SeasonInfo {
            season_number: n,
            name: String::new(),
            episode_count: 10,
            air_date: Some("2011-04-17".into()),
            poster_path: None,
            status,
            status_4k: MediaStatus::Unknown,
            requested,
            failed: false,
        }
    }

    #[test]
    fn season_texts() {
        let r = season_row(&season(1, MediaStatus::Unknown, false)).unwrap();
        assert_eq!(r.name, "Season 1");
        assert_eq!(r.detail, "10 episodes · 2011");
        assert!(r.requestable && r.selected);
        assert_eq!(r.status_label, "");
        let r = season_row(&season(2, MediaStatus::Available, false)).unwrap();
        assert!(!r.requestable && !r.selected);
        assert_eq!(r.status_label, "In library");
        let r = season_row(&season(3, MediaStatus::Unknown, true)).unwrap();
        assert_eq!(r.status_label, "Requested");
        let mut s = season(4, MediaStatus::Deleted, false);
        s.air_date = None;
        s.episode_count = 1;
        s.name = "Final Season".into();
        let r = season_row(&s).unwrap();
        assert!(r.requestable);
        assert_eq!((r.name.as_str(), r.detail.as_str()), ("Final Season", "1 episode"));
    }

    #[test]
    fn seasons_ticked_at_first() {
        let mut seasons = vec![
            season(0, MediaStatus::Unknown, false),
            season(1, MediaStatus::Available, false),
            season(2, MediaStatus::Unknown, false),
            season(3, MediaStatus::Unknown, false),
            season(4, MediaStatus::Unknown, false),
        ];
        // Announced only.
        seasons[4].air_date = None;
        let ticked = |seasons: &[SeasonInfo], which| {
            let rows = season_rows(seasons, which, "2026-12-22");
            rows.iter().filter(|r| r.selected).map(|r| r.number).collect::<Vec<_>>()
        };
        // Never the specials.
        assert_eq!(season_rows(&seasons, 0, "2026-12-22").len(), 4);
        assert_eq!(ticked(&seasons, 0), vec![2, 3, 4]);
        assert_eq!(ticked(&seasons, 1), vec![2]);
        assert_eq!(ticked(&seasons, 2), vec![3]);
        assert_eq!(ticked(&seasons, 3), Vec::<i32>::new());
        // Only one that hasn't started is left.
        assert_eq!(ticked(&seasons[4..], 1), vec![4]);
        assert_eq!(ticked(&seasons[4..], 2), vec![4]);
        assert_eq!(ticked(&seasons[..2], 2), Vec::<i32>::new());
    }

    #[test]
    fn held_requests_show_as_requested() {
        let r = result(MediaStatus::Unknown, false);
        let mut held = Held::new();
        assert_eq!(search_row(&r, None, &held).unwrap().status, "none");
        assert_eq!(standing(&r, &held), "missing");
        held.hold(&asked(1399, Some(vec![1])), false);
        assert_eq!(held.sending(1399, "tv"), Some(false));
        assert_eq!(held.sending(1399, "movie"), None);
        assert_eq!(search_row(&r, None, &held).unwrap().status, "pending");
        assert_eq!(standing(&r, &held), "requested");
        held.hold(&asked(1399, Some(vec![1])), true);
        assert_eq!(held.sending(1399, "tv"), Some(true));
        held.release(1399, "tv");
        assert_eq!(held.sending(1399, "tv"), None);
        assert_eq!(search_row(&r, None, &held).unwrap().status, "none");
    }

    #[test]
    fn a_held_request_ends_only_its_own_offer() {
        let mut held = Held::new();
        assert_eq!(held.send_now(5, "tv"), None);
        held.hold(&asked(5, Some(vec![1])), false);
        held.set_offer(5, "tv", 31);
        held.hold(&asked(5, None), false);
        // The movie's offer isn't up yet.
        assert_eq!(held.offers(), [31]);
        assert_eq!(held.send_now(5, "tv"), Some(31));
        assert_eq!(held.sending(5, "tv"), Some(true));
        assert_eq!(held.sending(5, "movie"), Some(false));
        // On its way: nothing to send again, and no offer to end.
        assert_eq!(held.send_now(5, "tv"), None);
        assert!(held.offers().is_empty());
        assert_eq!(held.send_now(5, "movie"), Some(0));
    }

    fn profile(id: u64, name: &str) -> seerr::QualityProfile {
        seerr::QualityProfile { id, name: name.into() }
    }

    fn choices() -> QualityChoices {
        QualityChoices {
            server_id: 0,
            profiles: vec![profile(4, "HD-1080p"), profile(6, "Anime")],
            default_profile: Some(4),
            anime_profile: Some(6),
        }
    }

    #[test]
    fn quality_rows() {
        let title = |media_type, anime, in_sonarr, failed| QualityFor { media_type, anime, in_sonarr, failed };
        let show = |loaded: Loaded, title| {
            let (options, note) = quality_options(&loaded, title);
            (options.iter().map(|o| o.value).collect::<Vec<_>>(), note)
        };
        let all = Some(Some(choices()));
        let tv = MediaType::Tv;
        assert_eq!(show(all.clone(), title(tv, false, false, false)), (vec![0, 4, 6], "Usually HD-1080p.".into()));
        assert_eq!(show(all.clone(), title(tv, true, false, false)), (vec![0, 4, 6], "Usually Anime.".into()));
        // A failed reload keeps what there was.
        assert_eq!(show(all.clone(), title(tv, false, false, true)).0, vec![0, 4, 6]);
        assert!(show(all, title(tv, false, true, false)).1.starts_with("If Sonarr"));
        assert!(show(None, title(tv, false, false, true)).1.starts_with("Couldn't"));
        // One quality: the row says which, and the default is asked for.
        let one = Some(Some(QualityChoices { profiles: vec![profile(4, "HD-1080p")], ..choices() }));
        let only = |loaded, media_type| quality_options(&loaded, title(media_type, false, false, false));
        for media_type in [tv, MediaType::Movie] {
            let row = |label: &str| (vec![QualityOption { label: label.into(), value: 0 }], String::new());
            assert_eq!(only(one.clone(), media_type), row("HD-1080p"));
            assert_eq!(only(Some(None), media_type), row("Seerr's default"));
        }
    }

    #[test]
    fn a_picked_quality_belongs_to_its_server() {
        let mut q = Qualities::new();
        // Not known yet: ask.
        assert!(q.movie_has_choice());
        assert_eq!(q.picked(MediaType::Tv, 4), None);
        assert!(q.set(MediaType::Tv, Some(choices())));
        assert!(!q.set(MediaType::Tv, Some(choices())));
        let picked = q.picked(MediaType::Tv, 6).unwrap();
        assert_eq!(picked, Quality { server_id: 0, profile_id: 6 });
        assert_eq!(q.name(MediaType::Tv, picked), Some("Anime"));
        assert_eq!(q.name(MediaType::Movie, picked), None);
        assert_eq!(q.picked(MediaType::Tv, 0), None);
        assert!(q.set(MediaType::Tv, Some(QualityChoices { server_id: 1, ..choices() })));
        assert_eq!(q.name(MediaType::Tv, picked), None);
        q.set(MediaType::Movie, None);
        assert!(!q.movie_has_choice());
        q.set(MediaType::Movie, Some(choices()));
        assert!(q.movie_has_choice());
    }

    #[test]
    fn error_texts() {
        assert_eq!(problem(&Error::Network("x".into())), "it can't be reached");
        assert!(problem(&Error::Api { status: 500, message: "bad".into() }).contains("HTTP 500"));
        assert_eq!(request_error_text("Dune", &Error::AlreadyRequested("x".into())), "Dune was already requested");
        assert!(request_error_text("Dune", &Error::QuotaExceeded("Movie Quota exceeded".into())).contains("quota"));
        for away in [Error::Network("x".into()), Error::Api { status: 503, message: "no".into() }] {
            assert_eq!(request_error_text("Dune", &away), "Couldn't reach Seerr, so Dune wasn't requested");
        }
        let late = Error::Api { status: 504, message: "no".into() };
        assert_eq!(request_error_text("Dune", &late), "Seerr didn't answer in time, so Dune may not be requested");
        assert!(request_error_text("Dune", &Error::Forbidden("no".into())).contains("permission"));
        let blocked = Error::Forbidden("This media is blocklisted.".into());
        assert_eq!(request_error_text("Dune", &blocked), "Dune is on Seerr's blocklist, so it can't be requested");
        // Every place that says this has a button to try again.
        assert_eq!(request_error_text("Dune", &Error::Api { status: 500, message: "bad".into() }), "Seerr didn't take the request for Dune.");
    }

    #[tokio::test]
    async fn a_request_asks_for_what_was_picked() {
        use serde_json::json;
        use wiremock::matchers::{body_partial_json, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        for body in [
            json!({ "mediaType": "movie", "mediaId": 5 }),
            json!({ "mediaType": "tv", "mediaId": 5, "seasons": [2, 3], "serverId": 1, "profileId": 4 }),
        ] {
            Mock::given(method("POST"))
                .and(path("/api/v1/request"))
                .and(body_partial_json(body))
                .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": 1, "status": 1 })))
                .expect(1)
                .mount(&server)
                .await;
        }
        let c = Client::new(&server.uri(), "k").unwrap();
        let movie = Request { base: c.base_url().into(), tmdb_id: 5, title: "Dune".into(), seasons: None, quality: None };
        movie.send(&c).await.unwrap();
        let quality = Some(Quality { server_id: 1, profile_id: 4 });
        Request { seasons: Some(vec![2, 3]), quality, ..movie }.send(&c).await.unwrap();
    }

    #[test]
    fn missing_labels() {
        assert_eq!(missing_label(0), "");
        assert_eq!(missing_label(1), "Request 1 missing season");
        assert_eq!(missing_label(3), "Request 3 missing seasons");
    }
}
