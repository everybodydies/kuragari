//! Simkl, AniList and MyAnimeList in the desktop app: the Settings cards, and what the rest
//! of the window does when something changes there. The tracking itself is
//! [`kuragari_core::tracking`], which both apps share.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use jellyfin::Item;
use kuragari_core::messages::MessageGroup;
use kuragari_core::tracking as core;
use slint::ComponentHandle;

pub(crate) use kuragari_core::tracking::*;

use crate::app::{App, AppRef, ToastKind};
use crate::toasts::ToldOf;
use crate::{AppState, AppWindow, Prefs as UiPrefs, ServiceStatus};

/// Switches "Keep rewatches on Simkl" off again if the account has none. When
/// Simkl doesn't say, the first rewatch that is sent finds out.
pub(crate) fn check_rewatches(app: &AppRef) {
    let app2 = app.clone();
    app.spawn(async { simkl_has_rewatches().await }, move |w, answer| match answer {
        Ok(Some(true)) => {}
        Ok(Some(false)) => rewatches_need_pro(&app2, w),
        Ok(None) => log::info!("Simkl doesn't say which plan the account has"),
        Err(why) => log::info!("couldn't ask Simkl for the account's plan: {why}"),
    });
}

fn rewatches_need_pro(app: &AppRef, w: &AppWindow) {
    if !crate::prefs::get().simkl_rewatches {
        return;
    }
    let u = w.global::<UiPrefs>();
    u.set_simkl_rewatches(false);
    u.invoke_changed();
    app.toast_with_action("Simkl keeps rewatches only for PRO and VIP accounts", ToastKind::Info, "See plans", |app, _| crate::open_url(app, "https://simkl.com/vip/"));
}

impl Host for App {
    fn store(&self) -> &store::Store {
        &self.store
    }

    fn rt(&self) -> &tokio::runtime::Handle {
        &self.rt
    }

    fn jf(&self) -> Option<jellyfin::Client> {
        App::jf(self)
    }

    fn cache_dir(&self) -> &Path {
        &self.paths.cache_dir
    }

    fn rules(&self) -> Rules {
        crate::prefs::get().rules()
    }

    fn shows(&self, group: MessageGroup) -> bool {
        crate::prefs::get().says(group)
    }

    fn toast(self: &Arc<Self>, message: impl Into<String>, error: bool) {
        App::toast(self, message, error);
    }

    fn tell(self: &Arc<Self>, news: News) {
        match news {
            News::Status { service, connected, busy, label } => {
                let app = self.clone();
                self.on_ui(move |w| set_status(&app, w, service, connected, busy, label));
            }
            News::Away { service, away } => {
                if away {
                    crate::internet::look(self);
                }
                self.on_ui(move |w| {
                    let st = w.global::<AppState>();
                    match service {
                        Service::Simkl => st.set_simkl_away(away),
                        Service::AniList => st.set_anilist_away(away),
                        Service::MyAnimeList => st.set_mal_away(away),
                    }
                    if !away {
                        crate::again::hurry();
                    }
                });
            }
            News::Pin { code, url, link, seconds } => self.on_ui(move |w| {
                let st = w.global::<AppState>();
                st.set_simkl_pin(code.into());
                st.set_simkl_pin_url(url.into());
                st.set_simkl_pin_link(link.into());
                st.set_simkl_pin_seconds_left(seconds);
            }),
            News::SimklV1(v1) => self.on_ui(move |w| w.global::<AppState>().set_simkl_v1(v1)),
            News::SimklClientForgotten => self.on_ui(|w| w.global::<AppState>().set_simkl_client_id("".into())),
            News::Sync(text) => self.on_ui(move |w| w.global::<AppState>().set_sync_status(text.into())),
            News::Restored => crate::downloads::check_finished_soon(),
            News::Connected(service) => {
                if service == Service::Simkl {
                    let app = self.clone();
                    self.rt.spawn(async move { crate::lists::simkl_signed_in(&app).await });
                    // It says which episodes are the last.
                    crate::calendar::changed();
                    if crate::prefs::get().simkl_rewatches {
                        // Perhaps another account than before.
                        check_rewatches(self);
                    }
                }
                crate::elsewhere::look_now();
                // Auto-download of the Watching list can start.
                crate::downloads::check_finished_soon();
            }
            News::Disconnected(service) => {
                if service == Service::Simkl {
                    crate::lists::forget_simkl(self);
                }
                crate::elsewhere::disconnected(self);
                // With neither left, finished shows are asked about instead.
                crate::downloads::check_finished_soon();
            }
            News::RatingsForgotten => self.on_ui(|w| crate::ratings::clear(w, crate::ratings::Page::Finished)),
            News::Sent => trackers_changed(self),
            News::Synced { message, group, about } => self.toast_joined(group, about, message),
            News::SendsWatched { message, offer } => {
                self.toast_undo_beside(
                    message,
                    crate::app::UNDO_DELETE,
                    move |app, _| {
                        let undone = core::undo_watched(app, offer);
                        app.toast(if undone { offer.undone() } else { "Too late to undo that".into() }, !undone);
                    },
                    // Else it would go out while the app closes. The next start asks again.
                    move |app| {
                        if !app.quitting() {
                            core::send_watched_now(offer);
                        }
                    },
                );
            }
            News::Tracked { item_id, title, told, note, message, group, about } => {
                let app = self.clone();
                self.on_ui(move |w| {
                    if !crate::player::show_tracked(w, &item_id, &note, &told) {
                        app.toast_told(group, about, message, ToldOf { title, told });
                    }
                });
            }
            News::SimklNote { catalog, id, note } => {
                let app = self.clone();
                self.rt.spawn(async move { crate::lists::simkl_note_saved(&app, catalog, id, note).await });
            }
            News::SimklRewatchesNeedPro => self.on_ui({
                let app = self.clone();
                move |w| rewatches_need_pro(&app, w)
            }),
            News::MayHaveChanged => {
                crate::titles::expire();
                trackers_changed(self);
            }
        }
    }

    fn changed(change: Change<'_>) {
        use crate::lists;
        match change {
            Change::AniListAccount => crate::calendar::forget(),
            Change::AniListEntries => {
                kuragari_core::followed::forget();
                lists::mark_stale(lists::Service::AniList);
            }
            Change::AniListSaved(entry) => {
                crate::airing::entry_saved(entry);
                lists::entry_changed(entry.media_id, entry.status);
            }
            Change::AniListRemoved(media_id) => {
                crate::airing::entry_removed(media_id);
                lists::entry_changed(media_id, None);
            }
            Change::SimklEntries => lists::mark_stale(lists::Service::Simkl),
            Change::AnimeLists => {
                crate::calendar::forget();
                lists::match_changed();
            }
        }
    }

    fn on_main(&self, f: impl FnOnce() + Send + 'static) {
        self.on_ui(|_| f());
    }

    fn open_url(self: &Arc<Self>, url: &str) {
        crate::open_url(self, url);
    }

    async fn count_down(&self, lasts: Duration) {
        App::count_down(self, lasts, |w, left| w.global::<AppState>().set_simkl_pin_seconds_left(left)).await;
    }

    fn keep_until_exit(&self, task: tokio::task::JoinHandle<()>) {
        App::keep_until_exit(self, task);
    }

    fn finished_here(self: &Arc<Self>, item: &Item) -> Option<Seen> {
        crate::elsewhere::finished_here(self, item);
        crate::rewatch::finished(self, item)
    }

    fn would_finish(self: &Arc<Self>, items: &[Item]) -> Vec<Option<Seen>> {
        crate::rewatch::would_finish(self, items)
    }

    fn kept_series(self: &Arc<Self>, id: &str) -> Option<kuragari_core::downloads::KeptSeries> {
        crate::download_info::kept(self, id)
    }

    fn unsynced_watched(&self, season_id: &str, account: &(String, String)) -> Vec<Item> {
        crate::downloads::unsynced_watched(season_id, account)
    }
}

/// The open page asks again where its title stands.
fn trackers_changed(app: &AppRef) {
    let app2 = app.clone();
    app.on_ui(move |w| {
        crate::extras::trackers_changed(&app2, w);
    });
}

fn set_status(app: &AppRef, w: &AppWindow, service: Service, connected: bool, busy: bool, label: String) {
    let st = w.global::<AppState>();
    let was_connected = match service {
        Service::Simkl => st.get_simkl(),
        Service::AniList => st.get_anilist(),
        Service::MyAnimeList => st.get_mal(),
    }
    .connected;
    let v = ServiceStatus { connected, busy, label: label.into() };
    let expired = !connected && !busy && core::has_expired(service);
    match service {
        Service::Simkl => st.set_simkl_expired(expired),
        Service::AniList => st.set_anilist_expired(expired),
        Service::MyAnimeList => st.set_mal_expired(expired),
    }
    // First: which sections Search has, among others, goes by it.
    match service {
        Service::Simkl => st.set_simkl(v),
        Service::AniList => st.set_anilist(v),
        Service::MyAnimeList => st.set_mal(v),
    }
    // Disconnected, or signed out by the service: the lists screen
    // forgets that account's lists.
    if !connected {
        let lists = match service {
            Service::Simkl => crate::lists::Service::Simkl,
            Service::AniList | Service::MyAnimeList => crate::lists::Service::AniList,
        };
        // One that wasn't connected had no part in lists that others share.
        if was_connected || !lists.connected() {
            crate::lists::signed_out(app, w, lists);
        }
        // The open page keeps what a silent service said: not from this account.
        if was_connected {
            crate::extras::trackers_switched(app, w);
        }
    }
    if service == Service::Simkl && connected != was_connected {
        crate::extras::simkl_switched(app, w);
    }
    if connected && !was_connected {
        // Where a kept page's links lead goes by what is connected.
        crate::lists::service_came();
    }
    crate::titles::expire();
    crate::lists::services_changed(app, w);
    crate::prefs::home_sources_changed(w);
}

/// Registers the Settings callbacks for the tracking services, restores saved
/// sign-ins and starts the background queue worker.
pub fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    // A saved ID that is Kuragari's own shows as an empty field ("use Kuragari's app").
    st.set_simkl_client_id(core::own_client_id(&app.store, Service::Simkl).into());
    st.set_anilist_client_id(core::own_client_id(&app.store, Service::AniList).into());
    st.set_mal_client_id(core::own_client_id(&app.store, Service::MyAnimeList).into());
    st.set_simkl_has_app(core::app_client_id(Service::Simkl).is_some());
    st.set_anilist_has_app(core::app_client_id(Service::AniList).is_some());
    st.set_anilist_redirect_url(core::anilist_redirect_url().into());
    st.set_mal_redirect_url(core::mal_redirect_url().into());
    let idle = ServiceStatus { connected: false, busy: false, label: core::LABEL_NOT_CONNECTED.into() };
    st.set_simkl(idle.clone());
    st.set_anilist(idle.clone());
    st.set_mal(idle);
    st.set_simkl_pin("".into());

    let a = app.clone();
    st.on_simkl_connect(move |cid| core::simkl_connect(&a, cid.to_string()));
    let a = app.clone();
    st.on_simkl_cancel(move || core::cancel_sign_in(&a, Service::Simkl));
    let a = app.clone();
    st.on_simkl_disconnect(move || core::disconnect(&a, Service::Simkl));
    let a = app.clone();
    st.on_anilist_connect(move |cid| core::anilist_connect(&a, cid.to_string()));
    let a = app.clone();
    st.on_anilist_cancel(move || core::cancel_sign_in(&a, Service::AniList));
    let a = app.clone();
    st.on_anilist_paste_token(move |text| core::anilist_paste(&a, text.to_string()));
    let a = app.clone();
    st.on_anilist_disconnect(move || core::disconnect(&a, Service::AniList));
    let a = app.clone();
    st.on_mal_connect(move |cid| core::mal_connect(&a, cid.to_string()));
    let a = app.clone();
    st.on_mal_cancel(move || core::cancel_sign_in(&a, Service::MyAnimeList));
    let a = app.clone();
    st.on_mal_disconnect(move || core::disconnect(&a, Service::MyAnimeList));
    let a = app.clone();
    st.on_sync_now(move || core::sync_now(&a));

    core::start(app, env!("CARGO_PKG_VERSION"));
}
