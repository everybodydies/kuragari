//! Whose lists: all services have one screen between them, My list. What is
//! on MyAnimeList is read along with AniList's, or instead of it.
//! What each service loaded ([`Lists`]) and the screen's Filter & sort menu
//! are kept here; `AppState.lists-*` has what the screen shows of them.

use std::collections::BTreeMap;

use kuragari_core::my_list::AnimeOn;

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Service {
    /// The anime lists: AniList's, with what is on MyAnimeList, or only that.
    AniList,
    Simkl,
}

pub(super) static ANILIST: Lists = Lists::new();
pub(super) static SIMKL: Lists = Lists::new();

/// One service's lists.
pub(super) struct Lists {
    /// Bumped by every load and by sign-outs.
    pub loads: AtomicU64,
    /// A match was corrected since the lists were loaded.
    pub stale: AtomicBool,
    /// Bumped when the lists changed there, or may have.
    pub changes: AtomicU64,
    /// The load that nobody has asked to see yet, and `changes` as it began.
    ahead: Mutex<Option<(u64, u64)>>,
    pub state: Mutex<Option<Loaded>>,
    view: Mutex<View>,
}

#[derive(Debug, Default)]
struct View {
    loading: bool,
    error: String,
}

/// The Filter & sort menu, kept across visits, and whose lists it is for.
static MENU: Mutex<Option<(Vec<Service>, Menu)>> = Mutex::new(None);
/// Its picks as they are saved, also those of a group it lacks for now.
static PICKS: Mutex<filters::Saved> = Mutex::new(filters::Saved { picked: BTreeMap::new(), descending: BTreeMap::new() });
/// Where they are saved.
pub(super) const FILTERS_KEY: &str = "my_list_filters";

impl Lists {
    const fn new() -> Lists {
        Lists {
            loads: AtomicU64::new(0),
            stale: AtomicBool::new(false),
            changes: AtomicU64::new(0),
            ahead: Mutex::new(None),
            state: Mutex::new(None),
            view: Mutex::new(View { loading: false, error: String::new() }),
        }
    }

    fn view<T>(&self, f: impl FnOnce(&mut View) -> T) -> T {
        f(&mut self.view.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn error(&self) -> String {
        self.view(|v| v.error.clone())
    }

    pub fn loading(&self) -> bool {
        self.view(|v| v.loading)
    }

    /// The load that just began is for later.
    pub fn is_ahead(&self) {
        *self.ahead.lock().unwrap_or_else(|e| e.into_inner()) = Some((self.loads.load(Ordering::SeqCst), self.changes.load(Ordering::SeqCst)));
    }

    /// Whether the lists were being loaded ahead until now, and nothing
    /// changed since that began. From here on it is a load like any other.
    pub fn take_ahead(&self) -> bool {
        let now = (self.loads.load(Ordering::SeqCst), self.changes.load(Ordering::SeqCst));
        self.ahead.lock().unwrap_or_else(|e| e.into_inner()).take() == Some(now)
    }

    pub fn loaded(&self) -> bool {
        self.state.lock().is_ok_and(|s| s.is_some())
    }
}

/// The services whose lists My list shows.
pub(super) fn services() -> Vec<Service> {
    in_use(Service::connected, anime_on())
}

/// Those that are connected. The anime lists have only anime, which can be on Simkl
/// alone while that is connected too.
fn in_use(connected: impl Fn(Service) -> bool, anime: AnimeOn) -> Vec<Service> {
    let anilist = anime.on_anime_list() || !connected(Service::Simkl);
    Service::ALL.into_iter().filter(|s| connected(*s) && (*s != Service::AniList || anilist)).collect()
}

/// Where anime shows from: the setting, of the services that are there.
pub(crate) fn anime_on() -> AnimeOn {
    crate::tracking::anime_now()
}

pub(super) fn with_menu<T>(f: impl FnOnce(&mut Menu) -> T) -> T {
    let services = services();
    let mut menu = MENU.lock().unwrap_or_else(|e| e.into_inner());
    // A service came or went since.
    if menu.as_ref().is_some_and(|(of, _)| *of != services) {
        *menu = None;
    }
    let (_, menu) = menu.get_or_insert_with(|| {
        let mut menu = filters::lists_menu(services.contains(&Service::Simkl), services.len() > 1);
        menu.restore(&PICKS.lock().unwrap_or_else(|e| e.into_inner()));
        (services, menu)
    });
    f(menu)
}

/// What to save of the menu after a pick.
pub(super) fn picks() -> filters::Saved {
    let now = with_menu(|m| m.save());
    let mut picks = PICKS.lock().unwrap_or_else(|e| e.into_inner());
    *picks = now.or_keep(std::mem::take(&mut picks));
    picks.clone()
}

pub(super) fn restore(saved: filters::Saved) {
    with_menu(|m| m.restore(&saved));
    *PICKS.lock().unwrap_or_else(|e| e.into_inner()) = saved;
}

/// Why nothing shows, while no service could be read. A failure of one of
/// two is said in the bar instead.
fn error() -> String {
    let services = services();
    if services.is_empty() {
        return "Connect AniList, MyAnimeList or Simkl in Settings > Tracking to see your lists here.".into();
    }
    services.into_iter().map(|s| s.lists().error()).find(|e| !e.is_empty()).unwrap_or_default()
}

/// Puts what loads and what failed on the screen.
pub(super) fn show_state(w: &AppWindow) {
    let st = w.global::<AppState>();
    st.set_lists_loading(services().iter().any(|s| s.lists().loading()));
    let error = error();
    st.set_lists_error_fix(settings_fix(&error).into());
    st.set_lists_error(error.into());
}

impl Service {
    pub(super) const ALL: [Service; 2] = [Service::AniList, Service::Simkl];

    /// As it is called for the user: of the anime lists the first one.
    pub fn name(self) -> &'static str {
        match self {
            Service::AniList => crate::tracking::anime_service().name(),
            Service::Simkl => "Simkl",
        }
    }

    pub(super) fn other(self) -> Service {
        match self {
            Service::AniList => Service::Simkl,
            Service::Simkl => Service::AniList,
        }
    }

    /// By its [`Service::name`], as the window says it.
    pub(super) fn named(name: &str) -> Option<Service> {
        match name {
            "Simkl" => Some(Service::Simkl),
            "AniList" | "MyAnimeList" => Some(Service::AniList),
            _ => None,
        }
    }

    pub(super) fn lists(self) -> &'static Lists {
        match self {
            Service::AniList => &ANILIST,
            Service::Simkl => &SIMKL,
        }
    }

    pub(crate) fn connected(self) -> bool {
        match self {
            Service::AniList => crate::tracking::anilist_client().is_some(),
            Service::Simkl => crate::tracking::simkl_client().is_some(),
        }
    }

    /// The same service, as the code both apps share has it.
    pub(super) fn tracked(self) -> crate::tracking::Service {
        match self {
            Service::AniList => crate::tracking::Service::AniList,
            Service::Simkl => crate::tracking::Service::Simkl,
        }
    }

    pub(super) fn not_connected(self) -> &'static str {
        match self {
            Service::AniList => ANILIST_NOT_CONNECTED,
            Service::Simkl => SIMKL_NOT_CONNECTED,
        }
    }

    pub(super) fn set_loading(self, w: &AppWindow, loading: bool) {
        self.lists().view(|v| v.loading = loading);
        show_state(w);
    }

    pub(super) fn set_error(self, w: &AppWindow, error: &str) {
        self.lists().view(|v| v.error = error.to_owned());
        show_state(w);
    }
}

/// The name of the open list.
pub(super) fn open_list(st: &AppState) -> Option<String> {
    let i = usize::try_from(st.get_lists_tab()).unwrap_or(0);
    st.get_list_tabs().row_data(i).map(|t| t.name.to_string())
}

/// Empties the screen: nothing of the lists it showed stays.
pub(super) fn blank(w: &AppWindow) {
    let st = w.global::<AppState>();
    st.set_list_tabs(model(Vec::new()));
    st.set_lists_tab(0);
    st.set_lists_have(model(Vec::new()));
    st.set_lists_missing(model(Vec::new()));
    st.set_lists_total(0);
    st.set_lists_summary(SharedString::new());
    late::over(About::MyList);
    st.set_lists_note(SharedString::new());
}

/// Forgets what `service` loaded.
pub(super) fn forget(w: &AppWindow, service: Service) {
    let lists = service.lists();
    lists.loads.fetch_add(1, Ordering::SeqCst);
    again::done(Part::MyList(service));
    if let Ok(mut s) = lists.state.lock() {
        *s = None;
    }
    service.set_loading(w, false);
    service.set_error(w, "");
    // The other service's titles are put back by the next [`render`].
    blank(w);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connected_service_is_left_out_only_for_the_other() {
        use Service::{AniList, Simkl};
        assert_eq!(in_use(|_| true, AnimeOn::TOGETHER), [AniList, Simkl]);
        assert_eq!(in_use(|_| true, AnimeOn { simkl: false, mal: false, ..AnimeOn::TOGETHER }), [AniList, Simkl], "it has the movies and shows");
        assert_eq!(in_use(|_| true, AnimeOn { mal: false, ..AnimeOn::NOT_ANILIST }), [Simkl]);
        assert_eq!(in_use(|_| true, AnimeOn::NOT_ANILIST), [AniList, Simkl], "MyAnimeList has some");
        assert_eq!(in_use(|s| s == AniList, AnimeOn { mal: false, ..AnimeOn::NOT_ANILIST }), [AniList], "Simkl was signed out since");
        assert_eq!(in_use(|_| false, AnimeOn::TOGETHER), []);
    }
}
