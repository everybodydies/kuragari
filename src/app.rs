//! Shared app context: the UI handle, the tokio runtime, storage, the
//! Jellyfin client and small helpers every feature module uses.
//!
//! `App` is `Send + Sync` and lives in an `Arc`. Feature modules spawn
//! network work with [`App::spawn`], whose completion closure runs on the
//! UI thread with the window, so Slint types (images, models) are only ever
//! built there.

use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use kuragari_core::messages::{About, MessageGroup, failed_downloads};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::images::ImageLoader;
pub use crate::toasts::ToastKind;
use crate::toasts::{Button, Posted, Toast, Toasts, ToldOf};
use crate::{AppState, AppWindow, Screen};

/// Where the user is. Kept as a stack for the back button.
#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    SignIn,
    Home,
    Library { id: String, name: String },
    /// An episode or season id opens its series, and becomes the series' id
    /// once that has loaded.
    Details { id: String },
    /// One episode on a page of its own (Settings > Clicking an episode).
    EpisodePage { id: String },
    /// Someone in a cast; `via` is the title they were opened from.
    Person { id: String, name: String, via: Option<crate::person::Via> },
    Search,
    Settings,
    Downloads,
    Calendar,
    /// My list: AniList's and Simkl's lists.
    Lists,
    /// Browsing AniList's or Simkl's catalogue.
    Browse { service: crate::lists::Service },
    /// An anime the library lacks, by AniList id, on the Details screen.
    Anime { id: u64 },
    /// A title the library lacks, by its card's id (`crate::titles`), on the
    /// Details screen. Becomes an `Anime` when AniList is to show it.
    Title { id: String },
    Player,
}

impl Route {
    /// The top-level pages: only one copy of each is in the stack.
    fn is_single(&self) -> bool {
        matches!(self, Route::Home | Route::Search | Route::Settings | Route::Downloads | Route::Calendar | Route::Lists | Route::Browse { .. })
    }

    pub fn screen(&self) -> Screen {
        match self {
            Route::SignIn => Screen::Signin,
            Route::Home => Screen::Home,
            Route::Library { .. } => Screen::Library,
            Route::Details { .. } | Route::EpisodePage { .. } | Route::Anime { .. } | Route::Title { .. } => Screen::Details,
            Route::Person { .. } => Screen::Person,
            Route::Search => Screen::Search,
            Route::Settings => Screen::Settings,
            Route::Downloads => Screen::Downloads,
            Route::Calendar => Screen::Calendar,
            Route::Lists => Screen::Lists,
            Route::Browse { .. } => Screen::Browse,
            Route::Player => Screen::Player,
        }
    }
}

/// The pages open, and the ones left with back.
struct Nav {
    /// Never empty; the last one shows.
    stack: Vec<Route>,
    /// What forward returns to, the page left last at the end.
    ahead: Vec<Route>,
}

impl Nav {
    fn new(route: Route) -> Nav {
        Nav { stack: vec![route], ahead: Vec::new() }
    }

    fn top(&self) -> Route {
        self.stack.last().cloned().unwrap_or(Route::Home)
    }

    fn push(&mut self, route: Route) {
        // Opening the page that already shows goes nowhere.
        if self.stack.last() == Some(&route) {
            return;
        }
        self.ahead.clear();
        if route.is_single() {
            self.stack.retain(|r| *r != route);
        }
        self.stack.push(route);
    }

    fn back(&mut self) -> Route {
        if self.stack.len() > 1
            && let Some(left) = self.stack.pop()
            // Forward doesn't start playback again.
            && left != Route::Player
        {
            self.ahead.push(left);
        }
        self.top()
    }

    /// `to` takes the place of `from`, if that is on top. What forward
    /// returns to stays.
    fn replace(&mut self, from: &Route, to: &Route) -> bool {
        if self.stack.last() != Some(from) {
            return false;
        }
        self.stack.pop();
        if to.is_single() {
            self.stack.retain(|r| r != to);
        }
        // Opened from its own page: one Back is enough.
        if self.stack.last() != Some(to) {
            self.stack.push(to.clone());
        }
        true
    }

    /// Takes out the pages under the one that shows, and those to go forward
    /// to, that are `gone`.
    fn drop_gone(&mut self, gone: impl Fn(&Route) -> bool) {
        let top = self.stack.pop();
        self.stack.retain(|r| !gone(r));
        // Opened from one that is gone, and on again: one Back is enough.
        self.stack.dedup();
        if let Some(top) = top {
            if self.stack.last() == Some(&top) {
                self.stack.pop();
            }
            self.stack.push(top);
        }
        self.ahead.retain(|r| !gone(r));
    }

    /// Skips the pages that are `gone`.
    fn forward(&mut self, gone: impl Fn(&Route) -> bool) -> Option<Route> {
        while self.ahead.pop_if(|r| gone(r)).is_some() {}
        let route = self.ahead.pop()?;
        self.stack.push(route.clone());
        Some(route)
    }
}

pub struct Paths {
    /// SQLite database and other durable files.
    pub data_dir: PathBuf,
    /// Image cache, anime lists: safe to delete.
    pub cache_dir: PathBuf,
}

pub struct App {
    pub ui: slint::Weak<AppWindow>,
    pub rt: tokio::runtime::Handle,
    pub store: store::Store,
    pub images: ImageLoader,
    pub paths: Paths,
    /// The last page shown took the place of another on the Details screen.
    pub swaps_details: AtomicBool,
    /// Stable per-install id sent to Jellyfin.
    pub device_id: String,
    /// Signed-in Jellyfin client, `None` while signed out.
    jf: RwLock<Option<jellyfin::Client>>,
    /// Signed in to Jellyfin, or out.
    pub jf_changed: tokio::sync::Notify,
    nav: Mutex<Nav>,
    toasts: Mutex<Toasts<ToastAction, Commit>>,
    /// The toasts' time is being kept ([`App::keep_time`]). Changes only while
    /// `toasts` is locked.
    keeping_time: AtomicBool,
    /// Set as Kuragari quits ([`App::flush_undo`]).
    quitting: AtomicBool,
    /// Work that should finish before the app quits: see
    /// [`App::keep_until_exit`].
    pending: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

pub type AppRef = Arc<App>;

/// A toast's button: runs on the UI thread when clicked.
type ToastAction = Box<dyn FnOnce(&AppRef, &AppWindow) + Send>;

/// What an Undo toast makes final when Undo isn't pressed (files deleted
/// for good). Runs off the UI thread.
type Commit = Box<dyn FnOnce(&AppRef) + Send>;

/// How long an Undo toast offers Undo (the pointer resting on it stops
/// the clock): most changes, and deletes, which cost more to lose.
pub const UNDO_WINDOW: Duration = Duration::from_secs(6);
pub const UNDO_DELETE: Duration = Duration::from_secs(8);
/// Steps in which the toasts' time runs (an offer's bar glides between them).
const TOAST_TICK: Duration = Duration::from_millis(100);

impl App {
    pub fn new(
        ui: slint::Weak<AppWindow>,
        rt: tokio::runtime::Handle,
        store: store::Store,
        paths: Paths,
        device_id: String,
    ) -> AppRef {
        let images = ImageLoader::new(rt.clone(), paths.cache_dir.join("images"));
        Arc::new(App {
            ui,
            rt,
            store,
            images,
            paths,
            swaps_details: AtomicBool::new(false),
            device_id,
            jf: RwLock::new(None),
            jf_changed: tokio::sync::Notify::new(),
            nav: Mutex::new(Nav::new(Route::SignIn)),
            toasts: Mutex::default(),
            keeping_time: AtomicBool::new(false),
            quitting: AtomicBool::new(false),
            pending: Mutex::new(Vec::new()),
        })
    }

    // ----- Jellyfin client ---------------------------------------------

    /// The signed-in Jellyfin client, if any.
    pub fn jf(&self) -> Option<jellyfin::Client> {
        self.jf.read().ok()?.clone()
    }

    pub fn set_jf(&self, client: Option<jellyfin::Client>) {
        if let Ok(mut g) = self.jf.write() {
            *g = client;
        }
        self.jf_changed.notify_waiters();
    }

    pub fn device_info(&self) -> jellyfin::DeviceInfo {
        jellyfin::DeviceInfo {
            client: "Kuragari".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            device: device_name(),
            device_id: self.device_id.clone(),
        }
    }

    // ----- Async helpers -------------------------------------------------

    /// Runs `fut` on the tokio runtime, then `done` on the UI thread with
    /// the window (skipped if the window is gone).
    pub fn spawn<T, F, D>(&self, fut: F, done: D)
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
        D: FnOnce(&AppWindow, T) + Send + 'static,
    {
        self.run(fut, done);
    }

    /// [`App::spawn`] for a change someone made, which quitting waits for:
    /// the window already shows it as made.
    pub fn spawn_change<T, F, D>(&self, fut: F, done: D)
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
        D: FnOnce(&AppWindow, T) + Send + 'static,
    {
        self.keep_until_exit(self.run(fut, done));
    }

    fn run<T, F, D>(&self, fut: F, done: D) -> tokio::task::JoinHandle<()>
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
        D: FnOnce(&AppWindow, T) + Send + 'static,
    {
        let ui = self.ui.clone();
        self.rt.spawn(async move {
            let value = fut.await;
            let _ = ui.upgrade_in_event_loop(move |w| done(&w, value));
        })
    }

    /// Runs `done` on the UI thread once `delay` is over. A `sleep` handed to
    /// [`App::spawn`] is made on the UI thread, which has no timer, and panics.
    pub fn after(&self, delay: Duration, done: impl FnOnce(&AppWindow) + Send + 'static) {
        self.spawn(async move { tokio::time::sleep(delay).await }, move |w, ()| done(w));
    }

    /// Lets `task` finish when the app quits (the final "playback stopped"
    /// report, queuing a scrobble): `main` waits for these, up to a limit,
    /// before it drops the runtime. Callable from any thread.
    pub fn keep_until_exit(&self, task: tokio::task::JoinHandle<()>) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.retain(|t| !t.is_finished());
            pending.push(task);
        }
    }

    /// Waits for the tasks given to [`App::keep_until_exit`], at most
    /// `limit` in all. Returns false when some didn't finish in time.
    pub async fn finish_pending(&self, limit: Duration) -> bool {
        let tasks = self.pending.lock().map(|mut p| std::mem::take(&mut *p)).unwrap_or_default();
        let all = async {
            for task in tasks {
                let _ = task.await;
            }
        };
        tokio::time::timeout(limit, all).await.is_ok()
    }

    /// Runs `f` on the UI thread. Callable from any thread.
    pub fn on_ui(&self, f: impl FnOnce(&AppWindow) + Send + 'static) {
        let _ = self.ui.upgrade_in_event_loop(move |w| f(&w));
    }

    /// Gives `show` the whole seconds left of `lasts`, on the UI thread, once
    /// a second until 0: how long a sign-in code still works. Drop it to stop.
    pub async fn count_down(&self, lasts: Duration, show: impl Fn(&AppWindow, i32) + Clone + Send + 'static) {
        let end = tokio::time::Instant::now() + lasts;
        loop {
            let left = end.saturating_duration_since(tokio::time::Instant::now()).as_secs_f64().round();
            let show = show.clone();
            self.on_ui(move |w| show(w, left as i32));
            if left <= 0.0 {
                return;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    /// Shows a toast for a few seconds, in front of the others. Callable from
    /// any thread.
    pub fn toast(self: &Arc<Self>, message: impl Into<String>, error: bool) {
        let kind = if error { ToastKind::Error } else { ToastKind::Success };
        self.show_toast(plain(message, kind));
    }

    /// A neutral notice ("You left the group"): no success check.
    pub fn toast_info(self: &Arc<Self>, message: impl Into<String>) {
        self.show_toast(plain(message, ToastKind::Info));
    }

    /// A toast that Settings can turn off with the others of its `group`. Only
    /// for what went as it should (see [`MessageGroup`]).
    pub fn toast_about(self: &Arc<Self>, group: impl Into<Option<MessageGroup>>, message: impl Into<String>) {
        self.show_toast(Toast { group: group.into(), ..plain(message, ToastKind::Success) });
    }

    /// The same as a neutral notice, without the success check.
    pub fn toast_info_about(self: &Arc<Self>, group: MessageGroup, message: impl Into<String>) {
        self.show_toast(Toast { group: Some(group), ..plain(message, ToastKind::Info) });
    }

    /// As [`App::toast_about`], but takes the place of one about the same that
    /// is still up.
    pub fn toast_joined(self: &Arc<Self>, group: Option<MessageGroup>, about: Option<About>, message: impl Into<String>) {
        self.show_toast(Toast { group, about, ..plain(message, ToastKind::Success) });
    }

    /// [`App::toast_joined`] with the services' logos in place of their names.
    pub fn toast_told(self: &Arc<Self>, group: Option<MessageGroup>, about: Option<About>, message: impl Into<String>, told: ToldOf) {
        self.show_toast(Toast { group, about, told: Some(told), ..plain(message, ToastKind::Success) });
    }

    /// A toast about how things stand with `what` now ("Back online"): it
    /// takes the place of the one that said how they stood before, also of an
    /// error.
    pub fn toast_latest(self: &Arc<Self>, what: &str, message: impl Into<String>, kind: ToastKind) {
        self.show_toast(Toast { about: Some(About::latest(what)), ..plain(message, kind) });
    }

    /// [`App::toast_latest`] with a button, as in [`App::toast_with_action`].
    pub fn toast_latest_with_action(
        self: &Arc<Self>,
        what: &str,
        message: impl Into<String>,
        kind: ToastKind,
        label: &str,
        action: impl Fn(&AppRef, &AppWindow) + Send + 'static,
    ) {
        let toast = with_button(message, kind, label, Box::new(action), None);
        self.show_toast(Toast { about: Some(About::latest(what)), ..toast });
    }

    /// Says which downloads failed, together with those that did just before.
    pub fn toast_failed_downloads(self: &Arc<Self>, failed: &[(String, String)]) {
        if let Some((message, about)) = failed_downloads(failed) {
            self.show_toast(Toast { about: Some(about), ..plain(message, ToastKind::Error) });
        }
    }

    /// A toast with a button at its end ("Try again", "Settings"). An
    /// "Undo" button gets the Undo toast's countdown and Ctrl+Z (see
    /// [`App::toast_undo`], here with nothing to commit).
    pub fn toast_with_action(
        self: &Arc<Self>,
        message: impl Into<String>,
        kind: ToastKind,
        label: &str,
        action: impl Fn(&AppRef, &AppWindow) + Send + 'static,
    ) {
        let mut toast = with_button(message, kind, label, Box::new(action), None);
        if label == "Undo" {
            (toast.undo, toast.about) = (Some(UNDO_WINDOW), Some(last_change()));
        }
        self.show_toast(toast);
    }

    /// A toast that offers Undo for `window` (the pointer resting on the
    /// stack stops the clock; Ctrl+Z presses the front one). Exactly one of
    /// the two runs: `undo` on the UI thread when Undo is pressed, or `commit`
    /// once the offer ends any other way: time up, closed, or the app quitting
    /// ([`App::flush_undo`]). `commit` runs off the UI thread. Pass a no-op
    /// commit when the change is already final and Undo just takes it back (a
    /// settings reset). The next such offer ends this one, since its Undo
    /// would bring back what was there before both changes; for changes that
    /// have nothing to do with each other there is
    /// [`App::toast_undo_beside`]. Returns the offer's number, for
    /// [`App::dismiss_toast`].
    pub fn toast_undo(
        self: &Arc<Self>,
        message: impl Into<String>,
        window: Duration,
        undo: impl FnOnce(&AppRef, &AppWindow) + Send + 'static,
        commit: impl FnOnce(&AppRef) + Send + 'static,
    ) -> u64 {
        self.show_toast(Toast { about: Some(last_change()), ..offer(message, window, undo, commit) })
    }

    /// As [`App::toast_undo`], for a change that can be taken back whatever
    /// came after it, such as a delete: it stands beside other offers.
    pub fn toast_undo_beside(
        self: &Arc<Self>,
        message: impl Into<String>,
        window: Duration,
        undo: impl FnOnce(&AppRef, &AppWindow) + Send + 'static,
        commit: impl FnOnce(&AppRef) + Send + 'static,
    ) -> u64 {
        self.show_toast(offer(message, window, undo, commit))
    }

    fn toasts(&self) -> std::sync::MutexGuard<'_, Toasts<ToastAction, Commit>> {
        self.toasts.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a toast offers Undo now.
    pub fn undo_offered(&self) -> bool {
        self.toasts().undo_offered()
    }

    /// Runs the commits of the open Undo offers now and waits for them.
    /// Called from `main` as Kuragari quits, so a delayed delete is never
    /// lost. All at once: a request may wait for Seerr for a while.
    pub fn flush_undo(self: &Arc<Self>) {
        self.quitting.store(true, Ordering::SeqCst);
        let commits = self.toasts().quit();
        std::thread::scope(|s| {
            for commit in commits {
                s.spawn(move || commit(self));
            }
        });
    }

    /// Kuragari is quitting: work handed to background tasks now may never run.
    pub fn quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    /// Carries out an offer that ended, in the background (and waited for at
    /// quit).
    fn carry_out(self: &Arc<Self>, commit: Option<Commit>) {
        if let Some(commit) = commit {
            let app = self.clone();
            let task = self.rt.spawn_blocking(move || commit(&app));
            self.keep_until_exit(self.rt.spawn(async move {
                let _ = task.await;
            }));
        }
    }

    /// Returns its number, 0 if the user doesn't want it.
    fn show_toast(self: &Arc<Self>, toast: AppToast) -> u64 {
        if !toast.wanted(|group| crate::prefs::get().says(group)) {
            return 0;
        }
        if toast.kind == ToastKind::Error {
            log::warn!("{}", toast.message);
        }
        let (Posted { number, ended }, kept) = {
            let mut toasts = self.toasts();
            (toasts.post(toast), self.keeping_time.swap(true, Ordering::SeqCst))
        };
        self.carry_out(ended);
        self.show_toasts();
        if !kept {
            let app = self.clone();
            self.rt.spawn(async move { app.keep_time().await });
        }
        number
    }

    /// Brings the window's stack in line with what is up.
    fn show_toasts(self: &Arc<Self>) {
        let app = self.clone();
        self.on_ui(move |w| {
            let up = app.toasts().shown();
            crate::toast_rows::show(w, &up);
        });
    }

    /// Lets the toasts' time run until none is left.
    async fn keep_time(self: Arc<Self>) {
        let mut last = std::time::Instant::now();
        loop {
            tokio::time::sleep(TOAST_TICK).await;
            let (tx, rx) = tokio::sync::oneshot::channel();
            self.on_ui(move |w| {
                let _ = tx.send((w.global::<AppState>().get_toasts_held(), w.window().is_minimized()));
            });
            // The window is gone: quitting, where flush_undo runs.
            let Ok((held, away)) = rx.await else { return };
            // Not what went by while the window hung or the computer slept.
            let time = last.elapsed().min(3 * TOAST_TICK);
            last = std::time::Instant::now();
            let (commits, changed, over) = {
                let mut toasts = self.toasts();
                let before = toasts.len();
                let commits = toasts.pass(time, held, away);
                // Only an Undo offer shows its time.
                let changed = toasts.len() != before || (toasts.undo_offered() && !held);
                let over = toasts.len() == 0;
                if over {
                    self.keeping_time.store(false, Ordering::SeqCst);
                }
                (commits, changed, over)
            };
            for commit in commits {
                self.carry_out(Some(commit));
            }
            if changed {
                self.show_toasts();
            }
            if over {
                return;
            }
        }
    }

    /// Ends the toast with this number, if it is still up (its close button,
    /// or what it says no longer applies). An Undo offer becomes final.
    pub fn dismiss_toast(self: &Arc<Self>, number: u64) {
        let commit = self.toasts().end(number);
        self.carry_out(commit);
        self.show_toasts();
    }

    /// The button of the toast with this number.
    fn press_toast(self: &Arc<Self>, number: u64) {
        let action = self.toasts().press(number);
        self.show_toasts();
        if let (Some(action), Some(w)) = (action, self.ui.upgrade()) {
            action(self, &w);
        }
    }

    /// Ctrl+Z: Undo on the front offer.
    fn press_undo(self: &Arc<Self>) {
        let offer = self.toasts().front_offer();
        if let Some(number) = offer {
            self.press_toast(number);
        }
    }

    // ----- Navigation ----------------------------------------------------

    pub fn route(&self) -> Route {
        self.nav.lock().map(|n| n.top()).unwrap_or(Route::Home)
    }

    /// Pushes a route and shows its screen. Pushing the route that is
    /// already on top replaces it.
    pub fn push(&self, w: &AppWindow, route: Route) {
        if let Ok(mut nav) = self.nav.lock() {
            nav.push(route.clone());
        }
        self.show(w, &route);
    }

    /// `push` for a page chosen in the rail: one that already shows goes to
    /// its top.
    pub fn choose(&self, w: &AppWindow, route: Route) {
        if self.route() == route {
            self.to_top(w);
        }
        self.push(w, route);
    }

    /// Scrolls the page that shows to its top.
    pub fn to_top(&self, w: &AppWindow) {
        let st = w.global::<AppState>();
        st.set_page_to_top(st.get_page_to_top().wrapping_add(1));
    }

    /// The page that shows as `screen`, or did last of those Back leads to.
    pub fn last_as(&self, screen: Screen) -> Option<Route> {
        self.nav.lock().ok()?.stack.iter().rev().find(|r| r.screen() == screen).cloned()
    }

    /// The page Back leads to.
    pub fn below(&self) -> Option<Route> {
        let nav = self.nav.lock().ok()?;
        nav.stack.iter().rev().nth(1).cloned()
    }

    /// Whether `route` is open, also under other pages.
    pub fn is_behind(&self, route: &Route) -> bool {
        self.nav.lock().is_ok_and(|nav| nav.stack.contains(route))
    }

    /// The page on top, opened as `from`, turned out to be `to`. False when
    /// another page is on top by now.
    pub fn replace(&self, w: &AppWindow, from: &Route, to: Route) -> bool {
        if !self.nav.lock().is_ok_and(|mut nav| nav.replace(from, &to)) {
            return false;
        }
        crate::again::moved(from, &to);
        self.show(w, &to);
        true
    }

    /// The page opened as `from` (an episode or season) turned out to be the
    /// series `to`: coming back to it, or reloading it, is about the series.
    /// Opened from that series' own page, it takes that page's place.
    pub fn settle_details(&self, w: &AppWindow, from: &str, to: &str) {
        if let Ok(mut nav) = self.nav.lock() {
            settle(&mut nav.stack, from, to);
            w.global::<AppState>().set_can_go_back(nav.stack.len() > 1);
        }
        crate::again::moved(&Route::Details { id: from.into() }, &Route::Details { id: to.into() });
    }

    /// An episode's own page was opened by the id of one of its versions: it
    /// is the page of the episode, `to`, from now on.
    pub fn settle_episode_page(&self, from: &str, to: &str) {
        if let Ok(mut nav) = self.nav.lock()
            && let Some(page) = nav.stack.iter_mut().rfind(|r| matches!(r, Route::EpisodePage { id } if id == from))
        {
            *page = Route::EpisodePage { id: to.to_string() };
        }
        crate::again::moved(&Route::EpisodePage { id: from.into() }, &Route::EpisodePage { id: to.into() });
    }

    /// Replaces the whole stack, e.g. after sign-in or sign-out.
    pub fn reset(&self, w: &AppWindow, route: Route) {
        if let Ok(mut nav) = self.nav.lock() {
            *nav = Nav::new(route.clone());
        }
        crate::again::forget();
        crate::late::forget();
        self.show(w, &route);
    }

    /// Pops the top route. Returns the route now on top.
    pub fn pop(&self, w: &AppWindow) -> Route {
        let top = self.nav.lock().map(|mut n| n.back()).unwrap_or(Route::Home);
        self.show(w, &top);
        top
    }

    /// The pages that are `gone` aren't come back to. The one that shows stays.
    pub fn drop_gone(&self, w: &AppWindow, gone: impl Fn(&Route) -> bool) {
        if let Ok(mut nav) = self.nav.lock() {
            nav.drop_gone(gone);
            w.global::<AppState>().set_can_go_back(nav.stack.len() > 1);
        }
    }

    /// Returns to the page last left with `pop`, if no other was opened
    /// since, skipping those that are `gone`. Returns its route.
    pub fn forward(&self, w: &AppWindow, gone: impl Fn(&Route) -> bool) -> Option<Route> {
        let route = self.nav.lock().ok()?.forward(gone)?;
        self.show(w, &route);
        Some(route)
    }

    fn show(&self, w: &AppWindow, route: &Route) {
        let st = w.global::<AppState>();
        let depth = self.nav.lock().map(|n| n.stack.len()).unwrap_or(1);
        st.set_can_go_back(depth > 1 && !matches!(route, Route::SignIn));
        st.set_current_library_id(match route {
            Route::Library { id, .. } => id.as_str().into(),
            _ => "".into(),
        });
        // One title's page after another: the screen stays, so the page
        // fades out by itself (library::after_leaving).
        self.swaps_details.store(
            st.get_screen() == Screen::Details && route.screen() == Screen::Details,
            Ordering::SeqCst,
        );
        st.set_screen(route.screen());
        crate::again::shown();
    }
}

fn settle(nav: &mut Vec<Route>, from: &str, to: &str) {
    let to = Route::Details { id: to.to_string() };
    let Some(i) = nav.iter().rposition(|r| matches!(r, Route::Details { id } if id == from)) else { return };
    if i > 0 && nav[i - 1] == to {
        nav.remove(i);
    } else {
        nav[i] = to;
    }
}

type AppToast = Toast<ToastAction, Commit>;

fn plain(message: impl Into<String>, kind: ToastKind) -> AppToast {
    Toast { message: message.into(), told: None, kind, button: None, undo: None, group: None, about: None }
}

fn offer(
    message: impl Into<String>,
    window: Duration,
    undo: impl FnOnce(&AppRef, &AppWindow) + Send + 'static,
    commit: impl FnOnce(&AppRef) + Send + 'static,
) -> AppToast {
    let toast = with_button(message, ToastKind::Success, "Undo", Box::new(undo), Some(Box::new(commit)));
    Toast { undo: Some(window), ..toast }
}

fn with_button(message: impl Into<String>, kind: ToastKind, label: &str, action: ToastAction, commit: Option<Commit>) -> AppToast {
    Toast { button: Some(Button { label: label.into(), action, commit }), ..plain(message, kind) }
}

/// What a plain Undo offer is about: only the last change can be taken back.
fn last_change() -> About {
    About::latest("the last change")
}

/// The toasts' buttons, and Ctrl+Z.
pub fn init_toast(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    st.on_toast_pressed({
        let app = app.clone();
        move |number| app.press_toast(number as u64)
    });
    st.on_toast_dismissed({
        let app = app.clone();
        move |number| app.dismiss_toast(number as u64)
    });
    st.on_toast_undo_pressed({
        let app = app.clone();
        move || app.press_undo()
    });
}

/// Host name for the Jellyfin device list.
fn device_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "Desktop".into())
}

/// Brings the window to the front, for a click outside it (the media panel,
/// a notification). Wayland may only mark it as wanting attention.
pub fn raise(w: &AppWindow) {
    use slint::winit_030::WinitWindowAccessor;
    w.window().with_winit_window(|win| {
        win.set_minimized(false);
        win.focus_window();
    });
}

/// Whether the window is the one in use: it has the keyboard. In the
/// background, minimised or not made yet, it isn't.
pub fn in_use(w: &AppWindow) -> bool {
    use slint::winit_030::WinitWindowAccessor;
    w.window().with_winit_window(|win| win.has_focus()).unwrap_or(false)
}

// ----- Model helpers -------------------------------------------------------

pub fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// Brings `current` up to date with `rows`. While it lists the same things
/// (by `key`, in the same order) only the rows that changed are written, so
/// their controls stay and animate the change; a new model would build them
/// again, already changed. Returns the model to set when the list differs.
pub fn sync_model<T: Clone + PartialEq + 'static, K: PartialEq>(
    current: &ModelRc<T>,
    rows: Vec<T>,
    key: impl Fn(&T) -> K,
) -> Option<ModelRc<T>> {
    if !current.iter().map(|r| key(&r)).eq(rows.iter().map(&key)) {
        return Some(model(rows));
    }
    for (i, row) in rows.into_iter().enumerate() {
        if current.row_data(i).as_ref() != Some(&row) {
            current.set_row_data(i, row);
        }
    }
    None
}

/// Turns `current` into `rows` row by row, for a list some things joined,
/// left or moved in: the cards of those that stay are kept, and only the
/// others are built. Returns the model to set when the two have nothing in
/// common: that is another list.
pub fn edit_model<T: Clone + PartialEq + 'static, K: PartialEq>(
    current: &ModelRc<T>,
    rows: Vec<T>,
    key: impl Fn(&T) -> K,
) -> Option<ModelRc<T>> {
    let Some(rows_now) = current.as_any().downcast_ref::<VecModel<T>>() else { return Some(model(rows)) };
    let keys: Vec<K> = rows.iter().map(&key).collect();
    let n = keys.len();
    let mut have: Vec<K> = current.iter().map(|r| key(&r)).collect();
    if !have.iter().any(|k| keys.contains(k)) {
        return Some(model(rows));
    }
    for i in (0..have.len()).rev() {
        if !keys.contains(&have[i]) {
            have.remove(i);
            rows_now.remove(i);
        }
    }
    for (i, (row, k)) in rows.into_iter().zip(keys).enumerate() {
        // One that moved further down: the ones after it stay.
        if have.get(i).is_some_and(|h| *h != k) && have.get(i + 1) == Some(&k) {
            have.remove(i);
            rows_now.remove(i);
        }
        if have.get(i) == Some(&k) {
            if current.row_data(i).as_ref() != Some(&row) {
                rows_now.set_row_data(i, row);
            }
            continue;
        }
        if let Some(from) = have.iter().skip(i).position(|h| *h == k) {
            have.remove(i + from);
            rows_now.remove(i + from);
        }
        have.insert(i, k);
        rows_now.insert(i, row);
    }
    // One listed twice before, and once now.
    while rows_now.row_count() > n {
        rows_now.remove(rows_now.row_count() - 1);
    }
    None
}

/// Updates every row of `model` for which `matches` is true.
pub fn update_rows<T: Clone + 'static>(
    model: &ModelRc<T>,
    matches: impl Fn(&T) -> bool,
    update: impl Fn(&mut T),
) {
    for i in 0..model.row_count() {
        if let Some(mut row) = model.row_data(i)
            && matches(&row)
        {
            update(&mut row);
            model.set_row_data(i, row);
        }
    }
}

pub(crate) use kuragari_core::errors::log_failure;

#[cfg(test)]
mod tests {
    /// `spawn(sleep(..))` compiles, but panics on the UI thread.
    #[test]
    fn timers_start_on_the_runtime() {
        fn look(dir: &std::path::Path) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    look(&path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let code: String = std::fs::read_to_string(&path).unwrap().split_whitespace().collect();
                    let found = ["sleep", "timeout"].iter().any(|t| code.contains(&format!(".spawn(tokio::time::{t}(")));
                    assert!(!found, "{}: use App::after, or make the timer in an async block", path.display());
                }
            }
        }
        look(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
    }

    #[test]
    fn quitting_waits_for_a_change_on_its_way_to_the_server() {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        use std::time::Duration;
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let dir = std::env::temp_dir();
        let paths = super::Paths { data_dir: dir.clone(), cache_dir: dir };
        let app = super::App::new(slint::Weak::default(), rt.handle().clone(), store::Store::open_in_memory().unwrap(), paths, "test".into());
        let arrived = std::sync::Arc::new(AtomicBool::new(false));
        let there = arrived.clone();
        app.spawn_change(
            async move {
                tokio::time::sleep(Duration::from_millis(50)).await;
                there.store(true, SeqCst);
            },
            |_, ()| {},
        );
        assert!(rt.block_on(app.finish_pending(Duration::from_secs(10))) && arrived.load(SeqCst));
    }

    #[test]
    fn a_changed_list_keeps_the_rows_that_stay() {
        let edit = |from: &[&'static str], to: &[&'static str]| {
            let m = super::model(from.to_vec());
            let replaced = super::edit_model(&m, to.to_vec(), |r| *r).is_some();
            (replaced, slint::Model::iter(&m).collect::<Vec<_>>())
        };
        for (from, to) in [
            (vec!["a", "b", "c", "d"], vec!["a", "c", "d"]),
            (vec!["a", "b"], vec!["x", "a", "y", "b", "z"]),
            (vec!["a", "b", "c", "d"], vec!["b", "c", "d", "a"]),
            (vec!["a", "b", "c", "d"], vec!["d", "c", "b", "a"]),
            (vec!["a", "a", "b"], vec!["b", "a"]),
            (vec!["a", "b"], vec!["a", "b", "a"]),
        ] {
            assert_eq!(edit(&from, &to), (false, to));
        }
        // Another list, or none: a new model.
        assert!(edit(&["a", "b"], &["c"]).0);
        assert!(edit(&["a"], &[]).0);
        assert!(edit(&[], &["a"]).0);
    }

    use super::*;

    fn details(id: &str) -> Route {
        Route::Details { id: id.into() }
    }

    #[test]
    fn a_page_whose_title_was_deleted_isnt_come_back_to() {
        let gone = |r: &Route| *r == details("gone");
        let mut nav = Nav::new(Route::Home);
        for route in [details("show"), details("gone"), details("show"), details("gone"), details("other")] {
            nav.push(route);
        }
        nav.back();
        nav.drop_gone(gone);
        // The one that shows stays until it is left.
        assert_eq!(nav.stack, [Route::Home, details("show"), details("gone")]);
        assert_eq!(nav.back(), details("show"));
        assert_eq!(nav.ahead, [details("other"), details("gone")]);
        nav.drop_gone(gone);
        assert_eq!(nav.ahead, [details("other")]);
    }

    #[test]
    fn a_browse_that_takes_the_others_place_is_there_once() {
        let of = |service| Route::Browse { service };
        let (anilist, simkl) = (of(crate::lists::Service::AniList), of(crate::lists::Service::Simkl));
        let mut nav = Nav::new(Route::Home);
        for route in [simkl.clone(), details("film"), Route::Lists, anilist.clone()] {
            nav.push(route);
        }
        assert!(nav.replace(&anilist, &simkl));
        assert_eq!(nav.stack, [Route::Home, details("film"), Route::Lists, simkl]);
    }

    #[test]
    fn forward_returns_to_the_pages_left_with_back() {
        let mut nav = Nav::new(Route::Home);
        nav.push(Route::Search);
        nav.push(details("show"));
        assert_eq!(nav.forward(|_| false), None);
        assert_eq!(nav.back(), Route::Search);
        assert_eq!(nav.back(), Route::Home);
        // Nothing further back: that isn't a page left.
        assert_eq!(nav.back(), Route::Home);
        assert_eq!(nav.forward(|_| false), Some(Route::Search));
        assert_eq!(nav.forward(|_| false), Some(details("show")));
        assert_eq!(nav.forward(|_| false), None);
        assert_eq!(nav.stack, [Route::Home, Route::Search, details("show")]);
    }

    #[test]
    fn opening_another_page_forgets_the_ones_ahead() {
        let mut nav = Nav::new(Route::Home);
        nav.push(details("show"));
        nav.back();
        // Home again, from Home.
        nav.push(Route::Home);
        assert_eq!(nav.forward(|_| false), Some(details("show")));
        nav.back();
        nav.push(Route::Settings);
        assert_eq!(nav.forward(|_| false), None);
        assert_eq!(nav.stack, [Route::Home, Route::Settings]);
    }

    #[test]
    fn a_page_that_turns_out_to_be_another_takes_its_place() {
        let title = Route::Title { id: "tv:1".into() };
        let anime = Route::Anime { id: 7 };
        let mut nav = Nav::new(Route::Home);
        nav.push(title.clone());
        nav.push(details("show"));
        nav.back();
        assert!(nav.replace(&title, &anime));
        assert_eq!(nav.stack, [Route::Home, anime.clone()]);
        assert_eq!(nav.forward(|_| false), Some(details("show")));
        // Left meanwhile: nothing changes.
        assert!(!nav.replace(&title, &anime));
        // Opened from the page it turns out to be: that shows once.
        nav.back();
        nav.push(title.clone());
        assert!(nav.replace(&title, &anime));
        assert_eq!(nav.stack, [Route::Home, anime]);
    }

    #[test]
    fn forward_does_not_reopen_the_player() {
        let mut nav = Nav::new(Route::Home);
        nav.push(details("show"));
        nav.push(Route::Player);
        assert_eq!(nav.back(), details("show"));
        assert_eq!(nav.forward(|_| false), None);
        assert_eq!(nav.back(), Route::Home);
        assert_eq!(nav.forward(|_| false), Some(details("show")));
    }

    #[test]
    fn forward_skips_pages_that_are_gone() {
        let show = details("deleted");
        let mut nav = Nav::new(Route::Downloads);
        nav.push(show.clone());
        nav.push(details("show"));
        nav.back();
        nav.back();
        assert_eq!(nav.forward(|r| *r == show), Some(details("show")));
        assert_eq!(nav.stack, [Route::Downloads, details("show")]);
        nav.back();
        assert_eq!(nav.forward(|_| true), None);
        assert_eq!(nav.stack, [Route::Downloads]);
    }

    #[test]
    fn an_opened_episode_becomes_its_series() {
        let mut nav = vec![Route::Home, details("ep")];
        settle(&mut nav, "ep", "show");
        assert_eq!(nav, [Route::Home, details("show")]);
        // The player opened on top while it loaded.
        let mut nav = vec![Route::Home, details("ep"), Route::Player];
        settle(&mut nav, "ep", "show");
        assert_eq!(nav, [Route::Home, details("show"), Route::Player]);
    }

    #[test]
    fn an_episode_opened_over_its_series_takes_its_place() {
        let mut nav = vec![Route::Home, details("show"), details("ep")];
        settle(&mut nav, "ep", "show");
        assert_eq!(nav, [Route::Home, details("show")]);
    }

    #[test]
    fn an_episode_page_stays() {
        let page = Route::EpisodePage { id: "ep".into() };
        let mut nav = vec![details("show"), page.clone()];
        settle(&mut nav, "ep", "show");
        assert_eq!(nav, [details("show"), page]);
    }

    #[test]
    fn sync_model_updates_in_place_while_the_list_is_the_same() {
        let current = model(vec![(1, false), (2, false)]);
        assert!(sync_model(&current, vec![(1, false), (2, true)], |r| r.0).is_none());
        assert_eq!(current.iter().collect::<Vec<_>>(), [(1, false), (2, true)]);
    }

    #[test]
    fn sync_model_replaces_a_list_that_differs() {
        let current = model(vec![(1, false), (2, false)]);
        for rows in [vec![(2, false), (1, false)], vec![(1, false)], vec![(1, false), (2, false), (3, false)]] {
            let new = sync_model(&current, rows.clone(), |r| r.0).expect("a new model");
            assert_eq!(new.iter().collect::<Vec<_>>(), rows);
        }
        assert_eq!(current.iter().collect::<Vec<_>>(), [(1, false), (2, false)]);
    }
}
