//! Everything asked for on Seerr, newest first: where each request stands,
//! and what this account may do with it.
//!
//! Seerr's list has no titles or posters, so each title's details are read
//! once and kept with the list. Of a show that is partly there they also say
//! which seasons are, so those are read again now and then.
//!
//! [`List`] is what the app has read so far. It asks for nothing itself: the
//! app calls [`fetch`] and [`read_title`], hands the answers in, and drops
//! those that a newer load made stale.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::again::note;
use seerr::{Client, Error, MediaRequest, MediaStatus, MediaType, RequestPage, RequestStatus, SeasonInfo, User};

/// Requests asked for at a time (Seerr gives at most 100).
const PAGE: u32 = 50;
/// The rows show posters 56 px wide.
const POSTER_WIDTH: u32 = 154;
/// A list younger than this isn't read again when it comes on screen.
const FRESH: Duration = Duration::from_secs(10);
/// How long a partly available show's seasons are believed, and how long a
/// title that couldn't be read is left alone.
const SEASONS_FRESH: Duration = Duration::from_secs(5 * 60);

/// Title details asked for at once.
static DETAILS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(6);

/// How many requests wait for this account's answer, 0 when it can't give
/// one.
pub async fn waiting(c: &Client) -> Result<u32, Error> {
    if !c.me().await?.can_manage_requests() {
        return Ok(0);
    }
    c.waiting().await
}

/// A title on Seerr.
pub type Key = (MediaType, u64);

/// The seasons that are all there, those that are in part, and those that were
/// there.
#[derive(Debug, Clone, Default, PartialEq)]
struct Seasons {
    there: Vec<u32>,
    begun: Vec<u32>,
    deleted: Vec<u32>,
}

/// A title, from its details.
#[derive(Debug, Clone, PartialEq)]
pub struct Title {
    /// Empty when Seerr couldn't say.
    name: String,
    year: Option<i32>,
    poster: Option<String>,
    seasons: Seasons,
    seasons_4k: Seasons,
    at: Instant,
}

/// The requests read so far.
#[derive(Default)]
pub struct List {
    requests: Vec<MediaRequest>,
    /// Where the next page starts, and how many there are in all.
    next: u32,
    total: u32,
    /// Who the API key acts as.
    user: Option<User>,
    /// Only their requests.
    mine: bool,
    /// Someone else's requests came up.
    others: bool,
    loaded: Option<Instant>,
    loading: bool,
    titles: HashMap<Key, Title>,
    asking: HashSet<Key>,
    /// Requests being changed.
    busy: HashSet<u64>,
}

/// What to ask [`fetch`] for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Load {
    /// It adds the next page.
    more: bool,
    mine: bool,
    from: u32,
    until: u32,
}

/// A request, as its row shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: u64,
    /// Empty until the title's details are read.
    pub title: String,
    /// `"movie"` or `"series"`.
    pub kind: &'static str,
    /// "2024 · Season 2 · Requested 3 days ago · by Mia"
    pub meta: String,
    pub poster_url: Option<String>,
    /// `waiting`, `approved`, `downloading`, `partial`, `available`,
    /// `declined`, `failed` or `gone`, for the icon and colour.
    pub status: &'static str,
    pub status_text: String,
    /// How far its download is, 0 to 1, while there is one.
    pub progress: Option<f32>,
    /// What the account may do: approve or decline, send again, delete.
    pub can_answer: bool,
    pub can_retry: bool,
    pub can_delete: bool,
    /// What the confirm says before deleting it.
    pub delete_note: String,
    /// It is being changed.
    pub busy: bool,
}

impl List {
    /// Whether to read the list when it comes on screen.
    pub fn is_stale(&self) -> bool {
        !self.loading && self.loaded.is_none_or(|at| at.elapsed() >= FRESH)
    }

    /// Whether the list was read, or is being read: a change on Seerr then
    /// means reading it again.
    pub fn is_used(&self) -> bool {
        self.is_loaded() || self.loading
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded.is_some()
    }

    /// Being read, with nothing to show yet.
    pub fn is_first_load(&self) -> bool {
        self.loading && self.loaded.is_none()
    }

    /// Whether there are more to read.
    pub fn has_more(&self) -> bool {
        self.next < self.total
    }

    /// Whether the next page can be read now.
    pub fn can_load_more(&self) -> bool {
        !self.loading && self.has_more()
    }

    /// How many requests there are, read or not.
    pub fn total(&self) -> u32 {
        self.total
    }

    /// Only this account's own are listed.
    pub fn only_mine(&self) -> bool {
        self.mine
    }

    /// Someone else's requests came up, so listing only the account's own
    /// makes a difference.
    pub fn has_others(&self) -> bool {
        self.others
    }

    pub fn get(&self, id: u64) -> Option<&MediaRequest> {
        self.requests.iter().find(|r| r.id == id)
    }

    /// The name of a request's title, if it is known.
    pub fn name_of(&self, r: &MediaRequest) -> Option<&str> {
        self.titles.get(&key_of(r)).map(|t| t.name.as_str()).filter(|n| !n.is_empty())
    }

    pub fn rows(&self, today: crate::dates::Date) -> Vec<Row> {
        self.requests
            .iter()
            .map(|r| Row {
                busy: self.busy.contains(&r.id),
                ..row_of(r, self.titles.get(&key_of(r)), self.user.as_ref(), today)
            })
            .collect()
    }

    /// Lists only the account's own requests, or everyone's, from the start.
    /// What is known about titles stays.
    pub fn set_only_mine(&mut self, mine: bool) {
        *self = List {
            mine,
            others: self.others,
            user: self.user.take(),
            titles: std::mem::take(&mut self.titles),
            asking: std::mem::take(&mut self.asking),
            busy: std::mem::take(&mut self.busy),
            ..List::default()
        };
    }

    /// Starts reading the list again, as far as it was read, or its next
    /// page (`more`).
    pub fn start(&mut self, more: bool) -> Load {
        self.loading = true;
        let (from, until) = if more { (self.next, 0) } else { (0, self.next) };
        Load { more, mine: self.mine, from, until }
    }

    /// [`fetch`] answered `load`.
    pub fn arrived(&mut self, load: Load, user: User, page: RequestPage) {
        self.loading = false;
        self.loaded = Some(Instant::now());
        if !load.more {
            self.requests.clear();
        }
        add(&mut self.requests, page.requests);
        self.next = page.next;
        // An empty page ends the list, whatever the total says.
        self.total = if page.next == load.from { load.from } else { page.total };
        self.others |= self.requests.iter().any(|r| r.requested_by.as_ref().is_some_and(|b| b.id != user.id));
        self.user = Some(user);
    }

    /// [`fetch`] failed: what was read stays.
    pub fn failed(&mut self) {
        self.loading = false;
    }

    /// The titles to read with [`read_title`]. Each is given out once, until
    /// [`List::title_arrived`].
    pub fn wanted_titles(&mut self) -> Vec<Key> {
        let mut wanted = Vec::new();
        for r in &self.requests {
            let key = key_of(r);
            if wants_title(r, self.titles.get(&key)) && self.asking.insert(key) {
                wanted.push(key);
            }
        }
        wanted
    }

    /// Titles that [`read_title`] couldn't read: they are wanted again now
    /// instead of after a while.
    pub fn read_again(&mut self, keys: &[Key]) {
        for key in keys {
            if self.titles.get(key).is_some_and(|t| t.name.is_empty()) {
                self.titles.remove(key);
            }
        }
    }

    /// Whether titles are still being read.
    pub fn is_reading_titles(&self) -> bool {
        !self.asking.is_empty()
    }

    /// What [`read_title`] said.
    pub fn title_arrived(&mut self, key: Key, title: Option<Title>) {
        self.asking.remove(&key);
        match title {
            Some(t) => drop(self.titles.insert(key, t)),
            // What was known stays, for as long again.
            None => self.titles.entry(key).or_insert_with(|| title_of(String::new(), None, None, &[])).at = Instant::now(),
        }
    }

    /// Marks a request as being changed. `false` when it already is.
    pub fn begin(&mut self, id: u64) -> bool {
        self.busy.insert(id)
    }

    pub fn is_changing(&self, id: u64) -> bool {
        self.busy.contains(&id)
    }

    /// The change to a request was answered.
    pub fn end(&mut self, id: u64) {
        self.busy.remove(&id);
    }

    /// What Seerr did, before its list is read again.
    pub fn apply(&mut self, id: u64, action: Action) {
        let status = match action {
            Action::Delete => {
                let before = self.requests.len();
                self.requests.retain(|r| r.id != id);
                let gone = (before - self.requests.len()) as u32;
                self.total = self.total.saturating_sub(gone);
                self.next = self.next.saturating_sub(gone);
                return;
            }
            Action::Decline => RequestStatus::Declined,
            Action::Approve | Action::Retry => RequestStatus::Approved,
        };
        if let Some(r) = self.requests.iter_mut().find(|r| r.id == id) {
            r.status = status;
        }
    }
}

pub fn key_of(r: &MediaRequest) -> Key {
    (r.media_type, r.tmdb_id)
}

// ----- What a row says -----------------------------------------------------

/// The app that downloads this kind of title for Seerr.
pub fn arr(t: MediaType) -> &'static str {
    match t {
        MediaType::Movie => "Radarr",
        MediaType::Tv => "Sonarr",
    }
}

/// Whether only the title's details say which requested seasons are there:
/// the show has some of its seasons, and maybe not these.
fn asks_seasons(r: &MediaRequest) -> bool {
    !r.seasons.is_empty()
        && matches!(r.status, RequestStatus::Approved | RequestStatus::Unknown)
        && matches!(r.version_status(), MediaStatus::PartiallyAvailable | MediaStatus::Available)
}

/// Where a request stands: a code for the row's icon and colour, and the
/// line itself.
pub(crate) fn status_of(r: &MediaRequest, title: Option<&Title>) -> (&'static str, String) {
    match r.status {
        RequestStatus::PendingApproval => return ("waiting", "Waiting for approval".into()),
        RequestStatus::Declined => return ("declined", "Declined".into()),
        RequestStatus::Failed => return ("failed", format!("Failed: Seerr couldn't send it to {}", arr(r.media_type))),
        RequestStatus::Approved | RequestStatus::Completed | RequestStatus::Unknown => {}
    }
    let completed = r.status == RequestStatus::Completed;
    let media = r.version_status();
    if r.is_gone() {
        return ("gone", "No longer on the server".into());
    }
    let wanted = r.seasons.len();
    let known = title.map(|t| if r.is_4k { &t.seasons_4k } else { &t.seasons });
    if completed && let Some(k) = known {
        match r.seasons.iter().filter(|n| k.deleted.contains(n)).count() {
            0 => {}
            all if all == wanted => return ("gone", "No longer on the server".into()),
            some => return ("partial", format!("Partly in library · {} of {wanted} seasons", wanted - some)),
        }
    }
    let known = known.filter(|_| asks_seasons(r));
    let has = |list: fn(&Seasons) -> &Vec<u32>| known.map_or(0, |k| r.seasons.iter().filter(|n| list(k).contains(n)).count());
    let done = r.seasons_done.max(has(|t| &t.there));
    // A show stays available when another season of it is requested.
    let there = completed || if asks_seasons(r) { done == wanted } else { media == MediaStatus::Available };
    if there {
        return ("available", "In library".into());
    }
    if let Some(part) = r.download {
        // 100 % is for when it has arrived.
        return ("downloading", format!("Downloading · {}%", ((part * 100.0).round() as i32).clamp(0, 99)));
    }
    if done > 0 {
        return ("partial", format!("Partly in library · {done} of {wanted} seasons"));
    }
    if has(|t| &t.begun) > 0 || (media == MediaStatus::PartiallyAvailable && !asks_seasons(r)) {
        return ("partial", "Partly in library".into());
    }
    ("approved", "Approved".into())
}

/// "Season 2", "Seasons 1 to 4", "Seasons 1, 3 and 5", "7 seasons".
pub(crate) fn seasons_text(seasons: &[u32]) -> String {
    let mut n = seasons.to_vec();
    n.sort_unstable();
    n.dedup();
    let specials = n.first() == Some(&0);
    if specials {
        n.remove(0);
    }
    let text = match n.as_slice() {
        [] => String::new(),
        [one] => format!("Season {one}"),
        [a, b] => format!("Seasons {a} and {b}"),
        [first, .., last] if (last - first) as usize == n.len() - 1 => format!("Seasons {first} to {last}"),
        [a, b, c] => format!("Seasons {a}, {b} and {c}"),
        many => format!("{} seasons", many.len()),
    };
    match (text.is_empty(), specials) {
        (true, true) => "Specials".into(),
        (false, true) => format!("{text} and specials"),
        _ => text,
    }
}

/// What deleting the request doesn't do, for its confirm.
pub(crate) fn delete_note(code: &str, t: MediaType) -> String {
    let after = match code {
        "downloading" => format!("The download carries on in {}.", arr(t)),
        "approved" | "partial" => format!("{} keeps the title, so it can still download.", arr(t)),
        "available" => "Its files stay on the server.".into(),
        _ => return "Delete this request from Seerr?".into(),
    };
    format!("Delete this request? {after}")
}

/// `2026-12-20T23:30:00.000Z` -> that day here.
fn day_of(created: &str) -> Option<crate::dates::Date> {
    crate::dates::day_here(created)
}

/// What an account may do with a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Allowed {
    pub answer: bool,
    pub retry: bool,
    pub delete: bool,
}

impl Allowed {
    /// `mine`: the account made it. `manage`: it may manage everyone's.
    pub fn of(r: &MediaRequest, mine: bool, manage: bool) -> Self {
        let waiting = r.status == RequestStatus::PendingApproval;
        Allowed { answer: manage && waiting, retry: manage && r.status == RequestStatus::Failed, delete: manage || (mine && waiting) }
    }
}

fn row_of(r: &MediaRequest, title: Option<&Title>, user: Option<&User>, today: crate::dates::Date) -> Row {
    let (code, status) = status_of(r, title);
    let mine = user.zip(r.requested_by.as_ref()).is_some_and(|(u, by)| u.id == by.id);
    let may = Allowed::of(r, mine, user.is_some_and(User::can_manage_requests));
    let by = r.requested_by.as_ref().filter(|_| !mine).map(|b| format!("by {}", b.name)).unwrap_or_default();
    let meta = [
        title.and_then(|t| t.year).map(|y| y.to_string()).unwrap_or_default(),
        seasons_text(&r.seasons),
        if r.is_4k { "4K".into() } else { String::new() },
        r.created_at.as_deref().and_then(day_of).map(|d| format!("Requested {}", crate::cards::ago(d, today))).unwrap_or_default(),
        by,
    ];
    Row {
        id: r.id,
        title: match title {
            Some(t) if t.name.is_empty() => "Title unavailable".into(),
            Some(t) => t.name.clone(),
            None => String::new(),
        },
        kind: if r.media_type == MediaType::Movie { "movie" } else { "series" },
        meta: crate::cards::join(&meta),
        poster_url: title.and_then(|t| t.poster.as_deref()).map(|p| seerr::poster_url(p, POSTER_WIDTH)),
        status: code,
        status_text: status,
        progress: r.download.filter(|_| code == "downloading"),
        can_answer: may.answer,
        can_retry: may.retry,
        can_delete: may.delete,
        delete_note: delete_note(code, r.media_type),
        busy: false,
    }
}

// ----- Loading -------------------------------------------------------------

/// Who the key acts as, and the requests `load` is for: from its first until
/// as many as were read before are read, or there are no more.
pub async fn fetch(c: &Client, load: Load) -> Result<(User, RequestPage), Error> {
    let Load { mine, from, until, .. } = load;
    // Asked every time: what this account may do can change in Seerr.
    let user = c.me().await?;
    let by = mine.then_some(user.id);
    let mut all = c.request_list(by, from, PAGE).await?;
    while all.next < until.min(all.total) {
        let page = c.request_list(by, all.next, PAGE).await?;
        if page.next == all.next {
            break;
        }
        (all.next, all.total) = (page.next, page.total);
        add(&mut all.requests, page.requests);
    }
    Ok((user, all))
}

/// Adds a page. A request made meanwhile moves the others down, so its first
/// ones may be here already.
fn add(list: &mut Vec<MediaRequest>, page: Vec<MediaRequest>) {
    for r in page {
        if !list.iter().any(|have| have.id == r.id) {
            list.push(r);
        }
    }
}

pub(crate) fn title_of(name: String, year: Option<i32>, poster: Option<String>, seasons: &[SeasonInfo]) -> Title {
    let with = |of: fn(&SeasonInfo) -> MediaStatus| {
        let which = |status| seasons.iter().filter(|s| of(s) == status).map(|s| s.season_number).collect();
        Seasons { there: which(MediaStatus::Available), begun: which(MediaStatus::PartiallyAvailable), deleted: which(MediaStatus::Deleted) }
    };
    Title {
        name,
        year,
        poster: poster.filter(|p| !p.trim().is_empty()),
        seasons: with(|s| s.status),
        seasons_4k: with(|s| s.status_4k),
        at: Instant::now(),
    }
}

/// A title's details, `None` when Seerr doesn't say.
pub async fn read_title(c: &Client, (kind, id): Key) -> Option<Title> {
    let _turn = DETAILS.acquire().await.ok()?;
    let title = match kind {
        MediaType::Movie => c.movie_details(id).await.map(|d| title_of(d.title, d.year, d.poster_path, &[])),
        MediaType::Tv => c.tv_details(id).await.map(|d| title_of(d.name, d.year, d.poster_path, &d.seasons)),
    };
    title.inspect_err(note_title).map_err(|e| log::info!("seerr title {kind:?} {id}: {e}")).ok()
}

/// As [`note`], for one title's details. Seerr also answers 500 for a title
/// that TMDB no longer has, for good: a page shouldn't go on asking for that.
pub(crate) fn note_title(e: &Error) {
    if e.status() != Some(500) {
        note(e);
    }
}

/// Whether `r`'s title is still to be read, or to be read again.
fn wants_title(r: &MediaRequest, have: Option<&Title>) -> bool {
    // Seasons that came can be deleted, and come back.
    let came = r.status == RequestStatus::Completed && !r.seasons.is_empty() && !r.is_gone();
    have.is_none_or(|t| (t.name.is_empty() || asks_seasons(r) || came) && t.at.elapsed() >= SEASONS_FRESH)
}

// ----- Acting --------------------------------------------------------------

/// What can be done with a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Approve,
    Decline,
    Retry,
    Delete,
}

impl Action {
    pub fn parse(s: &str) -> Option<Action> {
        Some(match s {
            "approve" => Action::Approve,
            "decline" => Action::Decline,
            "retry" => Action::Retry,
            "delete" => Action::Delete,
            _ => return None,
        })
    }

    /// "Couldn't … the request for Dune".
    pub fn verb(self) -> &'static str {
        match self {
            Action::Approve => "approve",
            Action::Decline => "decline",
            Action::Retry => "retry",
            Action::Delete => "delete",
        }
    }

    /// Asks `c` to do it to request `id`.
    pub async fn send(self, c: &Client, id: u64) -> Result<(), Error> {
        match self {
            Action::Approve => c.approve(id).await,
            Action::Decline => c.decline(id).await,
            Action::Retry => c.retry(id).await,
            Action::Delete => c.delete_request(id).await,
        }
    }
}

/// What to say when Seerr didn't do it because someone was quicker, here or
/// there. The request then stands as they wanted it.
pub fn overtaken(e: &Error, action: Action, name: &str) -> Option<String> {
    match (e, action) {
        (Error::NotFound(_), _) => Some(format!("The request for {name} is no longer on Seerr")),
        (Error::AlreadyRequested(_), Action::Approve | Action::Decline) => Some(format!("The request for {name} was already answered")),
        (Error::AlreadyRequested(_), Action::Retry) => Some(format!("The request for {name} was already sent again")),
        _ => None,
    }
}

/// Why Seerr didn't do it, to end a sentence with.
pub fn refusal(e: &Error) -> String {
    match e {
        // The key itself was fine a moment ago, for the list.
        Error::Forbidden(_) | Error::Unauthorized(_) => "your Seerr account isn't allowed to".into(),
        other => crate::requests::problem(other),
    }
}

// ----- Opening -------------------------------------------------------------

/// The Jellyfin item Seerr names for a request, if this server has it and it
/// is that title: Seerr may watch another Jellyfin, where the same id is
/// something else.
pub async fn named_item(jf: &jellyfin::Client, r: &MediaRequest) -> Option<String> {
    let item = jf.item(r.jellyfin_id.as_ref()?).await.ok()?;
    (item.provider_id("Tmdb").and_then(|t| t.trim().parse().ok()) == Some(r.tmdb_id)).then_some(item.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn someone_who_was_quicker_is_no_failure() {
        let answered = Error::AlreadyRequested("Only pending requests can be approved or declined.".into());
        let told = |e, action| overtaken(e, action, "Dune");
        assert_eq!(told(&answered, Action::Approve).as_deref(), Some("The request for Dune was already answered"));
        assert_eq!(told(&answered, Action::Decline).as_deref(), Some("The request for Dune was already answered"));
        let sent = Error::AlreadyRequested("Only failed requests can be retried.".into());
        assert_eq!(told(&sent, Action::Retry).as_deref(), Some("The request for Dune was already sent again"));
        let gone = Error::NotFound("Request not found.".into());
        assert_eq!(told(&gone, Action::Delete).as_deref(), Some("The request for Dune is no longer on Seerr"));
        assert_eq!(told(&Error::Unauthorized("no".into()), Action::Delete), None);
        // It ends a sentence.
        assert!(!refusal(&answered).ends_with('.'));
    }

    #[tokio::test]
    async fn a_title_tmdb_removed_is_not_asked_for_again() {
        let missed = async |status| {
            let e = Error::Api { status, message: String::new() };
            crate::again::noting(async { note_title(&e) }).await.1
        };
        assert!(missed(500).await.is_none());
        assert!(missed(503).await.is_some());
    }

    fn request(status: RequestStatus, media: MediaStatus, seasons: &[u32]) -> MediaRequest {
        MediaRequest {
            id: 5,
            status,
            media_type: if seasons.is_empty() { MediaType::Movie } else { MediaType::Tv },
            tmdb_id: 20,
            is_4k: false,
            media_status: media,
            media_status_4k: MediaStatus::Unknown,
            seasons: seasons.to_vec(),
            seasons_done: 0,
            created_at: None,
            requested_by: Some(seerr::Requester { id: 7, name: "Mia".into() }),
            jellyfin_id: None,
            download: None,
        }
    }

    fn title(there: &[u32], begun: &[u32]) -> Title {
        Title { name: "T".into(), year: Some(2024), poster: None, seasons: Seasons { there: there.to_vec(), begun: begun.to_vec(), deleted: Vec::new() }, seasons_4k: Seasons::default(), at: Instant::now() }
    }

    fn user(id: u64, permissions: u64) -> User {
        User { id, display_name: "U".into(), email: None, permissions }
    }

    #[test]
    fn a_movies_status() {
        use {MediaStatus as M, RequestStatus as R};
        let code = |s, m| status_of(&request(s, m, &[]), None).0;
        assert_eq!(code(R::PendingApproval, M::Pending), "waiting");
        assert_eq!(code(R::Declined, M::Unknown), "declined");
        assert_eq!(code(R::Approved, M::Processing), "approved");
        assert_eq!(code(R::Approved, M::Available), "available");
        assert_eq!(code(R::Completed, M::Available), "available");
        // Taken off the server later; asked for again it is on its way.
        assert_eq!(code(R::Completed, M::Deleted), "gone");
        assert_eq!(code(R::Completed, M::Processing), "gone", "deleted, and asked for again since");
        assert_eq!(code(R::Approved, M::Deleted), "approved");
        assert_eq!(status_of(&request(R::Failed, M::Unknown, &[]), None).1, "Failed: Seerr couldn't send it to Radarr");
        let mut r = request(R::Approved, M::Processing, &[]);
        r.download = Some(0.999);
        assert_eq!(status_of(&r, None), ("downloading", "Downloading · 99%".into()));
        // The normal version is there, the 4K one isn't.
        let mut r = request(R::Approved, M::Available, &[]);
        r.is_4k = true;
        assert_eq!(status_of(&r, None).0, "approved");
    }

    #[test]
    fn a_shows_status_goes_by_the_seasons_asked_for() {
        use {MediaStatus as M, RequestStatus as R};
        let r = request(R::Approved, M::PartiallyAvailable, &[2, 3]);
        // Only season 1 is there.
        assert_eq!(status_of(&r, Some(&title(&[1], &[]))).0, "approved");
        assert_eq!(status_of(&r, Some(&title(&[1, 2], &[]))), ("partial", "Partly in library · 1 of 2 seasons".into()));
        assert_eq!(status_of(&r, Some(&title(&[1], &[2]))), ("partial", "Partly in library".into()));
        assert_eq!(status_of(&r, Some(&title(&[2, 3], &[]))).0, "available");
        // Not looked up yet: nothing is claimed.
        assert_eq!(status_of(&r, None).0, "approved");
        // A show that is all there keeps that status when a season is added.
        assert_eq!(status_of(&request(R::Approved, M::Available, &[4]), Some(&title(&[1, 2, 3], &[]))).0, "approved");
        // The same for 4K, whatever the normal version has.
        let mut r = request(R::Approved, M::Available, &[4]);
        r.is_4k = true;
        r.media_status_4k = M::Available;
        let mut t = title(&[1, 2, 3, 4], &[]);
        t.seasons_4k.there = vec![1, 2, 3];
        assert_eq!(status_of(&r, Some(&t)).0, "approved");
        t.seasons_4k.there.push(4);
        assert_eq!(status_of(&r, Some(&t)).0, "available");
        // All of it came, and some was deleted since.
        let done = request(R::Completed, M::PartiallyAvailable, &[1, 2]);
        let mut t = title(&[1], &[]);
        assert_eq!(status_of(&done, Some(&t)).0, "available");
        t.seasons.deleted = vec![2];
        assert_eq!(status_of(&done, Some(&t)), ("partial", "Partly in library · 1 of 2 seasons".into()));
        t.seasons.deleted = vec![1, 2, 3];
        assert_eq!(status_of(&done, Some(&t)).0, "gone");
        // That can change again, so it is looked up again.
        assert!(!wants_title(&done, Some(&t)));
        if let Some(earlier) = Instant::now().checked_sub(SEASONS_FRESH) {
            t.at = earlier;
            assert!(wants_title(&done, Some(&t)));
            assert!(!wants_title(&request(R::Completed, M::Available, &[]), Some(&t)));
        }
        // A newer Seerr says it itself.
        let mut told = request(R::Approved, M::Processing, &[1, 2, 3]);
        told.seasons_done = 1;
        assert_eq!(status_of(&told, None).1, "Partly in library · 1 of 3 seasons");
    }

    #[test]
    fn seasons_read_well() {
        assert_eq!(seasons_text(&[]), "");
        assert_eq!(seasons_text(&[0]), "Specials");
        assert_eq!(seasons_text(&[2]), "Season 2");
        assert_eq!(seasons_text(&[2, 1]), "Seasons 1 and 2");
        assert_eq!(seasons_text(&[4, 2, 3, 1]), "Seasons 1 to 4");
        assert_eq!(seasons_text(&[1, 3, 5]), "Seasons 1, 3 and 5");
        assert_eq!(seasons_text(&[1, 3, 5, 7]), "4 seasons");
        assert_eq!(seasons_text(&[0, 1]), "Season 1 and specials");
    }

    #[test]
    fn only_what_the_account_may_do_is_offered() {
        let today = crate::dates::date(2026, 12, 23).unwrap();
        let offers = |status, user: User| {
            let r = row_of(&request(status, MediaStatus::Pending, &[]), None, Some(&user), today);
            (r.can_answer, r.can_retry, r.can_delete)
        };
        use RequestStatus as R;
        // An admin, and someone who manages requests.
        for permissions in [2, 16] {
            assert_eq!(offers(R::PendingApproval, user(1, permissions)), (true, false, true));
            assert_eq!(offers(R::Failed, user(1, permissions)), (false, true, true));
            assert_eq!(offers(R::Completed, user(1, permissions)), (false, false, true));
        }
        // Others only take back their own, before it is answered.
        assert_eq!(offers(R::PendingApproval, user(7, 32)), (false, false, true));
        assert_eq!(offers(R::Approved, user(7, 32)), (false, false, false));
        assert_eq!(offers(R::Failed, user(7, 32)), (false, false, false));
        assert_eq!(offers(R::PendingApproval, user(8, 32)), (false, false, false));
    }

    #[test]
    fn the_line_names_who_asked_unless_it_was_you() {
        let today = crate::dates::date(2026, 12, 23).unwrap();
        let mut r = request(RequestStatus::Approved, MediaStatus::Processing, &[2]);
        // Noon, so it is the same day in most time zones.
        r.created_at = Some("2026-12-20T12:00:00.000Z".into());
        let t = title(&[], &[]);
        assert_eq!(row_of(&r, Some(&t), Some(&user(1, 2)), today).meta, "2024 · Season 2 · Requested 3 days ago · by Mia");
        r.is_4k = true;
        assert_eq!(row_of(&r, Some(&t), Some(&user(7, 32)), today).meta, "2024 · Season 2 · 4K · Requested 3 days ago");
    }

    #[test]
    fn the_confirm_says_what_stays() {
        assert_eq!(delete_note("waiting", MediaType::Movie), "Delete this request from Seerr?");
        assert_eq!(delete_note("downloading", MediaType::Tv), "Delete this request? The download carries on in Sonarr.");
        assert_eq!(delete_note("available", MediaType::Tv), "Delete this request? Its files stay on the server.");
    }

    #[test]
    fn a_change_shows_before_the_list_is_read_again() {
        let mut s = List { requests: vec![request(RequestStatus::PendingApproval, MediaStatus::Pending, &[])], next: 1, total: 60, ..List::default() };
        s.apply(5, Action::Approve);
        assert_eq!(s.requests[0].status, RequestStatus::Approved);
        s.apply(9, Action::Delete);
        assert_eq!((s.requests.len(), s.next, s.total), (1, 1, 60));
        s.apply(5, Action::Delete);
        assert_eq!((s.requests.len(), s.next, s.total), (0, 0, 59));
    }

    #[test]
    fn pages_add_up_until_there_are_no_more() {
        let page = |ids: &[u64], next, total| RequestPage {
            requests: ids.iter().map(|&id| MediaRequest { id, ..request(RequestStatus::Approved, MediaStatus::Processing, &[]) }).collect(),
            next,
            total,
        };
        let ids = |l: &List| l.requests.iter().map(|r| r.id).collect::<Vec<_>>();
        let mut l = List::default();
        assert!(l.is_stale() && !l.is_used());
        let first = l.start(false);
        assert!(l.is_first_load() && l.is_used() && !l.is_stale());
        l.arrived(first, user(7, 32), page(&[9, 8], 2, 4));
        // Read just now, and all from the account itself.
        assert!(!l.is_stale() && l.can_load_more() && !l.has_others());
        let more = l.start(true);
        assert!(!l.can_load_more());
        l.arrived(more, user(8, 32), page(&[8, 7], 4, 5));
        assert_eq!(ids(&l), [9, 8, 7]);
        assert!(l.has_others());
        // An empty page ends it, whatever the total says.
        let more = l.start(true);
        l.arrived(more, user(8, 32), page(&[], 4, 5));
        assert_eq!((ids(&l).len(), l.total(), l.has_more()), (3, 4, false));
        // Reading it again goes as far as before, and replaces it.
        let again = l.start(false);
        assert_eq!((again.from, again.until), (0, 4));
        l.failed();
        assert_eq!(ids(&l), [9, 8, 7]);
        l.start(false);
        l.arrived(again, user(8, 32), page(&[10], 1, 1));
        assert_eq!(ids(&l), [10]);
        // The other list starts from its beginning.
        l.set_only_mine(true);
        assert!(l.only_mine() && l.has_others() && !l.is_loaded() && ids(&l).is_empty());
    }

    #[test]
    fn titles_are_asked_for_once() {
        let mut l = List { requests: vec![request(RequestStatus::Approved, MediaStatus::Processing, &[])], ..List::default() };
        let key = (MediaType::Movie, 20);
        assert_eq!(l.wanted_titles(), [key]);
        assert!(l.wanted_titles().is_empty());
        let today = crate::dates::date(2026, 12, 23).unwrap();
        assert_eq!(l.rows(today)[0].title, "");
        // Seerr couldn't say: left alone for a while.
        l.title_arrived(key, None);
        assert!(l.wanted_titles().is_empty());
        assert_eq!(l.rows(today)[0].title, "Title unavailable");
        assert_eq!(l.name_of(&l.requests[0]), None);
        l.title_arrived(key, Some(title(&[], &[])));
        assert_eq!(l.name_of(&l.requests[0]), Some("T"));
        // Failing later keeps what was known.
        l.title_arrived(key, None);
        assert_eq!(l.rows(today)[0].title, "T");
        assert!(l.begin(5) && !l.begin(5));
        assert!(l.rows(today)[0].busy);
        l.end(5);
        assert!(!l.rows(today)[0].busy);
    }

    #[tokio::test]
    async fn a_reload_reads_as_far_as_before() {
        use serde_json::json;
        use wiremock::matchers::{path, query_param};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(path("/api/v1/auth/me"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": 7, "permissions": 32 })))
            .mount(&server)
            .await;
        // 120 requests; one more came in between the first two pages.
        for (skip, ids) in [(0, 71..=120), (50, 22..=71), (100, 1..=21)] {
            let results: Vec<_> = ids.rev().map(|id| json!({ "id": id, "status": 2, "media": { "tmdbId": id, "mediaType": "movie" } })).collect();
            Mock::given(path("/api/v1/request"))
                .and(query_param("skip", skip.to_string()))
                .and(query_param("requestedBy", "7"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "pageInfo": { "results": 121 }, "results": results })))
                .mount(&server)
                .await;
        }
        let c = seerr::Client::new(&server.uri(), "k").unwrap();
        let (_, first) = fetch(&c, Load { more: false, mine: true, from: 0, until: 0 }).await.unwrap();
        assert_eq!((first.requests.len(), first.next, first.total), (50, 50, 121));
        let (_, all) = fetch(&c, Load { more: false, mine: true, from: 0, until: 100 }).await.unwrap();
        assert_eq!((all.requests.len(), all.next), (99, 100));
        let (_, rest) = fetch(&c, Load { more: false, mine: true, from: 100, until: 0 }).await.unwrap();
        assert_eq!((rest.requests.len(), rest.next), (21, 121));
    }
}
