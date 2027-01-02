//! Downloads: films and episodes kept on the iPhone, and played without the
//! server.
//!
//! The list and its rules are in [`kuragari_core::downloads`]. iOS moves the
//! videos itself, so they go on while the app is closed: the app gives a
//! [`Transfers`], which gets a [`Transfer`] and answers with
//! [`Kuragari::transfer_progress`] and [`Kuragari::transfer_ended`]. After a
//! launch it says which it still has ([`Kuragari::transfers_found`]); nothing
//! starts before that.
//!
//! "Don't download over cellular" is iOS's to keep, transfer by transfer. One
//! asked for on cellular is made ready and waits, so it starts by itself on
//! Wi-Fi even with the app closed.

mod finished;
mod offline;
mod run;
mod shelf;
mod shows;
mod watching;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use jellyfin::{Client, ImageType, Item, ItemKind, MediaSource};
use kuragari_core::cards::{episode_name, format_duration};
use kuragari_core::downloads as core;
use kuragari_core::downloads::{
    Connection, Entry, Going, HELD_TOAST, Host as _, LocalPlayback, State, arranged, by_season, group, group_key, group_key_ref, has_picture, in_order, in_order_where, is_of, keep_arranged,
    Server, next_downloaded, no_space_status, plural, previous_downloaded, season_name, season_of, season_rows, seasons_of, show_meta, shown_item_name, shown_name,
    shown_state, size_text, space_summary, status_text, waits_for, is_audio,
};
use kuragari_core::marking::is_special;
use kuragari_core::play::has_file;
use kuragari_core::versions;
use serde::{Deserialize, Serialize};

pub use finished::FinishedQuestion;
pub use offline::DownloadedTitle;
pub(crate) use run::Desk;
pub(crate) use shelf::file_url;
use shelf::{Shelf, belongs};
pub(crate) use shelf::InPlay;
pub use shows::{AfterWatching, ShowDownloads};
use shows::{auto_of, syncs, whole_shows};

use crate::{News, Error, Inner, Kuragari, MessageAbout, MessageGroup, Result, Said};

/// Image widths, as the screens show them.
const POSTER_W: u32 = 360;
const STILL_W: u32 = 480;
/// How long the app is kept awake to get the next downloads going.
const SETTLE_WAIT: Duration = Duration::from_secs(20);

/// How long of that the server gets to answer: longer than a check from before
/// the app slept can still take.
const SERVER_WAIT: Duration = Duration::from_secs(15);

/// How long a title just marked is left alone.
const MARK_WAIT: Duration = Duration::from_secs(10);

/// A video for iOS to get.
#[derive(Clone, PartialEq, uniffi::Record)]
pub struct Transfer {
    /// The download it is for.
    pub id: String,
    pub url: String,
    /// The `Authorization` header. Never log it.
    pub authorization: String,
    /// Where the video goes. Until it is whole, what iOS needs to go on with
    /// it after a stop is kept there.
    pub part: String,
    /// It can go on where it stopped. A conversion always starts again.
    pub resumable: bool,
    /// The bytes to expect, roughly.
    pub estimate: Option<u64>,
    /// Only over Wi-Fi: not over cellular, nor another phone's hotspot.
    pub not_on_cellular: bool,
}

/// How a transfer ended.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum TransferEnd {
    /// The video is at its `part`.
    Arrived,
    /// It was asked to stop, and what's needed to go on is at its `part`.
    Stopped,
    /// The connection or the server went away.
    Lost,
    /// The server answered with an error.
    Refused { status: u16 },
    NotSaved { reason: String },
    /// There was no space for it on this iPhone.
    Full,
}

/// iOS's side of the downloads. Called on any thread.
#[uniffi::export(with_foreign)]
pub trait Transfers: Send + Sync {
    fn start(&self, transfer: Transfer);
    /// Answered with [`Kuragari::transfer_ended`] once nothing more is
    /// written, also when there is no such transfer.
    fn stop(&self, id: String);
    /// Free bytes for downloads on this iPhone. Never called on the main thread.
    fn free_space(&self) -> Option<u64>;
}

/// Hears of downloads. Called on any thread.
#[uniffi::export(with_foreign)]
pub trait DownloadsListener: Send + Sync {
    /// The list, a download's state, or what a show is set to.
    fn changed(&self);
    /// Only how far the running ones are: about twice a second for each.
    fn progressed(&self);
    /// Something to say for a moment. `group`: the switch that turns it off.
    /// `about`: it takes the place of one about the same.
    fn said(&self, message: String, error: bool, group: Option<MessageGroup>, about: Option<MessageAbout>);
    /// As `said`, with a button that takes the offer.
    fn offered(&self, message: String, offer: Arc<PlacesOffer>);
    /// Downloads finished that a notification can tell of.
    fn finished(&self, news: News);
    /// The server has something else now than the pages may show, without the
    /// user having changed it on one: they should load again.
    fn server_moved(&self);
}

/// Where titles were left on this iPhone, when another device had got further.
#[derive(uniffi::Object)]
pub struct PlacesOffer {
    desk: Desk,
    label: String,
    kept: Vec<core::Kept>,
}

#[uniffi::export]
impl PlacesOffer {
    /// What the button says.
    pub fn label(&self) -> String {
        self.label.clone()
    }

    /// It is on screen. Until then it comes again at the next start.
    pub fn shown(&self) {
        self.desk.shelf.forget_offers(&self.kept);
    }

    /// Uses those places after all.
    pub fn take(&self) {
        let Some(account) = self.desk.account() else { return };
        self.desk.shelf.list.use_places_from_here(&self.kept, &account);
        self.desk.changed();
        self.desk.shelf.sync_wake.notify_one();
    }
}

/// How the iPhone is online.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Link {
    Offline,
    /// Cellular, or another phone's hotspot.
    Cellular,
    Other,
}

/// The settings for downloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct DownloadSettings {
    pub not_on_cellular: bool,
    /// Mbit/s to convert to, 0 for the original file.
    pub quality: u32,
    /// The most space for downloads in GB, 0 for no limit.
    pub limit_gb: u32,
    /// How many download at the same time, 1 to 4.
    pub at_once: u32,
    pub after_watching: AfterWatching,
    /// Delete a show (Simkl) or season (AniList) once it is Completed and
    /// rated there. With neither connected, ask to once it is watched.
    pub delete_when_rated: bool,
    /// Deleting a whole show also turns off its auto-download.
    pub stop_auto_on_delete: bool,
    /// Auto-download the shows on the AniList Watching list: the next few
    /// episodes of each, up to a total of unwatched ones for all of them.
    pub auto_watching: bool,
    pub watching_per_show: u32,
    pub watching_total: u32,
    /// When their season runs out of episodes, the next one's first ones follow.
    #[uniffi(default = true)]
    pub watching_next_season: bool,
    /// The same for Simkl's Watching list, with the same numbers.
    #[uniffi(default = false)]
    pub auto_watching_simkl: bool,
    /// And MyAnimeList's.
    #[uniffi(default = false)]
    pub auto_watching_mal: bool,
    /// Replace downloads by themselves once the server has a newer file.
    #[uniffi(default = false)]
    pub auto_newer: bool,
    /// Also while the server is there. Otherwise a download plays only without
    /// it.
    #[uniffi(default = true)]
    pub plays_downloads: bool,
    /// Subtitle files next to the video on the server come along.
    #[uniffi(default = true)]
    pub subtitle_files: bool,
}

impl Default for DownloadSettings {
    fn default() -> Self {
        DownloadSettings {
            not_on_cellular: true,
            quality: 0,
            limit_gb: 0,
            at_once: 2,
            after_watching: AfterWatching::Keep,
            delete_when_rated: false,
            stop_auto_on_delete: true,
            auto_watching: false,
            watching_per_show: 3,
            watching_total: 20,
            watching_next_season: true,
            auto_watching_simkl: false,
            auto_watching_mal: false,
            auto_newer: false,
            plays_downloads: true,
            subtitle_files: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum DownloadSort {
    #[default]
    Added,
    Title,
    Size,
}

/// How far a show or film has been watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum DownloadSeen {
    Unwatched,
    Progress,
    Watched,
}

/// The order on the Downloads screen, and what shows there. `None` lets all
/// of it through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct DownloadFilters {
    pub sort: DownloadSort,
    pub descending: bool,
    pub seen: Option<DownloadSeen>,
    /// Whether it auto-downloads.
    pub auto: Option<bool>,
}

impl Default for DownloadFilters {
    fn default() -> Self {
        DownloadFilters { sort: DownloadSort::Added, descending: true, seen: None, auto: None }
    }
}

impl DownloadFilters {
    fn arrange(&self) -> core::Arrange {
        core::Arrange {
            sort: match self.sort {
                DownloadSort::Added => core::SortBy::Added,
                DownloadSort::Title => core::SortBy::Title,
                DownloadSort::Size => core::SortBy::Size,
            },
            descending: self.descending,
            watched: self.seen.map(|s| match s {
                DownloadSeen::Unwatched => core::Seen::Unwatched,
                DownloadSeen::Progress => core::Seen::Progress,
                DownloadSeen::Watched => core::Seen::Watched,
            }),
            auto: self.auto,
        }
    }
}

/// What the Downloads screen shows.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DownloadsPage {
    pub shows: Vec<DownloadCard>,
    pub films: Vec<DownloadCard>,
    pub filters: DownloadFilters,
    /// The filters leave some out.
    pub hiding: bool,
    /// "8.1 GB of 50 GB used · 120.0 GB free", or "".
    pub summary: String,
    /// What everything still to come waits for: "Waiting for Wi-Fi", or "".
    pub waiting: String,
    /// The saved list couldn't be read, so what is downloaded now isn't kept.
    pub unreadable: bool,
    /// Some show keeps its next episodes downloaded, or the Watching list's
    /// do.
    pub auto: bool,
    /// Every download by its title's id.
    pub marks: HashMap<String, DownloadMark>,
}

/// A download on its title's own page.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DownloadMark {
    /// "queued", "no-space", "downloading", "paused", "done" or "failed".
    pub state: String,
    pub progress: f32,
    /// "512 MB of 1.0 GB · 10 MB/s · 4 min left"
    pub status: String,
    /// "Newer file on the server · 3.1 GB": it has another file now than the one
    /// downloaded, for [`Kuragari::download_again`]. Else "".
    #[uniffi(default = "")]
    pub newer: String,
    /// That one downloads by itself.
    #[uniffi(default = false)]
    pub newer_comes: bool,
    /// It was made for another user, so it only goes on once they sign in.
    #[uniffi(default = false)]
    pub foreign: bool,
    /// Not done, but the copy of the older file still plays.
    #[uniffi(default = false)]
    pub old_plays: bool,
    /// How much of it is there.
    #[uniffi(default = 0)]
    pub bytes: u64,
    /// It is here, and what was watched of it still has to sync.
    #[uniffi(default = false)]
    pub unsynced: bool,
}

/// A film, or a show's downloads together.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DownloadCard {
    /// The film's id, or what [`Kuragari::downloaded_show`] takes.
    pub key: String,
    pub series: bool,
    pub title: String,
    pub subtitle: String,
    pub image_url: Option<String>,
    /// As in [`Card`](crate::Card).
    #[uniffi(default = None)]
    pub logo_url: Option<String>,
    /// As in [`DownloadMark`], or "" once all is there.
    pub state: String,
    pub progress: f32,
    pub watched: f32,
    pub played: bool,
    pub unwatched: u32,
    /// How many of its next episodes are kept downloaded, 0 for none.
    pub next: u32,
    /// Everything in it.
    pub ids: Vec<String>,
    pub can_pause: bool,
    pub can_resume: bool,
    pub play_id: Option<String>,
    /// "Resume S1 · E3".
    pub play_label: String,
    /// "6 episodes (8.1 GB)", or "4.2 GB" for a film.
    pub size: String,
    /// "2 newer files", or "Newer file · 3.1 GB" for a film: as in
    /// [`DownloadMark`], for all of it.
    #[uniffi(default = "")]
    pub newer: String,
    /// That one downloads by itself.
    #[uniffi(default = false)]
    pub newer_comes: bool,
    /// What was watched of a film still has to sync.
    #[uniffi(default = false)]
    pub unsynced: bool,
    /// What Play starts was begun: it can also play from the start.
    #[uniffi(default = false)]
    pub started: bool,
    /// Those that can be marked watched together, or the film itself.
    #[uniffi(default = [])]
    pub markable: Vec<String>,
    /// Those are all watched, so they can only be marked unwatched.
    #[uniffi(default = false)]
    pub unmarks: bool,
    /// A show's watched episodes, while others aren't watched yet.
    #[uniffi(default = [])]
    pub watched_ids: Vec<String>,
    /// Whether the show or film is a favourite. `None` while that can't be
    /// told or changed: see [`Kuragari::know_favourites`].
    #[uniffi(default = None)]
    pub favourite: Option<bool>,
}

/// A downloaded show's own page.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DownloadedShow {
    pub card: DownloadCard,
    /// "6 episodes from 2 seasons downloaded · 8.1 GB"
    pub meta: String,
    pub backdrop_url: Option<String>,
    pub seasons: Vec<DownloadedSeason>,
    /// The season of the episode Play starts.
    pub season: u32,
    /// Its episodes can be marked together. Saved without the show's id, the
    /// server can only be told of each by itself.
    pub marks_together: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DownloadedSeason {
    pub name: String,
    /// As the server counts them, which may name them otherwise.
    pub number: i32,
    pub episodes: Vec<DownloadedEpisode>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DownloadedEpisode {
    pub id: String,
    /// "E3", or "".
    pub number: String,
    pub title: String,
    /// What "Hide spoilers" shows in its place until it is started.
    pub safe_title: String,
    pub overview: String,
    pub runtime: String,
    /// "Filler" or "Recap", or "".
    pub filler: String,
    pub image_url: Option<String>,
    pub played: bool,
    pub watched: f32,
    /// As in [`Episode`](crate::browse::Episode).
    pub started: bool,
    /// One of the downloads before it still is to be watched.
    pub behind: bool,
    pub mark: DownloadMark,
}

/// A row of a show's Download menu.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DownloadOption {
    /// "All seasons", "Season 2".
    pub name: String,
    /// "5 more episodes", "Downloaded".
    pub note: String,
    /// Episodes a press downloads.
    pub left: u32,
    pub ids: Vec<String>,
}

/// What a press on Download did.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Added {
    pub message: String,
    /// The new downloads, for [`Kuragari::remove_downloads`] as Undo.
    pub ids: Vec<String>,
}

/// Downloads deleted, but still there for Undo.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Deleted {
    pub message: String,
    /// For [`Kuragari::undo_delete`] or [`Kuragari::finish_delete`].
    pub batch: u64,
}

#[uniffi::export]
impl Kuragari {
    /// Opens the downloads in `folder`. Only the first call does anything.
    pub fn start_downloads(
        &self,
        folder: String,
        transfers: Arc<dyn Transfers>,
        listener: Arc<dyn DownloadsListener>,
    ) -> Result<()> {
        let rt = self.handle()?;
        if self.inner.downloads.get().is_some() {
            return Ok(());
        }
        let shelf = Shelf::open(self.inner.store.clone(), folder.into(), transfers, listener);
        let desk = Desk { inner: self.inner.clone(), shelf: Arc::new(shelf) };
        if self.inner.downloads.set(desk.clone()).is_err() {
            return Ok(());
        }
        // In case the app ended between saving the settings and the rules.
        desk.follow_settings();
        desk.finish_deletes(|_, _| true);
        rt.spawn(desk.clone().watch_server());
        rt.spawn(desk.clone().follow_server());
        rt.spawn(desk.clone().tell_server());
        rt.spawn(desk.sync());
        Ok(())
    }

    /// The transfers iOS still has after a launch, by their downloads' ids.
    /// From here on, queued downloads start.
    pub fn transfers_found(&self, ids: Vec<String>) {
        let Some(desk) = self.inner.downloads.get() else { return };
        for id in ids {
            if !(if is_audio(&id) { desk.shelf.list.adopt_audio(&id) } else { desk.adopt(&id, None) }) {
                desk.shelf.transfers.stop(id);
            }
        }
        desk.shelf.ready.send_replace(true);
        desk.changed();
        desk.pump();
    }

    /// `bytes` of `id` have arrived, of `total` if the server said.
    pub fn transfer_progress(&self, id: String, bytes: u64, total: Option<u64>) {
        if let Some(desk) = self.inner.downloads.get() {
            desk.progress(&id, bytes, total);
        }
    }

    /// False: nobody knows this download any more, so its part file can go.
    pub fn transfer_ended(&self, id: String, end: TransferEnd) -> bool {
        let Some(desk) = self.inner.downloads.get() else { return true };
        if is_audio(&id) {
            return desk.audio_ended(id, end);
        }
        if let Some(tell) = desk.shelf.arrival(&id)
            && tell.send((end.clone(), desk.shelf.busy())).is_ok()
        {
            return true;
        }
        // While the app was closed. What broke off starts again by itself.
        end == TransferEnd::Arrived && desk.adopt(&id, Some(end)) || desk.shelf.knows(&id)
    }

    /// How the iPhone is online now.
    pub fn connection_changed(&self, link: Link) {
        let Some(desk) = self.inner.downloads.get() else { return };
        let now = match link {
            Link::Offline => Connection::None,
            Link::Cellular => Connection::Cellular,
            Link::Other => Connection::NotCellular,
        };
        // Also for another one of the same kind.
        if let Ok(client) = self.inner.client() {
            client.network_changed();
        }
        self.inner.set_online(now != Connection::None);
        if now != Connection::None {
            kuragari_core::tracking::look_again();
            self.inner.seerr_link.look_again();
        }
        if desk.shelf.set_link(now) != now {
            if now == Connection::None {
                desk.ask_server();
            }
            desk.shelf.listener.changed();
            desk.shelf.server_wake.notify_one();
            desk.shelf.sync_wake.notify_one();
            desk.pump();
        }
    }

    /// The app is in front again, or somebody signed in: looks at once
    /// whether the server is there, what was watched, and for new episodes.
    pub fn wake_downloads(&self) {
        let Some(desk) = self.inner.downloads.get() else { return };
        desk.shelf.server_wake.notify_one();
        desk.shelf.ask_shows();
    }

    /// The app is being left, or iOS woke it for its transfers: hands the next
    /// downloads to iOS, as far as there are free slots. Returns once that is
    /// done, so keep the app awake for it.
    pub async fn leave_downloads(&self) {
        self.hand_over(SETTLE_WAIT).await;
    }

    // What the screens show.

    /// `free`: the space left on the iPhone in bytes.
    pub fn downloads(&self, free: Option<u64>) -> DownloadsPage {
        let Some(desk) = self.inner.downloads.get() else {
            return DownloadsPage {
                shows: Vec::new(),
                films: Vec::new(),
                filters: DownloadFilters::default(),
                hiding: false,
                summary: String::new(),
                waiting: String::new(),
                unreadable: false,
                auto: false,
                marks: HashMap::new(),
            };
        };
        desk.page(free)
    }

    /// Whether Play on the title `id` finds a download without the server: its
    /// own, also of another version, or an episode of the show or season.
    pub fn plays_here(&self, id: String) -> bool {
        self.inner.downloaded(&id).or_else(|| self.inner.downloaded_of(&id)).is_some()
    }

    /// `None`: nothing of it is downloaded any more.
    pub fn downloaded_show(&self, key: String) -> Option<DownloadedShow> {
        self.inner.downloads.get()?.show(&key)
    }

    /// The Download menu of a show: its seasons, and all of them together.
    pub async fn download_options(&self, series_id: String) -> Result<Vec<DownloadOption>> {
        let Some(desk) = self.inner.downloads.get().cloned() else { return Ok(Vec::new()) };
        let id = series_id.clone();
        let episodes = self.ask(move |client| async move { versions::episodes(&client, &id, None).await }).await?;
        let options = desk.options(&by_season(&episodes));
        desk.shelf.keep_page(series_id, by_season(&episodes));
        Ok(options)
    }

    /// The same menu now, `None` unless it was asked for lately.
    pub fn download_options_now(&self, series_id: String) -> Option<Vec<DownloadOption>> {
        let desk = self.inner.downloads.get()?;
        let (_, seasons) = desk.shelf.pages().into_iter().find(|(id, _)| *id == series_id)?;
        Some(desk.options(&seasons))
    }

    /// Sorts and filters what [`downloads`](Self::downloads) lists.
    /// Reads which titles are favourites, if that wasn't done lately, for
    /// [`DownloadCard::favourite`].
    pub async fn know_favourites(&self) -> Result<()> {
        let inner = self.inner.clone();
        self.ask(move |client| async move {
            kuragari_core::anime_match::library(&client).await?;
            inner.show_downloads_again();
            Ok(())
        })
        .await
    }

    pub fn set_download_filters(&self, filters: DownloadFilters) {
        if let Some(desk) = self.inner.downloads.get() {
            desk.shelf.set_filters(filters);
            desk.shelf.listener.changed();
        }
    }

    pub fn download_settings(&self) -> DownloadSettings {
        self.inner.download_settings()
    }

    // What the user does.

    /// Downloads a film, an episode, a season, or a show without its specials.
    pub async fn download(&self, id: String) -> Result<Added> {
        let desk = self.desk()?;
        let hide = self.inner.look_settings().hide_spoilers;
        let (name, items) = self
            .ask(move |client| async move {
                let item = client.item(&id).await?;
                let items = items_of(&client, &item).await?;
                Ok((shown_item_name(&item, hide), items))
            })
            .await?;
        let items = items.ok_or_else(|| Error::failed("Only movies and episodes can be downloaded."))?;
        self.run(async move { Ok(desk.add(&name, &items)) }).await
    }

    /// Downloads the episodes `ids` of a season.
    pub async fn download_episodes(&self, series_id: String, season_id: String, ids: Vec<String>) -> Result<Added> {
        let desk = self.desk()?;
        let hide = self.inner.look_settings().hide_spoilers;
        let items = self
            .ask(move |client| async move {
                let mut episodes = versions::episodes(&client, &series_id, Some(&season_id)).await?;
                episodes.retain(|e| has_file(e) && ids.contains(&e.id));
                Ok(episodes)
            })
            .await?;
        let name = match items.as_slice() {
            [one] => shown_item_name(one, hide),
            more => more.iter().find(|e| !is_special(e)).or(more.first()).and_then(|e| e.season_name.clone()).unwrap_or_else(|| "the season".into()),
        };
        self.run(async move { Ok(desk.add(&name, &items)) }).await
    }

    /// Downloads a row of [`download_options`](Self::download_options).
    pub fn download_option(&self, option: DownloadOption) -> Result<Added> {
        let desk = self.desk()?;
        let wanted: HashSet<&str> = option.ids.iter().map(String::as_str).collect();
        // Pages further back have menus too. All of the row, as some may be
        // there only by auto-download.
        let items: Vec<Item> = desk
            .shelf
            .pages()
            .iter()
            .find_map(|(_, seasons)| {
                season_rows(seasons, &HashMap::new(), &HashSet::new())
                    .iter()
                    .find(|r| r.name == option.name && r.episodes.iter().any(|e| wanted.contains(e.id.as_str())))
                    .map(|r| r.episodes.iter().map(|e| (*e).clone()).collect())
            })
            .ok_or_else(|| Error::failed("The episodes aren't loaded any more. Open the series again."))?;
        Ok(desk.add(&option.name, &items))
    }

    pub fn pause_downloads(&self, ids: Vec<String>) {
        if let Some(desk) = self.inner.downloads.get() {
            desk.shelf.list.pause(&ids);
            desk.changed();
            desk.pump();
        }
    }

    /// Goes on with paused downloads and tries failed ones again.
    pub fn resume_downloads(&self, ids: Vec<String>) {
        if let Some(desk) = self.inner.downloads.get() {
            desk.shelf.list.resume(&ids);
            desk.changed();
            desk.pump();
        }
    }

    /// Downloads the newer files the server has of these again. The ones there
    /// are go first, how far they were watched stays, and one that plays is left
    /// alone. What to say about it, if there was anything to do.
    pub async fn download_again(&self, ids: Vec<String>) -> Result<Option<Said>> {
        let desk = self.desk()?;
        // The old copy may have to go first: only while the server is there.
        self.ask(|client| async move { client.me().await }).await?;
        let hide = self.inner.look_settings().hide_spoilers;
        self.run(async move { Ok(desk.start_again(&ids, hide)) }).await
    }

    /// Takes downloads off the list; their files stay until
    /// [`finish_delete`](Self::finish_delete). `shows`: whole shows and films,
    /// with what was queued since. `None`: there were none.
    ///
    /// A show that would download them again at once stops auto-downloading,
    /// unless the settings say otherwise: one deleted as a whole, or one that loses several episodes, its last,
    /// not all of them watched.
    pub fn delete_downloads(&self, ids: Vec<String>, shows: bool) -> Option<Deleted> {
        let desk = self.inner.downloads.get()?;
        let list = &desk.shelf.list;
        let picked = |e: &Entry| ids.contains(&e.id);
        let (all, stops) = list.with_entries(|es| {
            if !shows {
                return (ids.clone(), core::abandoned_shows(es, picked));
            }
            let all = whole_shows(es, &ids);
            let stops = core::emptied_shows(es, |e| all.contains(&e.id));
            (all, stops)
        })?;
        let stopped = if desk.shelf.settings().stop_auto_on_delete { desk.stop_auto(&stops) } else { Vec::new() };
        // One queued until the stop goes too.
        let all = if shows { list.with_entries(|es| whole_shows(es, &all)).unwrap_or(all) } else { all };
        desk.trash(&all, stopped)
    }

    pub fn undo_delete(&self, batch: u64) {
        let Some(desk) = self.inner.downloads.get() else { return };
        // Before the downloads are back, so the screens show both.
        desk.resume_auto(desk.shelf.take_stopped(batch));
        let (_, again) = desk.shelf.list.restore(batch);
        if !again.is_empty() {
            desk.finish_deletes(|b, e| b == batch && again.contains(&e.id));
        }
        desk.changed();
        desk.pump();
    }

    /// The chance for Undo is over: the files go.
    pub fn finish_delete(&self, batch: u64) {
        if let Some(desk) = self.inner.downloads.get() {
            desk.shelf.take_stopped(batch);
            desk.finish_deletes(|b, _| b == batch);
        }
    }

    /// Deletes downloads for good, as Undo for [`download`](Self::download).
    pub fn remove_downloads(&self, ids: Vec<String>) {
        let Some(desk) = self.inner.downloads.get() else { return };
        desk.discard(desk.shelf.list.remove(&ids));
        desk.pump();
    }

    pub fn set_download_settings(&self, settings: DownloadSettings) -> Result<()> {
        let desk = self.desk()?;
        let before = desk.shelf.settings();
        desk.shelf
            .set_settings(settings.clone())
            .map_err(|e| Error::failed(format!("That couldn't be saved: {e}")))?;
        if before.not_on_cellular != settings.not_on_cellular {
            // iOS has the rule with each transfer: they start again with the
            // new one, from where they are.
            desk.shelf.list.hold_running();
            desk.stop_audio(false);
        }
        let shows = |s: &DownloadSettings| {
            let watching = (s.auto_watching, s.auto_watching_simkl, s.auto_watching_mal, s.watching_per_show, s.watching_total, s.watching_next_season);
            (s.after_watching, s.delete_when_rated, watching)
        };
        desk.follow_settings();
        if shows(&before) != shows(&settings) {
            desk.shelf.ask_shows();
        }
        if !before.auto_newer && settings.auto_newer {
            desk.shelf.sync_wake.notify_one();
        }
        desk.changed();
        desk.pump();
        Ok(())
    }
}

impl Inner {
    pub(crate) fn download_settings(&self) -> DownloadSettings {
        self.downloads.get().map(|d| d.shelf.settings()).unwrap_or_default()
    }
}

/// The films or episodes that downloading `item` gets. `None`: it can't be.
async fn items_of(client: &Client, item: &Item) -> jellyfin::Result<Option<Vec<Item>>> {
    Ok(match item.kind {
        ItemKind::Movie | ItemKind::Episode | ItemKind::Video | ItemKind::MusicVideo => Some(vec![item.clone()]),
        ItemKind::Series => {
            let mut episodes = versions::episodes(&client, &item.id, None).await?;
            episodes.retain(|e| has_file(e) && e.parent_index_number != Some(0));
            Some(episodes)
        }
        ItemKind::Season => {
            let mut episodes = versions::episodes(&client, item.series_id.as_deref().unwrap_or_default(), Some(&item.id)).await?;
            episodes.retain(has_file);
            Some(episodes)
        }
        _ => None,
    })
}

impl Kuragari {
    /// Starts what it can for the time the app is away, for `wait` at most.
    async fn hand_over(&self, wait: Duration) {
        let Some(desk) = self.inner.downloads.get().cloned() else { return };
        desk.pump();
        let _ = self
            .run(async move {
                let settled = async {
                    // Started for this, iOS hasn't said yet what it still has.
                    let _ = desk.shelf.ready.subscribe().wait_for(|r| *r).await;
                    // An episode watched just now can mean a new one.
                    desk.shelf.shows_asked().await;
                    let _ = desk.shelf.busy.subscribe().wait_for(|n| *n == 0).await;
                    // One broke off, perhaps before the app slept: the others
                    // start once the server answers.
                    if desk.client().is_some() && desk.shelf.server() != Server::Up {
                        desk.shelf.server_wake.notify_one();
                        let _ = tokio::time::timeout(SERVER_WAIT, desk.shelf.server_answers()).await;
                        desk.pump();
                    }
                    // Also if it answered just now: those it starts are busy
                    // before it counts as up.
                    let _ = desk.shelf.busy.subscribe().wait_for(|n| *n == 0).await;
                };
                if tokio::time::timeout(wait, settled).await.is_err() {
                    log::info!("downloads weren't all ready before the app was left");
                }
                Ok(())
            })
            .await;
    }

    fn desk(&self) -> Result<Desk> {
        self.inner.downloads.get().cloned().ok_or_else(|| Error::failed("Downloads aren't ready yet. Try again in a moment."))
    }
}

impl Desk {
    /// Queues `items` of `name`. Those on the list already stay as they are.
    fn add(&self, name: &str, items: &[Item]) -> Added {
        let list = &self.shelf.list;
        let known: HashSet<String> =
            list.with_entries(|es| es.iter().filter(|e| !e.removed).map(|e| e.id.clone()).collect()).unwrap_or_default();
        // Auto-download queued some already: they are asked for by hand now.
        let by_hand = |es: &mut Vec<Entry>| {
            es.iter_mut().filter(|e| e.auto && items.iter().any(|i| i.id == e.id)).map(|e| e.auto = false).count()
        };
        if list.with_entries(by_hand).unwrap_or(0) > 0 {
            self.save();
        }
        let ids: Vec<String> = items.iter().map(|i| i.id.clone()).filter(|id| !known.contains(id)).collect();
        if ids.is_empty() {
            let message = if items.is_empty() { "There is nothing to download." } else { "That is in Downloads already." };
            return Added { message: message.into(), ids };
        }
        // Its delete ends first, so it is never on the list and in the trash.
        self.finish_deletes(|_, e| ids.contains(&e.id));
        list.add(items, &self.account().unwrap_or_default(), core::now_unix());
        self.pump();
        self.changed();
        let no_room = self.shelf.no_room(self.account().as_ref());
        let waiting = ids.iter().filter(|id| no_room.contains(*id)).count();
        let what = match items {
            [_] => name.to_owned(),
            _ => format!("{} episode{} of {name}", ids.len(), plural(ids.len())),
        };
        let message = if waiting == ids.len() {
            core::no_room_text(&what, self.shelf.list.short_of(&self.limits()), "iPhone")
        } else {
            let doing = if self.shelf.held() { HELD_TOAST } else { "Downloading" };
            let rest = match waiting {
                0 => String::new(),
                n => format!(". {n} wait{} for space", if n == 1 { "s" } else { "" }),
            };
            format!("{doing} {what}{rest}")
        };
        Added { message, ids }
    }

    /// Takes downloads off the list; their files stay until the chance for
    /// Undo is over. `stopped`: rules whose auto-download went off with them.
    fn trash(&self, ids: &[String], stopped: Vec<(String, core::ShowRule)>) -> Option<Deleted> {
        let (batch, taken) = self.shelf.list.trash(ids);
        let mut message = match taken.as_slice() {
            [] => {
                self.resume_auto(stopped);
                return None;
            }
            [one] if !one.item.name.is_empty() => format!("Deleted {}", shown_name(one, self.inner.look_settings().hide_spoilers)),
            more => format!("Deleted {} download{}", more.len(), plural(more.len())),
        };
        message.push_str(&core::stopped_text(&stopped));
        self.shelf.note_stopped(batch, stopped);
        self.changed();
        self.pump();
        Some(Deleted { message, batch })
    }

    /// Finishes the deletes `pick` chooses: their files go.
    fn finish_deletes(&self, pick: impl Fn(u64, &Entry) -> bool) {
        let Some(done) = self.shelf.list.commit(pick, false) else { return };
        self.save();
        self.delete(done.files);
        if done.waits_for_sync {
            self.shelf.sync_wake.notify_one();
        }
    }

    /// Deletes files on a blocking thread, then saves.
    fn delete(&self, going: Option<Going>) {
        let Some(going) = going else { return };
        let (desk, busy) = (self.clone(), self.shelf.busy());
        self.inner.rt.spawn_blocking(move || {
            desk.shelf.list.delete(&going);
            desk.changed();
            desk.pump();
            drop(busy);
        });
    }

    fn waiting(&self) -> Option<&'static str> {
        if self.shelf.link() == Connection::None {
            return Some("Waiting for a connection");
        }
        waits_for(self.shelf.held(), self.shelf.server())
    }

    fn start_again(&self, ids: &[String], hide: bool) -> Option<Said> {
        if self.shelf.held() {
            return Some(Said { message: core::AGAIN_HELD.into(), group: None });
        }
        let account = self.account()?;
        let plays = self.shelf.in_play();
        let ids: Vec<String> = ids.iter().filter(|id| !plays.contains(*id)).cloned().collect();
        let again = self.shelf.list.download_again(&ids, &account, &self.shelf.limits(), core::now_unix());
        let text = core::again_text(&again, self.shelf.list.short_of(&self.shelf.limits()), "iPhone", |e| shown_name(e, hide));
        let group = again.is_plain().then_some(MessageGroup::Downloads);
        if !again.old.is_empty() {
            self.delete(again.files);
            self.changed();
            self.pump();
        }
        text.map(|message| Said { message, group })
    }

    /// A newer file can only be had from a server that answers.
    fn offers_newer(&self) -> bool {
        self.shelf.link() != Connection::None && !matches!(self.shelf.server(), Server::Away | Server::SignedOut)
    }

    /// The downloads whose newer file comes by itself.
    fn coming_newer(&self) -> HashSet<String> {
        let shelf = &self.shelf;
        let Some(account) = self.account().filter(|_| shelf.settings().auto_newer && self.waiting().is_none()) else { return HashSet::new() };
        shelf.list.coming_newer(&account, &shelf.limits())
    }

    fn mark(&self, e: &Entry, no_room: &HashSet<String>, coming: &HashSet<String>, account: Option<&core::Account>) -> DownloadMark {
        let short = no_room.contains(&e.id);
        // iOS holds this one back until there is Wi-Fi.
        let held = self.waiting().filter(|_| e.state == State::Downloading);
        DownloadMark {
            state: if held.is_some() { "queued" } else { shown_state(e, short) }.into(),
            progress: e.fraction(),
            status: match held {
                Some(what) => kuragari_core::cards::join(&[what.into(), size_text(e)]),
                None if short && e.state == State::Queued => no_space_status(e),
                None => status_text(e, self.waiting()),
            },
            newer: if self.offers_newer() { core::newer_text(e, coming) } else { String::new() },
            newer_comes: coming.contains(&e.id),
            foreign: !belongs(e, account),
            bytes: e.bytes,
            unsynced: e.is_unsynced(),
            old_plays: e.state != State::Done && e.is_here(),
        }
    }

    /// The downloads in order, as they are shown: also those whose watched mark
    /// they hear of later count as watched.
    fn to_show(&self) -> Option<Vec<Entry>> {
        self.to_show_where(|_| true)
    }

    /// [`Self::to_show`] of the episodes of the show `key`, without copying the
    /// rest: its page asks for them at every step of a download.
    fn episodes_to_show(&self, key: &str) -> Option<Vec<Entry>> {
        self.to_show_where(|e| e.item.kind == ItemKind::Episode && group_key_ref(&e.item) == key)
    }

    fn to_show_where(&self, wanted: impl Fn(&Entry) -> bool) -> Option<Vec<Entry>> {
        let account = self.account();
        let mut list = self.shelf.list.with_entries(|es| in_order_where(es, account.as_ref(), wanted))?;
        let marked = self.inner.watched_with_undo();
        for e in list.iter_mut().filter(|e| marked.iter().any(|id| e.has_version(id)) && belongs(e, account.as_ref())) {
            (e.played, e.position_ticks) = (true, 0);
        }
        Some(list)
    }

    fn page(&self, free: Option<u64>) -> DownloadsPage {
        let list = self.to_show().unwrap_or_default();
        let account = self.account();
        let no_room = self.shelf.no_room(account.as_ref());
        let limits = self.limits();
        let newer = self.coming_newer();
        let coming = list.iter().any(|e| matches!(e.state, State::Queued | State::Downloading));
        let mut page = DownloadsPage {
            shows: Vec::new(),
            films: Vec::new(),
            filters: self.shelf.filters(),
            hiding: false,
            summary: space_summary(&list, limits.space, free),
            waiting: self.waiting().filter(|_| coming).unwrap_or_default().into(),
            unreadable: self.shelf.read_only,
            auto: self.which().any() || self.shelf.list.rules().values().any(|r| syncs(r, account.as_ref())),
            marks: list.iter().map(|e| (e.id.clone(), self.mark(e, &no_room, &newer, account.as_ref()))).collect(),
        };
        let mut cards = self.cards(&list, &no_room);
        let auto: HashSet<&str> = cards.iter().filter(|c| c.next > 0).map(|c| c.key.as_str()).collect();
        let order = arranged(&list, page.filters.arrange(), |key| auto.contains(key));
        page.hiding = order.len() < cards.len();
        keep_arranged(&mut cards, &order, |c| &c.key);
        for card in cards {
            if card.series { &mut page.shows } else { &mut page.films }.push(card);
        }
        page
    }

    fn cards(&self, list: &[Entry], no_room: &HashSet<String>) -> Vec<DownloadCard> {
        let waiting = self.waiting();
        let client = self.client();
        let (rules, account, listed) = (self.shelf.list.rules(), self.account(), self.listed());
        let per_show = self.shelf.settings().watching_per_show;
        let coming = self.coming_newer();
        let next_of = |key: &str| match rules.get(key) {
            Some(r) if auto_of(r, account.as_ref()) > 0 => auto_of(r, account.as_ref()),
            r if listed.contains(key) && !r.is_some_and(|r| r.left_out) => per_show,
            _ => 0,
        };
        group(list, no_room, waiting, |_| false)
            .into_iter()
            .map(|g| {
                let own = &g.entries;
                let next = core::next_of(own.iter().copied());
                let any = |states: &[State]| own.iter().any(|e| states.contains(&e.state));
                let held = waiting.is_some() && g.state == "downloading";
                let film = own[0];
                // Saved without the show's id, the server can only be told of
                // each by itself.
                let title = if g.series { film.item.series_id.as_deref() } else { Some(film.item.id.as_str()) };
                let markable: Vec<&Entry> = own.iter().copied().filter(|e| (!g.series || e.item.series_id.is_some()) && belongs(e, account.as_ref())).collect();
                DownloadCard {
                    newer: if self.offers_newer() { core::newer_on_card(&g, &coming) } else { String::new() },
                    newer_comes: core::newer_comes(&g, &coming),
                    series: g.series,
                    title: g.title,
                    subtitle: match waiting {
                        Some(what) if held && !g.series => what.into(),
                        _ => g.subtitle,
                    },
                    image_url: own
                        .iter()
                        .find_map(|e| saved_art(e, "poster.jpg"))
                        .or_else(|| own.iter().find_map(|e| served_poster(e, client.as_ref()))),
                    logo_url: own.iter().find_map(|e| served_logo(e, client.as_ref())),
                    state: if held { "queued" } else { g.state }.into(),
                    progress: g.progress,
                    watched: g.watched,
                    played: g.played,
                    unsynced: g.unsynced,
                    unwatched: g.unwatched as u32,
                    next: next_of(&g.key),
                    ids: own.iter().map(|e| e.id.clone()).collect(),
                    started: next.is_some_and(Entry::is_started),
                    unmarks: !markable.is_empty() && markable.iter().all(|e| e.played),
                    markable: markable.iter().map(|e| e.id.clone()).collect(),
                    watched_ids: if g.series && own.iter().any(|e| !e.played) {
                        own.iter().filter(|e| e.played).map(|e| e.id.clone()).collect()
                    } else {
                        Vec::new()
                    },
                    favourite: title.zip(client.as_ref()).filter(|_| self.offers_newer()).and_then(|(id, c)| kuragari_core::anime_match::favourite(c, id)),
                    can_pause: any(&[State::Queued, State::Downloading]),
                    can_resume: any(&[State::Paused, State::Failed]),
                    play_id: next.map(|e| e.id.clone()),
                    play_label: next.map(core::play_label).unwrap_or_default(),
                    size: if g.series { core::delete_label(own.iter().copied()) } else { core::format_bytes(film.on_disk()) },
                    key: g.key,
                }
            })
            .collect()
    }

    fn show(&self, key: &str) -> Option<DownloadedShow> {
        let list = self.episodes_to_show(key)?;
        if list.is_empty() {
            return None;
        }
        let account = self.account();
        let no_room = self.shelf.no_room(account.as_ref());
        let coming = self.coming_newer();
        let card = self.cards(&list, &no_room).pop()?;
        let unwatched = core::Unwatched::of(&list);
        let client = self.client();
        let seasons = seasons_of(&list);
        let next = core::next_of(&list).map(|e| season_of(&e.item));
        let done = list.iter().filter(|e| e.state == State::Done).count();
        let filler = kuragari_core::filler::kept(&self.shelf.store, key);
        Some(DownloadedShow {
            meta: show_meta(done, list.len(), seasons.len(), list.iter().map(Entry::on_disk).sum()),
            backdrop_url: list.iter().find_map(|e| saved_art(e, "backdrop.jpg")),
            season: next.and_then(|n| seasons.iter().position(|s| *s == n)).unwrap_or(0) as u32,
            seasons: seasons
                .iter()
                .map(|season| DownloadedSeason {
                    name: season_name(*season),
                    number: *season,
                    episodes: list
                        .iter()
                        .filter(|e| season_of(&e.item) == *season)
                        .map(|e| DownloadedEpisode {
                            overview: e.item.overview.clone().unwrap_or_default(),
                            started: e.position_ticks > 0,
                            behind: unwatched.is_before(e),
                            id: e.id.clone(),
                            number: e.item.index_number.map(|n| format!("E{n}")).unwrap_or_default(),
                            title: e.item.name.clone(),
                            safe_title: episode_name(e.item.index_number),
                            runtime: e.item.runtime_secs().filter(|s| *s > 0.0).map(format_duration).unwrap_or_default(),
                            filler: filler.label(&e.id).into(),
                            image_url: e
                                .still()
                                .and_then(|t| file_url(Path::new(t)))
                                .or_else(|| served_still(e, client.as_ref())),
                            played: e.played,
                            watched: if e.played { 0.0 } else { e.watched_fraction() },
                            mark: self.mark(e, &no_room, &coming, account.as_ref()),
                        })
                        .collect(),
                })
                .collect(),
            marks_together: list.iter().all(|e| e.item.series_id.is_some()),
            card,
        })
    }

    fn options(&self, seasons: &[core::SeasonEpisodes]) -> Vec<DownloadOption> {
        let states: HashMap<String, State> = self
            .shelf
            .list
            .with_entries(|es| es.iter().filter(|e| !e.removed).map(|e| (e.id.clone(), e.state)).collect())
            .unwrap_or_default();
        season_rows(seasons, &states, &self.shelf.no_room(self.account().as_ref()))
            .into_iter()
            .map(|r| DownloadOption {
                left: r.left.len() as u32,
                ids: r.left.iter().map(|e| e.id.clone()).collect(),
                name: r.name,
                note: r.status.note,
            })
            .collect()
    }
}

/// A picture saved for a download's show or film.
fn saved_art(e: &Entry, name: &str) -> Option<String> {
    let path = e.art_folder()?.join(name);
    has_picture(&path).then(|| file_url(&path)).flatten()
}

/// The server's pictures, for a download that hasn't its own yet.
fn served_poster(e: &Entry, client: Option<&Client>) -> Option<String> {
    let (id, tag) = e.item.poster()?;
    Some(client?.image_url(id, ImageType::Primary, Some(POSTER_W), Some(tag)))
}

/// The title as a picture, which isn't downloaded: the iPhone still has it if
/// it was shown before.
fn served_logo(e: &Entry, client: Option<&Client>) -> Option<String> {
    kuragari_core::cards::logo_url(client?, &e.item)
}

fn served_still(e: &Entry, client: Option<&Client>) -> Option<String> {
    let (kind, id, tag) = e.item.thumb()?;
    Some(client?.image_url(id, kind, Some(STILL_W), Some(tag)))
}

/// Downloads that stay as they are, from [`Inner::hold_downloads_of`].
pub(crate) struct Held {
    desk: Desk,
    shows: Vec<String>,
}

impl Held {
    pub(crate) fn release_later(self) {
        let rt = self.desk.inner.rt.clone();
        rt.spawn(async move {
            tokio::time::sleep(MARK_WAIT).await;
            drop(self);
        });
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.desk.shelf.list.release(&self.shows);
        self.desk.shelf.ask_shows();
    }
}

impl Inner {
    /// Signed out: what runs goes back to the queue.
    pub(crate) fn hold_downloads(&self) {
        if let Some(desk) = self.downloads.get() {
            desk.shelf.list.hold_running();
            desk.stop_audio(false);
            desk.changed();
        }
    }

    /// The finished download of a film or episode. It goes on where its own
    /// account stopped; another one starts it from the beginning.
    pub(crate) fn downloaded(&self, id: &str) -> Option<LocalPlayback> {
        let desk = self.downloads.get()?;
        let entry = desk.shelf.list.with_entry(id, |e| e.clone())?;
        let mut found = entry.playback(uuid::Uuid::new_v4().simple().to_string())?;
        if !belongs(&entry, desk.account().as_ref()) {
            found.item.user_data = None;
            found.item = self.with_unsent(found.item);
        }
        Some(found)
    }

    /// The same once the server has sent `item`, so another account goes on
    /// where it stopped too.
    pub(crate) fn downloaded_with(&self, item: &Item) -> Option<LocalPlayback> {
        let mut found = self.downloaded(&item.id)?;
        let account = self.downloads.get()?.account();
        // Another device may have got further than what waits here.
        let behind = || self.downloads.get().is_some_and(|d| d.shelf.list.with_entry(&item.id, |e| e.pending_sync && e.is_behind(item, e.position_ticks)) == Some(true));
        if !self.owns_download(&item.id, account.as_ref()) || found.item.user_data.is_none() || behind() {
            found.item.user_data = self.with_unsent(item.clone()).user_data;
        }
        Some(found)
    }

    /// The opening and ending saved with a download.
    pub(crate) fn saved_songs(&self, id: &str) -> kuragari_core::songs::Heard {
        self.downloads.get().map(|d| d.shelf.list.songs_of(id)).unwrap_or_default()
    }

    /// The file (media source) a finished download of `id` is of.
    pub(crate) fn downloaded_version(&self, id: &str) -> Option<String> {
        let finished = |e: &mut Entry| e.copy().media_source.as_ref().filter(|_| e.is_here()).map(|s| s.id.clone());
        self.downloads.get()?.shelf.list.with_entry(id, finished).flatten()
    }

    pub(crate) fn owns_download(&self, id: &str, account: Option<&core::Account>) -> bool {
        self.downloads.get().is_some_and(|d| d.shelf.list.with_entry(id, |e| belongs(e, account)) == Some(true))
    }

    /// The downloaded episode that goes on with a season or show.
    pub(crate) fn downloaded_of(&self, id: &str) -> Option<LocalPlayback> {
        let desk = self.downloads.get()?;
        let list = desk.shelf.list.with_entries(|es| in_order(es, desk.account().as_ref()))?;
        self.downloaded(&core::next_in(&list, id, None)?.id)
    }

    /// The downloaded episode after `item`, and its picture.
    pub(crate) fn next_downloaded(&self, item: &Item) -> Option<(Item, Option<String>)> {
        let viewer = self.downloads.get()?.account();
        self.with_picture(|es| next_downloaded(es, item, viewer.as_ref()))
    }

    /// The one before `item`.
    pub(crate) fn previous_downloaded(&self, item: &Item) -> Option<(Item, Option<String>)> {
        self.with_picture(|es| previous_downloaded(es, item))
    }

    /// The poster saved with the download of a film or an episode, which is
    /// its show's.
    pub(crate) fn poster_file(&self, id: &str) -> Option<String> {
        self.downloads.get()?.shelf.list.with_entry(id, |e| saved_art(e, "poster.jpg"))?
    }

    /// The picture saved with the download of a film or an episode.
    pub(crate) fn thumb_file(&self, id: &str) -> Option<String> {
        let thumb = PathBuf::from(self.downloads.get()?.shelf.list.with_entry(id, |e| e.still().map(str::to_owned))??);
        // One that was deleted can still be listed.
        has_picture(&thumb).then(|| file_url(&thumb))?
    }

    /// What another account watched of its download isn't told.
    fn with_picture(&self, find: impl FnOnce(&[Entry]) -> Option<Item>) -> Option<(Item, Option<String>)> {
        let desk = self.downloads.get()?;
        let mut found = desk.shelf.list.with_entries(|es| find(es)).flatten()?;
        if !self.owns_download(&found.id, desk.account().as_ref()) {
            found.user_data = None;
            found = self.with_unsent(found);
        }
        let thumb = self.thumb_file(&found.id);
        Some((found, thumb))
    }

    /// What the app last said about the connection.
    pub(crate) fn connection(&self) -> Connection {
        self.downloads.get().map_or(Connection::NotChecked, |d| d.shelf.link())
    }

    /// The iPhone has no connection, as far as the app said.
    pub(crate) fn is_offline(&self) -> bool {
        self.connection() == Connection::None
    }

    /// Whether asking the server is worth waiting for.
    pub(crate) fn server_may_answer(&self) -> bool {
        self.downloads.get().is_none_or(|d| d.shelf.link() != Connection::None && d.shelf.server() != core::Server::Away)
    }

    /// Whether the server may answer, as far as the last requests tell.
    pub(crate) fn may_be_reached(&self) -> bool {
        self.server_may_answer() && self.client().is_ok_and(|c| !c.is_gone())
    }

    /// Whether what can do without the server should wait for its word: not
    /// while it answers nothing, though it may only be slow.
    pub(crate) fn answers_soon(&self) -> bool {
        self.server_may_answer() && self.client().is_ok_and(|c| !c.is_silent())
    }

    /// The server's word on a show, with its seasons counted.
    pub(crate) fn heard_of_series(&self, item: &Item) {
        if let Some(desk) = self.downloads.get() {
            desk.heard_of_series(item);
        }
    }

    /// The server's word on a title: what was watched on another device, and
    /// the file it has.
    pub(crate) fn heard_of(&self, item: &Item) {
        let Some(desk) = self.downloads.get() else { return };
        let Some(account) = desk.account() else { return };
        let newer = desk.shelf.list.compare(item, &account);
        if desk.take_watched(item, &account) || newer {
            desk.changed();
        }
    }

    /// `ids` are about to be marked. A mark is taken back as easily as made,
    /// and a deleted file isn't: no clean-up for its show or film until this
    /// is dropped, or a while after [`Held::release_later`].
    pub(crate) fn hold_downloads_of(&self, ids: &[String]) -> Option<Held> {
        let desk = self.downloads.get()?.clone();
        let list = &desk.shelf.list;
        let of: HashSet<String> = list
            .with_entries(|es| es.iter().filter(|e| ids.iter().any(|id| e.has_version(id) || is_of(e, id))).map(|e| group_key(&e.item)).collect())
            .unwrap_or_default();
        let shows: Vec<String> = of.into_iter().collect();
        list.hold(&shows);
        Some(Held { desk, shows })
    }

    /// `ids` (films, episodes, seasons or shows) were marked on the server.
    pub(crate) fn marked_downloads(&self, ids: &[String], played: bool) {
        let Some(desk) = self.downloads.get().filter(|_| !ids.is_empty()) else { return };
        let account = desk.account();
        let is_marked = |e: &Entry| ids.iter().any(|id| e.has_version(id) || is_of(e, id));
        if !played {
            // The server is right, whatever was finished here just now.
            desk.shelf.list.forget_finished_now();
        }
        // What waited to be sent is over.
        let aside = account.as_ref().map(|a| desk.shelf.list.take_aside(a, is_marked));
        let mut watched = Vec::new();
        let changed = desk.shelf.list.with_entries(|es| {
            let mut any = false;
            for e in es.iter_mut().filter(|e| belongs(e, account.as_ref()) && is_marked(e)) {
                any = true;
                (e.position_ticks, e.pending_sync, e.unplaced) = (0, false, false);
                if played && !e.played && e.is_here() {
                    watched.push(e.item.clone());
                }
                if played { e.finish(core::now_unix()) } else { let _ = e.watch_again(); }
            }
            any
        });
        for item in &watched {
            desk.note_finished(item, false);
        }
        if changed == Some(true) || aside.is_some_and(|a| !a.is_empty()) {
            desk.changed();
        }
    }

    pub(crate) fn download_list(&self) -> Option<&core::Downloads> {
        self.downloads.get().map(|desk| &desk.shelf.list)
    }

    /// Nothing about them changed but how they are shown.
    pub(crate) fn show_downloads_again(&self) {
        if let Some(desk) = self.downloads.get() {
            desk.shelf.listener.changed();
        }
    }

    /// A mark changed some of them.
    pub(crate) fn save_downloads(&self) {
        if let Some(desk) = self.downloads.get() {
            desk.changed();
        }
    }

    /// Whether to delete a finished show isn't asked now.
    pub(crate) fn finished_again(&self) {
        if let Some(desk) = self.downloads.get() {
            desk.watching_again();
        }
    }

    /// Sends what waits for the server, if it is there.
    pub(crate) fn sync_soon(&self) {
        if let Some(desk) = self.downloads.get() {
            desk.shelf.sync_wake.notify_one();
        }
    }

    /// The server knows now that these were marked watched.
    pub(crate) fn marks_heard(&self, items: &[Item]) {
        if let Some(desk) = self.downloads.get() {
            items.iter().for_each(|item| desk.note_finished(item, false));
        }
    }

    /// These were marked by hand: what was watched of them offline and says
    /// otherwise isn't sent any more.
    pub(crate) fn drop_unsent(&self, ids: &[String], played: bool) -> core::Dropped {
        let Some(desk) = self.downloads.get() else { return Default::default() };
        let Some(account) = desk.account() else { return Default::default() };
        let dropped = desk.shelf.list.drop_unsent(ids, played, &account);
        if !dropped.is_empty() {
            desk.changed();
        }
        dropped
    }

    /// `id` was taken out of Continue Watching ([`core::Downloads::drop_place`]).
    pub(crate) fn drop_place(&self, id: &str) -> core::Dropped {
        let Some(desk) = self.downloads.get() else { return Default::default() };
        let Some(account) = desk.account() else { return Default::default() };
        let dropped = desk.shelf.list.drop_place(id, &account);
        desk.save();
        dropped
    }

    /// That was undone, for those `undone` says yes to.
    pub(crate) fn unsent_again(&self, dropped: &core::Dropped, undone: impl Fn(&str) -> bool) {
        let Some(desk) = self.downloads.get().filter(|_| !dropped.is_empty()) else { return };
        desk.shelf.list.unsent_again(dropped, undone);
        desk.changed();
    }

    /// These episodes start over: so do their downloads. Returns how they were.
    pub(crate) fn unwatch_downloads(&self, ids: &[String]) -> Vec<core::Before> {
        let Some(desk) = self.downloads.get() else { return Vec::new() };
        let Some(account) = desk.account() else { return Vec::new() };
        let was = desk.shelf.list.unwatch(ids, &account);
        if was.iter().any(|b| b.watched.is_some()) {
            desk.watching_again();
        }
        if !was.is_empty() {
            desk.changed();
        }
        was
    }

    /// The same for some that were begun already: they keep their position.
    pub(crate) fn downloads_not_watched(&self, ids: &[String]) {
        let Some(desk) = self.downloads.get() else { return };
        let Some(account) = desk.account() else { return };
        let was = desk.shelf.list.with_entries(|es| {
            es.iter_mut().filter(|e| ids.contains(&e.id) && e.belongs_to(&account)).filter_map(Entry::watch_again).count()
        });
        if was.unwrap_or(0) > 0 {
            desk.watching_again();
            desk.changed();
        }
    }

    /// That was undone: they are watched again.
    pub(crate) fn downloads_rewatched(&self, was: &[core::Before]) {
        let Some(desk) = self.downloads.get().filter(|_| !was.is_empty()) else { return };
        desk.shelf.list.rewatched(was);
        desk.changed();
        desk.shelf.ask_shows();
    }

    /// A watched film is played again.
    pub(crate) fn see_download_again(&self, id: &str) {
        let Some(desk) = self.downloads.get() else { return };
        let Some(account) = desk.account() else { return };
        if desk.shelf.list.with_entry(id, |e| e.belongs_to(&account) && e.see_again(core::now_unix())) == Some(true) {
            desk.changed();
        }
    }

    /// Whether a show gets its next episodes by itself.
    pub(crate) fn syncs_show(&self, series: &str) -> bool {
        self.downloads.get().is_some_and(|d| d.shelf.list.rules().get(series).is_some_and(|r| r.sync > 0))
    }

    /// Has auto-download and the clean-up look again.
    pub(crate) fn check_shows(&self) {
        if let Some(desk) = self.downloads.get() {
            desk.shelf.ask_shows();
        }
    }

    /// Playback of a downloaded title got to `ticks`. `local`: from its file,
    /// so the server may not hear of it.
    pub(crate) fn note_watched(&self, id: &str, ticks: i64, finished: bool, local: bool) {
        let at = jellyfin::syncplay::time_now();
        if let Some(desk) = self.downloads.get()
            && desk.shelf.list.note_progress(id, ticks, finished, local, at)
        {
            desk.save();
        }
    }

    /// Notes where a stream stopped, until the server has it. False if it
    /// can't be kept ([`core::Downloads::keep_streamed`]).
    pub(crate) fn keep_streamed(&self, item: &Item, source: &MediaSource, ticks: i64, finished: bool, account: Option<&core::Account>) -> bool {
        let (Some(desk), Some(account)) = (self.downloads.get(), account) else { return false };
        let at = jellyfin::syncplay::time_now();
        let kept = desk.shelf.list.keep_streamed(item, source, ticks, finished, at, account);
        if kept {
            // Home shows it, too.
            desk.changed();
        }
        kept
    }

    /// `items`, which the server just sent, with the marks it hasn't heard of.
    pub(crate) fn show_kept_marks<'a>(&self, items: impl IntoIterator<Item = &'a mut Item>) {
        if let Some((desk, account)) = self.downloads.get().and_then(|d| Some((d, d.account()?))) {
            items.into_iter().for_each(|item| desk.shelf.list.with_kept_marks(item, &account));
        }
    }

    /// [`core::Downloads::marks_waiting`].
    pub(crate) fn marks_waiting(&self) -> HashMap<String, core::MarkWaiting> {
        let desk = self.downloads.get().and_then(|d| Some((d, d.account()?)));
        desk.map(|(desk, account)| desk.shelf.list.marks_waiting(&account)).unwrap_or_default()
    }

    /// `item`, which the server just sent, with where this account stopped if
    /// the server hasn't been told yet.
    pub(crate) fn with_unsent(&self, item: Item) -> Item {
        match self.downloads.get().and_then(|d| Some((d, d.account()?))) {
            Some((desk, account)) => desk.shelf.list.with_unsent(item, &account),
            None => item,
        }
    }

    /// [`core::Downloads::may_report`].
    pub(crate) async fn may_report(&self, client: &Client, account: Option<&core::Account>, id: &str, ticks: i64) -> jellyfin::Result<bool> {
        match self.downloads.get().zip(account) {
            Some((desk, account)) => desk.shelf.list.may_report(client, account, id, ticks).await,
            None => Ok(true),
        }
    }

    /// The server took a report of `ticks` from the file of `id`.
    pub(crate) fn note_reported(&self, id: &str, ticks: i64) {
        if let Some(desk) = self.downloads.get()
            && desk.shelf.list.with_played(id, |e| e.take_report(ticks)) == Some(true)
        {
            desk.save();
        }
    }

    /// Playback of `id`, which is downloaded, was stopped. Shows that at once:
    /// a server that is away can take most of a minute to say so.
    pub(crate) fn playback_stopped(&self, id: &str) {
        let Some(desk) = self.downloads.get().cloned() else { return };
        desk.shelf.list.note_stopped(id);
        desk.changed();
        let id = id.to_owned();
        self.rt.spawn(async move {
            tokio::time::sleep(core::UNSENT_AFTER).await;
            if desk.shelf.list.still_unsent(&id) {
                desk.shelf.listener.changed();
            }
        });
    }

    /// The last report of a playback by `account` ended, see
    /// [`core::Downloads::stop_reported`].
    pub(crate) fn stop_reported(&self, id: &str, account: Option<&core::Account>, ticks: i64, finished: bool, told: bool) {
        let Some(desk) = self.downloads.get() else { return };
        desk.shelf.list.stop_reported(id, account, ticks, finished, told);
        if told {
            desk.shelf.list.with_entries(core::drop_removed);
        } else {
            desk.shelf.sync_wake.notify_one();
        }
        desk.changed();
    }

    /// The file of `id` plays: no clean-up takes it until this is dropped.
    pub(crate) fn plays_download(&self, id: &str) -> Option<InPlay> {
        self.downloads.get().map(|d| d.shelf.play(id))
    }

    /// `item` was watched to the end, downloaded or not: another episode may
    /// be due, and this one's file may go.
    pub(crate) fn finished_watching(&self, item: &Item) {
        if let Some(desk) = self.downloads.get() {
            desk.shelf.list.finished_now(&item.id);
            desk.note_finished(item, item.played());
            desk.shelf.ask_shows();
        }
    }

    /// Who is signed in to the services has changed, or is known now.
    pub(crate) fn services_changed(&self) {
        if let Some(desk) = self.downloads.get() {
            desk.shelf.ask_shows();
            desk.shelf.listener.changed();
        }
    }

    /// What the account watched here of a season that the server hasn't been
    /// told yet.
    pub(crate) fn unsynced_watched(&self, season_id: &str, account: &core::Account) -> Vec<Item> {
        let Some(desk) = self.downloads.get() else { return Vec::new() };
        desk.shelf.list.unsynced_watched(season_id, account)
    }
}
