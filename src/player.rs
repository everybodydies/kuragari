//! Playback: mpv setup, the video surface, player controls, track menus,
//! intro / credits skipping, the up-next countdown and reporting progress
//! to Jellyfin.
//!
//! mpv is only touched on the UI thread, except to change the speed little by
//! little ([`glide_to`]). Progress reports go to the server from the tokio
//! runtime. Settings come from [`crate::prefs`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use std::collections::{BTreeMap, HashSet};

use jellyfin::{
    Item, ItemKind, MediaSegment, PlaybackStart, SegmentKind, secs_to_ticks, ticks_to_secs,
};
use libmpv2::Mpv;
use libmpv2::events::Event;
use slint::ComponentHandle;

use crate::app::{AppRef, Route, model};
use crate::now_playing::{self, Command, NowPlaying};
use crate::play_options;
use crate::prefs::{self, Prefs};
use crate::video::VideoRenderer;
use crate::{AppState, AppWindow, Chapter, PlayOpts, Track};

mod frame;
mod jump;
mod landing;
mod messages;
mod parts;
mod playback;
mod poll;
mod rebuffer;
mod segments;
mod stream_audio;
mod subtitle_files;
mod tracks;
mod trickplay;
mod up_next;
mod watch;

pub(crate) use kuragari_core::play::{has_file, resume_position};
pub(crate) use messages::*;
pub(crate) use parts::*;
pub(crate) use playback::*;
pub(crate) use poll::*;
pub(crate) use segments::*;
pub(crate) use up_next::*;

use kuragari_core::cut_short::{self, CutShort};
use kuragari_core::marks::{self, Mark, SeasonMarks, ShowMarks, clock, marks_of};
use kuragari_core::next_season;
use kuragari_core::marking::is_special;
use kuragari_core::play::{READS_BEFORE, neighbours, reads_before, settle_stream, stream_options};
use kuragari_core::progress::eof_is_end;
use kuragari_core::skipping::Skipping;
use kuragari_core::skips::{ShowSkips, show_skips};
use kuragari_core::tracks::TrackChoice;
use kuragari_core::trickplay::{Origin, Previews};
pub(crate) use tracks::{audio_to_keep, show_hud_low};
use landing::Landing;
pub(crate) use jump::{group_jumps, ordered as ordered_jump};
use jump::How;
use rebuffer::Rebuffer;
use tracks::*;
use trickplay::*;

/// The speed while Space or the mouse button is held.
const HOLD_SPEED: f64 = 2.0;
const VOLUME_KEY: &str = "player.volume";
/// The last saved volume that wasn't 0, for unmuting.
const HEARD_VOLUME_KEY: &str = "player.volume-before-mute";

/// The item being played.
struct Session {
    item: Item,
    start: PlaybackStart,
    started: bool,
    last_report: Instant,
    /// See [`cut_short::follow`](kuragari_core::cut_short::follow).
    cut_short: Option<i64>,
    paused: bool,
    position: f64,
    duration: f64,
    /// Intro / credits markers, from the server and by chapter names (empty
    /// if none), and what became of them.
    skipping: Skipping,
    /// They aren't known yet: see [`Session::settle_segments`].
    segments_loading: bool,
    /// The server's answer, and the file's chapters once it has loaded.
    marked: Option<Vec<MediaSegment>>,
    file_chapters: Option<Vec<jellyfin::Chapter>>,
    /// The show's own skip choices, from its page.
    show_skips: ShowSkips,
    /// What someone set for this season themselves.
    season_marks: SeasonMarks,
    /// The parts that move which were jumped over, and from where.
    jumped: Vec<(SegmentKind, f64)>,
    /// Someone pressed pause (see [`pause_cancels`]); a Watch Together
    /// group also pauses to wait for its members, which doesn't count.
    paused_by_hand: bool,
    /// It hasn't played since it opened or was last moved: Play starts right
    /// there, without "Rewind when resuming".
    starts_here: bool,
    /// The episodes after this one, once looked up.
    following: Vec<Item>,
    /// The episode before this one, once looked up.
    previous: Option<Item>,
    /// Playing a downloaded file (progress is also kept for offline sync).
    local: bool,
    /// mpv sent `StartFile` for this session's file. Events before that
    /// (an `EndFile` or `FileLoaded` still queued from the previous file)
    /// belong to another file and are ignored.
    file_started: bool,
    /// mpv's ids of the subtitle files that Jellyfin calls forced. A subtitle
    /// file has no forced flag of its own for mpv to read, and only newer
    /// versions of mpv than we support can be told.
    forced_files: Vec<i64>,
    /// The server's index of the audio track playing, for its reports.
    audio: Option<i32>,
    /// Someone picked subtitles or turned them off, so they no longer go by
    /// the audio.
    subtitles_picked: bool,
    /// Someone picked another audio track.
    audio_picked: bool,
    /// Another audio track of a converted video is on its way.
    switching: Option<Switching>,
    /// How much to load when playback runs dry.
    rebuffer: Rebuffer,
    /// An exact seek that mpv may not have carried out yet.
    landing: Option<Landing>,
    /// Where a held skip key is heading, for the exact seek once it is let go.
    held_skip: Option<f64>,
}

/// See [`stream_audio`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Switching {
    /// The server was asked for the video with this track (its number).
    Asked(i32),
    /// That is loading. `subtitles`: the file that was shown (its number),
    /// `Some(None)` for off, `None` when they hadn't been chosen yet. `then`:
    /// yet another was picked meanwhile.
    Loads { subtitles: Option<Option<i32>>, then: Option<i32> },
}

impl Session {
    /// A progress report at `position` with the audio track in use.
    fn report(&self, position: f64, paused: bool) -> jellyfin::PlaybackProgress {
        let audio = self.audio.or(self.start.media_source.default_audio_stream_index);
        self.start.progress_with_tracks(position, paused, audio, None)
    }

    fn next(&self) -> Option<&Item> {
        self.following.first()
    }

    /// The next episode that can play: offline, one whose download is still
    /// there.
    fn next_there(&self, offline: bool) -> Option<&Item> {
        self.following.iter().find(|e| !offline || crate::downloads::is_there(&e.id))
    }

    /// The markers, `None` while they are still on their way.
    fn known_segments(&self) -> Option<&[MediaSegment]> {
        (!self.segments_loading).then_some(self.skipping.parts())
    }
}

/// Trickplay thumbnails of the item in the player: the chosen set, and
/// the tile images loaded so far.
struct Trickplay {
    item_id: String,
    previews: Previews,
    /// Makes them, when they come from the video.
    maker: Option<trickplay::Making>,
    generation: u64,
    tiles: TileCache<slint::Image>,
    loading: HashSet<u32>,
    /// The frame the seek-bar hover asked for last: (tile, x, y).
    want: Option<(u32, u32, u32)>,
}

/// A small least-recently-used cache of trickplay tiles by index.
struct TileCache<T> {
    cap: usize,
    /// Most recently used last.
    entries: Vec<(u32, T)>,
}

impl<T> TileCache<T> {
    fn new(cap: usize) -> Self {
        Self { cap: cap.max(1), entries: Vec::new() }
    }

    /// The tile, now marked as the most recently used.
    fn get(&mut self, tile: u32) -> Option<&T> {
        let i = self.entries.iter().position(|(t, _)| *t == tile)?;
        let entry = self.entries.remove(i);
        self.entries.push(entry);
        self.entries.last().map(|(_, v)| v)
    }

    fn contains(&self, tile: u32) -> bool {
        self.entries.iter().any(|(t, _)| *t == tile)
    }

    /// Adds (or replaces) a tile, dropping the least recently used one
    /// when full.
    fn insert(&mut self, tile: u32, value: T) {
        self.entries.retain(|(t, _)| *t != tile);
        if self.entries.len() >= self.cap {
            self.entries.remove(0);
        }
        self.entries.push((tile, value));
    }
}

/// When an up-next card is up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CardAt {
    /// Over the credits: its countdown (or "Play now") ends the episode as
    /// watched, and dismissing it lets the credits play.
    Credits,
    /// Over the last seconds: the end of the episode is the end of its
    /// countdown, and dismissing it stops there instead.
    Ending,
    /// The episode has ended.
    Ended,
}

/// The up-next countdown card.
struct UpNext {
    next_id: String,
    seconds_left: u32,
    at: CardAt,
    /// Counts down; dropped once pausing stopped it. None over the last
    /// seconds, which count down by themselves.
    timer: Option<slint::Timer>,
    /// The credits that were skipped to get here: "Watch credits".
    skipped: Option<SkippedEnd>,
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    static UP_NEXT: RefCell<Option<UpNext>> = const { RefCell::new(None) };
    /// Bumped by every play / stop, so late responses for an older request
    /// are ignored.
    static PLAY_GEN: Cell<u64> = const { Cell::new(0) };
    /// The `PLAY_GEN` that [`pause_to_leave`] last paused: a video that still loads
    /// starts paused.
    static LEFT: Cell<u64> = const { Cell::new(u64::MAX) };
    /// Send a progress report on the next poll (after a seek).
    static FORCE_REPORT: Cell<bool> = const { Cell::new(false) };
    /// The speed picked last, which a group doesn't change, for "Keep the
    /// playback speed".
    static KEPT_SPEED: Cell<f32> = const { Cell::new(1.0) };
    /// The library of the item played last, whose track languages mpv has.
    static LIBRARY: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The tracks picked for that item's show. mpv has the language of the audio.
    static PICKED: RefCell<Option<TrackChoice>> = const { RefCell::new(None) };
    /// What mpv had before the options for those two, to put back.
    static REPLACED: RefCell<Vec<(&'static str, String)>> = const { RefCell::new(Vec::new()) };
    static MPV: RefCell<Option<&'static Mpv>> = const { RefCell::new(None) };
    /// What the last play asked for, so "Try again" can repeat it: the id,
    /// where to start, and whether the server was asked to transcode.
    static LAST_PLAY: RefCell<Option<(String, Start, bool)>> = const { RefCell::new(None) };
    /// The player moved on to another item by itself or from its own
    /// controls (autoplay, next / previous) since it was opened from a page.
    static MOVED_ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The episode or movie that just played to its end, so the trackers'
    /// confirmation can show on the up-next card.
    static LAST_ENDED: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Trickplay frames of the item in the player.
    static TRICKPLAY: RefCell<Option<Trickplay>> = const { RefCell::new(None) };
    /// Closed once the last report is over.
    static REPORTED: RefCell<Reported> = RefCell::new(tokio::sync::watch::channel(()).1);
    /// The last report sent to Jellyfin (start, progress or stopped), so the
    /// next one waits for it: see [`send_report`].
    static LAST_REPORT: RefCell<Option<(tokio::task::JoinHandle<()>, Report)>> = const { RefCell::new(None) };
    /// A volume not yet saved, and the timer that saves it.
    static VOLUME_PENDING: Cell<Option<f32>> = const { Cell::new(None) };
    static VOLUME_TIMER: slint::Timer = slint::Timer::default();
}

fn bump_gen() -> u64 {
    PLAY_GEN.with(|g| {
        g.set(g.get() + 1);
        g.get()
    })
}

fn is_current_gen(generation: u64) -> bool {
    PLAY_GEN.with(|g| g.get() == generation)
}

pub(crate) fn mpv() -> Option<&'static Mpv> {
    MPV.with(|m| *m.borrow())
}

/// Ours, whatever Settings says. The user's own mpv lines can change them.
const BASE_OPTIONS: &[(&str, &str)] = &[
    ("cache", "yes"),
    ("user-agent", concat!("kuragari/", env!("CARGO_PKG_VERSION"))),
    // mpv times the picture by how much sound is still to be played. Its
    // workaround for old PulseAudio bugs, on by default, reads that in steps
    // of a whole block of sound on PipeWire. We show frames when they are due
    // and never early (`video-timing-offset` in `create_mpv`), so there the
    // picture fell behind until a frame was dropped, every few seconds.
    #[cfg(all(unix, not(target_os = "macos")))]
    ("pulse-latency-hacks", "no"),
];

/// The options that keep the access token in stream addresses private. The
/// user's own mpv lines can change them.
fn private_options() -> Vec<(&'static str, String)> {
    let mut options = vec![
        // mpv names its sound stream after this, by default from the file's
        // title or else its address. Volume mixers show the name.
        ("title", "Kuragari".to_string()),
        ("audio-client-name", "Kuragari".to_string()),
        // mpv accepts any certificate unless told to check.
        ("tls-verify", "yes".to_string()),
    ];
    // FFmpeg before 8 built with OpenSSL (or any with Mbed TLS) trusts no one
    // unless it is given the system's list, and then every https stream would
    // fail. Windows has no such file.
    let macos = || Some(std::path::PathBuf::from("/etc/ssl/cert.pem")).filter(|f| cfg!(target_os = "macos") && f.exists());
    if let Some(file) = openssl_probe::probe().cert_file.or_else(macos) {
        options.push(("tls-ca-file", file.display().to_string()));
    }
    options
}

pub fn create_mpv(p: &Prefs) -> Result<&'static Mpv, libmpv2::Error> {
    // mpv lives for the whole program, so it is leaked to get a 'static
    // reference that the render context can borrow.
    let mpv = Mpv::with_initializer(|init| {
        init.set_option("vo", "libmpv")?;
        init.set_option("idle", "yes")?;
        init.set_option("keep-open", "no")?;
        // Don't let mpv_render_context_render block the UI thread until the
        // frame's display time.
        init.set_option("video-timing-offset", 0.0)?;
        init.set_option("input-default-bindings", "no")?;
        init.set_option("osc", "no")?;
        for (name, value) in BASE_OPTIONS {
            // An mpv built without PulseAudio doesn't have its option.
            if let Err(e) = init.set_option(name, *value) {
                log::warn!("mpv option {name}={value}: {e}");
            }
        }
        // Before the user's lines, so `tls-verify=no` there still works.
        for (name, value) in private_options() {
            init.set_option(name, value.as_str())?;
        }
        // Settings, then the user's own mpv lines. An option this mpv
        // doesn't know (older versions) is logged and skipped.
        for (name, value) in prefs::mpv_options(p) {
            if let Err(e) = init.set_option(name, value.as_str()) {
                log::warn!("mpv option {name}={value}: {e}");
            }
        }
        for (name, value) in prefs::custom_options_list(&p.mpv_options) {
            if let Err(e) = init.set_option(&name, value.as_str()) {
                log::warn!("mpv option {name}={value}: {e}");
            }
        }
        // Extra mpv options for testing, e.g.
        //   KURAGARI_MPV_OPTS="profile=fast hwdec=no"
        if let Ok(extra) = std::env::var("KURAGARI_MPV_OPTS") {
            for pair in extra.split_whitespace() {
                match pair.split_once('=') {
                    Some((name, value)) => {
                        // Skipped like a bad Settings line, so a typo doesn't
                        // stop the app from starting.
                        if let Err(e) = init.set_option(name, value) {
                            log::warn!("KURAGARI_MPV_OPTS {name}={value}: {e}");
                        }
                    }
                    None => log::warn!("ignoring mpv option without '=': {pair}"),
                }
            }
        }
        // Set last so nothing above turns it back on: when a stream fails to
        // open, mpv's ytdl hook would hand the URL (which carries the access
        // token) to yt-dlp on its command line.
        init.set_option("ytdl", "no")?;
        Ok(())
    })?;
    // Again after initializing: `config=yes` in the options loads an
    // mpv.conf then, which could turn it back on.
    mpv.set_property("ytdl", false)?;
    Ok(Box::leak(Box::new(mpv)))
}

/// Turns mpv's ytdl hook off again after options were applied (a `profile=`
/// or `include=` line can set it). See [`create_mpv`].
fn keep_ytdl_off(mpv: &Mpv) {
    if let Err(e) = mpv.set_property("ytdl", false) {
        log::warn!("couldn't keep mpv's ytdl hook off: {e}");
    }
}

/// Sets a property where a refusal changes nothing the user has to know
/// about, such as a track picked just as the file ends.
pub(crate) fn try_set(mpv: &Mpv, name: &str, value: impl libmpv2::SetData) {
    if let Err(e) = mpv.set_property(name, value) {
        log::debug!("mpv didn't set {name}: {e}");
    }
}

/// The group pauses or plays. Waits for mpv, as in [`ordered_jump`].
pub(crate) fn pause_for_group(mpv: &Mpv, pause: bool) {
    watch::forget_step();
    try_set(mpv, "pause", pause);
}

/// Another app or the browser opens: the episode waits for the user to come back
/// and play on. A Watch Together group isn't stopped for one of them.
pub(crate) fn pause_to_leave(w: &AppWindow) {
    if crate::syncplay::in_group() {
        return;
    }
    if !w.get_paused() {
        pause_cancels(w);
    }
    LEFT.set(PLAY_GEN.get());
    if let Some(mpv) = mpv().filter(|_| playing_item().is_some()) {
        watch::send(mpv, &["set", "pause", "yes"]);
    }
}

/// Like [`try_set`], for a command.
pub(crate) fn try_command(mpv: &Mpv, name: &str, args: &[&str]) {
    if let Err(e) = mpv.command(name, args) {
        log::debug!("mpv didn't {name}: {e}");
    }
}

fn set_option(mpv: &Mpv, name: &str, value: &str) {
    if let Err(e) = mpv.set_property(name, value) {
        log::warn!("mpv option {name}={value}: {e}");
    }
}

/// Options the player sets while it runs, to what was picked in it. A user's
/// line for one only counts until then, so there is nothing to put back.
const SET_BY_PLAYER: [&str; 13] = [
    "aid", "audio-delay", "audio-device", "glsl-shaders", "mute", "panscan", "pause", "sid", "speed", "start", "sub-delay", "video-zoom", "volume",
];

/// Gives an option the value it has without the user's line for it: the one
/// from Settings, ours, or mpv's default. What a `profile=` or `include=`
/// line set stays until Kuragari starts again.
fn put_back(mpv: &Mpv, name: &str, settings: &BTreeMap<&'static str, String>) {
    // ytdl never goes back on: see `create_mpv`.
    if name == "ytdl" || SET_BY_PLAYER.contains(&name) {
        return;
    }
    let ours = || BASE_OPTIONS.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string());
    let value = settings.get(name).cloned().or_else(ours).or_else(|| mpv.get_property::<String>(&format!("option-info/{name}/default-value")).ok());
    match value {
        // An empty list, such as no filters.
        Some(v) if v == "[]" => set_option(mpv, name, ""),
        Some(v) => set_option(mpv, name, &v),
        None => log::debug!("mpv has no default for {name}"),
    }
}

/// Applies changed settings to mpv right away (subtitle style shows on the
/// playing video). `custom`: also apply the "mpv options" lines.
pub fn apply_prefs(w: &AppWindow, old: &Prefs, new: &Prefs, custom: bool) {
    let Some(mpv) = mpv() else { return };
    // The settings below are those for everything.
    drop_library_options(mpv);
    let before = prefs::mpv_options(old);
    let after = prefs::mpv_options(new);
    // mpv decides on passthrough when it opens the track, so the track is
    // closed meanwhile; the audio filter couldn't work on undecoded sound.
    let reopen = (before.get("audio-spdif") != after.get("audio-spdif"))
        .then(|| mpv.get_property::<String>("aid").ok())
        .flatten()
        .filter(|aid| aid.parse::<i64>().is_ok());
    if reopen.is_some() {
        set_option(mpv, "aid", "no");
    }
    for (name, value) in &after {
        if before.get(name) != Some(value) {
            set_option(mpv, name, value);
        }
    }
    if let Some(aid) = reopen {
        set_option(mpv, "aid", &aid);
        rebuffer::reloading(mpv);
    }
    if custom {
        // A line that was removed must not stay in force.
        let lines = prefs::custom_options_list(&new.mpv_options);
        for (name, _) in prefs::custom_options_list(&old.mpv_options) {
            if !lines.iter().any(|(kept, _)| *kept == name) {
                put_back(mpv, &name, &after);
            }
        }
        for (name, value) in private_options() {
            set_option(mpv, name, &value);
        }
        for (name, value) in lines {
            // See `create_mpv`: stream URLs must never reach yt-dlp.
            if name == "ytdl" {
                log::warn!("mpv option ytdl is set by Kuragari and can't be changed");
                continue;
            }
            set_option(mpv, &name, &value);
        }
        rebuffer::options_applied(new);
        keep_ytdl_off(mpv);
    }
    set_library_options(mpv, new);
    let library = LIBRARY.with(|l| l.borrow().clone());
    let mode = |p: &Prefs| p.for_library(library.as_deref()).sub_mode;
    let (old_mode, new_mode) = (mode(old), mode(new));
    // Subtitles switched off (or back on) while something plays.
    if old_mode != new_mode && (old_mode == 2 || new_mode == 2) {
        set_option(mpv, "sid", if new_mode == 2 { "no" } else { "auto" });
        if new_mode == 2 {
            // Also for the files that are still on their way.
            subtitle_files::picked();
        }
        refresh_tracks(w, mpv);
    }
    let st = w.global::<AppState>();
    let max = new.max_volume as f32;
    if st.get_volume() > max {
        try_set(mpv, "volume", max as f64);
        st.set_volume(max);
    }
}

/// Gives mpv the track languages of the library `item` is in, and that of the
/// audio picked for its show, for the file about to load, and returns the
/// settings as they apply to it.
fn use_library_of(app: &AppRef, mpv: &Mpv, item: &Item) -> Prefs {
    let p = prefs::get();
    let library = if p.library_langs.is_empty() { None } else { crate::item_library::known(app, item) };
    let applied = p.for_library(library.as_deref());
    drop_library_options(mpv);
    LIBRARY.with(|l| *l.borrow_mut() = library);
    PICKED.set(tracks::choice_for(app, item));
    set_library_options(mpv, &p);
    applied
}

/// Sets what the current library sets itself, and puts the language of the
/// audio picked for the show first. Keeps the values that replaces for
/// [`drop_library_options`].
fn set_library_options(mpv: &Mpv, p: &Prefs) {
    let library = LIBRARY.with(|l| l.borrow().clone());
    for (name, value) in prefs::library_options(p, library.as_deref()) {
        replace_option(mpv, name, |_| Some(value));
    }
    if p.remember_tracks {
        PICKED.with_borrow(|picked| {
            if let Some(picked) = picked {
                replace_option(mpv, "alang", |langs| picked.audio_languages(langs));
            }
        });
    }
}

/// Sets `name` to what `new` makes of its value, until
/// [`drop_library_options`].
fn replace_option(mpv: &Mpv, name: &'static str, new: impl FnOnce(&str) -> Option<String>) {
    match mpv.get_property::<String>(name) {
        Ok(was) => {
            if let Some(value) = new(&was) {
                REPLACED.with(|r| r.borrow_mut().push((name, was)));
                set_option(mpv, name, &value);
            }
        }
        // Couldn't be put back afterwards.
        Err(e) => log::warn!("mpv option {name} couldn't be read, so it stays as it is: {e}"),
    }
}

/// Puts back the options replaced for the current library or show. They are
/// mpv's own values, so custom mpv lines and profiles come back as they were.
fn drop_library_options(mpv: &Mpv) {
    // One can have been replaced twice.
    for (name, shared) in REPLACED.with(|r| r.take()).into_iter().rev() {
        set_option(mpv, name, &shared);
    }
}

/// How often [`glide_to`] changes the speed, and how long 1x to 2x takes. In
/// steps of 20 ms, videos with 60 frames a second still dropped some.
const GLIDE_TICK: Duration = Duration::from_millis(5);
const GLIDE_TIME: Duration = Duration::from_millis(400);

/// How long the picture still has to catch up after that.
const GLIDE_SETTLES: Duration = Duration::from_millis(300);

/// How many seconds it may be behind meanwhile. More, and the computer is too
/// slow to show every frame: the longer mpv has to, the further it leaps after.
const GLIDE_BEHIND: f64 = 0.15;

struct SpeedChanges {
    /// How many there were: a glide stops when there was another one.
    count: u64,
    /// mpv's `framedrop`, to put back after the glide.
    framedrop: Option<String>,
}

static SPEED: Mutex<SpeedChanges> = Mutex::new(SpeedChanges { count: 0, framedrop: None });

impl SpeedChanges {
    fn settled(&mut self, mpv: &Mpv) {
        if let Some(framedrop) = self.framedrop.take() {
            try_set(mpv, "framedrop", framedrop);
        }
    }
}

fn speed_changes() -> MutexGuard<'static, SpeedChanges> {
    SPEED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Plays at `speed` at once, also when the speed was still changing.
pub(crate) fn set_speed(mpv: &Mpv, speed: f64) {
    let mut changes = speed_changes();
    changes.count += 1;
    changes.settled(mpv);
    try_set(mpv, "speed", speed);
}

/// Goes to `speed` in small steps. Slowed down in one go, the picture is up to
/// 0.3 s behind the sound that was already on its way, and mpv drops frames to
/// catch up. With small steps it is 0.1 s, and mpv shows them all a little
/// faster instead, if the computer can. Sped up, the picture is ahead and waits
/// for the sound, which small steps make shorter. On a thread of its own, as
/// drawing would hold up the steps.
fn glide_to(mpv: &'static Mpv, speed: f64) {
    let from = mpv.get_property::<f64>("speed").unwrap_or(speed);
    let mut changes = speed_changes();
    changes.count += 1;
    if speed > from {
        changes.settled(mpv);
    } else if changes.framedrop.is_none() {
        changes.framedrop = mpv.get_property("framedrop").ok();
        try_set(mpv, "framedrop", "no");
    }
    let mine = changes.count;
    drop(changes);
    // Nothing once there was another change. Locked meanwhile, so that it
    // can't overwrite that one.
    let unless_changed = move |then: &dyn Fn(&mut SpeedChanges)| {
        let mut changes = speed_changes();
        let still = changes.count == mine;
        if still {
            then(&mut changes);
        }
        still
    };
    let is_behind = move || mpv.get_property::<f64>("avsync").is_ok_and(|by| by > GLIDE_BEHIND);
    let glide = move || {
        let start = Instant::now();
        loop {
            let now = glide_at(from, speed, start.elapsed());
            let step = |changes: &mut SpeedChanges| {
                try_set(mpv, "speed", now);
                if is_behind() {
                    changes.settled(mpv);
                }
            };
            if !unless_changed(&step) {
                return;
            }
            if now == speed {
                break;
            }
            std::thread::sleep(GLIDE_TICK);
        }
        let reached = Instant::now();
        while reached.elapsed() < GLIDE_SETTLES && !is_behind() {
            std::thread::sleep(GLIDE_TICK);
        }
        unless_changed(&|changes| changes.settled(mpv));
    };
    if std::thread::Builder::new().name("speed".into()).spawn(glide).is_err() {
        set_speed(mpv, speed);
    }
}

/// The speed `elapsed` after a glide began.
fn glide_at(from: f64, to: f64, elapsed: Duration) -> f64 {
    let way = elapsed.as_secs_f64() / GLIDE_TIME.as_secs_f64();
    if way >= (to - from).abs() { to } else { from + way.copysign(to - from) }
}

/// Back to the speed that was picked, after another one for a while.
pub(crate) fn own_speed(w: &AppWindow, mpv: &'static Mpv) {
    glide_to(mpv, w.global::<AppState>().get_speed() as f64);
}

/// Whether `id` can't start: the server is away and it isn't downloaded. Going on
/// in the player says so there.
fn waits_for_server(app: &AppRef, w: &AppWindow, id: &str) -> bool {
    w.global::<AppState>().get_offline() && app.route() != Route::Player && crate::downloads::local_playback_at(app, id).is_none()
}

pub fn init(app: &AppRef, w: &AppWindow, mpv: &'static Mpv) -> Result<(), slint::SetRenderingNotifierError> {
    MPV.with(|m| *m.borrow_mut() = Some(mpv));
    setup_video(w, mpv)?;

    let max_volume = prefs::get().max_volume as f32;
    let saved = |key| app.store.get::<f32>(key).ok().flatten();
    let volume = saved(VOLUME_KEY).unwrap_or(100.0).clamp(0.0, max_volume);
    let heard = if volume > 0.0 { volume } else { saved(HEARD_VOLUME_KEY).unwrap_or(100.0).clamp(1.0, max_volume) };
    try_set(mpv, "volume", volume as f64);
    let st = w.global::<AppState>();
    st.set_volume(volume);
    st.set_volume_before_mute(heard);
    st.set_speed(1.0);

    // --- Transport (AppWindow callbacks from step 1) ---------------------
    {
        let app = app.clone();
        w.on_toggle_pause(move || {
            if let Some(w) = app.ui.upgrade() {
                if toggle_ended(&app, &w) {
                    return;
                }
                // Not left to the next poll, which a quick pause and play
                // could slip past.
                if !w.get_paused() {
                    pause_cancels(&w);
                }
            }
            // In a Watch Together group the server pauses everyone.
            if crate::syncplay::request_toggle_pause(&app, mpv) {
                return;
            }
            if app.ui.upgrade().is_some_and(|w| play_on(&w, mpv)) {
                return;
            }
            // The way playing on goes, so that a quick second press can't
            // overtake it.
            watch::send(mpv, &["cycle", "pause"]);
        });
    }
    {
        let ui = w.as_weak();
        w.on_seek_relative(move |secs, held| {
            let from = jump::base();
            let end = watch::get().duration.filter(|d| *d > 0.0).unwrap_or(f64::MAX);
            let target = (from + f64::from(secs)).clamp(0.0, end);
            let target = ui.upgrade().map_or(target, |w| within_reach(&w, target));
            jump::to(mpv, &ui, target, if held { How::Held } else { How::Exact });
        });
    }
    let ui = w.as_weak();
    w.on_frame_step(move |forward, held| {
        if crate::syncplay::refuse_frame_step() {
            return true;
        }
        let marking = ui.upgrade().is_some_and(|w| setting_parts(&w));
        frame::step(mpv, forward, held, marking)
    });
    {
        // PageUp / PageDown: seek to the chapter's start (through the
        // normal exact seek, so a Watch Together group follows).
        let ui = w.as_weak();
        w.on_chapter_step(move |forward| {
            let Some(w) = ui.upgrade() else { return -1.0 };
            let pos = jump::base();
            let times: Vec<f64> = chapter_list(mpv).iter().map(|c| f64::from(c.time)).collect();
            let Some(i) = chapter_target(&times, pos, forward) else { return -1.0 };
            let t = times[i] as f32;
            w.invoke_seek_absolute(t, true);
            t
        });
    }
    w.on_chapter_name(move |at| {
        let chapters = chapter_list(mpv);
        let i = chapters.iter().rposition(|c| c.time <= at + 0.01).unwrap_or(0);
        match chapters.get(i) {
            Some(c) if !c.title.is_empty() => c.title.clone(),
            _ => format!("Chapter {}", i + 1).into(),
        }
    });
    let ui = w.as_weak();
    w.on_seek_absolute(move |secs, exact| {
        let target = ui.upgrade().map_or(secs.into(), |w| within_reach(&w, secs.into()));
        jump::to(mpv, &ui, target, if exact { How::Exact } else { How::Preview });
    });
    {
        let ui = w.as_weak();
        w.on_toggle_fullscreen(move || {
            if let Some(w) = ui.upgrade() {
                set_fullscreen(&w, !w.window().is_fullscreen());
            }
        });
    }

    // --- AppState player callbacks ----------------------------------------
    {
        let app = app.clone();
        st.on_play(move |id, resume| {
            if let Some(w) = app.ui.upgrade() {
                // In a Watch Together group, Play starts it for everyone.
                if crate::syncplay::request_play(&app, &w, id.to_string(), resume) {
                    return;
                }
                if waits_for_server(&app, &w, &id) {
                    // It may be back by now.
                    crate::downloads::look_again();
                    app.toast_info(format!("{}.", w.global::<AppState>().get_needs_server()));
                    return;
                }
                play(&app, &w, id.to_string(), resume);
            }
        });
    }
    {
        let app = app.clone();
        st.on_stop_playback(move || {
            if let Some(w) = app.ui.upgrade() {
                crate::syncplay::on_local_stop(&app);
                stop(&app, &w);
            }
        });
    }
    {
        let app = app.clone();
        st.on_set_audio(move |id| {
            let Some(w) = app.ui.upgrade() else { return };
            if stream_audio::pick(&app, &w, mpv, id) {
                return;
            }
            try_set(mpv, "aid", id as i64);
            subtitles_for_audio(&app, mpv);
            rebuffer::reloading(mpv);
            refresh_tracks(&w, mpv);
            remember_choice(&app, mpv, "audio");
        });
    }
    {
        let app = app.clone();
        st.on_set_subtitle(move |id| {
            if id < 0 {
                try_set(mpv, "sid", "no");
            } else {
                try_set(mpv, "sid", id as i64);
            }
            if let Some(w) = app.ui.upgrade() {
                refresh_tracks(&w, mpv);
            }
            remember_choice(&app, mpv, "sub");
        });
    }
    {
        let app = app.clone();
        st.on_cycle_audio(move || cycle_audio(&app, mpv));
    }
    {
        let app = app.clone();
        st.on_cycle_subtitle(move || cycle_subtitle(&app, mpv));
    }
    {
        let app = app.clone();
        st.on_set_volume(move |v| {
            let v = v.clamp(0.0, prefs::get().max_volume as f32);
            try_set(mpv, "volume", v as f64);
            if let Some(w) = app.ui.upgrade() {
                w.global::<AppState>().set_volume(v);
            }
            save_volume_later(&app, v);
        });
    }
    {
        let ui = w.as_weak();
        st.on_set_speed(move |v| {
            // Everyone in a Watch Together group plays at normal speed.
            if crate::syncplay::refuse_speed_change() {
                if let Some(w) = ui.upgrade() {
                    w.global::<AppState>().set_speed(1.0);
                }
                return;
            }
            let v = v.clamp(0.25, 4.0);
            KEPT_SPEED.set(v);
            glide_to(mpv, v as f64);
            if let Some(w) = ui.upgrade() {
                w.global::<AppState>().set_speed(v);
            }
        });
    }
    {
        let ui = w.as_weak();
        st.on_hold_speed(move |on| {
            if on {
                if crate::syncplay::refuse_speed_change() {
                    return false;
                }
                glide_to(mpv, HOLD_SPEED);
                return true;
            }
            // A group joined meanwhile runs the speed itself.
            if !crate::syncplay::in_group()
                && let Some(w) = ui.upgrade()
            {
                own_speed(&w, mpv);
            }
            false
        });
    }
    {
        let app = app.clone();
        init_parts(&app, w, mpv);
        st.on_set_show_skip(move |id, part, mode| {
            if let Some(w) = app.ui.upgrade() {
                choose_show_skip(&app, &w, &id, part, mode);
            }
        });
    }
    {
        let ui = w.as_weak();
        st.on_skip_segment(move || {
            if let Some(w) = ui.upgrade() {
                skip_current_segment(&w, mpv);
            }
        });
    }
    {
        let ui = w.as_weak();
        st.on_skip_cancel(move || {
            if let Some(w) = ui.upgrade() {
                cancel_skip(&w, mpv);
            }
        });
    }
    {
        let ui = w.as_weak();
        st.on_skip_go_back(move || {
            if let Some(w) = ui.upgrade() {
                go_back(&w, mpv);
            }
        });
    }
    {
        let app = app.clone();
        st.on_up_next_watch_skipped(move || {
            if let Some(w) = app.ui.upgrade() {
                watch_skipped_end(&app, &w);
            }
        });
    }
    {
        let app = app.clone();
        st.on_play_previous(move || {
            if let Some(w) = app.ui.upgrade() {
                play_previous(&app, &w);
            }
        });
    }
    {
        let app = app.clone();
        st.on_play_next(move || {
            if let Some(w) = app.ui.upgrade() {
                play_next(&app, &w);
            }
        });
    }
    {
        let app = app.clone();
        st.on_up_next_cancel(move || {
            if let Some(w) = app.ui.upgrade() {
                // The episode still plays: it plays on.
                let at = UP_NEXT.with(|u| u.borrow().as_ref().map(|u| u.at));
                if let Some(at @ (CardAt::Credits | CardAt::Ending)) = at {
                    clear_up_next(&w);
                    SESSION.with(|s| {
                        if let Some(session) = s.borrow_mut().as_mut() {
                            match at {
                                CardAt::Ending => session.skipping.stop_after_this(),
                                _ => session.skipping.watch_credits(),
                            }
                        }
                    });
                    if at == CardAt::Ending {
                        show_hud_low(&w, "Stops when this ends");
                    }
                    return;
                }
                clear_up_next(&w);
                if app.route() == Route::Player {
                    leave_player(&app, &w);
                }
            }
        });
    }

    {
        let app = app.clone();
        let app2 = app.clone();
        // The file can't be opened: leave the player for its details page
        // (where the player was opened from that page, that's just going
        // back).
        st.on_player_open_details(move || {
            let Some(w) = app2.ui.upgrade() else { return };
            let Some((id, _, _)) = LAST_PLAY.with(|l| l.borrow().clone()) else { return };
            crate::syncplay::on_local_stop(&app2);
            stop(&app2, &w);
            // Played from a details page (the item's, or the episode's
            // series) and still on that item: stopping went back there.
            // After autoplay or next / previous moved on, the page shown
            // is another item's, so the failed item's page opens (unless
            // it is the one shown).
            let back_on_page = match app2.route() {
                Route::Details { id: shown } | Route::EpisodePage { id: shown } => shown == id || !MOVED_ON.with(|m| m.get()),
                _ => false,
            };
            if !back_on_page {
                w.global::<AppState>().invoke_open_item(id.into(), "".into());
            }
        });
        let app3 = app.clone();
        st.on_rewatch_answer(move |choice| {
            if let Some(w) = app3.ui.upgrade() {
                answer_ask(&app3, &w, choice);
            }
        });
        st.on_player_retry(move || {
            let Some(w) = app.ui.upgrade() else { return };
            if let Some((id, start, transcode)) = LAST_PLAY.with(|l| l.borrow().clone()) {
                play_with(&app, &w, id, start, transcode);
            }
        });
    }
    {
        let app = app.clone();
        st.on_player_transcode(move || {
            let Some(w) = app.ui.upgrade() else { return };
            if let Some((id, start, _)) = LAST_PLAY.with(|l| l.borrow().clone()) {
                play_with(&app, &w, id, start, true);
            }
        });
    }
    {
        let app = app.clone();
        st.on_trickplay_at(move |secs| trickplay_at(&app, secs as f64));
    }

    start_poll(app, w, mpv);
    Ok(())
}

/// How long the volume slider must rest before the volume is saved.
const VOLUME_SAVE_DELAY: Duration = Duration::from_millis(500);

/// Saves the volume once the slider has rested for [`VOLUME_SAVE_DELAY`]
/// (the slider reports every move, and each save is a SQLite write on the
/// UI thread). [`shutdown`] saves a volume still waiting.
fn save_volume_later(app: &AppRef, volume: f32) {
    VOLUME_PENDING.with(|p| p.set(Some(volume)));
    let app = app.clone();
    // Starting the timer again restarts its delay.
    VOLUME_TIMER.with(|t| t.start(slint::TimerMode::SingleShot, VOLUME_SAVE_DELAY, move || save_volume_now(&app)));
}

fn save_volume_now(app: &AppRef) {
    let Some(v) = VOLUME_PENDING.with(|p| p.take()) else { return };
    let mut saved = app.store.set(VOLUME_KEY, &v);
    if let Some(w) = app.ui.upgrade() {
        let st = w.global::<AppState>();
        // Only a volume that was kept: on the way down to 0 the slider passes
        // every quiet one.
        if v > 0.0 {
            st.set_volume_before_mute(v);
        }
        saved = saved.and(app.store.set(HEARD_VOLUME_KEY, &st.get_volume_before_mute()));
    }
    if let Err(e) = saved {
        log::warn!("couldn't save the volume: {e}");
    }
}

/// Creates the mpv render context once Slint's OpenGL context exists and
/// draws each new frame into a texture shown behind the UI.
fn setup_video(w: &AppWindow, mpv: &'static Mpv) -> Result<(), slint::SetRenderingNotifierError> {
    let renderer: Rc<RefCell<Option<VideoRenderer>>> = Rc::new(RefCell::new(None));
    let ui = w.as_weak();
    w.window().set_rendering_notifier(move |state, api| match state {
        slint::RenderingState::RenderingSetup => {
            let slint::GraphicsAPI::NativeOpenGL { get_proc_address } = api else {
                log::error!("Kuragari needs the OpenGL renderer");
                return;
            };
            let redraw_ui = ui.clone();
            let request_redraw = move || {
                let w = redraw_ui.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = w.upgrade() {
                        w.window().request_redraw();
                    }
                });
            };
            match VideoRenderer::new(mpv, get_proc_address, request_redraw) {
                Ok(r) => *renderer.borrow_mut() = Some(r),
                Err(e) => log::error!("could not create mpv render context: {e}"),
            }
        }
        slint::RenderingState::BeforeRendering => {
            let Some(w) = ui.upgrade() else { return };
            // Always let mpv render when it has a frame, even off-screen:
            // skipping the update/render cycle leaves the video black when the
            // player opens. With no file loaded this is a cheap no-op.
            let size = w.window().size();
            if let Some(r) = renderer.borrow_mut().as_mut()
                && let Some(frame) = r.render(size.width, size.height, play_options::ambient())
            {
                w.set_video_frame(frame.video);
                if let Some(glow) = frame.ambient {
                    w.global::<PlayOpts>().set_ambient_frame(glow);
                }
            }
        }
        slint::RenderingState::RenderingTeardown => {
            if let Some(r) = renderer.borrow_mut().take() {
                r.destroy();
            }
        }
        _ => {}
    })
}

fn set_fullscreen(w: &AppWindow, on: bool) {
    w.window().set_fullscreen(on);
    w.set_fullscreen(on);
}

#[cfg(test)]
mod tests;
