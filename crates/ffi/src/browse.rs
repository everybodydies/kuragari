//! Home, libraries, details and search.

use std::collections::HashMap;
use std::sync::{Arc, MutexGuard};

use jellyfin::{Client, ImageType, Item, ItemKind, ItemsQuery};
use kuragari_core::again::{note, noting};
use kuragari_core::away;
use kuragari_core::bonus;
use kuragari_core::browse::{self as core, Picks, Watched, collection_kind, favourites_query, kinds_of};
use kuragari_core::cards::{self, BACKDROP_W, CardData, HeroData};
use kuragari_core::details::{count_seasons, details_text, opens_at, season_of};
use kuragari_core::errors::log_failure;
use kuragari_core::facts::remaining_secs;
use kuragari_core::home::{self, OnHome, is_media_library, next_up_beside};
use kuragari_core::marking::{is_special, left_to_mark};
use kuragari_core::people::crew;
use kuragari_core::play::{has_file, still_next};
use kuragari_core::recent;
use kuragari_core::rewatch;
use kuragari_core::tracking::may_stand;
use kuragari_core::versions::{self, Offer, Which};
use serde::{Deserialize, Serialize};

use crate::about::{BasedOn, Fact, badges, own_facts};
use crate::people::{Face, faces, seerr_id};
use crate::{Again, Inner, Kuragari, Result, RewatchChoice};

/// Cards in one row of Home.
const ROW: u32 = 16;
/// Titles in Home's Favourites row.
const FAVOURITES: u32 = 50;
/// Titles in one page of a library.
/// The most titles one page brings.
const MOST: u32 = 1000;
/// The filters of a library, followed by its id.
const FILTERS_KEY: &str = "library.filters.";
/// The `kind` of a [`Library`] that is a collection.
const COLLECTION: &str = "collection";
/// Results of one search.
const RESULTS: u32 = 40;
/// Image widths, about 2 to 3 times the size on screen.
const STILL_W: u32 = 480;

/// One poster or wide picture with its lines of text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct Card {
    pub id: String,
    /// "movie", "series", "season", "episode", "collection", "folder", "extra" or "other".
    pub kind: String,
    pub title: String,
    pub subtitle: String,
    /// What "Hide spoilers" shows in their place until an episode is started.
    pub safe_title: String,
    pub safe_subtitle: String,
    pub image_url: Option<String>,
    /// The image is an episode's own picture, which "Hide spoilers" blurs.
    pub still: bool,
    /// Of an episode: its show's, small, or the show's poster. It is
    /// behind the page the card opens until that has loaded.
    #[uniffi(default = None)]
    pub backdrop_url: Option<String>,
    /// The title as a picture, if the server has one: its page opens with it.
    #[uniffi(default = None)]
    pub logo_url: Option<String>,
    /// How far it was watched, 0 to 1.
    pub progress: f32,
    /// It has a resume point, also if it was watched before, when `progress`
    /// is 0.
    pub started: bool,
    pub played: bool,
    /// Episodes left to watch.
    pub unplayed: i32,
    pub favourite: bool,
    /// It stands for the last episode of a season.
    #[uniffi(default = false)]
    pub finale: bool,
    /// The show of an episode whose `title` is its own name.
    #[uniffi(default = "")]
    pub series: String,
    /// An episode that the server only knows about.
    #[uniffi(default = false)]
    pub missing: bool,
}

impl From<CardData> for Card {
    fn from(c: CardData) -> Self {
        Self {
            id: c.id,
            kind: c.kind.into(),
            title: c.title,
            subtitle: c.subtitle,
            safe_title: c.safe_title,
            safe_subtitle: c.safe_subtitle,
            image_url: c.image_url,
            still: c.still,
            backdrop_url: c.backdrop_url,
            logo_url: c.logo_url,
            progress: c.progress,
            started: c.started,
            played: c.played,
            unplayed: c.unplayed,
            favourite: c.favourite,
            finale: false,
            series: String::new(),
            missing: false,
        }
    }
}

impl Card {
    /// How far it was watched is as on `now`, a card of the same title.
    pub(crate) fn go_on_from(&mut self, now: &CardData) {
        self.subtitle.clone_from(&now.subtitle);
        self.safe_subtitle.clone_from(&now.safe_subtitle);
        (self.progress, self.started, self.played) = (now.progress, now.started, now.played);
    }
}

/// A title at the top of Home.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct Hero {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub meta: String,
    pub safe_meta: String,
    pub overview: String,
    pub backdrop_url: Option<String>,
    /// The backdrop is the own picture of an episode that isn't started.
    pub still: bool,
    pub poster_url: Option<String>,
    /// The title as a picture, if the server has one.
    #[uniffi(default = None)]
    pub logo_url: Option<String>,
    pub progress: f32,
    /// It has a resume point, also if it was watched before, when `progress`
    /// is 0.
    #[uniffi(default = false)]
    pub resumes: bool,
}

impl Hero {
    /// As [`Card::go_on_from`].
    pub(crate) fn go_on_from(&mut self, now: &HeroData) {
        self.meta.clone_from(&now.meta);
        self.safe_meta.clone_from(&now.safe_meta);
        (self.progress, self.resumes, self.still) = (now.progress, now.resumes, self.still && now.still);
    }
}

impl From<HeroData> for Hero {
    fn from(h: HeroData) -> Self {
        Self {
            id: h.id,
            kind: h.kind.into(),
            title: h.title,
            meta: h.meta,
            safe_meta: h.safe_meta,
            overview: h.overview,
            backdrop_url: h.backdrop_url,
            still: h.still,
            poster_url: h.poster_url,
            logo_url: h.logo_url,
            progress: h.progress,
            resumes: h.resumes,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct HomeRow {
    /// Stays the same between loads.
    pub key: String,
    pub title: String,
    /// Wide pictures instead of posters.
    pub wide: bool,
    pub cards: Vec<Card>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct Home {
    pub heroes: Vec<Hero>,
    pub rows: Vec<HomeRow>,
    /// A row couldn't be loaded, and may be later.
    #[uniffi(default = None)]
    #[serde(skip)]
    pub again: Option<Again>,
    /// Some of it didn't load, and is as it was before.
    #[uniffi(default = false)]
    #[serde(skip)]
    pub kept: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Library {
    pub id: String,
    pub name: String,
    /// "movies", "tvshows", "boxsets", "homevideos", "musicvideos" or "mixed".
    /// "collection" for a collection or folder, whose page filters it.
    pub kind: String,
    /// It has more than shows and collections: titles that are half watched
    /// or have a picture quality.
    pub films: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum LibrarySort {
    #[default]
    Title,
    Added,
    Released,
    Rating,
    Watched,
}

impl LibrarySort {
    fn key(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Added => "added",
            Self::Released => "released",
            Self::Rating => "rating",
            Self::Watched => "watched",
        }
    }
}

/// The order of a library and what it shows. Nothing picked shows all of it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct LibraryFilters {
    pub sort: LibrarySort,
    pub descending: bool,
    /// "" for all, "unwatched", "watched" or "progress".
    pub watched: String,
    pub favourites: bool,
    pub genres: Vec<String>,
    /// 1990 for the nineties.
    pub decades: Vec<i32>,
    /// The lowest rating out of 10 that shows, 0 for all.
    pub rating: u8,
    pub uhd: bool,
    pub hdr: bool,
}

impl LibraryFilters {
    fn picks(&self) -> Picks<'_> {
        Picks {
            sort: self.sort.key(),
            descending: self.descending,
            watched: match self.watched.as_str() {
                "unwatched" => Watched::Unwatched,
                "watched" => Watched::Watched,
                "progress" => Watched::InProgress,
                _ => Watched::Any,
            },
            favourites: self.favourites,
            genres: self.genres.iter().map(String::as_str).collect(),
            decades: self.decades.clone(),
            rating: (self.rating > 0).then_some(self.rating.into()),
            uhd: self.uhd,
            hdr: self.hdr,
        }
    }
}

/// As [`kinds_of`]. Nothing for a collection or a folder, which lists all that
/// is right in it.
fn kinds_of_library(library: &Library) -> Vec<ItemKind> {
    if library.kind == COLLECTION { Vec::new() } else { kinds_of(&library.kind) }
}

fn listing(library: &Library, filters: &LibraryFilters, kinds: Vec<ItemKind>) -> ItemsQuery {
    let query = filters.picks().query(&kinds).parent(library.id.clone());
    if kinds.is_empty() { query } else { query.types(kinds).recursive(true) }
}

/// What a library can be filtered by, as the server lists it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LibraryChoices {
    /// By name.
    pub genres: Vec<String>,
    /// Newest first.
    pub decades: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LibraryPage {
    pub cards: Vec<Card>,
    /// Where the next page starts, `None` after the last one. With HDR picked
    /// a page can be empty and have a next one.
    pub next: Option<u32>,
    /// How many titles the filters leave, `None` with HDR picked: the server
    /// can't tell.
    #[uniffi(default = None)]
    pub total: Option<u32>,
}

/// Where the titles with a letter begin in a library sorted by title.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LetterPlace {
    /// The first one's.
    pub id: String,
    /// How many titles the server counts before it: how much there is to
    /// load. Only `id` says where it is.
    pub before: u32,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Season {
    pub id: String,
    pub name: String,
    /// 0 for specials.
    pub number: Option<i32>,
    pub played: bool,
    pub unplayed: i32,
    /// A season before this one still has something to watch. Specials come
    /// before nothing and after nothing.
    pub behind: bool,
    /// The server only knows that there is one: no episode of it is there.
    #[uniffi(default = false)]
    pub empty: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Details {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub subtitle: String,
    pub meta: String,
    /// The end of `meta`, for who shows them in a line of their own.
    #[uniffi(default = "")]
    pub genres: String,
    pub overview: String,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    /// The title as a picture, if the server has one.
    #[uniffi(default = None)]
    pub logo_url: Option<String>,
    pub played: bool,
    pub favourite: bool,
    pub progress: f32,
    pub progress_label: String,
    pub safe_progress_label: String,
    pub play_label: String,
    pub can_play: bool,
    pub can_restart: bool,
    pub seasons: Vec<Season>,
    /// What of a show can be watched again; empty while it isn't finished.
    pub rewatch: Vec<RewatchChoice>,
    /// "Rewatching · 3 of 28", in place of Watched. Empty: not rewatching.
    pub rewatch_label: String,
    /// The season to show first, an index into `seasons`.
    pub initial_season: u32,
    /// The episode that was opened. The page is about it: Play starts it.
    pub opened: Option<Opened>,
    /// What a collection or folder holds.
    pub items: Vec<Card>,
    /// "Denis Villeneuve, Jon Spaihts", or "".
    pub directors: String,
    pub writers: String,
    pub cast: Vec<Face>,
    /// Seerr's id of it, for [`Kuragari::person_titles`].
    pub seerr_id: Option<String>,
    /// The quality of its file: "4K", "Dolby Vision", "Atmos", "7.1". Of a
    /// show, the one of `next_episode`'s; empty until
    /// [`Kuragari::quality`] tells.
    pub badges: Vec<String>,
    /// Seconds of a film left to watch, for [`crate::about::ends_at`].
    pub seconds_left: Option<f64>,
    pub facts: Vec<Fact>,
    /// What it was made from, as far as the server says.
    #[uniffi(default = None)]
    pub based_on: Option<BasedOn>,
    /// The episode that Play starts.
    pub next_episode: Option<String>,
    /// "S2 · E5" of it, or "".
    #[uniffi(default = "")]
    pub next_code: String,
    /// The files to choose from, if it or that episode has more than one.
    pub versions: Option<Versions>,
    /// A connected service may have it: keep a place for where it stands
    /// until [`Kuragari::title_tracking`] tells.
    #[uniffi(default = true)]
    pub may_stand: bool,
    #[uniffi(default = None)]
    pub trailer: Option<Trailer>,
    /// Whether this account may delete it from the server:
    /// [`Kuragari::server_delete_choices`].
    #[uniffi(default = false)]
    pub can_delete: bool,
    /// It is anime, as far as that is known by now: [`Kuragari::songs`].
    #[uniffi(default = false)]
    pub has_songs: bool,
    /// Of a [remembered](Kuragari::remembered_details) page: says that the rest
    /// waits for the server. Empty when all of it is there.
    #[uniffi(default = "")]
    pub rest: String,
}

/// Where a title's trailer is.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum Trailer {
    /// On the server: [`Kuragari::trailer_file`] says which video it is.
    File,
    /// A page on the web, mostly YouTube.
    Link { url: String },
}

impl From<bonus::Trailer> for Trailer {
    fn from(t: bonus::Trailer) -> Self {
        match t {
            bonus::Trailer::File => Trailer::File,
            bonus::Trailer::Link(url) => Trailer::Link { url },
        }
    }
}

/// What a mark that waits for the server makes of a title.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct WaitingMark {
    pub played: bool,
    /// Where it was left goes also if it is `played` already.
    pub clears: bool,
}

/// An episode that leads to its show's page.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Opened {
    pub id: String,
    pub overview: String,
    pub played: bool,
}

/// A title with more than one file, like one in 4K and one in 1080p.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Versions {
    /// The film or episode they are of, for [`Kuragari::pick_version`].
    pub of: String,
    /// "S1 · E3" for an episode, else empty.
    pub episode: String,
    /// "Plays and downloads this version."
    pub note: String,
    /// The largest picture first.
    pub files: Vec<Version>,
    /// The one that plays, an index into `files`.
    pub chosen: u32,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Version {
    pub id: String,
    /// "2160p", "Director's Cut".
    pub name: String,
    /// "4K · HDR10 · 62.0 GB · Downloaded".
    pub detail: String,
}

impl From<Offer> for Versions {
    fn from(o: Offer) -> Self {
        Self {
            episode: if o.is_episode() { cards::episode_code(&o.item) } else { String::new() },
            of: o.item.id,
            note: o.heading,
            files: o.rows.into_iter().map(|r| Version { id: r.id, name: r.name, detail: r.detail }).collect(),
            chosen: o.chosen as u32,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Episode {
    pub id: String,
    /// "E3", empty without a number.
    pub number: String,
    pub title: String,
    pub safe_title: String,
    pub overview: String,
    pub runtime: String,
    /// "Filler" or "Recap", or "".
    pub filler: String,
    pub image_url: Option<String>,
    pub progress: f32,
    /// It has a resume point, also if it was watched before, when `progress`
    /// is 0.
    pub started: bool,
    pub played: bool,
    /// One before it in the season still is to be watched.
    pub behind: bool,
    /// A special listed inside a regular season, or the other way round: what
    /// is up to it isn't what comes before it in the list.
    pub apart: bool,
    /// The server lists it without having the file: it can't be played.
    pub missing: bool,
}

#[uniffi::export]
impl Kuragari {
    /// `showing` is the Home on the screen: what doesn't load stays as it is
    /// there.
    pub async fn home(&self, showing: Option<Home>) -> Result<Home> {
        let inner = self.inner.clone();
        self.ask(move |client| async move {
            let (loaded, missed) = noting(load_home(&inner, &client)).await;
            let home = inner.keep_home(&client, loaded?, showing, missed.is_none());
            Ok(Home { again: missed.map(Into::into), ..home })
        })
        .await
    }

    pub async fn libraries(&self) -> Result<Vec<Library>> {
        let asked = self.ask_or_remembered(|client| async move {
            let views = client.user_views().await?;
            Ok(views
                .into_iter()
                .filter(is_media_library)
                .map(|v| {
                    let kind = collection_kind(&v);
                    Library { kind: kind.into(), films: !matches!(kind, "tvshows" | "boxsets"), id: v.id, name: v.name }
                })
                .collect())
        });
        Ok(asked.await?.0)
    }

    /// How `library` was sorted and filtered last.
    pub fn library_filters(&self, library: String) -> LibraryFilters {
        let saved = self.inner.store.get(&format!("{FILTERS_KEY}{library}")).unwrap_or_else(|e| {
            log::warn!("reading a library's filters: {e}");
            None
        });
        saved.unwrap_or_default()
    }

    pub fn set_library_filters(&self, library: String, filters: LibraryFilters) {
        log_failure("saving a library's filters", self.inner.store.set(&format!("{FILTERS_KEY}{library}"), &filters));
    }

    pub async fn library_choices(&self, library: Library) -> Result<LibraryChoices> {
        let mut kinds = kinds_of_library(&library);
        if kinds.is_empty() {
            // The server looks at all that is under a collection: the years of a
            // show's episodes would match nothing that is right in it.
            kinds = vec![ItemKind::Movie, ItemKind::Series, ItemKind::Video, ItemKind::MusicVideo];
        }
        self.ask(move |client| async move {
            let found = client.query_filters(&library.id, &kinds).await?;
            let mut genres = found.genres;
            genres.sort_by_key(|g| g.to_lowercase());
            Ok(LibraryChoices { genres, decades: core::decades(&found.years) })
        })
        .await
    }

    /// [`Self::library_page`] as the server sent it since the app was started,
    /// for while it is away. `None`: it didn't.
    pub async fn remembered_library_page(&self, library: Library, filters: LibraryFilters, start: u32, most: u32) -> Option<LibraryPage> {
        self.remember(move |client| async move { read_library_page(&client, &library, &filters, start, most, || true).await }).await
    }

    /// One page of a library's titles from `start` on.
    /// `most`: how many titles to bring at once, at most 1000.
    #[uniffi::method(default(most = 60))]
    pub async fn library_page(&self, library: Library, filters: LibraryFilters, start: u32, most: u32) -> Result<LibraryPage> {
        let inner = self.inner.clone();
        let asked = Some((library.id.clone(), filters.clone()));
        inner.browsing().clone_from(&asked);
        self.ask(move |client| async move {
            let page = read_library_page(&client, &library, &filters, start, most, || *inner.browsing() == asked);
            away::unless_gone(&client, page).await
        })
        .await
    }

    /// Where the titles with `letter` begin in `library`, sorted by title.
    /// `None`: it has none.
    pub async fn library_letter(&self, library: Library, filters: LibraryFilters, letter: String) -> Result<Option<LetterPlace>> {
        self.ask(move |client| async move {
            let kinds = kinds_of_library(&library);
            let listing = listing(&library, &filters, kinds);
            // Only from the end is it needed how many there are.
            let total = if filters.descending { client.items(&listing.clone().limit(1)).await?.total_record_count } else { 0 };
            let found = core::first_with(&client, listing, &letter.to_lowercase(), filters.descending, total).await?;
            Ok(found.map(|(id, before)| LetterPlace { id, before }))
        })
        .await
    }

    /// A title's page. A season or an episode opens its show there.
    pub async fn details(&self, id: String) -> Result<Details> {
        let inner = self.inner.clone();
        self.ask(move |client| async move { away::unless_gone(&client, load_details(&inner, &client, &id)).await }).await
    }

    /// [`Self::details`] from what the server said since the app was started,
    /// for while it is away: the whole page, or what lists told of the title.
    /// `None`: nothing did.
    pub async fn remembered_details(&self, id: String) -> Option<Details> {
        let inner = self.inner.clone();
        self.remember(move |client| async move { load_details(&inner, &client, &id).await }).await
    }

    pub async fn episodes(&self, series_id: String, season_id: String) -> Result<Vec<Episode>> {
        let inner = self.inner.clone();
        self.ask(move |client| async move { away::unless_gone(&client, load_episodes(&inner, &client, &series_id, &season_id)).await }).await
    }

    /// [`Self::episodes`] in the same way. `None`: the season wasn't opened.
    pub async fn remembered_episodes(&self, series_id: String, season_id: String) -> Option<Vec<Episode>> {
        let inner = self.inner.clone();
        self.remember(move |client| async move { load_episodes(&inner, &client, &series_id, &season_id).await }).await
    }

    /// Which episodes of a show are filler or a recap, by id with their label:
    /// [`Kuragari::episodes`] may not have known them yet. `ids`: the ones on
    /// the screen. It can take a moment. Without an answer it is what was known.
    pub async fn filler_labels(&self, series_id: String, ids: Vec<String>) -> Option<HashMap<String, String>> {
        let inner = self.inner.clone();
        self.run(async move {
            let client = inner.client()?;
            let before = kuragari_core::filler::kept(&inner.store, &series_id);
            let marks = kuragari_core::filler::look(&inner, &client, &series_id, &ids).await;
            // The page's downloads say it too.
            if marks != before {
                inner.show_downloads_again();
            }
            Ok(marks.labels().map(|(id, label)| (id.to_owned(), label.to_owned())).collect())
        })
        .await
        .ok()
    }

    /// Plays and downloads the file `version` of the film or episode `id` from
    /// now on. A show's other episodes follow where they have it.
    pub async fn pick_version(&self, id: String, version: String) -> Result<()> {
        let inner = self.inner.clone();
        self.ask(move |client| async move {
            let item = client.item(&id).await?;
            if let Err(e) = versions::choose(&inner.store, &item, &version) {
                log::warn!("saving the picked version: {e}");
                return Ok(Err(crate::Error::failed("Couldn't save your pick.")));
            }
            Ok(Ok(()))
        })
        .await?
    }

    /// The last few searches, newest first.
    pub fn recent_searches(&self) -> Vec<String> {
        self.inner.change_recent(|_| {})
    }

    /// Someone went on with what `text` found.
    pub fn remember_search(&self, text: String) {
        self.inner.change_recent(|list| recent::remember(list, &text));
    }

    /// `text`: one of them, `None` for all.
    pub fn forget_search(&self, text: Option<String>) {
        self.inner.change_recent(|list| list.retain(|q| text.as_ref().is_some_and(|t| t != q)));
    }

    pub async fn search(&self, text: String) -> Result<Vec<Card>> {
        let text = text.trim().to_string();
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let inner = self.inner.clone();
        self.ask(move |client| async move {
            let kinds = [ItemKind::Movie, ItemKind::Series, ItemKind::Episode];
            let mut found = client.search_kinds(&text, &kinds, RESULTS).await?;
            inner.show_kept_marks(&mut found);
            Ok(found
                .iter()
                .map(|i| {
                    let mut card = cards::poster_card(&client, i);
                    card.subtitle = cards::search_subtitle(card.kind, &card.subtitle);
                    let mut card = Card::from(card);
                    // Its page opens with the show's name at once.
                    if i.kind == ItemKind::Episode {
                        card.series = i.series_name.clone().unwrap_or_default();
                        card.missing = !has_file(i);
                    }
                    card
                })
                .collect())
        })
        .await
    }

    /// What the marks that wait for the server make of titles, by id. Laid over
    /// pages that can't load again meanwhile.
    pub fn marks_waiting(&self) -> HashMap<String, WaitingMark> {
        self.inner.marks_waiting().into_iter().map(|(id, w)| (id, WaitingMark { played: w.played, clears: w.clears })).collect()
    }

    pub async fn set_favourite(&self, id: String, favourite: bool) -> Result<()> {
        let inner = self.inner.clone();
        self.ask(move |client| async move {
            client.set_favorite(&id, favourite).await?;
            kuragari_core::anime_match::set_favourite(&id, favourite);
            inner.calendar_favourite(&id, favourite);
            inner.lists_favourite(&id, favourite);
            inner.show_downloads_again();
            Ok(())
        })
        .await
    }
}

impl Inner {
    fn browsing(&self) -> MutexGuard<'_, Option<(String, LibraryFilters)>> {
        self.browsing.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Inner {
    /// Those of whoever is signed in.
    fn change_recent(&self, change: impl FnOnce(&mut Vec<String>)) -> Vec<String> {
        let account = self.client().ok().and_then(|c| c.session()).map(|s| (s.server_id, s.user_id));
        recent::update(&self.store, account.as_ref(), change)
    }
}

/// What the server said Home has.
pub(crate) struct LoadedHome {
    pub(crate) home: Home,
    /// What it was made of.
    pub(crate) sent: OnHome,
    /// Rows it didn't answer for, by key.
    pub(crate) missing: Vec<String>,
    /// What the banner comes from didn't load.
    pub(crate) heroes_missing: bool,
    /// Every row that is on, by key, as they go from the top.
    pub(crate) order: Vec<String>,
}

async fn load_home(inner: &Arc<Inner>, client: &Client) -> jellyfin::Result<LoadedHome> {
    let choices = inner.home_choices();
    let shows = |key: &str| choices.rows.shows(key);
    let favourites = async {
        // Not asked for when it's off.
        if !shows(home::FAVOURITES) {
            return Ok(Vec::new());
        }
        client.items(&favourites_query(FAVOURITES)).await.map(|p| p.items)
    };
    let (resume, next_up, favourites, views) = tokio::join!(
        client.resume_items(ROW),
        client.next_up(ROW),
        favourites,
        client.user_views()
    );
    let views = views?;
    // A row that fails doesn't hide the others, except when the session is over.
    // Then it isn't known that there is nothing to go on with.
    let (resume_failed, next_up_failed) = (resume.is_err(), next_up.is_err());
    let failed = resume_failed || next_up_failed;
    let mut missing = Vec::new();
    let mut or_missing = |key: &str, items: jellyfin::Result<Vec<Item>>| {
        if items.is_err() && shows(key) {
            missing.push(key.to_owned());
        }
        or_empty(key, items)
    };
    let mut sent = OnHome::default();
    // The server may not know yet what was watched here a moment ago.
    let with_unsent = |i: Item| inner.with_unsent(i);
    let resume = or_missing(home::CONTINUE, resume)?;
    sent.add(&resume);
    let resume = home::go_on_with(resume, with_unsent);
    let next_up = or_missing(home::NEXT_UP, next_up)?;
    let next_up = rewatch::with_next_up(inner, client, next_up).await;
    sent.add(&next_up);
    let next_up = home::go_on_with(next_up, with_unsent);
    let favourites = or_missing(home::FAVOURITES, favourites)?;
    sent.add(&favourites);
    let views: Vec<Item> = views.into_iter().filter(is_media_library).collect();
    inner.know_libraries(client, views.iter().map(|v| (v.id.clone(), v.name.clone())).collect());
    let latest: Vec<_> = views
        .into_iter()
        .filter(|v| shows(&home::latest_key(&v.id)))
        .map(|v| {
            let client = client.clone();
            tokio::spawn(async move { (client.latest(Some(&v.id), ROW).await, v) })
        })
        .collect();

    let new = if choices.banner && resume.is_empty() && next_up.is_empty() && !failed {
        home::new_titles(client).await
    } else {
        Ok(Vec::new())
    };
    let heroes_missing = choices.banner && (resume_failed || next_up_failed && resume.is_empty() || new.is_err());
    let new = or_empty("new titles", new)?;
    sent.add(&new);
    let heroes = [&resume, &next_up, &new].into_iter().find(|i| !i.is_empty()).unwrap_or(&new);
    let heroes = heroes.iter().take(if choices.banner { home::HEROES as usize } else { 0 }).map(|i| cards::hero_from(client, i).into()).collect();
    let wide = |i: &Item| {
        let mut card = Card::from(cards::wide_card(client, i));
        // Rather a cut poster than none.
        if card.image_url.is_none() {
            card.image_url = cards::poster_card(client, i).image_url;
        }
        card
    };
    let poster = |i: &Item| Card::from(cards::poster_card(client, i));
    // With Continue Watching off, Next Up is where they show.
    let in_progress: &[Item] = if shows(home::CONTINUE) { &resume } else { &[] };
    let row = |key: &str, title: &str, wide: bool, cards: Vec<Card>| HomeRow {
        key: key.into(),
        title: title.into(),
        wide,
        cards,
    };
    let mut rows = vec![
        row(home::CONTINUE, "Continue Watching", true, resume.iter().map(wide).collect()),
        row(home::NEXT_UP, "Next Up", true, next_up_beside(&next_up, in_progress).into_iter().map(wide).collect()),
        row(home::FAVOURITES, "Favourites", false, favourites.iter().map(poster).collect()),
    ];
    let mut order: Vec<String> = [home::CONTINUE, home::NEXT_UP, home::FAVOURITES].into_iter().filter(|k| shows(k)).map(Into::into).collect();
    for answer in latest {
        let Ok((items, view)) = answer.await else { continue };
        let key = home::latest_key(&view.id);
        let items = or_missing(&key, items)?;
        sent.add(&items);
        let title = format!("Recently Added in {}", view.name);
        rows.push(row(&key, &title, false, items.iter().map(poster).collect()));
        order.push(key);
    }
    rows.retain(|r| !r.cards.is_empty() && shows(&r.key));
    Ok(LoadedHome { home: Home { heroes, rows, again: None, kept: false }, sent, missing, heroes_missing, order })
}

fn or_empty(row: &str, items: jellyfin::Result<Vec<Item>>) -> jellyfin::Result<Vec<Item>> {
    match items {
        Err(e) if !matches!(e, jellyfin::Error::Unauthorized) => {
            log::warn!("{row}: {e}");
            note(&e);
            Ok(Vec::new())
        }
        answer => answer,
    }
}

/// What a season says while its episodes wait for the server.
#[uniffi::export]
pub fn rest_waits() -> String {
    away::REST.into()
}

/// What a library's list ends with while the next titles wait for the server.
#[uniffi::export]
pub fn more_waits() -> String {
    away::MORE.into()
}

async fn read_library_page(
    client: &Client,
    library: &Library,
    filters: &LibraryFilters,
    start: u32,
    most: u32,
    wanted: impl Fn() -> bool,
) -> jellyfin::Result<LibraryPage> {
    let query = listing(library, filters, kinds_of_library(library)).page(start, most.clamp(1, MOST));
    let counts = !core::sifts(&query);
    let found = core::read(client, query, wanted).await?;
    let today = kuragari_core::dates::today();
    let next = start + found.read;
    Ok(LibraryPage {
        cards: found.items.iter().map(|i| cards::library_card(client, i, filters.sort.key(), today).into()).collect(),
        next: (found.read > 0 && next < found.total).then_some(next),
        total: counts.then_some(found.total),
    })
}

async fn load_episodes(inner: &Arc<Inner>, client: &Client, series: &str, season: &str) -> jellyfin::Result<Vec<Episode>> {
    let mut episodes = versions::episodes(client, series, Some(season)).await?;
    inner.show_kept_marks(&mut episodes);
    let marks = kuragari_core::filler::kept(&inner.store, series);
    Ok(season_episodes(client, episodes, &marks))
}

async fn load_details(inner: &Arc<Inner>, client: &Client, id: &str) -> jellyfin::Result<Details> {
    // Whether what belongs to the title was all there.
    let mut whole = true;
    let mut or_waits = |items: jellyfin::Result<Vec<Item>>| match items {
        Err(jellyfin::Error::NotRemembered) => {
            whole = false;
            Ok(Vec::new())
        }
        items => items,
    };
    let mut item = client.item(id).await?;
    let mut opened = None;
    if matches!(item.kind, ItemKind::Season | ItemKind::Episode)
        && let Some(series) = item.series_id.clone()
    {
        let series = client.item(&series).await?;
        opened = Some(std::mem::replace(&mut item, series));
    }
    let mut rewatch_label = String::new();
    let (seasons, next_up) = if item.kind == ItemKind::Series {
        let (seasons, next_up) = tokio::join!(client.seasons(&item.id), client.next_up_for_series(&item.id));
        let mut seasons = or_waits(seasons)?;
        inner.show_kept_marks(&mut seasons);
        count_seasons(&mut item, &seasons);
        if !client.is_remembered() {
            inner.heard_of_series(&item);
        }
        let again = rewatch::shown(inner, client, &item.id).await;
        rewatch_label = again.label;
        (seasons, again.next.or(next_up.unwrap_or(None)))
    } else {
        (Vec::new(), None)
    };
    let mut items = if matches!(item.kind, ItemKind::BoxSet | ItemKind::Folder) {
        or_waits(client.collection_items(&item.id).await)?
    } else {
        Vec::new()
    };
    inner.show_kept_marks(items.iter_mut().chain([&mut item]).chain(&mut opened));
    let next_up = still_next(client, &item.id, next_up, |i| inner.show_kept_marks([i])).await.unwrap_or(None);
    let initial_season = opened
        .as_ref()
        .and_then(|o| season_of(o, &seasons))
        .unwrap_or_else(|| opens_at(&seasons, next_up.as_ref()));
    // For one that isn't there, the show's page is about what Play starts.
    let opened = opened.filter(|o| o.kind == ItemKind::Episode && has_file(o));
    let next_up = opened.clone().or(next_up);
    let settle = |i: Item| versions::settle(&inner.store, client, i, Which::Picked);
    let mut next_up = match next_up {
        Some(next) => Some(settle(next).await),
        None => None,
    };
    let mut item = settle(item).await;
    // Again: a chosen version comes from the server.
    inner.show_kept_marks([&mut item].into_iter().chain(&mut next_up));
    let playing = next_up.as_ref().unwrap_or(&item);
    let versions = Offer::new(playing, inner.downloaded_version(&playing.id).as_deref()).map(Into::into);
    let may_stand = may_stand(inner, &item, seasons.get(initial_season).and_then(|s| s.index_number)).await;
    let text = details_text(&item, next_up.as_ref());
    let (directors, writers) = crew(&item);
    let poster_url = cards::page_poster(client, &item);
    let backdrop_url =
        item.backdrop().map(|(id, tag)| client.image_url(id, ImageType::Backdrop, Some(BACKDROP_W), Some(tag)));
    whole &= !client.is_remembered() || client.remembers_all_of(&item.id);
    Ok(Details {
        rest: if whole { String::new() } else { away::REST.into() },
        badges: badges(next_up.as_ref().unwrap_or(&item)),
        seconds_left: matches!(item.kind, ItemKind::Movie | ItemKind::Video).then(|| remaining_secs(&item)).flatten(),
        facts: own_facts(&item),
        based_on: kuragari_core::based_on::BasedOn::of_keywords(&item.tags).map(Into::into),
        versions,
        may_stand,
        trailer: bonus::trailer(&item).map(Into::into),
        has_songs: kuragari_core::tracking::known_anime(&item),
        can_delete: item.can_delete && matches!(item.kind, ItemKind::Movie | ItemKind::Series),
        next_code: next_up.as_ref().map(cards::episode_code).unwrap_or_default(),
        next_episode: next_up.map(|e| e.id),
        kind: cards::kind_str(item.kind).into(),
        played: item.played(),
        favourite: cards::is_favourite(&item),
        subtitle: text.subtitle,
        meta: text.meta,
        genres: kuragari_core::details::genres_text(&item),
        progress: text.progress,
        progress_label: text.progress_label,
        safe_progress_label: text.safe_progress_label,
        play_label: text.play_label,
        can_play: text.can_play,
        can_restart: text.can_restart,
        poster_url,
        backdrop_url,
        logo_url: cards::logo_url(client, &item),
        initial_season: initial_season as u32,
        rewatch: rewatch::choices(&seasons).into_iter().map(Into::into).collect(),
        rewatch_label,
        seasons: with_behind(seasons)
            .map(|(behind, s)| Season {
                played: s.played(),
                unplayed: cards::unplayed_count(&s),
                behind,
                empty: is_empty(&s),
                number: s.index_number,
                id: s.id,
                name: s.name,
            })
            .collect(),
        opened: opened.map(|o| Opened {
            played: o.played(),
            overview: o.overview.unwrap_or_default(),
            id: o.id,
        }),
        items: items.iter().map(|i| cards::poster_card(client, i).into()).collect(),
        directors,
        writers,
        cast: faces(client, &item),
        seerr_id: matches!(item.kind, ItemKind::Movie | ItemKind::Series).then(|| seerr_id(&item)).flatten(),
        id: item.id,
        title: item.name,
        overview: item.overview.unwrap_or_default(),
    })
}

fn is_empty(season: &Item) -> bool {
    season.location_type.as_deref() == Some("Virtual")
}

/// Each season with whether one before it isn't watched.
fn with_behind(seasons: Vec<Item>) -> impl Iterator<Item = (bool, Item)> {
    let left: Vec<i32> = seasons
        .iter()
        .filter(|s| !s.played() && !is_empty(s))
        .filter_map(|s| s.index_number.filter(|n| *n > 0))
        .collect();
    seasons.into_iter().map(move |s| (s.index_number.is_some_and(|n| left.iter().any(|l| *l < n)), s))
}

fn season_episodes(client: &Client, list: Vec<Item>, marks: &kuragari_core::filler::Marks) -> Vec<Episode> {
    let specials = list.iter().all(is_special);
    let mut left = false;
    list.into_iter()
        .map(|e| {
            let special = is_special(&e);
            let apart = special != specials;
            let behind = left && !apart;
            left |= left_to_mark(&e, specials);
            let number = e.index_number;
            let mut shown = Episode { behind, apart, ..episode(client, e) };
            if special && apart {
                shown.number = cards::number_in_season(number, true);
                shown.safe_title = cards::name_in_season(number, true);
            }
            shown
            Episode { behind, apart, filler: marks.label(&e.id).into(), ..episode(client, e) }
        })
        .collect()
}

fn episode(client: &Client, e: Item) -> Episode {
    Episode {
        behind: false,
        apart: false,
        number: cards::number_in_season(e.index_number, false),
        filler: String::new(),
        number: e.index_number.map(|n| format!("E{n}")).unwrap_or_default(),
        safe_title: cards::episode_name(e.index_number),
        runtime: e.runtime_secs().map(cards::format_duration).unwrap_or_default(),
        image_url: e
            .image_tag(ImageType::Primary)
            .map(|tag| client.image_url(&e.id, ImageType::Primary, Some(STILL_W), Some(tag))),
        progress: cards::progress_of(&e),
        started: e.resume_position_ticks() > 0,
        missing: !has_file(&e),
        played: e.played(),
        id: e.id,
        title: e.name,
        overview: e.overview.unwrap_or_default(),
    }
}
