//! New versions of Kuragari: once a day it asks GitHub for the newest
//! release, says it once in a system notification, and Settings > General
//! shows it until it is installed. Nothing is asked while "New versions" in
//! Settings > General is off, unless the user presses "Check now" there.
//!
//! The AppImage can put the new version in its own place ([`file`]), once the
//! user presses Update. A package's Kuragari is left to the package manager
//! and hears of nothing here. Any other copy gets a link to the download page.

mod file;
mod signature;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use kuragari_core::news::Open;
use semver::Version;
use serde::{Deserialize, Serialize};
use slint::ComponentHandle;

use crate::app::{AppRef, Route, ToastKind, raise};
use crate::prefs::settings_index::section;
use crate::{AppState, AppWindow, Prefs, SettingsSearch, UpdateStep, prefs};

/// Where a new version is downloaded.
const DOWNLOAD_PAGE: &str = "https://github.com/everybodydies/kuragari/releases/latest";
/// GitHub's newest release that isn't a draft or marked as a pre-release.
const NEWEST: &str = "https://api.github.com/repos/everybodydies/kuragari/releases/latest";
/// Settings key of [`Known`].
const KEY: &str = "updates";
/// Before the first look: signing in and loading Home come first.
const FIRST_LOOK: Duration = Duration::from_secs(60);
/// Between looks at the clock, and between tries while offline.
const RETRY: Duration = Duration::from_secs(60 * 60);
/// Between questions to GitHub, in seconds.
const DAY: i64 = 24 * 60 * 60;
const TIMEOUT: Duration = Duration::from_secs(20);
/// Without a byte for this long a download has failed.
const SILENCE: Duration = Duration::from_secs(30);
/// The row's button becomes another one in place: a double click on Update must
/// not cancel, nor a late one on Cancel restart.
const SETTLE: Duration = Duration::from_millis(600);

/// What is known about new versions, kept between starts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    /// When GitHub last answered (unix time).
    asked: i64,
    /// The newest release then.
    newest: Option<Version>,
    /// Kuragari can install that one itself, where its copy can be replaced.
    installs: bool,
    /// The last version there was a notification about.
    told: Option<Version>,
}

impl Known {
    /// A day has passed, or the clock was set back.
    fn due(&self, now: i64) -> bool {
        !(0..DAY).contains(&(now - self.asked))
    }

    fn learn(&mut self, newest: Option<&Release>) {
        self.newest = newest.map(|r| r.version.clone());
        self.installs = newest.is_some_and(|r| r.build.is_some());
    }

    /// The newest release, if it is newer than the version running. A beta
    /// is only news to who runs one.
    fn news(&self, running: &Version) -> Option<&Version> {
        self.newest.as_ref().filter(|v| *v > running && (v.pre.is_empty() || !running.pre.is_empty()))
    }
}

/// How this Kuragari came to be on the computer.
#[derive(Debug, Clone, PartialEq)]
enum Copy {
    /// An AppImage in a folder of the user's.
    AppImage(PathBuf),
    /// A package manager put it there and brings its updates.
    Package,
    Other,
}

impl Copy {
    fn running() -> Self {
        let Ok(exe) = std::env::current_exe() else { return Copy::Other };
        let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
        // The system gives the program's place without links, so on both sides.
        let mounted = env("APPDIR").and_then(|dir| dir.canonicalize().ok());
        match Self::of(exe, env("APPIMAGE"), mounted, file::of_a_user) {
            Copy::AppImage(image) if !file::replaceable(&image) => Copy::Other,
            copy => copy,
        }
    }

    /// `image` and `mounted` are what an AppImage tells the program inside. A
    /// program started by another AppImage has that one's. `of_a_user` says
    /// whether a file is a user's rather than the system's.
    fn of(exe: PathBuf, image: Option<PathBuf>, mounted: Option<PathBuf>, of_a_user: fn(&Path) -> bool) -> Self {
        let image = image.filter(|_| mounted.is_some_and(|m| m.is_absolute() && exe.starts_with(m)));
        let place = image.as_ref().unwrap_or(&exe);
        // People put AppImages into /opt too.
        let by_hand = image.as_ref().is_some_and(|i| i.starts_with("/opt") && of_a_user(i));
        if cfg!(target_os = "linux") && packages_own(place) && !by_hand {
            return Copy::Package;
        }
        image.map_or(Copy::Other, Copy::AppImage)
    }
}

/// Whether files here belong to a package manager.
fn packages_own(path: &Path) -> bool {
    ["/usr", "/opt", "/app", "/nix/store", "/gnu/store"].iter().any(|p| path.starts_with(p)) && !path.starts_with("/usr/local")
}

/// What became of the newest version here.
#[derive(Debug, Clone, Default, PartialEq)]
enum Step {
    #[default]
    None,
    /// With how much has arrived, in percent.
    Fetching(u8),
    Failed(String),
}

struct State {
    known: Known,
    step: Step,
    /// The last version that arrived without our signature. Remembered beside the
    /// step, so that a retry that breaks off doesn't bring back the link to it.
    refused: Option<Version>,
    /// In place already; the one running is still the old one.
    installed: Option<Version>,
    /// "Check now" waits for GitHub's answer.
    looking: bool,
    /// When the row's button last became another one.
    turned: Option<Instant>,
    fetching: Option<tokio::task::AbortHandle>,
}

struct Updates {
    running: Version,
    copy: Copy,
    http: reqwest::Client,
    state: Mutex<State>,
}

static UPDATES: OnceLock<Updates> = OnceLock::new();
/// Kuragari quits to start again.
static RESTART: AtomicBool = AtomicBool::new(false);

impl Updates {
    /// Whether the newest version can take this one's place.
    fn installs(&self, state: &State) -> bool {
        matches!(self.copy, Copy::AppImage(_)) && state.known.installs
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl State {
    /// The version to offer: newer than the one running and one that is
    /// installed already.
    fn news(&self, running: &Version) -> Option<Version> {
        self.known.news(self.installed.as_ref().unwrap_or(running)).cloned()
    }

    fn turn(&mut self, step: Step) {
        self.step = step;
        self.turned = Some(Instant::now());
    }

    /// The button hasn't changed under the pointer just now.
    fn settled(&self) -> bool {
        self.turned.is_none_or(|t| t.elapsed() >= SETTLE)
    }
}

pub fn init(app: &AppRef, window: &AppWindow) {
    let running = match Version::parse(env!("CARGO_PKG_VERSION")) {
        Ok(v) => v,
        Err(e) => return log::warn!("own version: {e}"),
    };
    let http = match reqwest::Client::builder()
        .user_agent(concat!("kuragari/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(TIMEOUT)
        .read_timeout(SILENCE)
        // A test server has no certificate.
        .https_only(address() == NEWEST)
        .build()
    {
        Ok(http) => http,
        Err(e) => return log::warn!("checking for a new version: {e}"),
    };
    let known = app.store.get::<Known>(KEY).ok().flatten().unwrap_or_default();
    let copy = Copy::running();
    log::info!("updates: {copy:?}");
    let packaged = copy == Copy::Package;
    let state = Mutex::new(State { known, step: Step::None, refused: None, installed: None, looking: false, turned: None, fetching: None });
    if UPDATES.set(Updates { running, copy, http, state }).is_err() {
        return;
    }
    let ui = window.global::<Prefs>();
    ui.set_packaged(packaged);
    if packaged {
        return;
    }
    let app2 = app.clone();
    ui.on_check_now(move || look(&app2));
    let app2 = app.clone();
    ui.on_update(move || start(&app2));
    let app2 = app.clone();
    ui.on_cancel_update(move || cancel(&app2));
    let app2 = app.clone();
    ui.on_restart(move || {
        if UPDATES.get().is_some_and(|u| u.state().settled()) {
            restart(&app2);
        }
    });
    let app2 = app.clone();
    ui.on_open_release(move || crate::open_url(&app2, DOWNLOAD_PAGE));
    show(app);
    app.rt.spawn(watch(app.clone()));
}

async fn watch(app: AppRef) {
    let Some(updates) = UPDATES.get() else { return };
    tokio::time::sleep(FIRST_LOOK).await;
    loop {
        if prefs::get().notify_versions && updates.state().known.due(store::unix_now()) {
            match newest(&updates.http, &address()).await {
                Ok(newest) => {
                    if let Some(version) = heard(&app, updates, newest.as_ref()) {
                        let (body, open) = what_a_click_does(updates);
                        crate::notify::new_version(&app, &version.to_string(), body, open);
                    }
                    // What "Check now" said before may no longer be so.
                    app.on_ui(|w| w.global::<Prefs>().set_check_note("".into()));
                    show(&app);
                }
                // Asked again in an hour.
                Err(e) => log::info!("checking for a new version: {e}"),
            }
        }
        tokio::time::sleep(RETRY).await;
    }
}

/// The "Check now" button. Asks also while the daily look is off.
fn look(app: &AppRef) {
    let Some(updates) = UPDATES.get() else { return };
    {
        let mut state = updates.state();
        if state.looking {
            return;
        }
        // The answer is known, and downloading.
        if state.fetching.is_some() {
            return app.on_ui(|w| to_the_row(w));
        }
        state.looking = true;
    }
    show(app);
    let app = app.clone();
    app.rt.clone().spawn(async move {
        let answer = newest(&updates.http, &address()).await;
        if let Ok(newest) = &answer {
            // No notification: the answer comes where it was asked for.
            heard(&app, updates, newest.as_ref());
        }
        updates.state().looking = false;
        show(&app);
        let app2 = app.clone();
        app.on_ui(move |w| say(&app2, w, updates, answer.err()));
    });
}

/// What "Check now" found: the row with the new version, or a line under the
/// button. Away from there it is a message.
fn say(app: &AppRef, w: &AppWindow, updates: &Updates, why: Option<reqwest::Error>) {
    let ui = w.global::<Prefs>();
    // Search results take the page's place.
    let searching = !w.global::<SettingsSearch>().get_query().is_empty();
    let here = row_shows(app, w) && !searching && !w.invoke_sheet_showing();
    ui.set_check_failed(why.is_some());
    ui.set_check_note("".into());
    if why.is_none() && !ui.get_new_version().is_empty() {
        ui.set_update_wanted(true);
        return if here { to_the_row(w) } else { offer(app, w) };
    }
    if let Some(e) = &why {
        log::info!("checking for a new version: {e}");
    }
    let note = answer_text(&updates.running, why.as_ref());
    if here {
        ui.set_check_note(note.into());
    } else if why.is_some() {
        app.toast(note, true);
    } else {
        app.toast_info(note);
    }
}

/// When there is no new version to show.
fn answer_text(running: &Version, why: Option<&reqwest::Error>) -> String {
    match why {
        None => format!("Found nothing newer than Kuragari {running}."),
        Some(e) if e.is_status() => "GitHub couldn't say if there is a new version. Try again later.".into(),
        Some(_) => "GitHub can't be reached. Check that this computer is online.".into(),
    }
}

/// Scrolls to the row with the new version and lights it up.
fn to_the_row(w: &AppWindow) {
    let title = w.global::<Prefs>().invoke_update_title();
    w.global::<SettingsSearch>().invoke_open(section::GENERAL as i32, title);
}

/// GitHub answered. Returns a version that nobody was told of yet.
fn heard(app: &AppRef, updates: &Updates, newest: Option<&Release>) -> Option<Version> {
    let mut state = updates.state();
    state.known.asked = store::unix_now();
    state.known.learn(newest);
    let news = state.news(&updates.running).filter(|v| state.known.told.as_ref() != Some(v));
    if news.is_some() {
        state.known.told = news.clone();
    }
    if let Err(e) = app.store.set(KEY, &state.known) {
        log::warn!("couldn't save when a new version was looked for: {e}");
    }
    news
}

fn what_a_click_does(updates: &Updates) -> (&'static str, Open) {
    if updates.installs(&updates.state()) {
        ("Click to update", Open::Update)
    } else {
        ("Download it from GitHub", Open::Page(DOWNLOAD_PAGE))
    }
}

/// The notification was clicked: to the row with the Update button. A video
/// goes on, and a sheet stays; there a message has the button.
pub fn open(app: &AppRef, w: &AppWindow) {
    raise(w);
    let ui = w.global::<Prefs>();
    if ui.get_new_version().is_empty() || app.route() == Route::SignIn {
        return;
    }
    if app.route() == Route::Player || w.invoke_sheet_showing() {
        return offer(app, w);
    }
    // The row's title now: a notification stays on after the update.
    to_the_row(w);
}

/// A message with what the row's button does now.
pub fn offer(app: &AppRef, w: &AppWindow) {
    let ui = w.global::<Prefs>();
    let title = ui.invoke_update_title();
    match ui.get_update_step() {
        UpdateStep::Fetching => app.toast_info(format!("Kuragari {} is downloading", ui.get_new_version())),
        UpdateStep::Installed => app.toast_with_action(title, ToastKind::Info, "Restart", |app, _| restart(app)),
        UpdateStep::Page => app.toast_with_action(title, ToastKind::Info, "Download", |app, _| crate::open_url(app, DOWNLOAD_PAGE)),
        UpdateStep::Refused => app.toast(ui.get_update_note(), true),
        UpdateStep::Offer | UpdateStep::Failed => app.toast_with_action(title, ToastKind::Info, "Update", |app, _| start(app)),
    }
}

/// The row with the update is on the page that shows.
fn row_shows(app: &AppRef, w: &AppWindow) -> bool {
    app.route() == Route::Settings && w.global::<AppState>().get_settings_tab() == section::GENERAL as i32
}

/// Brings Settings' General page up to date.
fn show(app: &AppRef) {
    app.on_ui(move |w| {
        // Read here, so that of two calls the later one shows the later state.
        let Some(updates) = UPDATES.get() else { return };
        let ui = w.global::<Prefs>();
        let state = updates.state();
        let (version, step, note) = row(&state, updates);
        let looking = state.looking;
        drop(state);
        ui.set_checking(looking);
        ui.set_new_version(version.map(|v| v.to_string()).unwrap_or_default().into());
        ui.set_update_step(step);
        ui.set_update_note(note.into());
    });
}

/// The version the row is about, what it offers and, for a download, what
/// there is to say of it.
fn row(state: &State, updates: &Updates) -> (Option<Version>, UpdateStep, String) {
    let news = state.news(&updates.running);
    match &state.step {
        Step::Fetching(percent) => (news, UpdateStep::Fetching, format!("{percent}%")),
        // Nothing newer than the one in place, so all that's left is the restart.
        _ if news.is_none() && state.installed.is_some() => (state.installed.clone(), UpdateStep::Installed, String::new()),
        _ if news.is_some() && news == state.refused => (news, UpdateStep::Refused, file::Failed::Unsigned.to_string()),
        Step::Failed(why) => (news, UpdateStep::Failed, why.clone()),
        Step::None if updates.installs(state) => (news, UpdateStep::Offer, String::new()),
        Step::None => (news, UpdateStep::Page, String::new()),
    }
}

// ----- Installing ---------------------------------------------------------------------

/// The Update button.
fn start(app: &AppRef) {
    let Some(updates) = UPDATES.get() else { return };
    let Copy::AppImage(image) = &updates.copy else { return };
    {
        let mut state = updates.state();
        if !state.settled() || state.fetching.is_some() || state.news(&updates.running).is_none() {
            return;
        }
        state.turn(Step::Fetching(0));
        let app2 = app.clone();
        state.fetching = Some(app.rt.spawn(async move { install(&app2, updates, image).await }).abort_handle());
    }
    show(app);
}

fn cancel(app: &AppRef) {
    let Some(updates) = UPDATES.get() else { return };
    {
        let mut state = updates.state();
        if !state.settled() {
            return;
        }
        // None: it ended just now, and stays as it is.
        let Some(task) = state.fetching.take() else { return };
        task.abort();
        state.turn(Step::None);
    }
    show(app);
}

async fn install(app: &AppRef, updates: &'static Updates, image: &Path) {
    let fetched = fetch(app, updates, image).await;
    let done = {
        // Under the lock, so that Cancel comes before or after all of it.
        let mut state = updates.state();
        if state.fetching.take().is_none() {
            return;
        }
        let installed = fetched.and_then(|new| new.map(|(version, file)| file.put_in_place(image).map(|()| version)).transpose());
        if let Ok(Some(version)) = &installed {
            state.installed = Some(version.clone());
        }
        if installed.as_ref().is_err_and(file::Failed::refused) {
            state.refused = state.news(&updates.running);
        }
        state.turn(installed.as_ref().map_or_else(|why| Step::Failed(why.to_string()), |_| Step::None));
        installed
    };
    show(app);
    let app2 = app.clone();
    match done {
        Ok(Some(version)) => {
            log::info!("installed Kuragari {version} at {}", image.display());
            app.on_ui(move |w| {
                // The row says it too.
                if !row_shows(&app2, w) {
                    app2.toast_with_action(format!("Kuragari {version} is installed"), ToastKind::Success, "Restart", |app, _| restart(app));
                }
            });
        }
        Ok(None) => app.toast_info("That version was taken back, so there is nothing to update to"),
        Err(why) => {
            log::warn!("updating Kuragari: {why}{}", why.cause());
            app.on_ui(move |w| {
                if row_shows(&app2, w) {
                    return;
                }
                if why.refused() {
                    app2.toast(why.to_string(), true);
                } else {
                    app2.toast_with_action(format!("Couldn't update Kuragari. {why}"), ToastKind::Error, "Try again", |app, _| start(app));
                }
            });
        }
    }
}

/// Downloads the newest version next to `image`. Asks GitHub again first: what
/// it said may be from yesterday. `None` when there is nothing newer any more.
async fn fetch(app: &AppRef, updates: &Updates, image: &Path) -> Result<Option<(Version, file::New)>, file::Failed> {
    let release = newest(&updates.http, &address()).await.map_err(file::Failed::Unreachable)?;
    {
        // The rest of the answer waits for the daily look, which tells of it.
        let mut state = updates.state();
        state.known.learn(release.as_ref());
        if state.news(&updates.running).is_none() {
            return Ok(None);
        }
    }
    show(app);
    let Some(Release { version, build: Some(build) }) = release else { return Err(file::Failed::NoBuild) };
    let new = file::fetch(&updates.http, &build, image, &signature::keys(), |percent| {
        let mut state = updates.state();
        // Cancelled meanwhile.
        if state.fetching.is_some() {
            state.step = Step::Fetching(percent);
            drop(state);
            show(app);
        }
    })
    .await?;
    Ok(Some((version, new)))
}

/// Quits, and `main` starts the new version.
fn restart(app: &AppRef) {
    // Nothing would open again.
    if !matches!(UPDATES.get().map(|u| &u.copy), Some(Copy::AppImage(image)) if image.is_file()) {
        return app.toast(format!("Couldn't restart. {}", file::Failed::Moved), true);
    }
    RESTART.store(true, Ordering::Relaxed);
    if let Err(e) = slint::quit_event_loop() {
        log::warn!("restarting: {e}");
    }
}

/// Once all is closed: becomes the version that was installed, if the user
/// asked for a restart. Returns only when they didn't or that failed.
pub fn restart_if_asked() -> std::io::Result<()> {
    match UPDATES.get().map(|u| &u.copy) {
        Some(Copy::AppImage(image)) if RESTART.load(Ordering::Relaxed) => Err(file::start(image)),
        _ => Ok(()),
    }
}

// ----- Asking GitHub ------------------------------------------------------------------

/// A release that this computer can run.
#[derive(Debug, Clone, PartialEq)]
struct Release {
    version: Version,
    /// `None` when GitHub gives no checksum with it.
    build: Option<file::Build>,
}

/// [`NEWEST`], or a test server's in a debug build.
fn address() -> String {
    let test = if cfg!(debug_assertions) { std::env::var("KURAGARI_UPDATES_API").ok() } else { None };
    test.unwrap_or_else(|| NEWEST.into())
}

/// The newest release. `None` when there is none (GitHub says "not found"), its
/// tag isn't a version, or it has no build for this system: one for the
/// iPhone alone, say. One without a signature isn't ours to offer, not even as
/// a link.
async fn newest(http: &reqwest::Client, url: &str) -> reqwest::Result<Option<Release>> {
    #[derive(Deserialize)]
    struct Answer {
        tag_name: String,
        #[serde(default)]
        assets: Vec<Asset>,
    }
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        browser_download_url: String,
        size: u64,
        digest: Option<String>,
    }
    let answer = http.get(url).header("Accept", "application/vnd.github+json").timeout(TIMEOUT).send().await?;
    if answer.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let body = answer.error_for_status()?.bytes().await?;
    let answer = serde_json::from_slice::<Answer>(&body)
        .map_err(|e| log::warn!("GitHub's newest release: {e}"))
        .ok();
    let Some((version, assets)) = answer.and_then(|a| Some((version_of(&a.tag_name)?, a.assets))) else { return Ok(None) };
    // The name that packaging/linux/package.sh gives it.
    let name = format!("kuragari-v{version}-linux-x86_64.AppImage");
    let signature = assets.iter().find(|a| a.name == format!("{name}.minisig")).map(|a| a.browser_download_url.clone());
    let build = signature.and_then(|signature| Some((assets.into_iter().find(|a| a.name == name)?, signature)));
    // There are builds for Linux only so far.
    if cfg!(target_os = "linux") && build.is_none() {
        return Ok(None);
    }
    let build = build.and_then(|(a, signature)| {
        let sha256 = a.digest?.strip_prefix("sha256:")?.to_lowercase();
        Some(file::Build { name, url: a.browser_download_url, size: a.size, sha256, signature })
    });
    Ok(Some(Release { version, build }))
}

/// `v0.4.0` -> 0.4.0.
fn version_of(tag: &str) -> Option<Version> {
    Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()
}

#[cfg(test)]
mod tests;
