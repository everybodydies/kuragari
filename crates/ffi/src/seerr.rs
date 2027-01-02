//! Seerr on the iPhone: connecting to it, what it lists and finds, requesting
//! titles, and the list of requests. What to show and to ask for is
//! `kuragari_core`'s `requests`, `request_list` and `discover`, which are the
//! desktop app's too.
//!
//! A request waits here while its Undo is offered. One that Seerr doesn't take,
//! or that can't reach it, is given up, and the user is offered to try again.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, MutexGuard};
use std::time::Duration;

use ::seerr::{Client, Error as SeerrError, MediaRequest, MediaStatus, MediaType, Quality, RequestStatus, Streams, TvDetails, User};
use jellyfin::ItemKind;
use kuragari_core::again::{self, Passes, said};
use kuragari_core::cards::{self, CardData};
use kuragari_core::certificates::Unsent;
use kuragari_core::errors::log_failure;
use kuragari_core::lists::{EntryId, Of, Sources, Target, Wish, library_for_search, page_on_seerr};
use kuragari_core::lists::pages::{edited, pages_of};
use kuragari_core::people::initials;
use kuragari_core::request_list::{self, Action, Key, List, arr, key_of, overtaken, refusal};
use kuragari_core::request_window::{self, WindowRow};
use kuragari_core::requests::{
    self, Held, MIN_QUERY_CHARS, Qualities, QualityFor, Request, media_type_str, missing_label, parse_id, problem,
    quality_options, request_error_text, search_rows, season_rows_for, seerr_name, status_of, still_sending,
};
use crate::next_season::SeasonOffer;
use kuragari_core::next_season::{self, Host as _, How, Next};
use kuragari_core::seerr_link::{self, Host, Link, News, State};
use serde::{Deserialize, Serialize};
use store::secrets::Secrets;
use tokio::runtime::Handle;

use crate::people::Face;
use crate::{Again, BasedOn, Card, Error, Inner, Kuragari, MessageGroup, Party, Result, TrustQuestion};

pub(crate) const SETTINGS_KEY: &str = "seerr.settings";
/// Titles with the same name to look through for one in the library.
const NAMESAKES: u32 = 30;
/// How long to look for a title in the library.
const FIND_WAIT: Duration = Duration::from_secs(4);
/// How long a show's page waits for a request that is being sent.
const ANSWER_WAIT: Duration = Duration::from_secs(20);

/// What the user has chosen about Seerr.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct SeerrSettings {
    /// What it finds, in Search.
    pub in_search: bool,
    /// The seasons missing from a show, on its page, and the titles missing
    /// on someone's.
    pub in_library: bool,
    /// The seasons ticked at first: 0 all, 1 the first missing one, 2 the
    /// newest, 3 none.
    pub seasons: u8,
    /// The next season of a show, near the end of the one being watched:
    /// 0 off, 1 ask, 2 request it at once.
    pub next_season: u8,
    /// So many episodes before the last.
    pub next_season_before: u32,
}

impl Default for SeerrSettings {
    fn default() -> Self {
        SeerrSettings { in_search: true, in_library: true, seasons: 0, next_season: How::Ask.into(), next_season_before: next_season::BEFORE }
    }
}

/// Seerr, as Settings and the pages show it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Seerr {
    pub connected: bool,
    /// Connecting, or checking the connection.
    pub busy: bool,
    /// "Connected to …", or why it isn't.
    pub label: String,
    /// The last address used, or "".
    pub address: String,
    pub settings: SeerrSettings,
    /// Titles requested here, which lists that were loaded before don't know,
    /// and what of them: see [`crate::ListCard::asked_as`].
    pub requested: Vec<String>,
    /// Goes up when lists loaded before may be out of date.
    pub changes: u32,
    /// Goes up when Seerr has taken a request.
    pub sent: u32,
    /// It was to be connected, and the iPhone doesn't trust its certificate.
    /// Once the user does, connect again.
    #[uniffi(default = None)]
    pub asks: Option<TrustQuestion>,
}

/// Where a title stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Stand {
    Missing,
    /// Some of its seasons are in the library.
    Partial,
    Requested,
    /// Seerr has sent it on to Radarr or Sonarr.
    OnItsWay,
    InLibrary,
}

/// `code`: from [`status_of`] or `requests::standing`.
pub(crate) fn stand(code: &str) -> Stand {
    match code {
        "available" | "in-library" => Stand::InLibrary,
        "partial" => Stand::Partial,
        "processing" | "on-its-way" => Stand::OnItsWay,
        "pending" | "requested" => Stand::Requested,
        _ => Stand::Missing,
    }
}

/// A title Seerr lists. With `card.kind` "request", its id is Seerr's
/// ("movie:550"); otherwise it is one of the library's.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SeerrCard {
    pub card: Card,
    pub stand: Stand,
    /// Its ids in the library, of a title that was searched for.
    #[uniffi(default = [])]
    pub library_ids: Vec<String>,
}

/// What Seerr has for a search.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SeerrFound {
    pub cards: Vec<SeerrCard>,
    /// That they are for the show, not for what was typed, or "".
    #[uniffi(default = "")]
    pub note: String,
}

/// "1 title hidden because it's in your library", or what they are once they
/// are `shown`.
#[uniffi::export]
pub fn hidden_titles_note(count: u32, shown: bool) -> String {
    requests::hidden_note(count as usize, shown)
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SeerrRow {
    pub key: String,
    pub title: String,
    pub cards: Vec<SeerrCard>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SeerrRows {
    pub rows: Vec<SeerrRow>,
    /// Some couldn't be loaded, and may be later.
    #[uniffi(default = None)]
    pub again: Option<Again>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeerrSeason {
    pub number: u32,
    pub name: String,
    /// "10 episodes · 2011"
    pub detail: String,
    /// Why it can't be requested, empty when it can.
    pub status: String,
    /// The same, for its colour. `Missing` when it can be requested.
    pub stand: Stand,
    #[uniffi(default = None)]
    pub poster_url: Option<String>,
    pub can_request: bool,
    /// Ticked at first.
    pub ticked: bool,
}

/// A quality to request a title in.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeerrQuality {
    pub label: String,
    pub server: u64,
    /// 0 for Seerr's default.
    pub profile: u64,
}

/// What Seerr knows of a title, to request it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SeerrTitle {
    pub id: String,
    pub title: String,
    /// "2024 · 1 h 52 min · ★ 7.9 · Drama"
    pub meta: String,
    /// The first of `meta`: "2024"
    #[uniffi(default = "")]
    pub year: String,
    /// The last of `meta`: "Drama"
    #[uniffi(default = "")]
    pub genres: String,
    /// What it was made from, without a score.
    #[uniffi(default = None)]
    pub based_on: Option<BasedOn>,
    pub overview: String,
    pub poster_url: Option<String>,
    #[uniffi(default = None)]
    pub backdrop_url: Option<String>,
    /// Without a page of their own here.
    #[uniffi(default = [])]
    pub cast: Vec<Face>,
    /// The trailer's page.
    #[uniffi(default = None)]
    pub trailer_url: Option<String>,
    /// Where it streams in the user's country: "On Netflix and Disney Plus".
    #[uniffi(default = "")]
    pub streams: String,
    pub stand: Stand,
    /// Where the season stands that it was opened for. `None`: all of the
    /// title was, or it isn't known what.
    #[uniffi(default = None)]
    pub own_stand: Option<Stand>,
    /// Its page in the library.
    pub library_id: Option<String>,
    pub can_request: bool,
    /// The account may request titles of this kind.
    #[uniffi(default = true)]
    pub may_request: bool,
    /// Why there is nothing to request, if that isn't clear from `stand`, or
    /// what there is to say of the season it was opened for.
    pub note: String,
    /// A show's, without the specials.
    pub seasons: Vec<SeerrSeason>,
    /// What the window for it lists: a show's seasons and requests, a movie's
    /// requests.
    #[uniffi(default = [])]
    pub rows: Vec<SeerrWindowRow>,
    /// The default first. With one there is nothing to pick.
    pub qualities: Vec<SeerrQuality>,
    pub quality_note: String,
}

/// Where a title is on AniList or Simkl.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeerrPage {
    /// "AniList", "MyAnimeList" or "Simkl"
    pub service: String,
    pub url: String,
    /// For the list editor; `None` when another page's entry stands for both.
    pub entry: Option<String>,
}

/// A title of the library on Seerr.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LibraryOnSeerr {
    /// As [`SeerrTitle::id`].
    pub id: String,
    /// "Request 2 missing seasons", or "".
    pub missing: String,
    /// "1 waiting" for requests that this account can answer, or "".
    pub waiting: String,
}

/// A row of the window for one title: a season, or a request and the seasons
/// it is for. See `request_window::WindowRow`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeerrWindowRow {
    /// The season it can request, `None` for a row that can't be ticked.
    pub season: Option<u32>,
    pub name: String,
    /// "10 episodes · 2011", of a request "by you".
    pub detail: String,
    /// "In library", "Waiting", empty when it can be requested.
    pub status: String,
    /// `status` says that it failed.
    pub failed: bool,
    pub request: Option<SeerrWindowRequest>,
}

/// A request that this account can do something with.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeerrWindowRequest {
    pub id: u64,
    pub can_answer: bool,
    pub can_retry: bool,
    pub can_delete: bool,
    pub delete_note: String,
}

impl From<WindowRow> for SeerrWindowRow {
    fn from(r: WindowRow) -> Self {
        SeerrWindowRow {
            season: u32::try_from(r.number).ok().filter(|_| r.requestable),
            name: r.name,
            // The phone has no room for the buttons beside more words.
            detail: if r.request.is_some() { r.by } else { r.detail },
            failed: r.status == "failed",
            status: match (r.status, r.status_label.as_str()) {
                ("waiting", "") => "Waiting".into(),
                ("failed", "") => "Failed".into(),
                _ => r.status_label,
            },
            request: r.request.map(|q| SeerrWindowRequest {
                id: q.id,
                can_answer: q.can_answer,
                can_retry: q.can_retry,
                can_delete: q.can_delete,
                delete_note: q.delete_note,
            }),
        }
    }
}

/// A button on a message, good for one tap.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeerrOffer {
    pub id: u64,
    /// "Undo" or "Try Again"
    pub label: String,
}

/// The app's side of Seerr. Called on any thread.
#[uniffi::export(with_foreign)]
pub trait SeerrListener: Send + Sync {
    fn changed(&self, seerr: Seerr);
    /// Something to say for a moment. `group`: the switch that turns it off.
    fn said(&self, message: String, error: bool, offer: Option<SeerrOffer>, group: Option<MessageGroup>);
    /// The button of this offer no longer does anything.
    fn offer_over(&self, id: u64);
    /// [`Kuragari::seerr_requests`] says something new.
    fn requests_changed(&self);
    /// Whether to request this season, once the player has closed. `None`: no
    /// longer asked. Answered with [`Kuragari::answer_season`].
    fn season_offered(&self, offer: Option<SeasonOffer>);
}

/// A request in the list. See `request_list::Row`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SeerrRequest {
    pub id: u64,
    /// As [`SeerrTitle::id`].
    pub title_id: String,
    /// Empty until it is known.
    pub title: String,
    pub kind: String,
    pub meta: String,
    pub poster_url: Option<String>,
    /// "waiting", "approved", "downloading", "partial", "available",
    /// "declined", "failed" or "gone".
    pub status: String,
    pub status_text: String,
    pub progress: Option<f32>,
    pub can_answer: bool,
    pub can_retry: bool,
    pub can_delete: bool,
    pub delete_note: String,
    pub busy: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SeerrRequests {
    pub rows: Vec<SeerrRequest>,
    /// Read at least once.
    pub loaded: bool,
    pub has_more: bool,
    /// How many there are, read or not.
    pub total: u32,
    /// Only the user's own are listed.
    pub only_mine: bool,
    /// Others have requests too.
    pub has_others: bool,
    /// Some titles couldn't be read. Loading the list again reads them.
    #[uniffi(default = None)]
    pub again: Option<Again>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RequestChange {
    Approve,
    Decline,
    Retry,
    Delete,
}

impl From<RequestChange> for Action {
    fn from(c: RequestChange) -> Self {
        match c {
            RequestChange::Approve => Action::Approve,
            RequestChange::Decline => Action::Decline,
            RequestChange::Retry => Action::Retry,
            RequestChange::Delete => Action::Delete,
        }
    }
}

// ----- What is kept --------------------------------------------------------

/// A request from the tap until Seerr has it.
#[derive(Clone)]
struct Asked {
    req: Request,
    /// The title was requested here before.
    before: bool,
    /// Its seasons and its entry on a list, as far as they weren't.
    parts: Vec<String>,
}

impl Asked {
    fn title_id(&self) -> String {
        format!("{}:{}", self.req.media_type(), self.req.tmdb_id)
    }

    /// None for a film.
    fn seasons(&self) -> &[u32] {
        self.req.seasons.as_deref().unwrap_or_default()
    }
}

enum Offer {
    Undo(Asked),
    Retry(Asked),
    /// A show's next season, not asked for yet.
    Season(Next),
}

pub(crate) struct Desk {
    listener: Option<Arc<dyn SeerrListener>>,
    shown: Seerr,
    /// The app is about to be suspended.
    leaving: bool,
    /// What there was to say while the app was away.
    unsaid: Vec<(String, bool, Option<SeerrOffer>, Option<MessageGroup>)>,
    held: Held,
    offers: HashMap<u64, Offer>,
    offered: u64,
    /// In seconds, of an Undo that nobody asked for.
    undo_lasts: u32,
    requested: HashSet<String>,
    /// Of a show by its id: the seasons, and entries on lists, that are asked
    /// for. Other seasons still can be.
    parts: HashMap<String, HashSet<String>>,
    list: List,
    /// Goes up with every load of the list, and what makes one stale.
    loads: u64,
    /// Titles of the list that couldn't be read, and when to try them again.
    unread: (Vec<Key>, Option<again::Again>),
    /// The newest load that has ended, and what went wrong with it.
    ended: (u64, Option<Error>),
}

impl Desk {
    pub(crate) fn new(store: &store::Store) -> Self {
        let settings = store.get(SETTINGS_KEY).unwrap_or_else(|e| {
            log::warn!("reading the Seerr settings: {e}");
            None
        });
        let State { connected, busy, label, address, .. } = State::saved(store);
        Desk {
            listener: None,
            shown: Seerr {
                connected,
                busy,
                label,
                address,
                settings: settings.unwrap_or_default(),
                requested: Vec::new(),
                changes: 0,
                sent: 0,
                asks: None,
            },
            leaving: false,
            unsaid: Vec::new(),
            held: Held::new(),
            offers: HashMap::new(),
            offered: 0,
            undo_lasts: 6,
            requested: HashSet::new(),
            parts: HashMap::new(),
            list: List::default(),
            loads: 0,
            unread: Default::default(),
            ended: (0, None),
        }
    }

    fn offer(&mut self, offer: Offer) -> SeerrOffer {
        self.offered += 1;
        let label = match offer {
            Offer::Undo(_) => "Undo".into(),
            Offer::Retry(_) => "Try Again".into(),
            Offer::Season(ref next) => format!("Request Season {}", next.season),
        };
        self.offers.insert(self.offered, offer);
        SeerrOffer { id: self.offered, label }
    }

    /// The title is asked for, with these parts of it. Those that weren't.
    fn ask(&mut self, id: &str, parts: Vec<String>) -> Vec<String> {
        self.requested.insert(id.into());
        let known = self.parts.entry(id.into()).or_default();
        parts.into_iter().filter(|p| known.insert(p.clone())).collect()
    }

    /// Nothing of the last connection stays.
    fn leave(&mut self) {
        self.requested.clear();
        self.parts.clear();
        self.list = List::default();
        self.unread = Default::default();
        self.loads += 1;
        self.ended = (self.loads, None);
        self.shown.changes += 1;
    }
}

fn not_connected() -> Error {
    Error::failed("Connect Seerr in Settings to request titles.")
}

/// A failed question to Seerr, as one sentence.
pub(crate) fn failed(what: &str, e: &SeerrError) -> Error {
    log::warn!("seerr: {what}: {e}");
    Error::Failed { message: format!("{what}: {}.", problem(e)), offline: e.is_away(), again: e.again().map(Into::into) }
}

/// The same on a page that asks again by itself.
fn failed_for_now(what: &str, e: &SeerrError) -> Error {
    match failed(what, e) {
        Error::Failed { message, offline, again } => Error::Failed { message: said(&message, e.again()), offline, again },
        other => other,
    }
}

// ----- The app's calls -----------------------------------------------------

#[uniffi::export]
impl Kuragari {
    /// Connects to the saved Seerr. Call it once.
    pub fn start_seerr(&self, listener: Arc<dyn SeerrListener>) -> Result<()> {
        self.handle()?;
        let mut desk = self.inner.seerr();
        if desk.listener.is_some() {
            return Ok(());
        }
        desk.listener = Some(listener);
        drop(desk);
        seerr_link::start(&self.inner);
        Ok(())
    }

    pub fn seerr(&self) -> Seerr {
        self.inner.seerr().shown.clone()
    }

    /// Connects to another Seerr. How it goes comes through the listener.
    pub fn connect_seerr(&self, address: String, api_key: String) {
        self.inner.end_offers();
        seerr_link::connect(&self.inner, &address, api_key);
    }

    /// Forgets the connection, and the requests whose Undo is up. While it
    /// is connecting, this cancels.
    pub fn disconnect_seerr(&self) {
        self.inner.end_offers();
        seerr_link::disconnect(&self.inner);
    }

    pub fn set_seerr_settings(&self, settings: SeerrSettings) -> Result<()> {
        let rule = self.inner.next_season_rule();
        let saved = self.inner.store.set(SETTINGS_KEY, &settings);
        // Also after a failure, so the switch goes back.
        self.inner.show_seerr(|d| {
            if saved.is_ok() {
                d.shown.settings = settings;
            }
        });
        // Asked by the new rule from now on.
        if rule != self.inner.next_season_rule() {
            next_season::clear(&self.inner);
        }
        saved.map_err(|e| Error::failed(format!("Couldn't save this setting: {e}")))
    }

    /// The app is in front again.
    pub fn resume_seerr(&self) {
        let unsaid = {
            let mut desk = self.inner.seerr();
            desk.leaving = false;
            std::mem::take(&mut desk.unsaid)
        };
        for (message, error, offer, group) in unsaid {
            // Its time may have run out meanwhile.
            let offer = offer.filter(|o| self.inner.seerr().offers.contains_key(&o.id));
            self.inner.tell_seerr(message, error, offer, group);
        }
        self.inner.seerr_link.look_again();
        next_season::look_at_waiting(&self.inner);
    }

    /// The app is about to be suspended: sends what is requested now, and
    /// ends once Seerr has answered, or after `seconds`.
    pub async fn finish_seerr(&self, seconds: u32) {
        let inner = self.inner.clone();
        let _ = self
            .run(async move {
                let waiting = {
                    let mut desk = inner.seerr();
                    desk.leaving = true;
                    desk.held.offers()
                };
                for offer in waiting {
                    inner.rt.spawn(inner.clone().send_offered(offer));
                }
                let all_sent = inner.wait_until(|d| d.held.is_empty());
                let _ = tokio::time::timeout(Duration::from_secs(seconds.into()), all_sent).await;
                Ok(())
            })
            .await;
    }

    // ----- Titles ----------------------------------------------------------

    /// Seerr's rows for Home.
    pub async fn seerr_rows(&self) -> Result<SeerrRows> {
        let inner = self.inner.clone();
        self.run(async move {
            let seerr = inner.seerr_client()?;
            let jf = inner.client().ok();
            let settled = inner.settled();
            let (found, missed) = again::noting(kuragari_core::discover::fetch(&seerr, jf.as_ref())).await;
            let found = found
                .map_err(|e| Error::Failed { message: kuragari_core::discover::trouble(&e).into(), offline: e.is_away(), again: missed.map(Into::into) })?;
            let today = kuragari_core::dates::today();
            // What is requested here is in `Seerr::requested`.
            let rows = kuragari_core::discover::rows(found, today, &Held::new());
            let rows: Vec<SeerrRow> = rows
                .into_iter()
                .map(|r| SeerrRow {
                    key: r.key.into(),
                    title: r.title.into(),
                    cards: r.cards.into_iter().map(|p| SeerrCard { stand: stand(p.status), card: p.card.into(), library_ids: Vec::new() }).collect(),
                })
                .collect();
            inner.believe(&settled, rows.iter().flat_map(|r| &r.cards).map(|c| (c.card.id.as_str(), c.stand)));
            Ok(SeerrRows { rows, again: missed.map(Into::into) })
        })
        .await
    }

    /// How many requests wait for this account's answer, 0 when it can't give
    /// one.
    pub async fn seerr_waiting(&self) -> Result<u32> {
        let inner = self.inner.clone();
        self.run(async move {
            let seerr = inner.seerr_client()?;
            kuragari_core::request_list::waiting(&seerr).await.map_err(|e| failed_for_now("Couldn't ask Seerr", &e))
        })
        .await
    }

    /// Titles Seerr finds, also those in the library. Nothing for a text
    /// that is too short.
    pub async fn search_seerr(&self, text: String) -> Result<SeerrFound> {
        let text = text.trim().to_string();
        let inner = self.inner.clone();
        self.run(async move {
            if text.chars().count() < MIN_QUERY_CHARS {
                return Ok(SeerrFound { cards: Vec::new(), note: String::new() });
            }
            let seerr = inner.seerr_client()?;
            let settled = inner.settled();
            // The app knows its own hearts, so it doesn't matter which these are.
            let library = async { library_for_search(inner.client().ok()?, |hit| hit.favourite).await };
            let (found, library) = tokio::join!(requests::search(&seerr, &text), library);
            let (results, instead) = found.map_err(|e| failed_for_now("Couldn't search Seerr", &e))?;
            let note = instead.map(|name| requests::instead_note(&text, &name)).unwrap_or_default();
            let rows = search_rows(&results, true, true, library.as_ref(), &Held::new());
            inner.lists_heard(&rows);
            let cards: Vec<SeerrCard> = rows
                .into_iter()
                .map(|r| {
                    let kind = if r.media_type == "movie" { "movie" } else { "series" };
                    let card = CardData {
                        id: format!("{}:{}", r.media_type, r.tmdb_id),
                        kind: "request",
                        title: r.title,
                        subtitle: cards::search_subtitle(kind, &r.year),
                        image_url: r.poster_url,
                        ..Default::default()
                    };
                    SeerrCard { card: card.into(), stand: stand(r.status), library_ids: r.library_ids }
                })
                .collect();
            inner.believe(&settled, cards.iter().map(|c| (c.card.id.as_str(), c.stand)));
            Ok(SeerrFound { cards, note })
        })
        .await
    }

    /// The pages of a title by Seerr's id on the services that are connected
    /// and have it.
    pub async fn seerr_pages(&self, id: String) -> Result<Vec<SeerrPage>> {
        let inner = self.inner.clone();
        self.run(async move {
            let (media_type, tmdb_id, _) = known_id(&id)?;
            let Ok(tmdb_id) = u32::try_from(tmdb_id) else { return Ok(Vec::new()) };
            let found = pages_of(&inner, &inner.listing(), tmdb_id, media_type == MediaType::Movie).await;
            let edited = edited(&found, inner.anime_on());
            let page = |e: &EntryId| SeerrPage { service: e.named_on().name().into(), url: e.url(), entry: edited.contains(e).then(|| e.card_id()) };
            Ok(found.iter().map(page).collect())
        })
        .await
    }

    /// Where Seerr shows a title on the web: its page, or the search for its
    /// name if Seerr doesn't have it. `id`: Seerr's, or a
    /// [`crate::ListCard::entry`] whose page was opened. `None`: Seerr isn't
    /// connected, or the title is forgotten.
    pub async fn seerr_web_page(&self, id: String) -> Result<Option<String>> {
        let inner = self.inner.clone();
        self.run(async move {
            let Ok(client) = inner.seerr_client() else { return Ok(None) };
            if let Some((media, tmdb)) = parse_id(&id) {
                return Ok(Some(client.title_page(media, tmdb)));
            }
            let Some(entry) = EntryId::parse(&id) else { return Ok(None) };
            let Some(p) = inner.found(entry).await else { return Ok(None) };
            Ok(Some(page_on_seerr(&Sources::of(&inner, client).await, &(&p).into()).await))
        })
        .await
    }

    /// A title by Seerr's id ("movie:550"). A request for a show whose Undo
    /// is still up is sent first: its seasons depend on it.
    /// `region`: the user's country, "DE", for where it streams. `entry`: the
    /// [`crate::ListCard::entry`] it is opened for, whose season is ticked.
    #[uniffi::method(default(region = "", entry = None))]
    pub async fn seerr_title(&self, id: String, region: String, entry: Option<String>) -> Result<SeerrTitle> {
        let inner = self.inner.clone();
        self.run(async move {
            let (media_type, tmdb_id, number) = known_id(&id)?;
            if media_type == MediaType::Tv {
                inner.settle_show(number).await;
            }
            let (seerr, user) = inner.seerr_link.signed_in().ok_or_else(not_connected)?;
            let settled = inner.settled();
            let (title, qualities, me) =
                tokio::join!(read(&seerr, inner.client().ok(), media_type, tmdb_id), seerr.quality_choices(media_type), seerr.me());
            // What the account may do can have changed since it signed in.
            let user = me.inspect_err(|e| log::warn!("seerr account: {e}")).ok().or(user);
            let title = title.map_err(|e| {
                if e.is_unknown_title() {
                    return Error::failed("Seerr doesn't know this title.");
                }
                failed_for_now("Couldn't load this title", &e)
            })?;
            let entry = entry.as_deref().and_then(EntryId::parse).filter(|_| title.show.is_some());
            let wish = inner.wish_of(entry, &title, seerr.clone()).await;
            let mut known = Qualities::new();
            let no_qualities = qualities.is_err();
            match qualities {
                Ok(q) => drop(known.set(media_type, q)),
                Err(e) => log::warn!("seerr quality profiles: {e}"),
            }
            let library_id = match title.status {
                MediaStatus::Available | MediaStatus::PartiallyAvailable => {
                    // Without the library's answer, it can still be requested.
                    let find = inner.in_library(&title.title, media_type, tmdb_id);
                    tokio::time::timeout(FIND_WAIT, find).await.unwrap_or(None)
                }
                _ => None,
            };
            let now = if title.requested { Stand::Requested } else { stand(status_of(title.status, false).0) };
            inner.believe(&settled, std::iter::once((id.as_str(), now)));
            let seasons = inner.seerr().shown.settings.seasons;
            let title = title.finish(id, media_type, user.as_ref(), library_id, &known, no_qualities, seasons, wish.as_ref(), &region);
            if media_type == MediaType::Tv {
                inner.learn_seasons(&title, number, entry, wish.as_ref());
            }
            Ok(title)
        })
        .await
    }

    /// A film or show in the library (by its Jellyfin id) on Seerr, with the
    /// seasons it lacks, if Settings doesn't hide them.
    pub async fn library_on_seerr(&self, item_id: String) -> Result<Option<LibraryOnSeerr>> {
        let inner = self.inner.clone();
        self.shown_unless_later(move |client| {
            let (inner, item_id) = (inner.clone(), item_id.clone());
            async move {
                let Some((seerr, user)) = inner.seerr_link.signed_in() else { return Ok(None) };
                let user = user.as_ref();
                let item = client.item(&item_id).await?;
                let Some(tmdb) = item.provider_id("Tmdb").and_then(|t| t.trim().parse::<u64>().ok()) else { return Ok(None) };
                let answers = user.is_some_and(User::can_manage_requests);
                let (kind, found) = match item.kind {
                    ItemKind::Series => {
                        let lacks = inner.seerr().shown.settings.in_library && user.is_none_or(User::can_request_tv);
                        // Only the count needs the library.
                        let library = lacks.then(|| client.clone());
                        let read = requests::tv_with_library(&seerr, tmdb, library, Some(item.id.clone()), |hit| hit.favourite).await;
                        ("tv", read.map(|tv| (if lacks { tv.requestable_seasons().len() } else { 0 }, tv.requests)))
                    }
                    // Only the count of what waits needs Seerr's answer.
                    ItemKind::Movie if answers => ("movie", seerr.movie_details(tmdb).await.map(|m| (0, m.requests))),
                    ItemKind::Movie => ("movie", Ok((0, Vec::new()))),
                    _ => return Ok(None),
                };
                let (missing, requests) = found.unwrap_or_else(|e| {
                    log::info!("seerr: a title of the library: {e}");
                    again::note(&e);
                    (0, Vec::new())
                });
                Ok(Some(LibraryOnSeerr {
                    id: format!("{kind}:{tmdb}"),
                    missing: missing_label(missing),
                    waiting: request_window::waiting_label(request_window::waiting(&requests, user)),
                }))
            }
        })
        .await
    }

    // ----- Requesting ------------------------------------------------------

    /// Requests a title. `seasons`: a show's. Seerr gets it after
    /// `undo_seconds`, unless the offer that is said with it is taken. `entry`:
    /// the [`crate::ListCard::entry`] it is for.
    #[uniffi::method(default(entry = None))]
    pub fn request_title(
        &self,
        id: String,
        title: String,
        seasons: Vec<u32>,
        quality: Option<SeerrQuality>,
        undo_seconds: u32,
        entry: Option<String>,
    ) -> Result<()> {
        self.inner.request(id, title, seasons, quality, undo_seconds, entry)
    }

    /// The button of an offer was tapped.
    pub fn take_offer(&self, id: u64) {
        let inner = &self.inner;
        let Some(offer) = inner.seerr().offers.remove(&id) else { return };
        match offer {
            Offer::Undo(asked) => {
                inner.take_back(&asked);
                next_season::sent(inner, asked.req.tmdb_id, asked.seasons());
                next_season::look_at_waiting(inner);
                inner.say_seerr(format!("{} won't be requested", asked.req.title), false, None);
            }
            Offer::Retry(asked) => inner.send_in_background(asked),
            Offer::Season(next) => next_season::answer(inner, next.tmdb_id, next.season, true),
        }
    }

    // ----- The list of requests --------------------------------------------

    pub fn seerr_requests(&self) -> SeerrRequests {
        let desk = self.inner.seerr();
        let list = &desk.list;
        let rows = list.rows(kuragari_core::dates::today());
        SeerrRequests {
            rows: rows
                .into_iter()
                .map(|r| SeerrRequest {
                    title_id: list
                        .get(r.id)
                        .map(|q| format!("{}:{}", media_type_str(q.media_type), q.tmdb_id))
                        .unwrap_or_default(),
                    id: r.id,
                    title: r.title,
                    kind: r.kind.into(),
                    meta: r.meta,
                    poster_url: r.poster_url,
                    status: r.status.into(),
                    status_text: r.status_text,
                    progress: r.progress,
                    can_answer: r.can_answer,
                    can_retry: r.can_retry,
                    can_delete: r.can_delete,
                    delete_note: r.delete_note,
                    busy: r.busy,
                })
                .collect(),
            loaded: list.is_loaded(),
            has_more: list.has_more(),
            total: list.total(),
            only_mine: list.only_mine(),
            has_others: list.has_others(),
            again: desk.unread.1.map(Into::into),
        }
    }

    /// Reads the list again as far as it was read, or its next page.
    pub async fn load_seerr_requests(&self, more: bool) -> Result<()> {
        let inner = self.inner.clone();
        self.run(async move { inner.load_requests(more).await }).await
    }

    /// Lists only the user's own requests, or everyone's. Load it afterwards.
    pub fn show_my_requests(&self, only_mine: bool) {
        {
            let mut desk = self.inner.seerr();
            desk.loads += 1;
            desk.list.set_only_mine(only_mine);
        }
        self.inner.requests_changed();
    }

    /// Answers, sends again or deletes a request. How it went is said.
    pub async fn change_request(&self, id: u64, change: RequestChange) {
        let inner = self.inner.clone();
        let _ = self
            .run(async move {
                let found = {
                    let desk = inner.seerr();
                    desk.list.get(id).map(|r| (key_of(r), desk.list.name_of(r).unwrap_or("this title").to_string()))
                };
                if let Some((key, name)) = found
                    && inner.change_request(id, key, name, change.into()).await
                {
                    // Also after a failure: the row may offer what no longer works.
                    log_failure("reading the requests again", inner.load_requests(false).await);
                }
                Ok(())
            })
            .await;
    }

    /// The same from the window of the title `title_id` ([`SeerrTitle::id`]),
    /// called `name`. The title can be read again when it ends.
    pub async fn change_title_request(&self, title_id: String, name: String, id: u64, change: RequestChange) {
        let inner = self.inner.clone();
        let _ = self
            .run(async move {
                let (media_type, tmdb_id, _) = known_id(&title_id)?;
                if inner.change_request(id, (media_type, tmdb_id), name, change.into()).await && inner.seerr().list.is_used() {
                    let inner = inner.clone();
                    inner.rt.clone().spawn(async move { log_failure("reading the requests again", inner.load_requests(false).await) });
                }
                Ok(())
            })
            .await;
    }

    /// The page in the library of what was requested, if it is there.
    pub async fn requested_item(&self, id: u64) -> Option<String> {
        let inner = self.inner.clone();
        self.run(async move {
            let (request, name) = {
                let desk = inner.seerr();
                let Some(r) = desk.list.get(id).cloned() else { return Ok(None) };
                let name = desk.list.name_of(&r).unwrap_or_default().to_string();
                (r, name)
            };
            let jf = inner.client()?;
            let find = async {
                match request_list::named_item(&jf, &request).await {
                    Some(item) => Some(item),
                    None => inner.in_library(&name, request.media_type, request.tmdb_id).await,
                }
            };
            Ok(tokio::time::timeout(FIND_WAIT, find).await.unwrap_or(None))
        })
        .await
        .unwrap_or(None)
    }
}

/// A season of the show `id`, as in "tv:1429/4".
pub(crate) fn season_id(id: &str, season: u32) -> String {
    format!("{id}/{season}")
}

/// Seerr's id as its parts, the number also as the requests keep it.
fn known_id(id: &str) -> Result<(MediaType, u64, i32)> {
    let unknown = || Error::failed("Seerr doesn't know this title.");
    let (media_type, number) = parse_id(id).ok_or_else(unknown)?;
    let media_type = if media_type == "movie" { MediaType::Movie } else { MediaType::Tv };
    Ok((media_type, u64::try_from(number).map_err(|_| unknown())?, number))
}

// ----- A title -------------------------------------------------------------

/// Sizes TMDB has a picture in.
const BACKDROP_WIDTH: u32 = 1280;
const PHOTO_WIDTH: u32 = 185;
/// The ones at the top of the list, as many as fill a row.
const CAST: usize = 20;

/// A film's or show's details, alike.
struct Known {
    title: String,
    facts: Vec<String>,
    keywords: Vec<String>,
    overview: String,
    poster: Option<String>,
    backdrop: Option<String>,
    cast: Vec<::seerr::CastRef>,
    trailer: Option<String>,
    streams: Vec<Streams>,
    status: MediaStatus,
    requested: bool,
    requests: Vec<MediaRequest>,
    /// A show's, for which of its seasons an entry is.
    show: Option<TvDetails>,
    anime: bool,
    in_sonarr: bool,
}

/// `library`: to tell which seasons of a show are there.
async fn read(seerr: &Client, library: Option<jellyfin::Client>, media_type: MediaType, id: u64) -> Result<Known, SeerrError> {
    let score = |s: Option<f64>| s.filter(|s| *s > 0.0).map(|s| format!("★ {s:.1}")).unwrap_or_default();
    let year = |y: Option<i32>| y.map(|y| y.to_string()).unwrap_or_default();
    let genres = |g: Vec<String>| g.into_iter().take(3).collect::<Vec<_>>().join(", ");
    Ok(match media_type {
        MediaType::Movie => {
            let d = seerr.movie_details(id).await?;
            let length = d.runtime_minutes.filter(|m| *m > 0).map(|m| cards::format_duration(f64::from(m) * 60.0));
            Known {
                facts: vec![year(d.year), length.unwrap_or_default(), score(d.vote_average), genres(d.genres)],
                keywords: d.keywords,
                title: d.title,
                overview: d.overview,
                poster: d.poster_path,
                backdrop: d.backdrop_path,
                cast: d.cast,
                trailer: d.trailer,
                streams: d.streams,
                status: d.status,
                requested: d.requested,
                requests: d.requests,
                show: None,
                anime: false,
                in_sonarr: false,
            }
        }
        MediaType::Tv => {
            let d = requests::tv_with_library(seerr, id, library, None, |hit| hit.favourite).await?;
            let count = match d.number_of_seasons {
                None | Some(0) => String::new(),
                Some(1) => "1 season".into(),
                Some(n) => format!("{n} seasons"),
            };
            let show = Some(d.clone());
            Known {
                show,
                facts: vec![year(d.year), count, score(d.vote_average), genres(d.genres)],
                keywords: d.keywords,
                title: d.name,
                overview: d.overview,
                poster: d.poster_path,
                backdrop: d.backdrop_path,
                cast: d.cast,
                trailer: d.trailer,
                streams: d.streams,
                status: d.status,
                requested: d.requested,
                requests: d.requests,
                anime: d.anime,
                in_sonarr: d.in_sonarr,
            }
        }
    })
}

/// Where the season stands that `wish` says, of those Seerr has. `None`: it can
/// only be one of those that are requested or there, so the show tells as much.
fn own_stand(wish: &Wish, seasons: &[SeerrSeason]) -> Option<Stand> {
    if *wish == Wish::Unclear && !seasons.iter().any(|s| s.can_request) {
        return None;
    }
    let Of::Season(number) = wish.of() else { return Some(Stand::Missing) };
    let stand = seasons.iter().find(|s| s.number == number).map_or(Stand::Missing, |s| s.stand);
    // The season is there, but not the part of it that this is.
    let lacks_part = matches!(wish, Wish::Season { there: Some(false), .. });
    Some(if stand == Stand::InLibrary && lacks_part { Stand::Partial } else { stand })
}

fn streams_in(all: &[Streams], region: &str) -> String {
    streams_line(all.iter().find(|s| s.country.eq_ignore_ascii_case(region)).map_or(&[][..], |s| &s.names))
}

/// "On Netflix, Disney Plus and 2 more"
pub(crate) fn streams_line(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => format!("On {one}"),
        [one, two] => format!("On {one} and {two}"),
        [one, two, rest @ ..] => format!("On {one}, {two} and {} more", rest.len()),
    }
}

impl Known {
    #[allow(clippy::too_many_arguments)]
    fn finish(
        self,
        id: String,
        media_type: MediaType,
        user: Option<&User>,
        library_id: Option<String>,
        qualities: &Qualities,
        no_qualities: bool,
        ticked: u8,
        wish: Option<&Wish>,
        region: &str,
    ) -> SeerrTitle {
        let stand = stand(status_of(self.status, self.requested).0);
        let today = kuragari_core::dates::today().to_string();
        let of_show = self.show.as_ref().map(|s| s.seasons.as_slice()).unwrap_or_default();
        let (rows, about_season) = season_rows_for(of_show, ticked, &today, wish);
        let listed = match media_type {
            MediaType::Movie => request_window::movie_rows(&self.requests, user),
            MediaType::Tv => request_window::show_rows(rows.clone(), of_show, &self.requests, user),
        };
        let seasons: Vec<SeerrSeason> = rows
            .into_iter()
            .filter_map(|s| {
                let number = u32::try_from(s.number).ok()?;
                let known = of_show.iter().find(|k| k.season_number == number)?;
                // A request that failed is in the way of another one.
                let open = s.requestable && listed.iter().any(|r| r.requestable && r.number == s.number);
                Some(SeerrSeason {
                    number,
                    stand: if open { Stand::Missing } else { self::stand(status_of(known.status, true).0) },
                    poster_url: known.poster_path.as_deref().map(|p| ::seerr::poster_url(p, requests::POSTER_WIDTH)),
                    name: s.name,
                    detail: s.detail,
                    status: if s.requestable && !open { "Requested" } else { s.status_label }.into(),
                    can_request: open,
                    ticked: open && s.selected,
                })
            })
            .collect();
        let own_stand = wish.and_then(|w| own_stand(w, &seasons));
        // One that failed is sent again instead: Seerr takes no second one.
        let asked = self.requests.iter().any(|r| !r.is_4k && r.status == RequestStatus::Failed);
        let (open, allowed, what) = match media_type {
            MediaType::Movie => (stand == Stand::Missing && !asked, user.is_none_or(User::can_request_movies), "movies"),
            MediaType::Tv => (seasons.iter().any(|s| s.can_request), user.is_none_or(User::can_request_tv), "series"),
        };
        let note = match (open, allowed) {
            (true, false) => format!("Your Seerr account can't request {what}."),
            (false, _) if media_type == MediaType::Tv && seasons.is_empty() => "Seerr has no seasons of this series yet.".into(),
            _ if !about_season.is_empty() => about_season,
            (false, _) if media_type == MediaType::Tv => "Every season is requested or in the library.".into(),
            (false, _) if asked && stand == Stand::Missing => "It was requested before, and that failed. It can be sent again.".into(),
            _ => String::new(),
        };
        let about = QualityFor { media_type, anime: self.anime, in_sonarr: self.in_sonarr, failed: no_qualities };
        let (options, quality_note) = quality_options(qualities.get(media_type), about);
        let server = qualities.get(media_type).as_ref().and_then(|q| q.as_ref()).map(|q| q.server_id).unwrap_or_default();
        SeerrTitle {
            id,
            title: seerr_name(&self.title, "Untitled".into()),
            meta: cards::join(&self.facts),
            year: self.facts.first().cloned().unwrap_or_default(),
            genres: self.facts.last().cloned().unwrap_or_default(),
            based_on: kuragari_core::based_on::BasedOn::of_keywords(&self.keywords).map(Into::into),
            overview: self.overview,
            poster_url: self
                .poster
                .filter(|p| !p.trim().is_empty())
                .map(|p| ::seerr::poster_url(&p, requests::POSTER_WIDTH)),
            backdrop_url: self.backdrop.map(|p| ::seerr::poster_url(&p, BACKDROP_WIDTH)),
            cast: self
                .cast
                .into_iter()
                .take(CAST)
                .map(|c| Face {
                    id: String::new(),
                    initials: initials(&c.name),
                    name: c.name,
                    role: c.role,
                    photo_url: c.photo_path.map(|p| ::seerr::poster_url(&p, PHOTO_WIDTH)),
                })
                .collect(),
            trailer_url: self.trailer,
            streams: streams_in(&self.streams, region),
            stand,
            own_stand,
            library_id,
            can_request: open && allowed,
            may_request: allowed,
            note,
            seasons,
            rows: listed.into_iter().map(Into::into).collect(),
            qualities: options
                .into_iter()
                .map(|o| SeerrQuality { label: o.label, server, profile: u64::try_from(o.value).unwrap_or_default() })
                .collect(),
            quality_note,
        }
    }
}

// ----- The work ------------------------------------------------------------

impl Host for Inner {
    fn rt(&self) -> &Handle {
        &self.rt
    }

    fn store(&self) -> &store::Store {
        &self.store
    }

    fn secrets(&self) -> store::Result<Secrets> {
        Ok(self.secrets.clone())
    }

    fn seerr_link(&self) -> &Link {
        &self.seerr_link
    }

    fn seerr_changed(self: &Arc<Self>, now: State, news: News) {
        let asks = now.refused.and_then(|server| self.trust_question(&server, Unsent::ApiKey));
        self.show_seerr(|d| {
            match news {
                News::Looks => {}
                News::Other => d.leave(),
                News::Back => d.shown.changes += 1,
            }
            let s = &mut d.shown;
            (s.connected, s.busy, s.label, s.address, s.asks) = (now.connected, now.busy, now.label, now.address, asks);
        });
        self.set_away(Party::Seerr, now.away);
        if news == News::Other {
            next_season::clear(self);
        }
        if news != News::Looks {
            next_season::look_at_waiting(self);
        }
    }

    fn seerr_trouble(self: &Arc<Self>, message: String) {
        self.say_seerr(message, true, None);
    }
}

impl Inner {
    pub(crate) fn seerr_settings(&self) -> SeerrSettings {
        self.seerr().shown.settings.clone()
    }

    fn seerr(&self) -> MutexGuard<'_, Desk> {
        self.seerr.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Goes up when the requests may be others now.
    pub(crate) fn seerr_changes(&self) -> (u32, u32) {
        let desk = self.seerr();
        (desk.shown.changes, desk.shown.sent)
    }

    pub(crate) fn seerr_client(&self) -> Result<Client> {
        self.seerr_link.client().ok_or_else(not_connected)
    }

    /// Changes what is shown and says so.
    fn show_seerr(&self, change: impl FnOnce(&mut Desk)) {
        self.show_seerr_if(|d| {
            change(d);
            true
        });
    }

    /// As [`Inner::show_seerr`], unless `change` finds that it is too late.
    fn show_seerr_if(&self, change: impl FnOnce(&mut Desk) -> bool) -> bool {
        // Held until the listener has it, so two changes arrive in order.
        let _telling = self.telling_seerr.lock().unwrap_or_else(|e| e.into_inner());
        let (shown, listener) = {
            let mut desk = self.seerr();
            if !change(&mut desk) {
                return false;
            }
            let mut requested: Vec<String> = desk.requested.iter().chain(desk.parts.values().flatten()).cloned().collect();
            requested.sort_unstable();
            desk.shown.requested = requested;
            (desk.shown.clone(), desk.listener.clone())
        };
        if let Some(l) = listener {
            l.changed(shown);
        }
        true
    }

    fn seerr_listener(&self) -> Option<Arc<dyn SeerrListener>> {
        self.seerr().listener.clone()
    }

    /// Says it once somebody is there to read it.
    fn say_seerr(&self, message: impl Into<String>, error: bool, offer: Option<SeerrOffer>) {
        self.tell_seerr(message, error, offer, None);
    }

    /// `group`: the switch that turns the message off.
    fn tell_seerr(&self, message: impl Into<String>, error: bool, offer: Option<SeerrOffer>, group: Option<MessageGroup>) {
        {
            let mut desk = self.seerr();
            if desk.leaving {
                desk.unsaid.push((message.into(), error, offer, group));
                return;
            }
        }
        if let Some(l) = self.seerr_listener() {
            l.said(message.into(), error, offer, group);
        }
    }

    fn requests_changed(&self) {
        if let Some(l) = self.seerr_listener() {
            l.requests_changed();
        }
    }

    // ----- Sending ---------------------------------------------------------

    /// Whether the pages of the library show what it lacks.
    pub(crate) fn wants_missing(&self) -> bool {
        self.seerr().shown.settings.in_library
    }

    /// The titles requested here that Seerr has taken.
    pub(crate) fn settled(&self) -> HashSet<String> {
        let desk = self.seerr();
        let on_its_way = |id: &str| parse_id(id).is_some_and(|(kind, n)| desk.held.shows_requested(n, kind));
        desk.requested.iter().chain(desk.parts.keys()).filter(|id| !on_its_way(id)).cloned().collect()
    }

    /// Seerr said where titles stand. Of those that were `settled` before it
    /// was asked, the ones nobody asks for any more were declined or deleted
    /// there. A show that is partly there stands as Seerr says, as more of
    /// it can be requested.
    pub(crate) fn believe<'a>(&self, settled: &HashSet<String>, titles: impl Iterator<Item = (&'a str, Stand)>) {
        let gone: Vec<(&str, Stand)> = titles
            .filter(|(id, stand)| matches!(stand, Stand::Missing | Stand::Partial) && settled.contains(*id))
            .collect();
        if !gone.is_empty() {
            self.show_seerr(|d| {
                for (id, stand) in gone {
                    let held = parse_id(id).is_some_and(|(kind, n)| d.held.sending(n, kind).is_some());
                    if !held {
                        d.requested.remove(id);
                        // Which seasons those are, its page says.
                        if stand == Stand::Missing {
                            d.parts.remove(id);
                        }
                    }
                }
            });
        }
    }

    /// Which season of the show `title` the entry of a list is.
    async fn wish_of(self: &Arc<Self>, entry: Option<EntryId>, title: &Known, seerr: Client) -> Option<Wish> {
        let wanted = self.wanted(entry?).await?;
        Sources::of(self, seerr).await.wish(&wanted, title.show.as_ref()?).await
    }

    /// Seerr said which seasons of a show are asked for, and it turned out
    /// which one `entry` is.
    fn learn_seasons(&self, show: &SeerrTitle, tmdb_id: i32, entry: Option<EntryId>, wish: Option<&Wish>) {
        let of = wish.map(Wish::of);
        let asked = |s: &SeerrSeason| matches!(s.stand, Stand::Requested | Stand::OnItsWay);
        let mut parts: HashSet<String> = show.seasons.iter().filter(|s| asked(s)).map(|s| season_id(&show.id, s.number)).collect();
        if let (Some(entry), Some(Of::Season(n))) = (entry, of)
            && show.seasons.iter().any(|s| s.number == n && asked(s))
        {
            parts.insert(entry.card_id());
        }
        self.show_seerr_if(|d| {
            // Seerr doesn't know that one yet.
            if d.held.sending(tmdb_id, "tv").is_some() {
                return false;
            }
            let known = d.parts.entry(show.id.clone()).or_default();
            // Of an entry whose season isn't known, only that it was asked for.
            let unsure = known.iter().filter(|p| !p.starts_with(&show.id) && entry.is_none_or(|e| e.card_id() != **p || matches!(of, None | Some(Of::Unclear))));
            parts.extend(unsure.cloned().collect::<Vec<_>>());
            let changed = *known != parts;
            *known = parts;
            changed
        });
        if let (Some(entry), Some(of)) = (entry, of) {
            self.placed(entry, &Target::tv(tmdb_id, of));
        }
    }

    /// Waits until `done`, looking again whenever a request was answered.
    async fn wait_until(&self, done: impl Fn(&Desk) -> bool) {
        loop {
            let answered = self.answered.notified();
            tokio::pin!(answered);
            // Before looking, or one in between would be missed.
            answered.as_mut().enable();
            if done(&self.seerr()) {
                return;
            }
            answered.await;
        }
    }

    /// How long an Undo stays that nobody asked for.
    pub(crate) fn undo_lasts(&self, seconds: u32) {
        self.seerr().undo_lasts = seconds;
    }

    pub(crate) fn offer_season(&self, offer: Option<SeasonOffer>) {
        if let Some(l) = self.seerr_listener() {
            l.season_offered(offer);
        }
    }

    /// Offers `next` in a message that says `why`.
    pub(crate) fn say_season(&self, why: String, next: Next) {
        let offer = self.seerr().offer(Offer::Season(next));
        self.say_seerr(why, false, Some(offer));
    }

    /// Requests a season as its question said.
    pub(crate) fn request_season(self: &Arc<Self>, next: &Next) {
        let undo_seconds = self.seerr().undo_lasts;
        let id = format!("tv:{}", next.tmdb_id);
        if let Err(e) = self.request(id, next.title(), vec![next.season], None, undo_seconds, None) {
            // Without a question, nobody waits for it.
            if next.asks {
                next_season::not_sent(&**self, next.tmdb_id, &[next.season]);
                self.say_seerr(e.to_string(), true, None);
            } else {
                next_season::later(&**self, next);
            }
        }
    }

    /// A request didn't get to Seerr.
    fn failed_to_ask(&self, asked: &Asked) {
        self.take_back(asked);
        next_season::not_sent(self, asked.req.tmdb_id, asked.seasons());
    }

    /// A request that is no longer wanted: nothing of it stays.
    fn take_back(&self, asked: &Asked) {
        self.show_seerr(|d| {
            d.held.release(asked.req.tmdb_id, asked.req.media_type());
            let id = asked.title_id();
            if let Some(known) = d.parts.get_mut(&id) {
                known.retain(|p| !asked.parts.contains(p));
            }
            if !asked.before {
                d.requested.remove(&id);
            }
        });
        self.answered.notify_waiters();
    }

    /// Seerr is left: what waits for its Undo isn't sent any more.
    fn end_offers(&self) {
        let offers = std::mem::take(&mut self.seerr().offers);
        for (id, offer) in offers {
            if let Offer::Undo(asked) = &offer {
                self.failed_to_ask(asked);
            }
            if let Some(l) = self.seerr_listener() {
                l.offer_over(id);
            }
        }
    }

    /// See [`Kuragari::request_title`].
    fn request(self: &Arc<Self>, id: String, title: String, seasons: Vec<u32>, quality: Option<SeerrQuality>, undo_seconds: u32, entry: Option<String>) -> Result<()> {
        let (media_type, _, tmdb_id) = known_id(&id)?;
        if media_type == MediaType::Tv && seasons.is_empty() {
            return Err(Error::failed("Pick at least one season."));
        }
        let picked = quality.filter(|q| q.profile > 0);
        let base = self.seerr_client()?.base_url().to_string();
        let req = Request {
            base,
            tmdb_id,
            title,
            seasons: (media_type == MediaType::Tv).then_some(seasons),
            quality: picked.as_ref().map(|q| Quality { server_id: q.server, profile_id: q.profile }),
        };
        // It is what was asked for, unless it is known to be another season.
        let entry = entry.filter(|e| {
            let of = EntryId::parse(e).and_then(|e| self.target_of(e)).and_then(|t| t.of()).unwrap_or(Of::Unclear);
            of == Of::Unclear || of.is_in(req.seasons.as_deref().unwrap_or_default())
        });
        let message = match &picked {
            Some(q) => format!("Requested {} in {}", req.title, q.label),
            None => format!("Requested {}", req.title),
        };
        let offer = {
            let mut desk = self.seerr();
            let media_type = req.media_type();
            if desk.held.sending(tmdb_id, media_type).is_some() {
                // The same film can only be the same request.
                return match req.seasons {
                    None => Ok(()),
                    Some(_) => Err(Error::failed(still_sending(&req.title))),
                };
            }
            let before = desk.requested.contains(&id);
            let seasons = req.seasons.iter().flatten().map(|n| season_id(&id, *n));
            let parts = desk.ask(&id, seasons.chain(entry).collect());
            let asked = Asked { before, parts, req };
            desk.held.hold(&asked.req, false);
            let offer = desk.offer(Offer::Undo(asked));
            desk.held.set_offer(tmdb_id, media_type, offer.id);
            offer
        };
        self.show_seerr(|_| ());
        let number = offer.id;
        self.say_seerr(message, false, Some(offer));
        let inner = self.clone();
        self.rt.spawn(async move {
            tokio::time::sleep(Duration::from_secs(undo_seconds.into())).await;
            inner.send_offered(number).await;
        });
        Ok(())
    }

    /// The Undo offer is over: the request goes to Seerr.
    async fn send_offered(self: Arc<Self>, offer: u64) {
        let asked = {
            let mut desk = self.seerr();
            let Some(Offer::Undo(asked)) = desk.offers.remove(&offer) else { return };
            desk.held.hold(&asked.req, true);
            asked
        };
        if let Some(l) = self.seerr_listener() {
            l.offer_over(offer);
        }
        self.send(asked).await;
    }

    /// Sends a request with no Undo, unless one for its title is on its way.
    fn send_in_background(self: &Arc<Self>, asked: Asked) {
        let started = self.show_seerr_if(|d| {
            let (id, kind) = (asked.req.tmdb_id, asked.req.media_type());
            if d.held.sending(id, kind).is_some() {
                return false;
            }
            d.held.hold(&asked.req, true);
            d.ask(&asked.title_id(), asked.parts.clone());
            true
        });
        if started {
            self.rt.spawn(self.clone().send(asked));
        } else if asked.req.seasons.is_some() {
            self.say_seerr(still_sending(&asked.req.title), true, None);
        }
    }

    /// The connection to the Seerr at `base`.
    fn connection_to(&self, base: &str) -> Option<Client> {
        self.seerr_client().ok().filter(|c| c.base_url() == base)
    }

    async fn send(self: Arc<Self>, asked: Asked) {
        let req = &asked.req;
        let Some(client) = self.connection_to(&req.base) else {
            self.failed_to_ask(&asked);
            self.say_seerr(format!("{} wasn't requested: Seerr isn't connected", req.title), true, None);
            return;
        };
        match req.send(&client).await {
            Ok(()) => {}
            // Disconnected meanwhile.
            Err(_) if self.connection_to(&req.base).is_none() => return self.failed_to_ask(&asked),
            Err(e @ (SeerrError::AlreadyRequested(_) | SeerrError::NothingToRequest(_))) => {
                self.say_seerr(request_error_text(&req.title, &e), false, None);
            }
            Err(e) => {
                log::warn!("seerr: a request failed: {e}");
                self.failed_to_ask(&asked);
                let (message, offer) = if e.is_unknown_title() {
                    (format!("Couldn't find {} on Seerr", req.title), None)
                } else {
                    // Trying again can't help with a title on the blocklist.
                    let offer = (!e.is_blocklisted()).then(|| self.seerr().offer(Offer::Retry(asked.clone())));
                    (request_error_text(&req.title, &e), offer)
                };
                self.say_seerr(message, true, offer);
                next_season::look_at_waiting(&self);
                return;
            }
        }
        self.show_seerr(|d| {
            d.held.release(req.tmdb_id, req.media_type());
            d.shown.sent += 1;
        });
        next_season::sent(&self, req.tmdb_id, asked.seasons());
        next_season::look_at_waiting(&self);
        self.answered.notify_waiters();
        if self.seerr().list.is_used() {
            log_failure("reading the requests again", self.load_requests(false).await);
        }
    }

    /// Sends a show's request now if its Undo is still up, and waits until
    /// Seerr has it.
    async fn settle_show(self: &Arc<Self>, tmdb_id: i32) {
        let offer = {
            let mut desk = self.seerr();
            if desk.held.sending(tmdb_id, "tv").is_none() {
                return;
            }
            desk.held.send_now(tmdb_id, "tv")
        };
        if let Some(offer) = offer {
            self.rt.spawn(self.clone().send_offered(offer));
        }
        let sent = self.wait_until(|d| d.held.sending(tmdb_id, "tv").is_none());
        let _ = tokio::time::timeout(ANSWER_WAIT, sent).await;
    }

    // ----- The library -----------------------------------------------------

    /// The Jellyfin id of a title, found by its name and TMDB id.
    async fn in_library(&self, name: &str, media_type: MediaType, tmdb_id: u64) -> Option<String> {
        if name.is_empty() {
            return None;
        }
        let kind = match media_type {
            MediaType::Movie => ItemKind::Movie,
            MediaType::Tv => ItemKind::Series,
        };
        let found = self.client().ok()?.search_kinds(name, &[kind], NAMESAKES).await;
        let found = found.inspect_err(|e| log::warn!("looking for a title in the library: {e}")).ok()?;
        found
            .into_iter()
            .find(|i| i.provider_id("Tmdb").and_then(|t| t.trim().parse().ok()) == Some(tmdb_id))
            .map(|i| i.id)
    }

    // ----- The list of requests --------------------------------------------

    async fn load_requests(self: &Arc<Self>, more: bool) -> Result<()> {
        let seerr = self.seerr_client()?;
        let (what, load) = {
            let mut desk = self.seerr();
            if more && !desk.list.can_load_more() {
                return Ok(());
            }
            desk.loads += 1;
            (desk.list.start(more), desk.loads)
        };
        let answer = request_list::fetch(&seerr, what).await;
        // A newer load has the say, and this one ends as that does.
        if self.seerr().loads != load {
            let _ = tokio::time::timeout(ANSWER_WAIT, self.wait_until(|d| d.ended.0 == d.loads)).await;
            let desk = self.seerr();
            return match &desk.ended {
                (last, Some(e)) if *last == desk.loads => Err(e.clone()),
                _ => Ok(()),
            };
        }
        let titles = {
            let mut desk = self.seerr();
            if desk.loads != load {
                return Ok(());
            }
            match answer {
                Ok((user, page)) => {
                    self.seerr_link.is_user(&seerr, &user);
                    desk.list.arrived(what, user, page);
                    desk.ended = (load, None);
                    let (unread, _) = std::mem::take(&mut desk.unread);
                    desk.list.read_again(&unread);
                    desk.list.wanted_titles()
                }
                Err(e) => {
                    desk.list.failed();
                    let e = failed_for_now("Couldn't load the requests from Seerr", &e);
                    desk.ended = (load, Some(e.clone()));
                    drop(desk);
                    self.answered.notify_waiters();
                    return Err(e);
                }
            }
        };
        self.answered.notify_waiters();
        self.requests_changed();
        for key in titles {
            let (inner, seerr) = (self.clone(), seerr.clone());
            self.rt.spawn(async move {
                let (title, missed) = again::noting(request_list::read_title(&seerr, key)).await;
                if !inner.is_connected_to(&seerr) {
                    return;
                }
                {
                    let mut desk = inner.seerr();
                    desk.list.title_arrived(key, title);
                    if let Some(new) = missed {
                        desk.unread.0.push(key);
                        desk.unread.1 = Some(desk.unread.1.map_or(new, |old| old.and(new)));
                    }
                }
                inner.requests_changed();
            });
        }
        Ok(())
    }

    fn is_connected_to(&self, seerr: &Client) -> bool {
        self.seerr_client().is_ok_and(|c| c.base_url() == seerr.base_url())
    }

    /// Which parts of the title `id` are still asked for without `request`. None
    /// of them where the list doesn't say which seasons that one is for. `None`:
    /// it was for 4K, which nothing here is.
    fn still_asked(&self, id: &str, request: u64) -> Option<HashSet<String>> {
        let (gone, parts) = {
            let desk = self.seerr();
            let Some(gone) = desk.list.get(request).filter(|r| r.is_4k || !r.seasons.is_empty()).cloned() else { return Some(HashSet::new()) };
            (gone, desk.parts.get(id).cloned().unwrap_or_default())
        };
        if gone.is_4k {
            return None;
        }
        let season = |part: &str| match part.strip_prefix(id).and_then(|n| n.strip_prefix('/')) {
            Some(n) => n.parse().ok(),
            None => match EntryId::parse(part).and_then(|e| self.target_of(e)).and_then(|t| t.of()) {
                Some(Of::Season(n)) => Some(n),
                _ => None,
            },
        };
        Some(parts.into_iter().filter(|p| season(p).is_some_and(|n| !gone.seasons.contains(&n))).collect())
    }

    /// Changes request `id`, for the title `key` called `name`. False when
    /// nothing was asked of Seerr, or it is no longer connected.
    async fn change_request(self: &Arc<Self>, id: u64, key: Key, name: String, action: Action) -> bool {
        let Ok(seerr) = self.seerr_client() else { return false };
        if !self.seerr().list.begin(id) {
            return false;
        }
        self.requests_changed();
        let result = action.send(&seerr, id).await;
        if !self.is_connected_to(&seerr) {
            return false;
        }
        let done = match &result {
            Ok(()) => Some(action),
            // Someone was quicker, here or in Seerr.
            Err(SeerrError::NotFound(_)) => Some(Action::Delete),
            Err(_) => None,
        };
        let title_id = format!("{}:{}", media_type_str(key.0), key.1);
        let left = done.filter(|a| matches!(a, Action::Delete | Action::Decline)).and_then(|_| self.still_asked(&title_id, id));
        self.show_seerr(|d| {
            d.list.end(id);
            if let Some(action) = done {
                d.list.apply(id, action);
                d.shown.changes += 1;
            }
            match left {
                Some(left) if left.is_empty() => {
                    d.requested.remove(&title_id);
                    d.parts.remove(&title_id);
                }
                Some(left) => drop(d.parts.insert(title_id, left)),
                None => {}
            }
        });
        self.requests_changed();
        match result {
            Ok(()) => {
                let message = match action {
                    Action::Approve => format!("Approved {name}"),
                    Action::Decline => format!("Declined {name}"),
                    Action::Retry => format!("Sent {name} to {} again", arr(key.0)),
                    Action::Delete => format!("Deleted the request for {name}"),
                };
                self.tell_seerr(message, false, None, Some(MessageGroup::Requests));
            }
            Err(e) => match overtaken(&e, action, &name) {
                Some(message) => self.say_seerr(message, false, None),
                None => {
                    log::warn!("seerr request {id}, {action:?}: {e}");
                    let message = format!("Couldn't {} the request for {name}: {}.", action.verb(), refusal(&e));
                    self.say_seerr(message, true, None);
                }
            },
        }
        true
    }
}

#[cfg(test)]
#[path = "tests/seerr.rs"]
pub(crate) mod tests;
