//! Starting something, and telling Jellyfin how far it got.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use jellyfin::{
    Client, ImageType, Item, ItemKind, MediaSegment, MediaSource, MediaStream, PlayMethod, PlaybackOptions, PlaybackProgress, PlaybackStart,
    StreamKind, secs_to_ticks, ticks_to_secs,
};
use kuragari_core::cards::{format_duration, join, not_started, progress_of};
use kuragari_core::cut_short::{self, CutShort};
use kuragari_core::downloads::{Account, LocalPlayback};
use kuragari_core::elsewhere;
use kuragari_core::errors::{log_failure, sentence};
use kuragari_core::facts;
use kuragari_core::next_season;
use kuragari_core::marking::is_special;
use kuragari_core::play::{
    READS_BEFORE, is_gone, neighbours, playable, player_titles, reads_before, resume_position, safe_player_line, send_resume_point,
    settle_stream, stream_options, with_audio,
};
use kuragari_core::progress::{end_mark, eof_is_end, past_mark, playing_length, reported_position};
use kuragari_core::tracks::{self, TrackChoice, audio_to_ask_for, audio_to_play, choice_key, choose_audio, choose_subtitle, subtitle_for_audio};
use kuragari_core::trickplay::{Origin, Previews};
use kuragari_core::versions::{self, Which};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use crate::about::Fact;
use crate::downloads::{InPlay, file_url};
use crate::libraries::account_of;
use crate::parts::Placed;
use crate::stills;
use crate::{Error, Inner, Kuragari, PartKind, PlayerSettings, Result};

/// How often the "stopped" report is tried.
const STOP_TRIES: u32 = 4;
/// How long the "stopped" report waits for a progress report before it.
const REPORT_WAIT: Duration = Duration::from_secs(5);
/// How long it waits for the first report: a server that hears of the start
/// after the end would list the video as playing.
const START_WAIT: Duration = Duration::from_secs(45);
/// How long the end of playback is told to a server that counts as away, as it
/// may be back.
const AWAY_WAIT: Duration = Duration::from_secs(1);
/// The same of a download, while the server only seems gone.
const GONE_WAIT: Duration = Duration::from_secs(5);
/// How often that is looked at.
const GONE_LOOK: Duration = Duration::from_millis(250);
/// How long the server gets to say where to go on with a download. Once it
/// took longer, nothing waits for it until it answers again.
const ITEM_WAIT: Duration = Duration::from_secs(1);
/// The same where a download is only second best: it is of another episode or
/// version than the server may name, or another account's, without this one's
/// place.
const SURE_WAIT: Duration = Duration::from_secs(5);
/// How long after a network blip the next episode is asked for again.
const NEXT_RETRY: Duration = Duration::from_secs(3);
/// Image width of the next episode's still.
const STILL_W: u32 = 480;
/// Of the picture on the lock screen.
const POSTER_W: u32 = 800;
/// Episodes in the list of what follows.
const FOLLOWING_MAX: usize = 40;

/// What the player opens. The addresses carry the access token: never log
/// or show them.
#[derive(Clone, PartialEq, uniffi::Record)]
pub struct PlayerSource {
    pub item_id: String,
    pub url: String,
    pub title: String,
    pub subtitle: String,
    /// The same without an episode's name, for "Hide spoilers" until it is
    /// started. One that was new as it was opened stays that.
    pub safe_subtitle: String,
    /// For the lock screen.
    pub image_url: Option<String>,
    /// Where to start, in seconds.
    pub start_at: f64,
    /// The server's length in seconds, 0 if it doesn't know.
    pub duration: f64,
    /// Subtitle files beside the video.
    pub subtitles: Vec<SubtitleFile>,
    /// Audio files beside the video, in other languages than its own. Only a
    /// smaller download has them.
    pub audio_files: Vec<AudioFile>,
    /// With [`audio_files`](Self::audio_files): the server's number for the
    /// one track in the video, which doesn't say what it is.
    pub kept_audio: Option<i32>,
    /// The audio tracks in the video, in its order.
    pub audio_tracks: Vec<Track>,
    /// The one of them that a video the server converts plays, when it has
    /// others to ask for: see [`Playback::with_audio`].
    pub converted_audio: Option<i32>,
    /// The subtitle tracks in the video, in its order.
    pub subtitle_tracks: Vec<Track>,
}

/// A track inside the video.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Track {
    /// The server's number for it, for [`Playback::report`].
    pub index: i32,
    /// "English - Dolby Digital+ - 5.1", empty if the server has no name.
    pub title: String,
}

impl From<&MediaStream> for Track {
    fn from(s: &MediaStream) -> Self {
        Self { index: s.index, title: s.display_title.clone().or_else(|| s.title.clone()).unwrap_or_default() }
    }
}

/// An episode before or after the one that plays.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct NextEpisode {
    pub id: String,
    pub title: String,
    /// "S2 · E6 · The Ferryman".
    pub subtitle: String,
    /// The same without the name, for "Hide spoilers" until it is started.
    pub safe_subtitle: String,
    pub started: bool,
    pub image_url: Option<String>,
    /// How far it was watched, 0 to 1.
    pub progress: f32,
    pub played: bool,
}

/// The episodes around the one that plays.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Neighbours {
    pub previous: Option<NextEpisode>,
    /// The next one first. Empty for a film and after the last one. `None` if
    /// nobody could say, but asking again may help.
    pub following: Option<Vec<NextEpisode>>,
}

impl NextEpisode {
    fn new(item: Item, image_url: Option<String>) -> Self {
        let (title, subtitle) = player_titles(&item);
        let progress = progress_of(&item);
        let started = !not_started(&item);
        let safe_subtitle = safe_player_line(&item);
        Self { played: item.played(), id: item.id, title, subtitle, safe_subtitle, started, image_url, progress }
    }
}

#[derive(Clone, PartialEq, uniffi::Record)]
pub struct SubtitleFile {
    /// The server's number for this track, for [`Playback::report`].
    pub index: i32,
    pub url: String,
    pub title: String,
    pub language: Option<String>,
}

#[derive(Clone, PartialEq, uniffi::Record)]
pub struct AudioFile {
    /// The server's number for this track, for [`Playback::report`].
    pub index: i32,
    pub url: String,
    pub title: String,
    pub language: Option<String>,
}

/// A track as the player lists it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PlayerTrack {
    /// The player's number for it, among those of its kind.
    pub id: i64,
    pub audio: bool,
    pub language: Option<String>,
    pub title: Option<String>,
    pub forced: bool,
    pub selected: bool,
    /// [`SubtitleFile::index`] or [`AudioFile::index`] of the file it is from.
    pub file: Option<i32>,
}

/// Which subtitles to switch to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SubtitlePick {
    /// Leave them as the player has them.
    Keep,
    Off,
    Track { id: i64 },
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Chapter {
    pub start: f64,
    pub name: String,
}

/// Where a small picture of the video is: a part of an image, in pixels. The
/// server's images hold many each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct PreviewFrame {
    /// For [`Playback::preview_image`].
    pub image: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// The iPhone makes it from the video, one after the other: ask for the
    /// next once this one is there.
    pub made_here: bool,
}

/// Places on the timeline.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Marks {
    pub chapters: Vec<Chapter>,
    /// The parts to skip, as the settings have it, for [`SkipRules`](crate::SkipRules).
    pub segments: Vec<Segment>,
}

/// A part the player skips or offers to skip.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Segment {
    pub kind: PartKind,
    /// The button's text: "Skip intro".
    pub label: String,
    /// "intro"
    pub name: String,
    /// Offers it after all, once its skip ended the video: "Watch credits".
    pub watch: String,
    pub start: f64,
    pub end: f64,
    /// It is skipped without a tap.
    pub automatic: bool,
    /// Someone marked it at this time, so it may be elsewhere in this video:
    /// ask after going back to it. Not once that question was closed.
    pub timed: bool,
}

/// One playback. Call [`report`](Self::report) when the video starts, every
/// ten seconds or so, and on pause and seek; call [`stop`](Self::stop) once
/// at the end.
#[derive(uniffi::Object)]
pub struct Playback {
    pub(crate) inner: Arc<Inner>,
    pub(crate) rt: Handle,
    pub(crate) client: Client,
    pub(crate) item: Item,
    pub(crate) start: PlaybackStart,
    /// The library it is in, for its languages.
    library: Option<String>,
    start_at: f64,
    /// The markers saved with the download that plays, `None` while the
    /// server sends the video.
    saved: Option<Vec<MediaSegment>>,
    /// While the file of a download plays, it isn't deleted.
    in_play: Mutex<Option<InPlay>>,
    /// The pictures for the timeline.
    previews: Option<Previews>,
    /// Makes them, from the first one until playback is over.
    maker: Mutex<Option<stills::Maker>>,
    /// Who watches, also once they are signed out.
    account: Option<Account>,
    state: Mutex<State>,
}

#[derive(Default)]
pub(crate) struct State {
    /// The player showed something, so the server is told when it stops.
    started: bool,
    stopped: bool,
    /// All that `stop` had to do is done.
    over: bool,
    /// Where the parts are.
    pub(crate) placed: Placed,
    /// Sends the reports, one after the other, while there are any.
    sending: Option<JoinHandle<()>>,
    /// The first report is still on its way.
    starting: bool,
    /// What to report once the one being sent has arrived.
    next: Option<PlaybackProgress>,
    /// See [`cut_short::follow`].
    cut_short: Option<i64>,
}

#[uniffi::export]
impl Kuragari {
    /// Gets `id` ready to play: a show plays its next episode, a season its
    /// first unwatched one. `from_start`: not from the resume point. What is
    /// downloaded plays from its file, also without the server, unless
    /// [`DownloadSettings::plays_downloads`](crate::DownloadSettings) is off.
    pub async fn play(&self, id: String, from_start: bool) -> Result<Arc<Playback>> {
        self.play_from(id, if from_start { Some(0.0) } else { None }, Which::Picked).await
    }

    /// As [`play`](Self::play), from `seconds`. `in_group`: where a Watch
    /// Together group is, which has the same version for everyone.
    pub async fn play_at(&self, id: String, seconds: f64, in_group: bool) -> Result<Arc<Playback>> {
        self.play_from(id, Some(seconds.max(0.0)), if in_group { Which::Main } else { Which::Picked }).await
    }

    /// As [`play`](Self::play), but the server converts the video, also one
    /// that is downloaded: for one the player can't open, see
    /// [`Playback::can_be_converted`]. `seconds`: `None` for the resume point.
    pub async fn play_converted(&self, id: String, seconds: Option<f64>) -> Result<Arc<Playback>> {
        self.start(id, seconds.map(|at| at.max(0.0)), Which::Picked, true).await
    }
}

impl Kuragari {
    /// `at`: in seconds, `None` for the resume point.
    async fn play_from(&self, id: String, at: Option<f64>, which: Which<'static>) -> Result<Arc<Playback>> {
        self.start(id, at, which, false).await
    }

    /// `convert`: by the server, whatever it is and whether it is downloaded.
    async fn start(&self, id: String, at: Option<f64>, which: Which<'static>, convert: bool) -> Result<Arc<Playback>> {
        let rt = self.handle()?.clone();
        let inner = self.inner.clone();
        let make = move |inner: Arc<Inner>, client: Client, item: Item, start, library, saved: Option<Vec<MediaSegment>>| {
            let account = account_of(&client);
            let resume = || resume_position(ticks_to_secs(item.resume_position_ticks()), inner.player_settings().rewind_on_resume);
            // Not at the end, where it would be over for a whole group.
            let latest = item.runtime_secs().map_or(f64::MAX, |all| (all - 5.0).max(0.0));
            let start_at = at.map_or_else(resume, |at| at.min(latest));
            let in_play = saved.as_ref().and_then(|_| inner.plays_download(&item.id));
            let previews = inner.previews_of(&item, &start, saved.is_some());
            let playback = Arc::new(Playback {
                inner: inner.clone(),
                rt: rt.clone(),
                client,
                item,
                start,
                library,
                start_at,
                saved,
                in_play: Mutex::new(in_play),
                previews,
                maker: Mutex::default(),
                account,
                state: Mutex::default(),
            });
            playback.plays_now();
            playback
        };
        let make_too = make.clone();
        let local = move |inner: Arc<Inner>, client, library, l: LocalPlayback| make_too(inner, client, l.item, l.start, library, Some(l.segments));
        // From here on: what the server says can make a clean-up take it.
        let kept = inner.plays_download(&id);
        let prefers = inner.download_settings().plays_downloads;
        // Another version was picked since, or it is to stream: the server has it.
        let wanted = |l: &LocalPlayback| {
            !inner.server_may_answer() || prefers && versions::is_wanted(&inner.store, &l.item, &l.start.media_source_id, which)
        };
        if let Some(mut found) = inner.downloaded(&id).filter(|_| !convert).filter(wanted) {
            let client = inner.client()?;
            return self
                .run(async move {
                    // The download can go by another version's id.
                    let _kept = (kept, inner.plays_download(&found.item.id));
                    let own = inner.owns_download(&found.item.id, account_of(&client).as_ref());
                    let (asks, wait) = if own { (inner.answers_soon(), ITEM_WAIT) } else { (inner.may_be_reached(), SURE_WAIT) };
                    if asks
                        && let Some(Ok(item)) = client.item_within(&found.item.id, wait).await
                    {
                        inner.heard_of(&item);
                        found = inner.downloaded_with(&item).unwrap_or(found);
                    }
                    let library = inner.library_for(inner.answers_soon().then_some(&client), &found.item).await;
                    Ok(local(inner, client, library, found))
                })
                .await;
        }
        drop(kept);
        // What plays if the server doesn't answer.
        let fallback = || if convert { None } else { inner.downloaded_of(&id).or_else(|| inner.downloaded(&id)) };
        let (without, plays) = (inner.clone(), local.clone());
        let play_fallback = async move |found: LocalPlayback| {
            let client = without.client()?;
            let library = without.library_for(None, &found.item).await;
            Ok(plays(without, client, library, found))
        };
        // It is to stream, but the server can lack it by now: then the file
        // still plays, if it is this very title and version.
        let is_same = |l: &LocalPlayback| versions::is_wanted(&inner.store, &l.item, &l.start.media_source_id, which);
        let may_be_gone = !prefers && !convert && inner.downloaded(&id).is_some_and(|l| is_same(&l));
        let mut told = None;
        if let Some(found) = fallback() {
            let (inner, client, title) = (inner.clone(), inner.client()?, id.clone());
            let answer = self
                .run(async move { Ok(if inner.may_be_reached() { client.item_within(&title, SURE_WAIT).await } else { None }) })
                .await?;
            match answer {
                None => return play_fallback(found).await,
                Some(Err(e)) if e.is_away() => return play_fallback(found).await,
                // Another error is told of when it is asked for again.
                Some(answer) => told = answer.ok(),
            }
        }
        let (asking, streams, title) = (inner.clone(), local.clone(), id.clone());
        let options = stream_options(inner.max_bitrate(), convert);
        let asked = self
            .ask(move |client| async move {
                let start = async {
                    let item = match told {
                        Some(item) => item,
                        None => client.item(&title).await?,
                    };
                    let again = match item.kind {
                        ItemKind::Series => asking.rewatched_next(&client, &item.id).await,
                        _ => None,
                    };
                    let item = playable(&client, item, again, |i| asking.show_kept_marks([i])).await?;
                    let item = versions::settle(&asking.store, &client, item, which).await;
                    asking.heard_of(&item);
                    let item = asking.with_unsent(item);
                    let chosen = item.media_sources.first().filter(|_| item.media_sources.len() > 1).map(|s| s.id.clone());
                    let is_chosen = |l: &LocalPlayback| chosen.as_ref().is_none_or(|id| *id == l.start.media_source_id);
                    if let Some(found) = asking.downloaded_with(&item).filter(|_| !convert && prefers).filter(is_chosen) {
                        let library = asking.library_for(Some(&client), &item).await;
                        return Ok(streams(asking, client, library, found));
                    }
                    let options = PlaybackOptions { media_source_id: chosen, ..options };
                    let (library, start) =
                        tokio::join!(asking.library_for(Some(&client), &item), client.playback_info_with(&item.id, &options));
                    let audio = |source: &MediaSource| asking.audio_for(&item, source, library.as_deref());
                    let start = settle_stream(&client, start?, options, audio).await;
                    Ok(make(asking, client, item, start, library, None))
                };
                match start.await {
                    Err(jellyfin::Error::NotFound(_) | jellyfin::Error::Forbidden(_)) if may_be_gone => Ok(None),
                    started => started.map(Some),
                }
            })
            .await;
        match asked {
            Err(Error::Failed { offline: true, .. }) if let Some(found) = fallback() => play_fallback(found).await,
            Ok(None) if let Some(found) = inner.downloaded(&id) => play_fallback(found).await,
            Ok(None) => Err(Error::failed("The server doesn't have this any more.")),
            Ok(Some(playback)) => Ok(playback),
            Err(e) => Err(e),
        }
    }
}

impl Inner {
    /// What was picked for this show or film, `None` with "Remember" off.
    fn track_choice(&self, item: &Item) -> Option<TrackChoice> {
        if !self.player_settings().remember_tracks {
            return None;
        }
        self.store.get(&choice_key(item)).unwrap_or_else(|e| {
            log::warn!("reading the track choice: {e}");
            None
        })
    }

    /// The server's number for the audio to play, `None` for the video's own.
    pub(crate) fn audio_for(&self, item: &Item, source: &MediaSource, library: Option<&str>) -> Option<i32> {
        let picked = self.track_choice(item).and_then(|c| c.audio);
        let streams: Vec<_> = source.media_streams.iter().filter(|s| s.kind == StreamKind::Audio).collect();
        choose_audio(&streams, picked.as_ref(), &self.player_settings().for_library(library).audio_codes())
    }
}

#[uniffi::export]
impl Playback {
    pub fn source(&self) -> PlayerSource {
        let (title, subtitle) = player_titles(&self.item);
        PlayerSource {
            item_id: self.item.id.clone(),
            url: self.address(&self.start.stream_url),
            title,
            subtitle,
            safe_subtitle: safe_player_line(&self.item),
            image_url: self.poster(),
            start_at: self.start_at,
            duration: self.length(0.0),
            subtitles: self
                .start
                .external_subtitles
                .iter()
                .map(|s| SubtitleFile {
                    index: s.index,
                    url: self.address(&s.url),
                    title: s.title.clone(),
                    language: s.language.clone(),
                })
                .collect(),
            audio_files: self
                .start
                .more_audio
                .iter()
                .map(|a| AudioFile { index: a.index, url: self.address(&a.url), title: a.title.clone(), language: a.language.clone() })
                .collect(),
            kept_audio: self.kept_audio().map(|s| s.index),
            audio_tracks: self.start.audio_streams().filter(|s| !s.is_external).map(Track::from).collect(),
            converted_audio: self
                .start
                .media_source
                .default_audio_stream_index
                .filter(|_| !audio_to_ask_for(&self.start).is_empty()),
            subtitle_tracks: self.start.embedded_subtitles().map(Track::from).collect(),
        }
    }

    /// Whether the server could still convert the video, once the player
    /// can't open it. Not a download: it may be damaged, and its page has the
    /// way to get it anew.
    pub fn can_be_converted(&self) -> bool {
        self.saved.is_none() && self.start.play_method != PlayMethod::Transcode
    }

    /// The small picture of the video at `seconds`, `None` if there are none.
    pub fn preview_frame(&self, seconds: f64) -> Option<PreviewFrame> {
        let Previews { info, from } = self.previews.as_ref()?;
        let (image, x, y) = info.frame_at(seconds)?;
        Some(PreviewFrame { image, x, y, width: info.width, height: info.height, made_here: *from == Origin::Video })
    }

    /// One of the images the previews are in, as an image file. `None` when it
    /// can't be had, as from a server that doesn't answer: the timeline goes
    /// without.
    pub async fn preview_image(self: Arc<Self>, image: u32) -> Option<Vec<u8>> {
        let playback = self.clone();
        let asked = self.rt.spawn(async move {
            let previews = playback.previews.as_ref()?;
            if previews.from == Origin::Video {
                return playback.make(previews, image)?.await.ok().flatten();
            }
            let had = previews.image(Some(playback.client.clone()), &playback.item.id, image).await;
            had.inspect_err(|e| log::info!("preview pictures: {e}")).ok()
        });
        asked.await.ok().flatten()
    }

    /// The mpv options for this video, to set before it is opened: for the
    /// languages of its library, if that has its own, for the audio picked for
    /// the show, and for its stream. Empty if it needs none.
    pub fn options(&self) -> HashMap<String, String> {
        let settings = self.inner.player_settings();
        let own = settings.clone().for_library(self.library.as_deref());
        let languages = if own == settings { Vec::new() } else { own.track_options() };
        let picked = self.inner.track_choice(&self.item).and_then(|c| c.audio_languages(&own.audio_codes()));
        // Each video has a player of its own, so 0 needn't be said.
        let before = Some(reads_before(&self.start)).filter(|s| *s != "0").map(|s| (READS_BEFORE, s.to_owned()));
        // The last one counts.
        languages.into_iter().chain(picked.map(|l| ("alang", l))).chain(before).map(|(name, value)| (name.into(), value)).collect()
    }

    /// The chapters, and the intro, recap and credits: those the server has
    /// marked, and by the chapters' names. `chapters`: the video's own, empty
    /// if it has none. `duration`: the player's own length, 0 if unknown. Ask once playback runs, so starting doesn't wait for
    /// it: until then, only the very end counts as watched.
    pub async fn marks(self: Arc<Self>, chapters: Vec<Chapter>, duration: f64) -> Marks {
        let playback = self.clone();
        let asked = self
            .rt
            .spawn(async move {
                match &playback.saved {
                    // The server may have had none yet when it was downloaded.
                    Some(saved) if saved.is_empty() && playback.inner.answers_soon() => {
                        playback.client.media_segments_within(playback.file(), SURE_WAIT).await.unwrap_or(Ok(Vec::new()))
                    }
                    Some(saved) => Ok(saved.clone()),
                    None => playback.client.media_segments(playback.file()).await,
                }
            })
            .await;
        let marked = match asked {
            Ok(Ok(found)) => found,
            Ok(Err(e)) => {
                log::info!("no intro or credits markers: {e}");
                Vec::new()
            }
            Err(e) => {
                log::error!("a request ended early: {e}");
                Vec::new()
            }
        };
        let length = self.length(duration);
        // The server's list is for the item's own file, not another version.
        let chapters: Vec<jellyfin::Chapter> = if !chapters.is_empty() {
            chapters.iter().map(|c| jellyfin::Chapter::new(c.start, &c.name)).collect()
        } else if self.start.media_source_id == self.item.id {
            self.item.chapters.clone()
        } else {
            Vec::new()
        };
        let segments = {
            let mut state = self.state();
            state.placed = Placed::new(marked, chapters.clone(), length);
            self.settle(&mut state.placed)
        };
        let shown = if self.inner.player_settings().show_chapters { chapters } else { Vec::new() };
        Marks { chapters: shown.into_iter().map(|c| Chapter { start: c.start_secs(), name: c.name }).collect(), segments }
    }

    /// The audio track to switch to: as it was picked for the show, else by
    /// the languages in Settings one that is in a file. Ask once the audio
    /// files are in `tracks`.
    pub fn audio_pick(&self, tracks: Vec<PlayerTrack>) -> Option<i64> {
        let known = self.known(&tracks);
        let choice = self.inner.track_choice(&self.item);
        choice.and_then(|c| c.audio_in(&known)).or_else(|| {
            let wanted = audio_to_play(&self.start, None, &self.settings().audio_codes())?;
            known.iter().find(|t| t.kind == "audio" && t.index == Some(wanted)).map(|t| t.id)
        })
    }

    /// The subtitles to switch to: as picked for the show, else by the
    /// languages in Settings those that were inside the video but come as
    /// files. Ask once the files are in `tracks`.
    pub fn subtitle_pick(&self, tracks: Vec<PlayerTrack>) -> SubtitlePick {
        let known = self.known(&tracks);
        match self.inner.track_choice(&self.item).and_then(|c| c.subtitle_in(&known)) {
            Some(Some(id)) => return SubtitlePick::Track { id },
            Some(None) => return SubtitlePick::Off,
            None => {}
        }
        // The player picks tracks when it opens the video, before the files.
        if known.iter().any(|t| t.kind == "sub" && t.selected) {
            return SubtitlePick::Keep;
        }
        let heard = tracks.iter().find(|t| t.audio && t.selected).and_then(|t| t.language.as_deref());
        // A converted stream may not say what it speaks.
        let own = self.start.media_source.default_audio_stream_index;
        let heard = heard.or_else(|| self.start.audio_streams().find(|s| Some(s.index) == own)?.language.as_deref());
        let settings = self.settings();
        let file = choose_subtitle(&self.start.external_subtitles, &settings.subtitle_codes(), settings.subtitle_mode(), heard);
        let track = tracks.iter().find(|t| !t.audio && file.is_some() && t.file == file);
        track.map_or(SubtitlePick::Keep, |t| SubtitlePick::Track { id: t.id })
    }

    /// Whether the subtitles go by the audio when another is picked: with "Only
    /// for other languages", unless some were picked for the show, or turned
    /// off. Not to be asked when that was done in this video.
    pub fn subtitles_follow(&self, tracks: Vec<PlayerTrack>) -> bool {
        self.settings().subtitle_mode() == 1
            && self.inner.track_choice(&self.item).and_then(|c| c.subtitle_in(&self.known(&tracks))).is_none()
    }

    /// The subtitles to switch to with the audio track `audio`, when they
    /// [follow](Self::subtitles_follow) it.
    pub fn subtitles_for(&self, tracks: Vec<PlayerTrack>, audio: i64) -> SubtitlePick {
        let known = self.known(&tracks);
        let heard = known.iter().find(|t| t.kind == "audio" && t.id == audio).and_then(|t| t.lang.as_deref());
        let settings = self.settings();
        match subtitle_for_audio(&known, &settings.subtitle_codes(), settings.subtitle_mode(), heard) {
            Some(Some(id)) => SubtitlePick::Track { id },
            Some(None) => SubtitlePick::Off,
            None => SubtitlePick::Keep,
        }
    }

    /// Keeps the picked track for the show or film. `picked`: `None` when
    /// subtitles were turned off.
    pub fn keep_track(&self, mut tracks: Vec<PlayerTrack>, audio: bool, picked: Option<i64>) {
        if !self.inner.player_settings().remember_tracks {
            return;
        }
        // The player may not have switched yet.
        for t in tracks.iter_mut().filter(|t| t.audio == audio) {
            t.selected = Some(t.id) == picked;
        }
        let mut choice = self.inner.track_choice(&self.item).unwrap_or_default();
        choice.note(&self.known(&tracks), if audio { "audio" } else { "sub" });
        log_failure("saving the track choice", self.inner.store.set(&choice_key(&self.item), &choice));
    }

    /// The same video with another audio track: the server converts it, so it
    /// has only one. `index`: of [`PlayerSource::audio_tracks`]. If it is still
    /// wanted, call [`takes_over`](Self::takes_over) on what comes back, play it
    /// from where this one is, and [`leave`](Self::leave) this one.
    pub async fn with_audio(self: Arc<Self>, index: i32) -> Result<Arc<Playback>> {
        let (playback, inner) = (self.clone(), self.inner.clone());
        // Converted again, even if the quality in Settings now allows the original.
        let options = stream_options(inner.max_bitrate(), true);
        let asked = self.rt.spawn(async move {
            match with_audio(&playback.client, &playback.start, options, index).await {
                Ok(start) => Ok(start),
                Err(e) => Err(playback.inner.failed(&playback.client, &e).await),
            }
        });
        let start = asked.await.unwrap_or_else(|e| {
            log::error!("a request ended early: {e}");
            Err(Error::failed("Something went wrong."))
        })?;
        Ok(Arc::new(Playback {
            inner,
            rt: self.rt.clone(),
            client: self.client.clone(),
            item: self.item.clone(),
            start,
            library: self.library.clone(),
            start_at: self.start_at,
            saved: None,
            in_play: Mutex::default(),
            previews: self.previews.clone(),
            maker: Mutex::default(),
            account: self.account.clone(),
            state: Mutex::default(),
        }))
    }

    /// This one, with the audio track that was picked, is about to play. Keeps
    /// the pick for the show or film.
    pub fn takes_over(self: Arc<Self>) {
        let inner = &self.inner;
        self.plays_now();
        let Some(index) = self.start.media_source.default_audio_stream_index else { return };
        if !inner.player_settings().remember_tracks {
            return;
        }
        let mut choice = inner.track_choice(&self.item).unwrap_or_default();
        choice.note_stream(&audio_to_ask_for(&self.start), index);
        log_failure("saving the track choice", inner.store.set(&choice_key(&self.item), &choice));
    }

    /// The downloaded episodes around this one, without asking the server, which
    /// can take a minute to say nothing. For a download that plays, until
    /// [`neighbours`](Self::neighbours) knows better: there may be others in
    /// between. `following` is never empty.
    pub fn downloaded_neighbours(&self) -> Neighbours {
        let next = |item: &Item| self.inner.next_downloaded(item);
        let all = std::iter::successors(next(&self.item), |(before, _)| next(before)).take(FOLLOWING_MAX);
        let all: Vec<_> = all.map(|(next, image_url)| NextEpisode::new(next, image_url)).collect();
        let previous = self.inner.previous_downloaded(&self.item).map(|(item, image_url)| NextEpisode::new(item, image_url));
        Neighbours { previous, following: (!all.is_empty()).then_some(all) }
    }

    /// Whether a downloaded file plays.
    pub fn is_download(&self) -> bool {
        self.saved.is_some()
    }

    /// The episodes before and after this one. Without the server the
    /// downloaded ones.
    pub async fn neighbours(self: Arc<Self>) -> Neighbours {
        let Some(series) = self.item.series_id.clone() else { return Neighbours { previous: None, following: Some(Vec::new()) } };
        let playback = self.clone();
        let asked = self.rt.spawn(async move {
            let again = if is_special(&playback.item) { playback.inner.rewatched_next(&playback.client, &series).await } else { None };
            let ask = || versions::episodes(&playback.client, &series, None);
            let episodes = match ask().await {
                Err(e) if e.is_transient() => {
                    tokio::time::sleep(NEXT_RETRY).await;
                    ask().await
                }
                done => done,
            };
            episodes.map(|episodes| (episodes, again.map(|e| e.id)))
        });
        let (episodes, again) = match asked.await {
            Ok(Ok(found)) => found,
            Ok(Err(e)) => {
                log::info!("no next episode from the server: {e}");
                let known = self.downloaded_neighbours();
                // One that is streamed ends only with the server there again.
                let may_help = self.saved.is_none() || self.inner.may_be_reached();
                return Neighbours { following: known.following.or_else(|| (!may_help).then(Vec::new)), ..known };
            }
            Err(e) => {
                log::error!("a request ended early: {e}");
                return Neighbours { previous: None, following: None };
            }
        };
        let shown = |item: Item| {
            let served = || Some(self.client.image_url(&item.id, ImageType::Primary, Some(STILL_W), Some(item.image_tag(ImageType::Primary)?)));
            // The connection may be gone by the time it shows.
            let image_url = self.inner.thumb_file(&item.id).or_else(served);
            NextEpisode::new(item, image_url)
        };
        let episodes: Vec<Item> = episodes.into_iter().map(|e| self.inner.with_unsent(e)).collect();
        let (previous, following) = neighbours(&episodes, &self.item.id, again.as_deref());
        Neighbours { previous: previous.map(shown), following: Some(following.into_iter().take(FOLLOWING_MAX).map(shown).collect()) }
    }

    /// "File info" in the player. `picture`: the size it shows, "3840×2160", and
    /// `length` in seconds. `audio` and `subtitles`: the tracks in use, as its
    /// menu names them.
    pub fn file_info(&self, picture: Option<String>, length: f64, audio: Option<String>, subtitles: Option<String>) -> Vec<Fact> {
        let local = self.saved.is_some();
        let mut facts = facts::file_facts(&self.start, &self.item.name, local);
        let format = facts::video_format(&self.start, local);
        let length = if length > 0.0 { format_duration(length) } else { String::new() };
        facts.extend([
            ("Length", length),
            ("Video", join(&[picture.unwrap_or_default(), format])),
            ("Audio", audio.unwrap_or_default()),
            ("Subtitles", subtitles.unwrap_or_default()),
        ]);
        facts.into_iter().filter(|(_, value)| !value.is_empty()).map(|(label, value)| Fact { label: label.into(), safe_value: value.clone(), value, full: String::new() }).collect()
    }

    /// Tells the server where playback is. Returns at once. While one report
    /// is on its way, only the newest of those that follow is kept, and one
    /// that fails isn't repeated, as the next one says more. `duration`: the
    /// player's own length, 0 if unknown. `audio` and `subtitle`: the
    /// server's numbers for the tracks in use, if known.
    pub fn report(
        self: Arc<Self>,
        position: f64,
        duration: f64,
        paused: bool,
        audio: Option<i32>,
        subtitle: Option<i32>,
    ) {
        let mut state = self.state();
        if state.stopped {
            return;
        }
        self.note(position, false);
        self.look_for_next_season(position, self.length(duration));
        let past = self.is_past(&state, position, duration);
        cut_short::follow(&self.inner.store, &mut state.cut_short, past, || {
            Some(CutShort::now(&self.item, &self.start.media_source, self.account.clone()?))
        });
        // Not past the server's own "watched" mark before ours.
        let shown = if past { position } else { reported_position(&self.item, position, self.length(duration)) };
        let progress = self.progress(shown, paused, audio, subtitle);
        state.next = Some(progress);
        if state.sending.is_none() {
            state.starting = !state.started;
            state.started = true;
            state.sending = Some(self.rt.spawn(self.clone().send_reports()));
        }
    }

    /// Whether the player reaching the end of the stream at `position` is the
    /// end of the video, rather than a connection that broke off or a
    /// download that isn't whole.
    pub fn is_end(&self, position: f64, duration: f64) -> bool {
        let length = self.length(duration);
        let state = self.state();
        eof_is_end(position, length, end_mark(self.inner.player_settings().watched_rule(), state.placed.known(), length))
    }

    /// Playback is over: saves the resume point, or marks it watched when
    /// `position` is far enough in. Tries for a while when the connection
    /// drops, so keep the app awake for it. Returns whether it counts as
    /// watched. Only the first call does anything.
    pub async fn stop(self: Arc<Self>, position: f64, duration: f64) -> Result<bool> {
        self.end(position, duration, false).await
    }

    /// As [`stop`](Self::stop), when the video goes on in another
    /// [`Playback`]: it doesn't count as watched yet.
    pub async fn leave(self: Arc<Self>, position: f64, duration: f64) -> Result<()> {
        self.end(position, duration, true).await.map(|_| ())
    }
}

impl Playback {
    async fn end(self: Arc<Self>, position: f64, duration: f64, goes_on: bool) -> Result<bool> {
        let (watched, sending) = {
            let mut state = self.state();
            let watched = !goes_on && self.is_past(&state, position, duration);
            if std::mem::replace(&mut state.stopped, true) {
                return Ok(false);
            }
            if !state.started {
                self.close_file();
                return Ok(false);
            }
            // The start still goes out, even when it had no time to yet.
            if !state.starting {
                state.next = None;
            }
            let wait = if state.starting { START_WAIT } else { REPORT_WAIT };
            (watched, state.sending.take().map(|s| (s, wait, state.starting)))
        };
        self.note(position, watched);
        let kept = self.is_kept();
        // A stream's too, from the start: the app may be closed before the
        // server has answered.
        let source = &self.start.media_source;
        let streamed =
            !kept && self.inner.keep_streamed(&self.item, source, secs_to_ticks(position), watched, self.account.as_ref());
        if self.inner.owns_download(&self.item.id, self.account.as_ref()) {
            self.inner.playback_stopped(&self.item.id);
        }
        let reporting = elsewhere::reporting(&self.inner.store, &self.item);
        // Simkl and AniList needn't wait for the server.
        if watched {
            self.inner.offer_rating(&self.item);
            next_season::finished(&self.inner, &self.item, self.is_again());
            kuragari_core::tracking::on_finished(&self.inner, self.item.clone());
        } else {
            elsewhere::stopped_here(&self.inner, &self.item);
        }
        cut_short::closed(&self.inner.store, &mut self.state().cut_short);
        let playback = self.clone();
        let sent = self.rt.spawn(async move {
            let _reporting = reporting;
            let before = sending.as_ref().map(|(sending, ..)| sending.abort_handle());
            let since = std::time::Instant::now();
            let told = async {
                if let Some((mut sending, wait, starting)) = sending
                    && tokio::time::timeout(wait, &mut sending).await.is_err()
                    && !starting
                {
                    // Stale by now, and it mustn't arrive after this one.
                    sending.abort();
                    playback.client.reach().gave_up(since, std::time::Instant::now());
                }
                playback.send_stopped(position, duration, watched, kept || streamed).await
            };
            tokio::select! {
                told = told => told,
                () = playback.server_is_gone(kept), if kept || streamed => {
                    // Nor after a mark made by hand, which waits for this. A start
                    // that arrived all the same Jellyfin ends by itself.
                    if let Some(before) = before {
                        before.abort();
                    }
                    // Or the mark would wait as long again.
                    playback.client.reach().gave_up(since, std::time::Instant::now());
                    Err(Error::Failed { message: "The progress is sent once the server is back.".into(), offline: true, again: None })
                }
            }
        });
        let sent = sent.await.unwrap_or_else(|e| {
            log::error!("a request ended early: {e}");
            Err(Error::failed("Couldn't save your progress on the server."))
        });
        // It is sent later, then.
        let waits = matches!(&sent, Err(Error::SignedOut | Error::Failed { offline: true, .. }));
        if kept || streamed {
            let ticks = secs_to_ticks(position);
            self.inner.stop_reported(&self.item.id, self.account.as_ref(), ticks, watched, sent.is_ok());
        }
        if watched {
            self.inner.finished_watching(&self.item);
        }
        self.is_over(watched);
        if kept || streamed && waits { Ok(watched) } else { sent.map(|()| watched) }
    }
}

impl Inner {
    /// The pictures for the timeline of `item`. `downloaded`: its file plays.
    fn previews_of(&self, item: &Item, start: &PlaybackStart, downloaded: bool) -> Option<Previews> {
        let can_make = stills::CAN_MAKE && (downloaded || self.may_make_of_stream());
        Previews::choose(item, start, downloaded, can_make)
    }

    /// Whether pictures may be made of a stream: they take a few MB each, too
    /// much for cellular.
    fn may_make_of_stream(&self) -> bool {
        self.connection().may_start(true)
    }

    /// Whether something is open in the player.
    pub(crate) fn plays(&self) -> bool {
        let last = self.playing.lock().unwrap_or_else(|e| e.into_inner()).upgrade();
        last.is_some_and(|p| !p.state().stopped)
    }
}

impl Playback {
    /// The player's settings as they apply to its library.
    fn settings(&self) -> PlayerSettings {
        self.inner.player_settings().for_library(self.library.as_deref())
    }

    /// The id for what belongs to the file that plays, not to the title.
    fn file(&self) -> &str {
        versions::file_id(&self.item, &self.start.media_source_id)
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `tracks` with what the server knows of their files. One taken out of
    /// the video counts as inside it.
    fn known(&self, tracks: &[PlayerTrack]) -> Vec<tracks::Track> {
        // Both list the subtitles inside the video in its order.
        let mine: Vec<i64> = tracks.iter().filter(|t| !t.audio && t.file.is_none()).map(|t| t.id).collect();
        let theirs = self.start.media_source.media_streams.iter().filter(|s| s.kind == StreamKind::Subtitle && !s.is_external);
        let theirs: Vec<bool> = theirs.map(|s| s.is_default).collect();
        let is_default = |t: &PlayerTrack| mine.len() == theirs.len() && mine.iter().position(|id| !t.audio && *id == t.id).is_some_and(|at| theirs[at]);
        let known = |t: &PlayerTrack| {
            let file = self.start.external_subtitles.iter().find(|s| Some(s.index) == t.file);
            let inside = file.filter(|f| f.inside_video);
            let own = self.kept_audio().filter(|_| t.audio && t.file.is_none());
            let beside = self.start.more_audio.iter().find(|a| t.audio && Some(a.index) == t.file);
            tracks::Track {
                id: t.id,
                index: own.map(|s| s.index).or(t.file),
                kind: if t.audio { "audio" } else { "sub" }.into(),
                lang: own.and_then(|s| s.language.clone()).or_else(|| t.language.clone()),
                title: own
                    .and_then(|s| s.title.clone())
                    .or_else(|| inside.map(|f| f.title.clone()))
                    .or_else(|| beside.map(|a| a.title.clone()))
                    .or_else(|| t.title.clone())
                    .filter(|t| !t.is_empty()),
                external: t.file.is_some() && inside.is_none() && beside.is_none(),
                forced: t.forced || file.is_some_and(|f| f.is_forced),
                default: file.map_or_else(|| is_default(t), |f| f.is_default),
                selected: t.selected,
                ..tracks::Track::default()
            }
        };
        tracks.iter().map(known).collect()
    }

    /// The one track in the video of a download with audio files: the
    /// conversion doesn't say what it is.
    fn kept_audio(&self) -> Option<&MediaStream> {
        let own = self.start.media_source.default_audio_stream_index;
        self.start.audio_streams().find(|s| Some(s.index) == own && !self.start.more_audio.is_empty())
    }

    /// The show's or film's poster. The one saved with a download shows
    /// without the server.
    fn poster(&self) -> Option<String> {
        self.inner.poster_file(&self.item.id).or_else(|| self.served_poster())
    }

    fn served_poster(&self) -> Option<String> {
        let (id, tag) = match self.item.kind {
            ItemKind::Episode => (self.item.series_id.as_deref()?, self.item.series_primary_image_tag.as_deref()?),
            _ => (self.item.id.as_str(), self.item.image_tag(ImageType::Primary)?),
        };
        Some(self.client.image_url(id, ImageType::Primary, Some(POSTER_W), Some(tag)))
    }

    /// Has image `n` made. `None` once playback is over.
    fn make(&self, previews: &Previews, n: u32) -> Option<tokio::sync::oneshot::Receiver<Option<Vec<u8>>>> {
        let (tell, told) = tokio::sync::oneshot::channel();
        // As `stop` locks them.
        let state = self.state();
        if state.stopped {
            return None;
        }
        // It may be on cellular by now.
        if self.saved.is_none() && !self.inner.may_make_of_stream() {
            return None;
        }
        let mut maker = self.maker.lock().unwrap_or_else(|e| e.into_inner());
        let Previews { info, .. } = previews;
        let maker = maker.get_or_insert_with(|| stills::maker(self.start.stream_url.clone(), info.width, info.height));
        maker.at(previews.second_of(n), move |still| {
            // Nobody may wait for it any more.
            let _ = tell.send(still.map(|s| s.bmp()));
        });
        Some(told)
    }

    /// The one before can't be opened at its end any more.
    fn plays_now(self: &Arc<Self>) {
        let mut playing = self.inner.playing.lock().unwrap_or_else(|e| e.into_inner());
        let before = std::mem::replace(&mut *playing, Arc::downgrade(self)).upgrade();
        if let Some(before) = before.filter(|b| b.state().over) {
            before.close_file();
        }
    }

    /// Everybody has heard of the end. What was watched to its end stays until
    /// something else plays or the player is closed: it can offer the credits
    /// that were skipped.
    fn is_over(self: &Arc<Self>, watched: bool) {
        let playing = self.inner.playing.lock().unwrap_or_else(|e| e.into_inner());
        self.state().over = true;
        if watched && std::ptr::eq(playing.as_ptr(), Arc::as_ptr(self)) {
            self.maker.lock().unwrap_or_else(|e| e.into_inner()).take();
            let mut in_play = self.in_play.lock().unwrap_or_else(|e| e.into_inner());
            *in_play = in_play.take().map(InPlay::ended);
        } else {
            self.close_file();
        }
    }

    /// The player is done with the file.
    fn close_file(&self) {
        self.maker.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.in_play.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    /// A download's paths as addresses.
    fn address(&self, at: &str) -> String {
        if self.saved.is_none() {
            return at.to_owned();
        }
        file_url(Path::new(at)).unwrap_or_else(|| at.to_owned())
    }

    /// Keeps the position with the download of this, if there is one.
    fn note(&self, position: f64, watched: bool) {
        if self.inner.owns_download(&self.item.id, self.account.as_ref()) {
            self.inner.note_watched(&self.item.id, secs_to_ticks(position), watched, self.saved.is_some());
        }
    }

    /// Whether the download that plays keeps the progress. Another account's
    /// doesn't: that one would seem to have watched it.
    fn is_kept(&self) -> bool {
        self.saved.is_some() && self.inner.owns_download(&self.item.id, self.account.as_ref())
    }

    pub(crate) fn length(&self, duration: f64) -> f64 {
        playing_length(&self.start, &self.item, duration, false)
    }

    /// Whether it counts as watched at `position`.
    fn is_past(&self, state: &State, position: f64, duration: f64) -> bool {
        past_mark(self.inner.player_settings().watched_rule(), state.placed.known(), position, self.length(duration))
    }

    fn progress(&self, position: f64, paused: bool, audio: Option<i32>, subtitle: Option<i32>) -> PlaybackProgress {
        let audio = audio.or(self.start.media_source.default_audio_stream_index);
        self.start.progress_with_tracks(position, paused, audio, subtitle)
    }

    /// Sends reports until there is none left, in the order they were made.
    async fn send_reports(self: Arc<Self>) {
        loop {
            let (progress, first) = {
                let mut state = self.state();
                let Some(progress) = state.next.take() else {
                    state.sending = None;
                    return;
                };
                (progress, state.starting)
            };
            let sent = match self.may_report(progress.position_ticks).await {
                Ok(true) if first => self.client.report_start(&progress).await,
                Ok(true) => self.client.report_progress(&progress).await,
                Ok(false) => {
                    self.state().starting = false;
                    continue;
                }
                Err(e) => Err(e),
            };
            match sent {
                Ok(()) if self.is_kept() => self.inner.note_reported(&self.item.id, progress.position_ticks),
                Ok(()) => {}
                Err(e) => log::info!("playback report: {e}"),
            }
            self.state().starting = false;
        }
    }

    /// Whether the server may hear that it plays at `ticks`: not while another
    /// device got further than this download since it was last online.
    async fn may_report(&self, ticks: i64) -> jellyfin::Result<bool> {
        Ok(!self.is_kept() || self.inner.may_report(&self.client, self.account.as_ref(), &self.item.id, ticks).await?)
    }

    /// Returns once telling the server of the end is only waiting. A stream
    /// (not `kept`) is tried until the server is known to be away.
    async fn server_is_gone(&self, kept: bool) {
        let since = tokio::time::Instant::now();
        loop {
            tokio::time::sleep(GONE_LOOK).await;
            let waited = since.elapsed();
            let is_away = waited >= AWAY_WAIT && !self.inner.server_may_answer();
            if is_away || kept && waited >= GONE_WAIT && self.client.is_gone() {
                return;
            }
        }
    }

    /// `kept`: what fails for now is sent later, which `offline` says.
    async fn send_stopped(&self, position: f64, duration: f64, watched: bool, kept: bool) -> Result<()> {
        let length = self.length(duration);
        // Watched: the full length, so the server marks it played, also when
        // the credits start before the server's own mark.
        let told = if watched { length.max(position) } else { reported_position(&self.item, position, length) };
        let progress = self.progress(told, false, None, None);
        // What a download has isn't lost, so nobody waits for the server.
        let tries = if self.is_kept() { 1 } else { STOP_TRIES };
        let mut tried = 0;
        loop {
            tried += 1;
            let may = if watched { Ok(true) } else { self.may_report(secs_to_ticks(position)).await };
            let sent = match may {
                Ok(true) => self.client.report_stopped(&progress).await,
                Ok(false) => {
                    return Err(Error::Failed { message: "The place is compared with the server's later.".into(), offline: true, again: None });
                }
                Err(e) => Err(e),
            };
            match sent {
                Ok(()) => break,
                Err(e) if e.is_transient() && tried < tries => {
                    tokio::time::sleep(Duration::from_secs(1 << tried)).await;
                }
                Err(jellyfin::Error::NotSignedIn) => return Err(Error::SignedOut),
                Err(jellyfin::Error::Unauthorized) => {
                    self.inner.expired(&self.client).await;
                    return Err(Error::SignedOut);
                }
                Err(e) => {
                    return Err(Error::Failed {
                        message: format!("Couldn't save your progress on the server: {}", sentence(&e)),
                        offline: e.is_transient(),
                        again: None,
                    });
                }
            }
        }
        // The report was held back: the real resume point goes separately.
        if !watched
            && told < position
            && let Err(e) = send_resume_point(&self.client, self.file(), secs_to_ticks(position)).await
        {
            log::info!("the resume point is a little early: {e}");
            if kept {
                return Err(Error::Failed { message: "The resume point is sent later.".into(), offline: true, again: None });
            }
        }
        if self.is_kept() && is_gone(&self.client, &self.item.id).await {
            return Err(Error::failed("The progress is sent once the title is found again."));
        }
        Ok(())
    }
}
