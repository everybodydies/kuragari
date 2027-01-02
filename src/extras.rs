//! The extra sections of the details page, filled in after the page itself:
//! file quality badges and the "Ends at" time, the tracker status line, cast
//! and crew, trailer and extras (`bonus.rs`), the collection (with Seerr requests for missing films), More
//! like this, the people you follow on AniList, the Details panel, and
//! Seerr's missing seasons for a series.
//!
//! Every part loads on its own and shows as it arrives; a part that fails or
//! has nothing to show stays hidden. A generation counter drops answers for
//! a page the user already left.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use jellyfin::{Client, ImageType, Item, ItemKind, ItemsQuery};
use kuragari_core::again::{Passes, noting};
use kuragari_core::based_on::{self, BasedOn};
use kuragari_core::collection::{self, Part as Film};
pub(crate) use kuragari_core::facts::{next_episode_text, quality_badges, series_facts};
use kuragari_core::season_end::{self, SEASON_ENDS};
use kuragari_core::facts::{NEXT_EPISODE, all_languages, ends_at, movie_facts, remaining_secs};
pub(crate) use kuragari_core::people::{cast_of, crew, initials, role_of, tmdb_of};
use seerr::TvDetails;
use slint::{ComponentHandle, Model, ModelRc, SharedString};

use crate::again::{self, Part};
use crate::app::{AppRef, model, sync_model, update_rows};
use crate::library::{CardData, ToCard, load_card_images, poster_card};
use crate::tracking::{Friend, Friends, scoped};
use crate::{AppState, AppWindow, Card, CastMember, Fact, Screen, ServiceScore, TrackerLine};

const SIMILAR_MAX: u32 = 16;
const HEADSHOT_W: u32 = 240;

/// Bumped whenever another title opens.
static GEN: AtomicU64 = AtomicU64::new(0);
/// The tracker lines of the details page.
static LINES: LineLoads = LineLoads::new();
/// Bumped whenever the people you follow are asked for, or go.
static FRIENDS_GEN: AtomicU64 = AtomicU64::new(0);
/// Bumped whenever it is asked when the season ends.
static SEASON_END_GEN: AtomicU64 = AtomicU64::new(0);
/// The people you follow on the page, with the AniList entry they are about
/// and the sign-in they were asked with ([`crate::tracking::anilist_account`]).
static FRIENDS: Mutex<Option<((u64, u64), Friends)>> = Mutex::new(None);

/// The times a page asked for its tracker lines; only the last answer counts.
pub(crate) struct LineLoads {
    round: AtomicU64,
    /// A load that replaces every line hasn't been answered yet.
    replacing: AtomicBool,
}

impl LineLoads {
    pub(crate) const fn new() -> Self {
        LineLoads { round: AtomicU64::new(0), replacing: AtomicBool::new(false) }
    }

    /// `keep`: a tracker that doesn't answer keeps its line, unless this
    /// overtakes a load that would have dropped it.
    pub(crate) fn begin(&self, keep: bool) -> u64 {
        if !keep {
            self.replacing.store(true, Ordering::SeqCst);
        }
        self.round.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Whether the answer of `round` keeps lines it lacks; `None` when it was
    /// asked for again since.
    pub(crate) fn answered(&self, round: u64) -> Option<bool> {
        (self.round.load(Ordering::SeqCst) == round).then(|| !self.replacing.swap(false, Ordering::SeqCst))
    }
}

/// What the open page needs later: the "Ends at" clock, the Seerr ids and
/// what its tracker lines are about.
#[derive(Default, Clone)]
struct Open {
    id: String,
    /// Seconds still to watch, for "Ends at" (movies only).
    remaining: Option<f64>,
    tmdb: Option<u64>,
    title: String,
    series: bool,
    /// The title itself, to load a section again.
    item: Box<Item>,
    /// The episode a series' Play button starts.
    next_up: Option<Box<Item>>,
}

static OPEN: Mutex<Option<Open>> = Mutex::new(None);
/// An episode's page: which one, and the seconds left of it.
static EPISODE_LEFT: Mutex<Option<(String, f64)>> = Mutex::new(None);

fn open() -> Option<Open> {
    OPEN.lock().ok()?.clone()
}

/// The open title by TMDB id, to find someone of its cast on Seerr.
pub(crate) fn open_tmdb() -> Option<crate::person::Via> {
    let o = open()?;
    Some((if o.series { seerr::MediaType::Tv } else { seerr::MediaType::Movie }, o.tmdb?))
}

/// The movie or series on the page.
pub(crate) fn open_item() -> Option<Box<Item>> {
    Some(open()?.item)
}

pub(crate) fn is_current(generation: u64, w: &AppWindow, id: &str) -> bool {
    GEN.load(Ordering::SeqCst) == generation && w.global::<AppState>().get_details().id == id
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    {
        let app = app.clone();
        st.on_request_missing_seasons(move || {
            let Some(o) = open() else { return };
            if let (true, Some(tmdb)) = (o.series, o.tmdb.and_then(|t| i32::try_from(t).ok())) {
                crate::requests::open_from_page(&app, tmdb, "tv", o.title, false);
            }
        });
    }
    {
        let app = app.clone();
        st.on_manage_on_seerr(move || {
            let Some(o) = open() else { return };
            if let Some(tmdb) = o.tmdb.and_then(|t| i32::try_from(t).ok()) {
                crate::requests::open_library_title(&app, tmdb, if o.series { "tv" } else { "movie" }, o.title);
            }
        });
    }
    {
        let app = app.clone();
        st.on_open_title_site(move |site| {
            let Some(w) = app.ui.upgrade() else { return };
            let (Some(o), Some(service)) = (open(), crate::title_menu::service(site)) else { return };
            let url = if service == crate::title_menu::SEERR {
                let (Some(seerr), Some(tmdb)) = (crate::requests::seerr_client(), o.tmdb.and_then(|t| i32::try_from(t).ok())) else { return };
                seerr.title_page(if o.series { "tv" } else { "movie" }, tmdb)
            } else {
                // The lines are about the season being watched, and another may
                // be picked.
                let line = || w.global::<AppState>().get_tracker_lines().iter().find(|l| l.service == service).map(|l| l.url.to_string());
                crate::ratings::page_of_season(&o.id, service).or_else(line).unwrap_or_default()
            };
            crate::open_url(&app, &url);
        });
    }
    {
        let app = app.clone();
        st.on_request_card(move |id| {
            let Some(w) = app.ui.upgrade() else { return };
            // The AniList and Simkl lists (also in Search), Discover, Browse and
            // an anime's page.
            if id.starts_with("al:") || matches!(w.global::<AppState>().get_screen(), Screen::Lists | Screen::Browse | Screen::Search) {
                crate::lists::request(&app, &id);
                return;
            }
            match w.global::<AppState>().get_screen() {
                Screen::Person => return crate::person::request_card(&app, &w, &id),
                Screen::Details => {}
                // Home's Seerr rows use the same Request button.
                _ => return crate::discover::request_card(&app, &w, &id),
            }
            // A title the library lacks, or a card on its page.
            if crate::titles::request(&app, &w, &id) {
                return;
            }
            let cards = w.global::<AppState>().get_collection();
            let Some(card) = cards.iter().find(|c| c.id == id && c.kind == "request") else { return };
            if card.status != "missing" {
                return;
            }
            if let Some((media, tmdb)) = crate::discover::parse_id(&id) {
                crate::requests::open_request(&app, tmdb, media, card.title.to_string(), crate::requests::year_of(&card.subtitle), card.has_image.then(|| card.image.clone()));
            }
        });
    }

    // "Ends at" follows the clock while a movie's page is open.
    let timer = Box::leak(Box::new(slint::Timer::default()));
    let ui = app.ui.clone();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(20), move || {
        let Some(w) = ui.upgrade() else { return };
        let st = w.global::<AppState>();
        if st.get_screen() != Screen::Details {
            return;
        }
        let id = st.get_details().id;
        let episode = || EPISODE_LEFT.lock().ok()?.clone().filter(|(e, _)| id == e.as_str()).map(|(_, left)| left);
        if let Some(left) = open().filter(|o| id == o.id.as_str()).and_then(|o| o.remaining).or_else(episode) {
            let text = ends_at(left, kuragari_core::dates::now());
            if st.get_ends_at() != text.as_str() {
                st.set_ends_at(text.into());
            }
        }
    });
}

/// Empties every section (another title is opening).
pub fn clear(w: &AppWindow) {
    GEN.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut o) = OPEN.lock() {
        *o = None;
    }
    if let Ok(mut e) = EPISODE_LEFT.lock() {
        *e = None;
    }
    let st = w.global::<AppState>();
    st.set_quality_badges(model(Vec::new()));
    st.set_ends_at(SharedString::new());
    st.set_averages(model(Vec::new()));
    st.set_based_on(Default::default());
    st.set_tracker_lines(model(Vec::new()));
    st.set_cast(model(Vec::new()));
    clear_friends(w);
    st.set_directors(SharedString::new());
    st.set_writers(SharedString::new());
    st.set_collection_name(SharedString::new());
    st.set_collection_note(SharedString::new());
    st.set_collection(model(Vec::new()));
    st.set_similar(model(Vec::new()));
    crate::bonus::clear(w);
    st.set_facts(model(Vec::new()));
    st.set_anime(Default::default());
    st.set_title_seasons(model(Vec::new()));
    st.set_missing_seasons_label(SharedString::new());
    st.set_on_seerr(false);
    st.set_details_can_delete(false);
    st.set_title_has_songs(false);
    st.set_on_seerr_waiting(SharedString::new());
    crate::airing::clear(w);
}

/// Fills the sections for `item` (a movie or series just shown), with
/// `next_up` the episode a series' Play button starts.
pub fn load(app: &AppRef, w: &AppWindow, item: &Item, next_up: Option<Item>) {
    let Some(client) = crate::library::client_for_page(app, w) else { return };
    if !matches!(item.kind, ItemKind::Movie | ItemKind::Series | ItemKind::Video) {
        clear(w);
        if item.kind == ItemKind::Episode {
            show_badges(w, item);
            let left = remaining_secs(item);
            if let Ok(mut e) = EPISODE_LEFT.lock() {
                *e = left.map(|left| (item.id.clone(), left));
            }
            let ends = left.map(|left| ends_at(left, kuragari_core::dates::now()));
            let st = w.global::<AppState>();
            st.set_ends_at(ends.unwrap_or_default().into());
            st.set_facts(model(file_facts(item)));
        }
        return;
    }
    let series = item.kind == ItemKind::Series;
    let same = open().is_some_and(|o| o.id == item.id);
    let reloading = same && w.global::<AppState>().get_similar().row_count() > 0;
    show_badges(w, item);
    let generation = show_item(app, w, item, next_up.clone());
    let tmdb = tmdb_of(item);
    let id = item.id.clone();

    // ----- More like this. The server picks and orders the titles anew each
    // time it is asked, so a page that reloads keeps the ones it shows.
    if reloading {
        refresh_similar(app, w, generation, &client, &id);
    } else {
        load_similar(app, generation, client.clone(), id);
    }

    crate::bonus::load(app, w, generation, client.clone(), item.clone());
    crate::airing::load_details(app, w, item, next_up.clone());
    let st = w.global::<AppState>();
    st.set_on_seerr(tmdb.is_some() && item.kind != ItemKind::Video);
    crate::songs::title_shown(w, item);
    st.set_details_can_delete(item.can_delete && matches!(item.kind, ItemKind::Movie | ItemKind::Series));
    if !same {
        st.set_on_seerr_waiting(SharedString::new());
    }
    if series {
        load_series_extras(app, w, generation, item, next_up, tmdb);
    } else {
        if let Some(tmdb) = tmdb.filter(|_| item.kind == ItemKind::Movie) {
            load_movie_requests(app, generation, item.id.clone(), tmdb);
        }
        load_collection(app, generation, &client, item, tmdb);
    }
}

/// Fills the sections for a series kept with its downloads: what it says by
/// itself, and what the trackers know. `next` is what Play starts.
pub(crate) fn load_saved(app: &AppRef, w: &AppWindow, item: &Item, next: Option<Item>, badges: Vec<SharedString>) {
    show_item(app, w, item, next);
    w.global::<AppState>().set_quality_badges(model(badges));
}

/// Makes `item` the title the page is about and shows what comes with it at
/// once, then its trackers. Returns this load's generation.
fn show_item(app: &AppRef, w: &AppWindow, item: &Item, next_up: Option<Item>) -> u64 {
    let generation = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    // Loaded again, as after a mark: a tracker that doesn't answer now keeps
    // its line, or its pill would go and come back.
    let reloaded = open().is_some_and(|o| o.id == item.id && same_season(o.next_up.as_deref(), next_up.as_ref()));
    let series = item.kind == ItemKind::Series;
    let remaining = (!series).then(|| remaining_secs(item)).flatten();
    // What it was made from stays for another season too, until it is known.
    let same_title = open().is_some_and(|o| o.id == item.id);
    if let Ok(mut o) = OPEN.lock() {
        *o = Some(Open {
            id: item.id.clone(),
            remaining,
            tmdb: tmdb_of(item),
            title: item.name.clone(),
            series,
            item: Box::new(item.clone()),
            next_up: next_up.clone().map(Box::new),
        });
    }
    let st = w.global::<AppState>();
    st.set_ends_at(remaining.map(|r| ends_at(r, kuragari_core::dates::now())).unwrap_or_default().into());
    let (directors, writers) = crew(item);
    st.set_directors(directors.into());
    st.set_writers(writers.into());
    st.set_cast(model(cast_rows(item)));
    if let Some(client) = app.jf() {
        let id = item.id.clone();
        load_headshots(app, &client, item, move |w| {
            let st = w.global::<AppState>();
            (st.get_details().id == id.as_str()).then(|| st.get_cast())
        });
    }
    st.set_facts(model(if series { to_facts(series_facts(item, None)) } else { file_facts(item) }));
    let known = st.get_based_on();
    // What AniList said stays while it is asked again.
    show_based_on(w, if same_title && known != Default::default() { known } else { to_based_on(BasedOn::of_keywords(&item.tags)) });
    load_trackers(app, generation, item, next_up, reloaded);
    generation
}

/// The movie `id` was watched here while its page was open: when it ends
/// follows from where it was left.
pub(crate) fn left_at(w: &AppWindow, id: &str, item: &Item) {
    let remaining = remaining_secs(item);
    if let Ok(mut o) = OPEN.lock()
        && let Some(open) = o.as_mut().filter(|o| o.id == id)
    {
        open.remaining = remaining;
        let ends = remaining.map(|r| ends_at(r, kuragari_core::dates::now())).unwrap_or_default();
        w.global::<AppState>().set_ends_at(ends.into());
    }
}

/// Whether the tracker lines are still about the same season, which can have
/// entries of its own: marking its last episode moves on to the next one.
fn same_season(before: Option<&Item>, now: Option<&Item>) -> bool {
    let season = |e: Option<&Item>| e.and_then(|e| e.parent_index_number);
    season(before).zip(season(now)).is_none_or(|(a, b)| a == b)
}

fn load_similar(app: &AppRef, generation: u64, client: Client, id: String) {
    again::begin(app, Part::Similar);
    let (app2, c, id2) = (app.clone(), client.clone(), id.clone());
    app.spawn(
        async move {
            let items = c.similar(&id2, SIMILAR_MAX).await?;
            Ok::<_, jellyfin::Error>(
                items.iter().filter(|i| i.id != id2).map(|i| poster_card(&c, i)).collect::<Vec<_>>(),
            )
        },
        move |w, result| {
            if !is_current(generation, w, &id) {
                return;
            }
            let missed = result.as_ref().err().and_then(Passes::again);
            again::settle(&app2, Part::Similar, missed, move |app, w| {
                if is_current(generation, w, &id) {
                    load_similar(app, generation, client.clone(), id.clone());
                }
            });
            let cards = match result {
                Ok(c) => c,
                Err(e) => {
                    log::info!("similar titles: {e}");
                    return;
                }
            };
            w.global::<AppState>().set_similar(model(cards.iter().map(CardData::to_card).collect()));
            load_card_images(&app2, &cards, |w| vec![w.global::<AppState>().get_similar()]);
        },
    );
}

/// Brings the watched marks of the More like this cards up to date.
fn refresh_similar(app: &AppRef, w: &AppWindow, generation: u64, client: &Client, id: &str) {
    let ids: Vec<String> = w.global::<AppState>().get_similar().iter().map(|c| c.id.to_string()).collect();
    let (c, app2, id) = (client.clone(), app.clone(), id.to_owned());
    app.spawn(
        async move {
            let page = c.items(&ItemsQuery::new().ids(ids).recursive(true)).await?;
            Ok::<_, jellyfin::Error>(page.items.iter().map(|i| poster_card(&c, i)).collect::<Vec<_>>())
        },
        move |w, result| {
            if !is_current(generation, w, &id) {
                return;
            }
            match result {
                Ok(mut cards) => {
                    let shown = w.global::<AppState>().get_similar();
                    mark_watched(&shown, &cards);
                    // Posters that didn't arrive before.
                    cards.retain(|c| shown.iter().any(|s| s.id == c.id.as_str() && !s.has_image));
                    load_card_images(&app2, &cards, |w| vec![w.global::<AppState>().get_similar()]);
                }
                Err(e) => log::info!("similar titles: {e}"),
            }
        },
    );
}

/// Gives the cards in `shown` the watched state they have in `now`.
fn mark_watched(shown: &ModelRc<Card>, now: &[CardData]) {
    for new in now.iter().map(CardData::to_card) {
        update_rows(
            shown,
            |c| c.id == new.id && (c.played, c.progress, c.unplayed_count) != (new.played, new.progress, new.unplayed_count),
            |c| {
                c.played = new.played;
                c.progress = new.progress;
                c.unplayed_count = new.unplayed_count;
            },
        );
    }
}

/// Where the title stands on each connected tracker. `keep`: a tracker that
/// doesn't answer keeps its line.
fn load_trackers(app: &AppRef, generation: u64, item: &Item, next_up: Option<Item>, keep: bool) {
    // A match corrected meanwhile: only the last answer counts.
    let movie = item.kind == ItemKind::Movie;
    let film = movie && item.played();
    again::begin(app, Part::Trackers);
    let round = LINES.begin(keep);
    let (app2, app3) = (app.clone(), app.clone());
    let item = item.clone();
    let id = item.id.clone();
    let (item2, next_up2) = (item.clone(), next_up.clone());
    let tags = item.tags.clone();
    app.spawn(
        noting(async move {
            let rules = crate::prefs::get().rules();
            // Where a film watched again is counted.
            let on = match film {
                true => crate::tracking::tracked_by(&app2, &item, &rules, rules.updating(crate::tracking::connected_services())).await,
                false => rules.updating(crate::tracking::connected_services()),
            };
            (crate::tracking::status_lines(&app2, &item, next_up.as_ref()).await, on)
        }),
        move |w, ((stands, on), missed)| {
            if !is_current(generation, w, &id) {
                return;
            }
            let Some(keep) = LINES.answered(round) else { return };
            // The anime lists may have come with the answer.
            crate::songs::title_shown(w, &item2);
            let asked = id.clone();
            again::settle(&app3, Part::Trackers, missed, move |app, w| {
                if is_current(generation, w, &asked) {
                    load_trackers(app, generation, &item2, next_up2.clone(), true);
                }
            });
            let st = w.global::<AppState>();
            let shown = st.get_tracker_lines();
            let entry_on = |service: &str| shown.iter().find(|l| l.service == service).map(|l| l.id).unwrap_or_default();
            let kept = |service: &str| keep && stands.iter().any(|s| s.keeps(service, &entry_on(service)));
            let kept = ["AniList", "MyAnimeList", "Simkl"].map(kept);
            let lines: Vec<_> = stands.iter().filter_map(|s| s.line.clone()).collect();
            let rows = tracker_rows(&shown, stands, keep);
            if film && crate::tracking::counts_again(rows.iter().map(|l| (l.service.as_str(), l.state.as_str())), on, &crate::prefs::get().rules()) {
                crate::rewatch::offer_film(w);
            } else if movie {
                crate::rewatch::offer(w, Vec::new());
            }
            match lines.iter().find(|l| l.service == "AniList").map(|l| (crate::lists::anilist_id(&l.entry), l.scope.clone())) {
                Some((Some(media), scope)) => load_friends(&app3, w, media, &scope),
                // AniList didn't answer: who is shown stays.
                None if kept[0] => {}
                _ => clear_friends(w),
            }
            show_averages(&app3, w, generation, &id, &lines, kept);
            // The server only knows what kind of work it is.
            let made = lines.iter().find_map(|l| l.based_on.clone());
            // Without AniList's answer the work isn't named: what is shown stays.
            let unsure = (kept[0] || kept[1]) && made.as_ref().is_none_or(|b| b.title.is_empty());
            if !unsure || st.get_based_on().line.is_empty() {
                show_based_on(w, to_based_on(made.or_else(|| BasedOn::of_keywords(&tags))));
            }
            if let Some(new) = sync_model(&shown, rows, |l| l.service.clone()) {
                st.set_tracker_lines(new);
            }
        },
    );
}

/// What the title was made from, in its facts line and its details.
fn show_based_on(w: &AppWindow, based_on: crate::BasedOn) {
    let st = w.global::<AppState>();
    st.set_based_on(based_on);
    let mut facts: Vec<Fact> = st.get_facts().iter().collect();
    place_based_on(&st, &mut facts);
    if let Some(new) = sync_model(&st.get_facts(), facts, |f| f.label.clone()) {
        st.set_facts(new);
    }
}

fn place_based_on(st: &AppState<'_>, facts: &mut Vec<Fact>) {
    let line = Some(st.get_based_on().line).filter(|l| !l.is_empty());
    based_on::place(facts, |f| &f.label, line.map(|l| Fact { label: based_on::BASED_ON.into(), safe_value: l.clone(), value: l, ..Default::default() }));
}

pub(crate) fn to_based_on(b: Option<BasedOn>) -> crate::BasedOn {
    b.map(|b| crate::BasedOn { said: b.said().into(), line: b.fact().into(), icon: b.icon.into(), kind: b.kind.into(), score: b.score.into(), url: b.url.into(), site: b.site.into() }).unwrap_or_default()
}

/// What everyone gives the title on the services, in its facts line.
/// `kept`: whether what AniList, MyAnimeList and Simkl had stays, as they
/// didn't answer.
fn show_averages(app: &AppRef, w: &AppWindow, generation: u64, id: &str, lines: &[crate::tracking::StatusLine], kept: [bool; 3]) {
    let on = |service: &str| lines.iter().find(|l| l.service == service);
    for (service, kept) in ["AniList", "MyAnimeList"].into_iter().zip(kept) {
        let average = on(service).and_then(|l| l.average);
        if average.is_some() || !kept {
            set_average(w, service, average);
        }
    }
    let entry = on("Simkl").map(|l| l.entry.clone()).filter(|e| !e.is_empty());
    // About the same entry it stays until the new one is here, so the line
    // doesn't move for nothing.
    let shown = w.global::<AppState>().get_tracker_lines().iter().find(|l| l.service == "Simkl").map(|l| l.id.to_string());
    if !kept[2] && shown != entry {
        set_average(w, "Simkl", None);
    }
    if let Some(entry) = entry {
        load_simkl_average(app, generation, id.to_owned(), entry);
    }
}

fn load_simkl_average(app: &AppRef, generation: u64, id: String, entry: String) {
    again::begin(app, Part::Average);
    let app2 = app.clone();
    let asked = entry.clone();
    app.spawn(noting(async move { crate::tracking::simkl_average(&app2, &asked).await }), {
        let app = app.clone();
        move |w, (average, missed)| {
            // Another match may have been picked meanwhile.
            let same = w.global::<AppState>().get_tracker_lines().iter().any(|l| l.id == entry.as_str());
            if !same || !is_current(generation, w, &id) {
                return;
            }
            if average.is_some() || missed.is_none() {
                set_average(w, "Simkl", average);
            }
            again::settle(&app, Part::Average, missed, move |app, w| {
                if is_current(generation, w, &id) {
                    load_simkl_average(app, generation, id.clone(), entry.clone());
                }
            });
        }
    });
}

fn set_average(w: &AppWindow, service: &str, average: Option<u32>) {
    let st = w.global::<AppState>();
    let mut rows: Vec<ServiceScore> = st.get_averages().iter().filter(|a| a.service != service).collect();
    if let Some(a) = average {
        rows.push(ServiceScore { service: service.into(), score: crate::lists::bubble(service, Some(a)).into() });
        rows.sort_by(|a, b| a.service.cmp(&b.service));
    }
    if let Some(new) = sync_model(&st.get_averages(), rows, |a| a.service.clone()) {
        st.set_averages(new);
    }
}

/// Something changed on the trackers: the open page asks again where its
/// title stands. An answer from before the change no longer counts.
pub(crate) fn trackers_changed(app: &AppRef, w: &AppWindow) {
    ask_trackers(app, w, true);
}

/// As [`trackers_changed`], and what no longer answers goes: anime is tracked
/// somewhere else now.
pub(crate) fn trackers_switched(app: &AppRef, w: &AppWindow) {
    ask_trackers(app, w, false);
}

fn ask_trackers(app: &AppRef, w: &AppWindow, keep: bool) {
    if let Some(o) = open()
        && w.global::<AppState>().get_details().id == o.id.as_str()
    {
        load_trackers(app, GEN.load(Ordering::SeqCst), &o.item, o.next_up.map(|n| *n), keep);
    } else if let Some(media) = crate::lists::anilist_id(&w.global::<AppState>().get_details().id) {
        // An anime the library lacks: its own pill follows the list editor.
        load_anime_friends(app, w, media);
        crate::lists::ask_mal(app, w);
    }
}

/// The open page's match was corrected: asks the trackers again.
pub fn reload_trackers(app: &AppRef, w: &AppWindow, item: &Item, next_up: Option<Item>) {
    if item.kind == ItemKind::Movie {
        // A film's Rewatch button goes by its AniList entry.
        crate::rewatch::offer(w, Vec::new());
    }
    lock_editor(&w.global::<AppState>().get_tracker_lines());
    load_trackers(app, GEN.load(Ordering::SeqCst), item, next_up, false);
}

/// The match of a title was corrected: until the trackers answer, its lines
/// name the old AniList entry, which mustn't be edited any more, and link to
/// the old page on Simkl.
pub(crate) fn lock_editor(lines: &ModelRc<TrackerLine>) {
    crate::app::update_rows(lines, |l| !l.id.is_empty() || !l.url.is_empty(), |l| {
        l.id = Default::default();
        l.url = Default::default();
    });
}

// ----- People you follow -------------------------------------------------------------

fn clear_friends(w: &AppWindow) {
    FRIENDS_GEN.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut f) = FRIENDS.lock() {
        *f = None;
    }
    let st = w.global::<AppState>();
    if st.get_friends().row_count() > 0 {
        st.set_friends(model(Vec::new()));
    }
}

/// Shows who you follow on AniList that has `media` on a list, on the open
/// details page. `scope`: the season the entry is ("Season 2"), or "".
fn load_friends(app: &AppRef, w: &AppWindow, media: u64, scope: &str) {
    let about = (media, crate::tracking::anilist_account());
    if FRIENDS.lock().is_ok_and(|f| f.as_ref().is_some_and(|(shown, _)| *shown != about)) {
        clear_friends(w);
    }
    again::begin(app, Part::Friends);
    let generation = FRIENDS_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let (app2, scope) = (app.clone(), scope.to_owned());
    app.spawn(noting(async move { crate::tracking::anilist_friends(media).await }), move |w, (friends, missed)| {
        if FRIENDS_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let scope2 = scope.clone();
        again::settle(&app2, Part::Friends, missed, move |app, w| {
            if FRIENDS_GEN.load(Ordering::SeqCst) == generation {
                load_friends(app, w, media, &scope2);
            }
        });
        let Some(mut friends) = friends else { return };
        w.global::<AppState>().set_friends_note(friends.note(&scope).into());
        let people = {
            let Ok(mut shown) = FRIENDS.lock() else { return };
            if let Some((_, old)) = shown.as_ref() {
                let old: Vec<&str> = old.people.iter().map(|p| p.name.as_str()).collect();
                friends.keep_order(&old);
            }
            let people = friends.people.clone();
            *shown = Some((about, friends));
            people
        };
        show_friends(&app2, w, about, people);
    });
}

/// [`load_friends`] for the page of an anime the library lacks.
pub(crate) fn load_anime_friends(app: &AppRef, w: &AppWindow, media: u64) {
    load_friends(app, w, media, "");
}

fn show_friends(app: &AppRef, w: &AppWindow, about: (u64, u64), people: Vec<Friend>) {
    let st = w.global::<AppState>();
    let shown = st.get_friends();
    let rows = people.iter().map(|p| {
        // The picture that is there stays until the new one arrives.
        let old = shown.iter().find(|o| o.name == p.name.as_str()).unwrap_or_default();
        CastMember {
            name: p.name.as_str().into(),
            role: p.standing.as_str().into(),
            initials: initials(&p.name).into(),
            score: p.score.as_str().into(),
            url: p.url.as_str().into(),
            image: old.image,
            has_image: old.has_image,
            ..Default::default()
        }
    });
    // In place where it can be: the face that has the focus keeps it.
    if let Some(new) = sync_model(&shown, rows.collect(), |p| p.name.clone()) {
        st.set_friends(new);
    }
    for (i, p) in people.into_iter().enumerate() {
        let Some(url) = p.avatar else { continue };
        load_photo(app, i, p.name, url, move |w| {
            let still = FRIENDS.lock().is_ok_and(|f| f.as_ref().is_some_and(|(shown, _)| *shown == about));
            still.then(|| w.global::<AppState>().get_friends())
        });
    }
}

// ----- Cast and crew ---------------------------------------------------------------

/// The cast without headshots ([`load_headshots`] adds them).
pub(crate) fn cast_rows(item: &Item) -> Vec<CastMember> {
    cast_of(item)
        .map(|p| CastMember {
            id: p.id.as_str().into(),
            name: p.name.as_str().into(),
            role: role_of(p).into(),
            initials: initials(&p.name).into(),
            ..Default::default()
        })
        .collect()
}

/// Loads the headshots into the rows `rows` gives (`None` once the page
/// has moved on).
pub(crate) fn load_headshots(
    app: &AppRef,
    client: &Client,
    item: &Item,
    rows: impl Fn(&AppWindow) -> Option<ModelRc<CastMember>> + Clone + Send + 'static,
) {
    for (i, p) in cast_of(item).enumerate() {
        let Some(tag) = p.primary_image_tag.as_deref() else { continue };
        if p.id.is_empty() {
            continue;
        }
        let url = client.image_url(&p.id, ImageType::Primary, Some(HEADSHOT_W), Some(tag));
        load_photo(app, i, p.name.clone(), url, rows.clone());
    }
}

/// Loads the picture of `name`, in row `i` of what `rows` gives (`None` once
/// the page has moved on).
fn load_photo(
    app: &AppRef,
    i: usize,
    name: String,
    url: String,
    rows: impl Fn(&AppWindow) -> Option<ModelRc<CastMember>> + Send + 'static,
) {
    let ui = app.ui.clone();
    app.images.load(url, move |img| {
        let Some(w) = ui.upgrade() else { return };
        let Some(people) = rows(&w) else { return };
        if let Some(mut row) = people.row_data(i)
            && row.name == name.as_str()
        {
            row.image = img;
            row.has_image = true;
            people.set_row_data(i, row);
        }
    });
}

/// Someone in the cast row.
#[derive(Debug, Clone)]
pub struct Face {
    pub name: String,
    pub role: String,
    pub image: Option<String>,
}

/// Fills the cast row of the open details page, which is `id`'s.
pub fn show_faces(app: &AppRef, w: &AppWindow, id: &str, faces: Vec<Face>) {
    let rows: Vec<CastMember> = faces
        .iter()
        .map(|f| CastMember {
            // No id: a character from AniList, not someone on the server.
            name: f.name.as_str().into(),
            role: f.role.as_str().into(),
            initials: initials(&f.name).into(),
            ..Default::default()
        })
        .collect();
    w.global::<AppState>().set_cast(model(rows));
    for (i, Face { name, image, .. }) in faces.into_iter().enumerate() {
        let Some(url) = image else { continue };
        let id = id.to_owned();
        load_photo(app, i, name, url, move |w| {
            let st = w.global::<AppState>();
            (st.get_details().id == id.as_str()).then(|| st.get_cast())
        });
    }
}

/// Rewrites the pills of AniList entry `id` ("al:<id>") on every page that
/// shows them, after its editor saved. `score`: as [`StatusLine::score`].
///
/// [`StatusLine::score`]: crate::tracking::StatusLine::score
pub(crate) fn update_pills(w: &AppWindow, about: impl Fn(&str) -> bool, state: &str, label: &str, score: Option<Option<u8>>) {
    let st = w.global::<AppState>();
    crate::app::update_rows(&st.get_tracker_lines(), |l| about(&l.id), |l| {
        l.label = scoped(&l.scope, state, label).into();
        l.state = state.into();
        if let Some(score) = score {
            l.score = crate::lists::bubble(&l.service, score.map(u32::from)).into();
        }
    });
}

/// Whether two services say the same of a title, as far as their pills tell:
/// each has its own names for the lists, and only AniList more than whole scores.
pub(crate) fn pills_alike(a: &TrackerLine, b: &TrackerLine) -> bool {
    let count = |l: &TrackerLine| l.label.rsplit_once(" · ").map(|(_, n)| n.to_owned()).filter(|n| n.starts_with(|c: char| c.is_ascii_digit()));
    let whole = |l: &TrackerLine| l.score.parse::<f32>().ok().map(|s| if l.service == "AniList" { s / 10.0 } else { s }.round());
    a.state == b.state && a.scope == b.scope && count(a) == count(b) && whole(a) == whole(b)
}

/// Tracker pills. `keep`: the page is about the same title as what is
/// `shown`, so that stays for a tracker that didn't answer.
pub(crate) fn tracker_rows(shown: &ModelRc<TrackerLine>, stands: Vec<crate::tracking::Stand>, keep: bool) -> Vec<TrackerLine> {
    let row = |stand: crate::tracking::Stand| {
        stand.line.as_ref().map(tracker_row).or_else(|| {
            let mut kept = shown.iter().find(|l| keep && stand.keeps(&l.service, &l.id))?;
            if let Some(score) = stand.rated {
                kept.score = crate::lists::bubble(stand.service, score.map(u32::from)).into();
            }
            Some(kept)
        })
    };
    stands.into_iter().filter_map(row).collect()
}

pub(crate) fn tracker_row(l: &crate::tracking::StatusLine) -> TrackerLine {
    TrackerLine {
        service: l.service.into(),
        state: l.state.into(),
        label: scoped(&l.scope, l.state, &l.label).into(),
        id: l.entry.as_str().into(),
        url: l.url.as_str().into(),
        scope: l.scope.as_str().into(),
        score: crate::lists::bubble(l.service, l.score.flatten().map(u32::from)).into(),
    }
}

// ----- Facts -------------------------------------------------------------------

/// [`movie_facts`] for the page. Audio and subtitles that don't fit their
/// line name every language in the tooltip.
fn file_facts(item: &Item) -> Vec<Fact> {
    let mut facts = to_facts(movie_facts(item));
    for f in &mut facts {
        f.full = all_languages(item, &f.label).into();
    }
    facts
}

pub(crate) fn to_facts(f: Vec<(String, String)>) -> Vec<Fact> {
    let fact = |(label, text): (String, String)| {
        let (value, below) = text.split_once('\n').unwrap_or((&text, ""));
        Fact { label: label.into(), safe_value: value.into(), value: value.into(), below: below.into(), ..Default::default() }
    };
    f.into_iter().map(fact).collect()
}

// ----- Series: Seerr and the episode's file ----------------------------------------

fn show_badges(w: &AppWindow, item: &Item) {
    let source = item.media_sources.first();
    let streams = source.map(|s| s.media_streams.as_slice()).unwrap_or(&item.media_streams);
    w.global::<AppState>().set_quality_badges(model(quality_badges(streams).into_iter().map(SharedString::from).collect()));
}

fn load_series_extras(app: &AppRef, w: &AppWindow, generation: u64, item: &Item, next_up: Option<Item>, tmdb: Option<u64>) {
    let id = item.id.clone();
    // Quality badges from the episode Play starts (a series has no file).
    if let Some(ep) = next_up.as_ref().filter(|ep| !ep.media_sources.is_empty()) {
        // One with several versions comes with its files.
        show_badges(w, ep);
    } else if let (Some(c), Some(ep)) = (crate::library::client_for_page(app, w), next_up) {
        let id = id.clone();
        app.spawn(async move { c.item(&ep.id).await }, move |w, result| {
            if !is_current(generation, w, &id) {
                return;
            }
            if let Ok(ep) = result {
                show_badges(w, &ep);
            }
        });
    }
    if let Some(tmdb) = tmdb {
        load_seerr_series(app, generation, item.clone(), tmdb);
    }
    load_season_end(app, generation, item.clone());
}

/// Simkl was connected or disconnected: the open page asks again when the
/// season ends.
pub(crate) fn simkl_switched(app: &AppRef, w: &AppWindow) {
    if let Some(o) = open()
        && o.series
        && w.global::<AppState>().get_details().id == o.id.as_str()
    {
        load_season_end(app, GEN.load(Ordering::SeqCst), *o.item);
    }
}

/// When the season of a running show ends, from Simkl.
fn load_season_end(app: &AppRef, generation: u64, item: Item) {
    let round = SEASON_END_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    again::begin(app, Part::SeasonEnd);
    let app2 = app.clone();
    let show = item.clone();
    app.spawn(
        noting(async move { season_end::of_show(&show, crate::requests::seerr_client().as_ref()).await }),
        move |w, (ends, missed)| {
            if SEASON_END_GEN.load(Ordering::SeqCst) != round || !is_current(generation, w, &item.id) {
                return;
            }
            let whole = missed.is_none();
            again::settle(&app2, Part::SeasonEnd, missed, move |app, w| {
                if is_current(generation, w, &item.id) {
                    load_season_end(app, generation, item.clone());
                }
            });
            // What is there stays when this couldn't be read.
            if ends.is_some() || whole {
                let st = w.global::<AppState>();
                let mut facts: Vec<Fact> = st.get_facts().iter().collect();
                let line = ends.and_then(|ends| to_facts(vec![(SEASON_ENDS.to_owned(), ends)]).pop());
                season_end::place(&mut facts, |f| &f.label, line);
                st.set_facts(model(facts));
            }
        },
    );
}

/// What Seerr knows of a series: its next episode, and the seasons missing
/// here.
fn load_seerr_series(app: &AppRef, generation: u64, item: Item, tmdb: u64) {
    let Some(seerr) = crate::requests::seerr_client() else { return };
    again::begin(app, Part::SeriesSeerr);
    let app2 = app.clone();
    let library = app.jf().filter(|_| crate::prefs::get().seerr_in_library);
    let series = item.id.clone();
    app.spawn(async move { crate::lists::tv_with_library(&seerr, tmdb, library, Some(series)).await }, move |w, result| {
        if !is_current(generation, w, &item.id) {
            return;
        }
        let missed = result.as_ref().err().and_then(Passes::again);
        let item2 = item.clone();
        again::settle(&app2, Part::SeriesSeerr, missed, move |app, w| {
            if is_current(generation, w, &item2.id) {
                load_seerr_series(app, generation, item2.clone(), tmdb);
            }
        });
        let tv = match result {
            Ok(tv) => tv,
            Err(e) => {
                log::info!("seerr details of {}: {e}", item.name);
                return;
            }
        };
        let st = w.global::<AppState>();
        let mut facts = to_facts(series_facts(&item, Some(&tv)));
        if let Some(next) = facts.iter_mut().find(|f| f.label == NEXT_EPISODE) {
            next.safe_value = next_episode_text(&tv, kuragari_core::dates::today(), false).unwrap_or_default().into();
        }
        // Simkl may have answered first.
        season_end::place(&mut facts, |f| &f.label, st.get_facts().iter().find(|f| f.label == SEASON_ENDS));
        place_based_on(&st, &mut facts);
        st.set_facts(model(facts));
        set_missing_seasons(w, &tv);
    });
}

/// The "Request 2 missing seasons" button, unless Settings turns it off.
fn set_missing_seasons(w: &AppWindow, tv: &TvDetails) {
    let n = if crate::prefs::get().seerr_in_library { tv.requestable_seasons().len() } else { 0 };
    let st = w.global::<AppState>();
    st.set_missing_seasons_label(kuragari_core::requests::missing_label(n).into());
    st.set_on_seerr_waiting(crate::requests::waiting_label(&tv.requests).into());
}

/// How many requests for the open movie wait for an answer. Nobody else needs
/// to know, so then Seerr isn't asked.
fn load_movie_requests(app: &AppRef, generation: u64, id: String, tmdb: u64) {
    let Some(seerr) = crate::requests::seerr_client().filter(|_| crate::requests::answers_requests()) else { return };
    app.spawn(async move { seerr.movie_details(tmdb).await }, move |w, result| {
        if !is_current(generation, w, &id) {
            return;
        }
        match result {
            Ok(m) => w.global::<AppState>().set_on_seerr_waiting(crate::requests::waiting_label(&m.requests).into()),
            Err(e) => log::info!("seerr requests of a movie: {e}"),
        }
    });
}

/// After a request for the movie was changed.
pub fn refresh_movie_requests(app: &AppRef, tmdb_id: i32) {
    if let Some(o) = open()
        && !o.series
        && let Some(tmdb) = o.tmdb.filter(|t| i32::try_from(*t) == Ok(tmdb_id))
    {
        load_movie_requests(app, GEN.load(Ordering::SeqCst), o.id, tmdb);
    }
}

/// Settings turned missing films and seasons on or off: the open page
/// (under Settings) follows.
pub fn reload_missing(app: &AppRef, w: &AppWindow) {
    let Some(o) = open() else { return };
    let st = w.global::<AppState>();
    if o.series {
        st.set_missing_seasons_label(SharedString::new());
        if let Some(tmdb) = o.tmdb.and_then(|t| i32::try_from(t).ok()) {
            refresh_missing_seasons(app, tmdb);
        }
    } else if !crate::prefs::get().seerr_in_library {
        // What is left is already here: no need to ask the server.
        let all = st.get_collection();
        let mine: Vec<Card> = all.iter().filter(|c| c.kind != "request").collect();
        if mine.len() == all.row_count() {
            return;
        }
        if mine.len() < 2 {
            st.set_collection_name(SharedString::new());
            st.set_collection_note(SharedString::new());
            st.set_collection(model(Vec::new()));
        } else {
            st.set_collection_note(format!("{} movies", mine.len()).into());
            st.set_collection(model(mine));
        }
    } else if let Some(client) = app.jf() {
        // The row on screen stays until the new one is in.
        load_collection(app, GEN.load(Ordering::SeqCst), &client, &o.item, o.tmdb);
    }
}

/// After a request from the season picker: count the missing seasons again.
pub fn refresh_missing_seasons(app: &AppRef, tmdb_id: i32) {
    let Some(o) = open() else { return };
    if !o.series || o.tmdb != u64::try_from(tmdb_id).ok() {
        return;
    }
    let Some(seerr) = crate::requests::seerr_client() else { return };
    let generation = GEN.load(Ordering::SeqCst);
    let id = o.id.clone();
    let tmdb = tmdb_id as u64;
    let library = app.jf().filter(|_| crate::prefs::get().seerr_in_library);
    let series = o.id;
    app.spawn(async move { crate::lists::tv_with_library(&seerr, tmdb, library, Some(series)).await }, move |w, result| {
        if is_current(generation, w, &id)
            && let Ok(tv) = result
        {
            set_missing_seasons(w, &tv);
        }
    });
}

// ----- Collection ------------------------------------------------------------------

fn load_collection(app: &AppRef, generation: u64, client: &Client, item: &Item, tmdb: Option<u64>) {
    again::begin(app, Part::Collection);
    let id = item.id.clone();
    let app2 = app.clone();
    let (client, item) = (client.clone(), item.clone());
    let (client2, item2) = (client.clone(), item.clone());
    let fetch = async move { collection::fetch(&client2, crate::requests::seerr_client(), &item2, tmdb, crate::discover::standing).await };
    app.spawn(noting(fetch), move |w, (data, missed)| {
        if !is_current(generation, w, &id) {
            return;
        }
        again::settle(&app2, Part::Collection, missed, move |app, w| {
            if is_current(generation, w, &item.id) {
                load_collection(app, generation, &client, &item, tmdb);
            }
        });
        let Some(mut data) = data else { return };
        // Asked now, not when the load began: Settings may have changed since.
        if !crate::prefs::get().seerr_in_library {
            data.drop_missing();
        }
        if data.parts.len() < 2 {
            return;
        }
        let shown = w.global::<AppState>().get_collection();
        let rows: Vec<Card> = data
            .parts
            .iter()
            .zip(&data.cards)
            .map(|(p, c)| {
                let mut card = c.to_card();
                card.status = match p {
                    Film::Library(i) if i.id == id => "current".into(),
                    Film::Library(_) => SharedString::new(),
                    Film::Missing { status, .. } => (*status).into(),
                };
                // The page loading again (something was marked) keeps the
                // posters that are in, and below the cards themselves.
                if let Some(old) = shown.iter().find(|o| o.id == card.id && o.has_image) {
                    card.image = old.image;
                    card.has_image = true;
                }
                card
            })
            .collect();
        let st = w.global::<AppState>();
        st.set_collection_note(data.note().into());
        st.set_collection_name(data.name.into());
        if let Some(rows) = crate::app::sync_model(&shown, rows, |c| c.id.clone()) {
            st.set_collection(rows);
        }
        load_card_images(&app2, &data.cards, |w| vec![w.global::<AppState>().get_collection()]);
    });
}

/// Mirrors a Seerr request's progress on the collection row's card.
pub fn set_request_state(w: &AppWindow, tmdb_id: i32, status: &str) {
    let cards: ModelRc<Card> = w.global::<AppState>().get_collection();
    let id = format!("movie:{tmdb_id}");
    update_rows(&cards, |c| c.kind == "request" && c.id == id.as_str(), |c| c.status = status.into());
}

/// A collection film's title, for the request toast and errors.
pub fn request_title(w: &AppWindow, tmdb_id: i32, media_type: &str) -> Option<String> {
    if media_type == "movie" {
        let id = format!("movie:{tmdb_id}");
        let cards = w.global::<AppState>().get_collection();
        return cards.iter().find(|c| c.kind == "request" && c.id == id.as_str()).map(|c| c.title.to_string());
    }
    let o = open()?;
    (o.series && o.tmdb == u64::try_from(tmdb_id).ok()).then_some(o.title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_pill_when_both_services_say_the_same() {
        let on = |service: &str, state: &str, label: &str, score: &str| TrackerLine { service: service.into(), state: state.into(), label: label.into(), score: score.into(), ..Default::default() };
        let line = |state: &str, label: &str, score: &str| on("Simkl", state, label, score);
        assert!(pills_alike(&line("paused", "Paused", ""), &line("paused", "On hold", "")));
        assert!(pills_alike(&on("AniList", "watching", "Watching · 7 of 12", "83"), &line("watching", "Watching · 7 of 12", "8")));
        assert!(!pills_alike(&on("AniList", "watching", "Watching", "83"), &line("watching", "Watching", "9")));
        assert!(!pills_alike(&line("watching", "Watching · 7 of 12", ""), &line("watching", "Watching · 7 of 24", "")));
        assert!(!pills_alike(&line("planned", "Planning", "8"), &line("planned", "Planning", "")));
        let season = TrackerLine { scope: "Season 2".into(), ..line("planned", "Season 2 · Planning", "") };
        assert!(!pills_alike(&season, &line("planned", "Planning", "")), "one is about a season only");
    }

    #[test]
    fn similar_cards_keep_their_place_when_their_marks_change() {
        let card = |id: &str, played: bool| Card { id: id.into(), title: id.into(), has_image: true, played, ..Default::default() };
        let shown = model(vec![card("a", false), card("b", false), card("c", true)]);
        let now = |id: &str, played: bool| CardData {
            id: id.into(),
            title: "Renamed".into(),
            played,
            ..Default::default()
        };
        // In another order, with one that isn't in the row and one missing.
        mark_watched(&shown, &[now("d", true), now("b", true), now("a", false)]);
        assert_eq!(shown.iter().collect::<Vec<_>>(), [card("a", false), card("b", true), card("c", true)]);
    }

    #[test]
    fn only_the_last_answer_counts_and_a_full_load_still_drops_lines() {
        let l = LineLoads::new();
        let opened = l.begin(false);
        // Overtaken by one that would keep lines.
        let sent = l.begin(true);
        assert_eq!(l.answered(opened), None);
        assert_eq!(l.answered(sent), Some(false));
        let sent = l.begin(true);
        assert_eq!(l.answered(sent), Some(true));
    }

    #[test]
    fn lines_are_kept_only_within_a_season() {
        let of = |season: i32| -> Item { serde_json::from_value(serde_json::json!({ "Id": "e", "Type": "Episode", "ParentIndexNumber": season })).unwrap() };
        let (one, two) = (of(1), of(2));
        assert!(same_season(Some(&one), Some(&of(1))), "the next episode");
        assert!(!same_season(Some(&one), Some(&two)), "the next season");
        assert!(same_season(Some(&one), None), "all watched");
        assert!(same_season(None, None), "a movie");
    }

    #[test]
    fn a_tracker_that_doesnt_answer_keeps_its_line() {
        use crate::tracking::{Stand, StatusLine};
        let line = |service: &'static str, label: &str| StatusLine { service, state: "watching", label: label.into(), ..Default::default() };
        let said = |l: StatusLine| Stand::said(l.service, Some(l));
        let shown = model(vec![tracker_row(&line("AniList", "Planned")), tracker_row(&line("Simkl", "Planned"))]);
        let labels = |stands, keep| tracker_rows(&shown, stands, keep).into_iter().map(|l| l.label.to_string()).collect::<Vec<_>>();
        let silent = || Stand::silent("Simkl", "sk:tv:5".into(), None);
        assert_eq!(labels(vec![said(line("AniList", "Watching")), silent()], true), ["Watching", "Planned"]);
        assert_eq!(labels(vec![said(line("AniList", "Watching"))], true), ["Watching"], "Simkl doesn't have it");
        assert_eq!(labels(vec![silent()], false), [""; 0], "another title's page");
        let waits = Stand::silent("Simkl", String::new(), Some(line("Simkl", "Dropped")));
        assert_eq!(labels(vec![waits], true), ["Dropped"], "a change that waits");
    }
}
