//! The OS's "now playing" controls (the media panel, the lock screen, media
//! keys, headset buttons): MPRIS over D-Bus on Linux and the BSDs, the
//! system media session on Windows and macOS.
//!
//! `player` calls [`show`] with what plays after every poll. A button
//! pressed there comes back as a [`Command`] on the UI thread, handled by
//! [`crate::player::on_media_command`]. Nothing is registered with the OS
//! until something plays, so an idle Kuragari doesn't sit in the panel.

use std::cell::RefCell;
use std::time::Instant;

use crate::AppWindow;
use crate::app::AppRef;

#[cfg(all(unix, not(target_os = "macos")))]
use mpris as platform;
#[cfg(any(windows, target_os = "macos"))]
use session as platform;

/// Width of the poster given to the OS.
const ART_W: u32 = 512;
/// The OS counts the position on by itself. When it would be off by more
/// than this (a seek, a stall), it is told the new position.
const MAX_DRIFT: f64 = 1.5;

/// What plays, as the OS shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct NowPlaying {
    /// Jellyfin item id.
    pub id: String,
    pub title: String,
    pub artist: String,
    /// Seconds; 0 when unknown.
    pub duration: f64,
    pub position: f64,
    pub paused: bool,
    pub speed: f64,
    /// 1.0 is 100 %.
    pub volume: f64,
    pub has_next: bool,
    pub has_previous: bool,
}

/// A button on the OS's controls. Times are in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Stop,
    SeekBy(f64),
    SeekTo(f64),
    #[cfg(all(unix, not(target_os = "macos")))]
    SetVolume(f64),
}

/// What the OS is showing: the item, and its poster once that has loaded.
#[derive(Clone, PartialEq)]
struct Shown {
    now: NowPlaying,
    /// A `file://` URL, or on Windows the poster's address on the server.
    art: Option<String>,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

pub fn init(app: &AppRef, w: &AppWindow) {
    platform::init(app, w);
}

/// Shows `now` in the OS's controls.
pub fn show(app: &AppRef, now: NowPlaying) {
    let same_item = SHOWN.with(|s| s.borrow().as_ref().is_some_and(|s| s.now.id == now.id));
    let new_art = if same_item { None } else { find_art(app, &now.id) };
    update(|shown| {
        let old_art = shown.take().filter(|_| same_item).and_then(|s| s.art);
        *shown = Some(Shown { now, art: old_art.or(new_art) });
    });
}

/// Nothing plays for the moment, but the next episode is on its way: what
/// was shown stays, paused.
pub fn hold() {
    update(|shown| {
        if let Some(s) = shown {
            s.now.paused = true;
        }
    });
}

/// Takes Kuragari out of the OS's controls.
pub fn clear() {
    update(|shown| *shown = None);
}

/// Changes what is shown, and passes it on if that made a difference.
fn update(change: impl FnOnce(&mut Option<Shown>)) {
    SHOWN.with(|s| {
        let mut shown = s.borrow_mut();
        let before = shown.clone();
        change(&mut shown);
        if *shown != before {
            platform::publish(shown.as_ref());
        }
    });
}

/// The poster of item `id`, which starts playing now, if it is at hand;
/// otherwise it is added once it has loaded. An episode gets its show's:
/// its own picture can be a spoiler.
#[cfg_attr(windows, allow(unused_variables))]
fn find_art(app: &AppRef, id: &str) -> Option<String> {
    #[cfg(not(windows))]
    if let Some(url) = crate::downloads::poster_file(id).and_then(|p| file_url(&p)) {
        return Some(url);
    }
    let client = app.jf()?;
    let (image_id, tag) = crate::player::current_poster()?;
    // Carries no access token (Jellyfin serves images without one).
    let url = client.image_url(&image_id, jellyfin::ImageType::Primary, Some(ART_W), Some(&tag));
    // Windows fetches it itself.
    #[cfg(windows)]
    let art = Some(url);
    // From the image cache where the OS takes a file: that also works
    // offline, and with a server only Kuragari can reach.
    #[cfg(not(windows))]
    let art = {
        let id = id.to_string();
        app.images.load_file(url, move |path| {
            let art = file_url(&path);
            update(|shown| {
                if let Some(s) = shown.as_mut().filter(|s| s.now.id == id) {
                    s.art = art;
                }
            });
        });
        None
    };
    art
}

#[cfg(not(windows))]
fn file_url(path: &std::path::Path) -> Option<String> {
    reqwest::Url::from_file_path(path).ok().map(String::from)
}

/// Hands a button press to the player, on the UI thread.
fn send(app: &AppRef, command: Command) {
    let app2 = app.clone();
    app.on_ui(move |w| crate::player::on_media_command(&app2, w, command));
}

/// The position the OS was last told, from which it counts on.
struct Clock {
    id: String,
    position: f64,
    paused: bool,
    speed: f64,
    at: Instant,
}

impl Clock {
    fn new(now: &NowPlaying, at: Instant) -> Self {
        Self { id: now.id.clone(), position: now.position, paused: now.paused, speed: now.speed, at }
    }

    /// Where the OS thinks playback is.
    fn position_at(&self, at: Instant) -> f64 {
        let elapsed = if self.paused { 0.0 } else { at.saturating_duration_since(self.at).as_secs_f64() };
        self.position + elapsed * self.speed
    }

    /// Playback isn't where the OS thinks it is.
    fn is_off(&self, now: &NowPlaying, at: Instant) -> bool {
        self.id != now.id || (self.position_at(at) - now.position).abs() > MAX_DRIFT
    }
}

/// Linux and the BSDs: a player on the session bus.
#[cfg(all(unix, not(target_os = "macos")))]
mod mpris {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use mpris_server::zbus;
    use mpris_server::{Metadata, PlaybackStatus, Player, Time, TrackId};
    use tokio::sync::watch;

    use super::{Clock, Command, NowPlaying, Shown, send};
    use crate::AppWindow;
    use crate::app::AppRef;

    /// How long to wait before trying the bus again after an error.
    const RETRY: Duration = Duration::from_secs(2);

    thread_local! {
        static SHOWN: RefCell<Option<watch::Sender<Option<Shown>>>> = const { RefCell::new(None) };
    }

    pub fn init(app: &AppRef, _w: &AppWindow) {
        let (tx, rx) = watch::channel(None);
        SHOWN.with(|s| *s.borrow_mut() = Some(tx));
        // On a thread of its own (the bus library's player isn't `Send`), so
        // the panel gets answers while the UI is busy, and Kuragari leaves it
        // at quit, when the UI loop has already ended.
        let app = app.clone();
        let thread = std::thread::Builder::new().name("kuragari-mpris".into());
        if let Err(e) = thread.spawn(move || app.rt.clone().block_on(run(app, rx))) {
            log::warn!("no system media controls: {e}");
        }
    }

    pub fn publish(shown: Option<&Shown>) {
        SHOWN.with(|s| {
            if let Some(tx) = s.borrow().as_ref() {
                tx.send_replace(shown.cloned());
            }
        });
    }

    /// Puts a player on the bus whenever something plays, one at a time.
    async fn run(app: AppRef, mut rx: watch::Receiver<Option<Shown>>) {
        let mut warned = false;
        while let Ok(first) = rx.wait_for(Option::is_some).await.map(|s| s.clone()) {
            let Some(first) = first else { continue };
            let Err(e) = serve(&app, &mut rx, &first).await else { continue };
            // No session bus, or the player before this one hasn't quite
            // let go of the name yet.
            if !std::mem::replace(&mut warned, true) {
                log::warn!("system media controls: {e}");
            }
            // Sooner when nothing plays any more.
            let _ = tokio::time::timeout(RETRY, rx.wait_for(Option::is_none)).await;
        }
    }

    /// Keeps the player on the bus until nothing plays any more.
    async fn serve(app: &AppRef, rx: &mut watch::Receiver<Option<Shown>>, first: &Shown) -> zbus::Result<()> {
        let now = &first.now;
        let player = Player::builder("kuragari")
            .identity("Kuragari")
            // Matches assets/kuragari.desktop, for the icon.
            .desktop_entry("kuragari")
            .can_raise(true)
            .can_play(true)
            .can_pause(true)
            .can_seek(true)
            .can_go_next(now.has_next)
            .can_go_previous(now.has_previous)
            .playback_status(status(now))
            .rate(now.speed)
            // The player's range of speeds. Setting one from here isn't
            // supported; the spec lets a player ignore it.
            .minimum_rate(0.25)
            .maximum_rate(4.0)
            .volume(now.volume)
            .position(time(now.position))
            .metadata(metadata(first))
            .build()
            .await?;
        let current = Rc::new(RefCell::new(now.clone()));
        connect(&player, app, &current);

        let clock = Cell::new(Some(Clock::new(now, Instant::now())));
        let updates = async {
            while rx.changed().await.is_ok() {
                let Some(shown) = rx.borrow_and_update().clone() else { break };
                current.replace(shown.now.clone());
                apply(&player, &shown, &clock).await?;
            }
            zbus::Result::Ok(())
        };
        // Dropping the player takes it off the bus.
        tokio::select! {
            r = updates => r,
            // Answers the bus; only ends with the player.
            () = player.run() => Ok(()),
        }
    }

    async fn apply(player: &Player, shown: &Shown, clock: &Cell<Option<Clock>>) -> zbus::Result<()> {
        let now = &shown.now;
        // Not signalled: clients ask for it.
        player.set_position(time(now.position));
        // Each of these signals only a change.
        player.set_metadata(metadata(shown)).await?;
        player.set_playback_status(status(now)).await?;
        player.set_rate(now.speed).await?;
        player.set_volume(now.volume).await?;
        player.set_can_go_next(now.has_next).await?;
        player.set_can_go_previous(now.has_previous).await?;

        let at = Instant::now();
        let old = clock.take();
        let off = old.as_ref().is_none_or(|c| c.is_off(now, at));
        if off {
            player.seeked(time(now.position)).await?;
        }
        let told = old.filter(|c| !off && c.paused == now.paused && c.speed == now.speed);
        clock.set(Some(told.unwrap_or_else(|| Clock::new(now, at))));
        Ok(())
    }

    fn connect(player: &Player, app: &AppRef, current: &Rc<RefCell<NowPlaying>>) {
        let on = |command: Command| {
            let app = app.clone();
            move |_: &Player| send(&app, command)
        };
        player.connect_play(on(Command::Play));
        player.connect_pause(on(Command::Pause));
        player.connect_play_pause(on(Command::Toggle));
        player.connect_next(on(Command::Next));
        player.connect_previous(on(Command::Previous));
        player.connect_stop(on(Command::Stop));
        let app2 = app.clone();
        player.connect_seek(move |_, by| send(&app2, Command::SeekBy(secs(by))));
        let (app2, current) = (app.clone(), current.clone());
        player.connect_set_position(move |_, track, to| {
            // The spec: ignore a position for another track, or outside it.
            let now = current.borrow();
            let to = secs(to);
            if *track == track_id(&now.id) && to >= 0.0 && (now.duration <= 0.0 || to <= now.duration) {
                send(&app2, Command::SeekTo(to));
            }
        });
        let app2 = app.clone();
        player.connect_set_volume(move |_, v| send(&app2, Command::SetVolume(v.max(0.0))));
        let app2 = app.clone();
        player.connect_raise(move |_| {
            app2.on_ui(crate::app::raise);
        });
    }

    fn status(now: &NowPlaying) -> PlaybackStatus {
        if now.paused { PlaybackStatus::Paused } else { PlaybackStatus::Playing }
    }

    fn metadata(shown: &Shown) -> Metadata {
        let now = &shown.now;
        let mut m = Metadata::new();
        m.set_trackid(Some(track_id(&now.id)));
        m.set_title(Some(now.title.as_str()));
        m.set_artist((!now.artist.is_empty()).then_some([now.artist.as_str()]));
        m.set_length((now.duration > 0.0).then(|| time(now.duration)));
        m.set_art_url(shown.art.as_deref());
        m
    }

    /// A D-Bus object path only takes ASCII letters, digits and `_`.
    pub(super) fn track_id(id: &str) -> TrackId {
        let id: String = id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        TrackId::try_from(format!("/kuragari/item/{id}")).unwrap_or(TrackId::NO_TRACK)
    }

    fn time(secs: f64) -> Time {
        Time::from_micros((secs * 1e6) as i64)
    }

    fn secs(time: Time) -> f64 {
        time.as_micros() as f64 / 1e6
    }
}

/// Windows (System Media Transport Controls) and macOS (Now Playing).
#[cfg(any(windows, target_os = "macos"))]
mod session {
    use std::cell::{Cell, RefCell};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use slint::ComponentHandle;
    use souvlaki::{
        MediaControlEvent as Event, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
        SeekDirection,
    };

    use super::{Clock, Command, Shown, send};
    use crate::AppWindow;
    use crate::app::AppRef;

    /// The step of the fast-forward and rewind buttons, in seconds.
    const SEEK_STEP: f64 = 10.0;

    /// The controls while something plays, and what they were last told.
    struct Session {
        controls: MediaControls,
        shown: Shown,
        clock: Clock,
        #[cfg(windows)]
        hwnd: Option<*mut std::ffi::c_void>,
    }

    thread_local! {
        static CONTEXT: RefCell<Option<(AppRef, slint::Weak<AppWindow>)>> = const { RefCell::new(None) };
        static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
        /// Something failed: the controls stay down until then.
        static RETRY_AT: Cell<Option<Instant>> = const { Cell::new(None) };
    }

    /// How long to wait before trying the controls again after an error.
    const RETRY: Duration = Duration::from_secs(10);

    /// Bumped when the controls are taken down. souvlaki leaves its seek
    /// handler behind on Windows, so an older one must know to keep quiet.
    static GENERATION: AtomicU64 = AtomicU64::new(0);

    pub fn init(app: &AppRef, w: &AppWindow) {
        CONTEXT.with(|c| *c.borrow_mut() = Some((app.clone(), w.as_weak())));
    }

    pub fn publish(shown: Option<&Shown>) {
        let Some(shown) = shown else {
            RETRY_AT.with(|r| r.set(None));
            take_down();
            return;
        };
        if RETRY_AT.with(Cell::get).is_some_and(|at| Instant::now() < at) {
            return;
        }
        // Windows keeps the last poster when the next item has none, so
        // that item starts afresh.
        let old_art = SESSION.with(|s| s.borrow().as_ref().is_some_and(|s| s.shown.art.is_some()));
        if cfg!(windows) && old_art && shown.art.is_none() {
            take_down();
        }
        let result = SESSION.with(|s| {
            let mut s = s.borrow_mut();
            match s.as_mut() {
                Some(session) => apply(session, shown),
                None => open(shown).map(|session| *s = session),
            }
        });
        if let Err(e) = result {
            log::warn!("system media controls: {e}");
            // Rather nothing than what played a while ago.
            take_down();
            RETRY_AT.with(|r| r.set(Some(Instant::now() + RETRY)));
        }
    }

    fn open(shown: &Shown) -> Result<Option<Session>, souvlaki::Error> {
        let Some((app, ui)) = CONTEXT.with(|c| c.borrow().clone()) else { return Ok(None) };
        let Some(w) = ui.upgrade() else { return Ok(None) };
        let hwnd = window_handle(&w);
        // souvlaki panics without one on Windows.
        if cfg!(windows) && hwnd.is_none() {
            return Ok(None);
        }
        let mut controls = MediaControls::new(PlatformConfig { display_name: "Kuragari", dbus_name: "kuragari", hwnd })?;
        let app = Arc::clone(&app);
        let generation = GENERATION.load(Ordering::SeqCst);
        controls.attach(move |event| {
            if GENERATION.load(Ordering::SeqCst) == generation
                && let Some(command) = command(&event)
            {
                send(&app, command);
            }
        })?;
        set_metadata(&mut controls, shown)?;
        set_playback(&mut controls, shown)?;
        Ok(Some(Session {
            controls,
            shown: shown.clone(),
            // At normal speed: see `apply`.
            clock: Clock { speed: 1.0, ..Clock::new(&shown.now, Instant::now()) },
            #[cfg(windows)]
            hwnd,
        }))
    }

    fn apply(session: &mut Session, shown: &Shown) -> Result<(), souvlaki::Error> {
        let (old, new) = (&session.shown.now, &shown.now);
        let at = Instant::now();
        let new_metadata = (&old.id, &old.title, &old.artist, old.duration, &session.shown.art)
            != (&new.id, &new.title, &new.artist, new.duration, &shown.art);
        // They count on at normal speed, so another speed drifts and is put
        // right each time it is off.
        let new_playback = new_metadata || old.paused != new.paused || session.clock.is_off(new, at);
        if new_metadata {
            set_metadata(&mut session.controls, shown)?;
        }
        if new_playback {
            set_playback(&mut session.controls, shown)?;
            session.clock = Clock { speed: 1.0, ..Clock::new(new, at) };
        }
        session.shown = shown.clone();
        Ok(())
    }

    fn take_down() {
        let Some(mut session) = SESSION.with(|s| s.borrow_mut().take()) else { return };
        GENERATION.fetch_add(1, Ordering::SeqCst);
        let _ = session.controls.set_playback(MediaPlayback::Stopped);
        // The OS would keep the last item.
        #[cfg(target_os = "macos")]
        let _ = session.controls.set_metadata(MediaMetadata::default());
        #[cfg(windows)]
        if let Err(e) = clear_display(session.hwnd) {
            log::debug!("clearing the system media controls: {e}");
        }
        // Dropping the controls detaches them.
    }

    /// Empties the title and poster, which souvlaki can't.
    #[cfg(windows)]
    fn clear_display(hwnd: Option<*mut std::ffi::c_void>) -> windows::core::Result<()> {
        use windows::Media::SystemMediaTransportControls;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
        let Some(hwnd) = hwnd else { return Ok(()) };
        let interop =
            windows::core::factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        // SAFETY: the handle of the app's window; a closed one is an error.
        let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(HWND(hwnd)) }?;
        let display = controls.DisplayUpdater()?;
        display.ClearAll()?;
        display.Update()
    }

    fn set_metadata(controls: &mut MediaControls, shown: &Shown) -> Result<(), souvlaki::Error> {
        let now = &shown.now;
        let mut metadata = MediaMetadata {
            title: Some(&now.title),
            // Empty rather than none: on Windows none keeps the last one.
            artist: Some(&now.artist),
            album: None,
            cover_url: shown.art.as_deref(),
            duration: (now.duration > 0.0).then(|| duration(now.duration)),
        };
        let result = controls.set_metadata(metadata.clone());
        if result.is_err() && metadata.cover_url.is_some() {
            // The poster is the likely cause; the rest matters more.
            metadata.cover_url = None;
            return controls.set_metadata(metadata);
        }
        result
    }

    fn set_playback(controls: &mut MediaControls, shown: &Shown) -> Result<(), souvlaki::Error> {
        let progress = Some(MediaPosition(duration(shown.now.position)));
        controls.set_playback(if shown.now.paused {
            MediaPlayback::Paused { progress }
        } else {
            MediaPlayback::Playing { progress }
        })
    }

    fn command(event: &Event) -> Option<Command> {
        let signed = |direction: &SeekDirection, secs: f64| match direction {
            SeekDirection::Forward => secs,
            SeekDirection::Backward => -secs,
        };
        Some(match event {
            Event::Play => Command::Play,
            Event::Pause => Command::Pause,
            Event::Toggle => Command::Toggle,
            Event::Next => Command::Next,
            Event::Previous => Command::Previous,
            Event::Stop => Command::Stop,
            Event::Seek(d) => Command::SeekBy(signed(d, SEEK_STEP)),
            Event::SeekBy(d, by) => Command::SeekBy(signed(d, by.as_secs_f64())),
            Event::SetPosition(p) => Command::SeekTo(p.0.as_secs_f64()),
            _ => return None,
        })
    }

    fn duration(secs: f64) -> Duration {
        Duration::try_from_secs_f64(secs).unwrap_or_default()
    }

    #[cfg(windows)]
    fn window_handle(w: &AppWindow) -> Option<*mut std::ffi::c_void> {
        use slint::winit_030::{WinitWindowAccessor, winit};
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        w.window()
            .with_winit_window(|win| match win.window_handle().ok()?.as_raw() {
                RawWindowHandle::Win32(h) => Some(h.hwnd.get() as *mut std::ffi::c_void),
                _ => None,
            })
            .flatten()
    }

    #[cfg(not(windows))]
    fn window_handle(_: &AppWindow) -> Option<*mut std::ffi::c_void> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn now(position: f64) -> NowPlaying {
        NowPlaying {
            id: "a".into(),
            title: "S1 E2 · Two".into(),
            artist: "Show".into(),
            duration: 1400.0,
            position,
            paused: false,
            speed: 1.0,
            volume: 1.0,
            has_next: true,
            has_previous: false,
        }
    }

    #[test]
    fn the_os_hears_of_a_seek_but_not_of_playing_on() {
        let start = Instant::now();
        let later = start + Duration::from_secs(60);
        let clock = Clock::new(&now(100.0), start);
        assert!(!clock.is_off(&now(160.0), later));
        assert!(!clock.is_off(&now(159.0), later));
        // A seek either way, and a minute of buffering.
        assert!(clock.is_off(&now(170.0), later));
        assert!(clock.is_off(&now(20.0), later));
        assert!(clock.is_off(&now(100.0), later));
        // Another item at the expected position.
        assert!(clock.is_off(&NowPlaying { id: "b".into(), ..now(160.0) }, later));
    }

    #[test]
    fn the_clock_follows_speed_and_pause() {
        let start = Instant::now();
        let later = start + Duration::from_secs(10);
        let fast = NowPlaying { speed: 2.0, ..now(0.0) };
        assert!(!Clock::new(&fast, start).is_off(&NowPlaying { position: 20.0, ..fast.clone() }, later));
        let paused = NowPlaying { paused: true, ..now(50.0) };
        assert!(!Clock::new(&paused, start).is_off(&paused, later));
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn any_item_id_makes_a_track_id() {
        assert_eq!(mpris::track_id("0a1b2c").as_str(), "/kuragari/item/0a1b2c");
        assert_eq!(mpris::track_id("0a-1b é").as_str(), "/kuragari/item/0a_1b__");
    }

    #[cfg(not(windows))]
    #[test]
    fn file_urls_are_escaped() {
        let url = file_url(std::path::Path::new("/home/a b/ü#1.jpg"));
        assert_eq!(url.as_deref(), Some("file:///home/a%20b/%C3%BC%231.jpg"));
    }
}
