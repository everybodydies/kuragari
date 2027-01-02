//! The details page: facts, seasons, episodes and watched marks.

use std::cell::RefCell;
use std::sync::atomic::AtomicBool;

use kuragari_core::again::{Passes, note, noting, said};
use kuragari_core::away;
use kuragari_core::marking::change::{self, MarkedOne, Place};

use super::*;
use crate::again::{self, Part};

const EPISODE_W: u32 = 480;

pub(super) struct DetailsData {
    pub(super) item: Item,
    details: DetailsText,
    pub(super) poster_url: Option<String>,
    pub(super) backdrop_url: Option<String>,
    pub(super) seasons: Vec<Season>,
    /// The Rewatch button's menu.
    rewatch_choices: Vec<crate::rewatch::Choice>,
    /// The Mark watched button's menu.
    pub(super) season_marks: Vec<crate::watched::SeasonMark>,
    /// "Rewatching · 3 of 28", or empty.
    rewatch_label: String,
    pub(super) initial_season: usize,
    opens_at: usize,
    /// The episode a series' Play button starts.
    pub(super) next_up: Option<Item>,
    /// The episode that was opened: its series scrolls to it and marks it.
    pub(super) target: Option<String>,
    /// Those of `initial_season`, if they were asked for already.
    pub(super) episodes: Option<Vec<EpisodeData>>,
    /// Only what lists told of it is remembered.
    partial: bool,
}

/// The page is what is remembered of the server while it is away.
static REMEMBERED: AtomicBool = AtomicBool::new(false);

/// Whether the title page shows less than the server has: what is remembered of
/// it, or its downloads.
pub(super) fn waits_for_server(w: &AppWindow) -> bool {
    REMEMBERED.load(Ordering::SeqCst) || w.global::<AppState>().get_details_saved()
}

thread_local! {
    /// The show whose page loaded last, and the episode its Play button names.
    static NEXT: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
    /// That page as it named it, while a mark that waits makes it another.
    static NAMED: RefCell<Option<Details>> = const { RefCell::new(None) };
}

/// The episode that Play names on the page of this show, if that is the page
/// that loaded last.
pub(crate) fn next_named(show: &str) -> Option<String> {
    NEXT.with_borrow(|n| n.as_ref().filter(|(of, _)| of == show).map(|(_, next)| next.clone()))
}

/// A show's page after a mark that waits for the server, or its Undo, and while
/// the server is away: it names the episode that Play starts now, as far as
/// that is known here.
pub(crate) fn name_next_here(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let mut d = st.get_details();
    let Some(named) = next_named(&d.id) else { return };
    let cut_off = st.get_offline() && !crate::downloads::is_there(&named) && crate::downloads::plays_here(&d.id);
    if cut_off || crate::downloads::waits_watched(app, &named) {
        NAMED.with_borrow_mut(|n| {
            n.get_or_insert_with(|| d.clone());
        });
        let next = crate::downloads::next_here(app, &d.id);
        let text = details_text(&Item { kind: ItemKind::Series, ..Item::default() }, next.as_ref());
        d.progress = text.progress;
        d.progress_label = text.progress_label.as_str().into();
        d.safe_progress_label = text.safe_progress_label.as_str().into();
        d.play_label = text.play_label.as_str().into();
    } else if let Some(was) = NAMED.take().filter(|n| n.id == d.id) {
        d.progress = was.progress;
        d.progress_label = was.progress_label;
        d.safe_progress_label = was.safe_progress_label;
        d.play_label = was.play_label;
    } else {
        return;
    }
    st.set_details(d);
}

/// The Details screen's placeholders for `id`, with nothing left of the
/// page before.
fn blank_details(w: &AppWindow, id: &str) {
    let st = w.global::<AppState>();
    // Seerr was asked for the page before, to open it in the browser.
    st.set_seerr_opening(SharedString::new());
    st.set_details_tint(slint::Color::default());
    st.set_details_error(SharedString::new());
    st.set_details_error_fix(SharedString::new());
    st.set_episodes_error(SharedString::new());
    st.set_details_rest(SharedString::new());
    st.set_episodes_rest(SharedString::new());
    REMEMBERED.store(false, Ordering::SeqCst);
    st.set_details_loading(true);
    st.set_details_saved(false);
    st.set_details(Details {
        id: id.into(),
        ..Default::default()
    });
    st.set_seasons(model(Vec::new()));
    season::clear(w);
    season::reset_filter(w);
    forget_target(w);
    // An episode list still loading for the previous page is stale now.
    next_gen(&GEN.episodes);
    crate::extras::clear(w);
    crate::matches::clear(w);
    crate::rewatch::offer(w, Vec::new());
    crate::versions::offer(w, None);
    crate::watched::offer(w, Vec::new());
    st.set_rewatch_label(SharedString::new());
    crate::downloads::decorate_details(w);
}

/// Hands the Details screen to a page that isn't the server's (an anime
/// the library lacks): blanks it, and drops what was loading for it.
pub(crate) fn take_details(w: &AppWindow, id: &str) {
    next_gen(&GEN.details);
    blank_details(w, id);
    w.global::<AppState>().set_episodes_loading(false);
    crate::ratings::clear(w, crate::ratings::Page::Details);
}

/// What a title's page shows first, from the server. A season or an episode
/// gives its series, except an episode on an `EpisodePage`.
pub(super) async fn fetch_details(app: &AppRef, client: &Client, id: &str, episode_page: bool) -> jellyfin::Result<DetailsData> {
    let item = client.item(id).await.inspect_err(note)?;
    let mut seasons_known = true;
    let mut item = crate::versions::settle(app, client, item, crate::versions::Which::Picked).await;
    let mut want_season = None;
    let mut target = None;
    if (item.kind == ItemKind::Season || (item.kind == ItemKind::Episode && !episode_page))
        && let Some(series) = item.series_id.clone()
    {
        if item.kind == ItemKind::Episode {
            target = Some(item.id.clone());
        }
        let series = client.item(&series).await.inspect_err(note)?;
        want_season = Some(std::mem::replace(&mut item, series));
    }
    let (seasons, next_up) = if item.kind == ItemKind::Series {
        let (s, n) = tokio::join!(client.seasons(&item.id), client.next_up_for_series(&item.id));
        let mut s = match s.inspect_err(note) {
            Err(jellyfin::Error::NotRemembered) => {
                seasons_known = false;
                Vec::new()
            }
            s => s?,
        };
        crate::downloads::show_kept_marks(app, &mut s);
        count_seasons(&mut item, &s);
        (s, n.inspect_err(note).unwrap_or(None))
    } else {
        (Vec::new(), None)
    };
    let rewatch = if item.kind == ItemKind::Series {
        crate::rewatch::shown(app, client, &item.id).await
    } else {
        Default::default()
    };
    let next_up = rewatch.next.or(next_up);
    let marks = |i: &mut Item| crate::downloads::show_kept_marks(app, [i]);
    let next_up = kuragari_core::play::still_next(client, &item.id, next_up, marks).await.inspect_err(note).unwrap_or(None);
    let mut next_up = match next_up {
        Some(next) => Some(crate::versions::settle(app, client, next, crate::versions::Which::Picked).await),
        None => None,
    };
    // Again: a chosen version comes from the server.
    crate::downloads::show_kept_marks(app, [&mut item].into_iter().chain(&mut next_up));
    // Where the series opens by itself: at its next episode.
    let opens_at = opens_at(&seasons, next_up.as_ref());
    let initial_season = want_season
        .as_ref()
        .and_then(|opened| season_of(opened, &seasons))
        .unwrap_or(opens_at);
    let details = details_text(&item, next_up.as_ref());
    let poster_url = page_poster(client, &item);
    let backdrop_url = item
        .backdrop()
        .map(|(id, tag)| client.image_url(id, ImageType::Backdrop, Some(BACKDROP_W), Some(tag)));
    Ok(DetailsData {
        partial: client.is_remembered() && !(seasons_known && client.remembers_all_of(&item.id)),
        seasons: seasons
            .iter()
            .map(|s| Season {
                id: s.id.as_str().into(),
                name: s.name.as_str().into(),
                number: s.index_number.unwrap_or(-1),
                played: s.played(),
                unplayed: unplayed_count(s),
            })
            .collect(),
        rewatch_choices: crate::rewatch::choices(&seasons),
        season_marks: crate::watched::seasons(&seasons),
        rewatch_label: rewatch.label,
        item,
        details,
        poster_url,
        backdrop_url,
        initial_season,
        opens_at,
        next_up,
        target,
        episodes: None,
    })
}

/// Opens details. A season opens its series with that season selected, and
/// an episode its series at that episode, except on an `EpisodePage`.
/// `season`: season index to select (keeps the selection when refreshing).
pub(super) fn load_details(app: &AppRef, w: &AppWindow, id: String, season: Option<i32>) {
    load_details_at(app, w, id, season, None);
}

/// The same, at one of the show's downloaded episodes: its id and the number of
/// its season.
pub(super) fn load_details_at(app: &AppRef, w: &AppWindow, id: String, season: Option<i32>, at: Option<(String, i32)>) {
    let client = app.jf();
    if client.is_none() && crate::downloads::show_gone(&id) {
        return;
    }
    let generation = next_gen(&GEN.details);
    let st = w.global::<AppState>();
    let held = st.get_details().id == id.as_str();
    // The page says that it couldn't load, or never got that far: there is
    // nothing to refresh.
    let refreshing = held && st.get_details_error().is_empty() && !st.get_details_loading();
    let episode_page = matches!(app.route(), Route::EpisodePage { .. });
    let opened = id.clone();
    if !held {
        blank_details(w, &id);
    } else {
        // Its downloads may have changed behind another page.
        crate::downloads::decorate_details(w);
    }
    if !refreshing {
        // From Downloads, or without the server: what is kept of it, at once.
        // Unless all of its page is remembered, which has its downloads too.
        let known = client.as_ref().is_some_and(|c| c.remembers_all_of(&id));
        if !episode_page && (st.get_offline() && !known || client.is_none() || crate::downloads::starts_from_downloads(&id)) {
            show_downloaded(app, w, &id);
        }
    } else if st.get_offline() {
        crate::download_info::film_changed(w);
    }
    if let Some(at) = &at {
        aim(w, at);
    }
    let filled = season::picked_number(w);
    // One filled from the downloads has no seasons to stay on.
    let season = season.filter(|_| st.get_seasons().row_count() > 0);
    let Some(client) = client.filter(|_| crate::downloads::is_on_server(&id)) else { return };
    // Not a page that was there: it is loaded again for what changed.
    let ahead = if refreshing || episode_page || st.get_offline() { None } else { super::ahead::take(&client, &id) };
    let away = st.get_offline();
    if away {
        // It may be back by now.
        crate::downloads::look_again();
    }
    let by_itself = again::begin(app, Part::Details);
    let app2 = app.clone();
    app.spawn(
        noting(async move {
            match ahead {
                Some(page) => (Ok(page), false),
                None => {
                    let ask = |client: Client| {
                        let (app, id) = (app2.clone(), id.clone());
                        async move { fetch_details(&app, &client, &id, episode_page).await }
                    };
                    away::or_remembered(&client, away, ask).await
                }
            }
        }),
        {
            let app = app.clone();
            move |w, ((result, remembered), missed)| {
                if !is_current(&GEN.details, generation) {
                    return;
                }
                let st = w.global::<AppState>();
                let page = result.as_ref().map_or_else(|_| opened.clone(), |d| d.item.id.clone());
                let missed = if remembered { missed.or(jellyfin::Error::NotRemembered.again()) } else { missed };
                again::settle(&app, Part::Details, missed, move |app, w| {
                    let st = w.global::<AppState>();
                    // Another title's page took this one's place.
                    if st.get_details().id != page.as_str() {
                        return;
                    }
                    let season = if st.get_details_error().is_empty() { Some(st.get_selected_season()) } else { season };
                    load_details(app, w, page.clone(), season);
                });
                st.set_details_loading(false);
                if remembered || result.as_ref().is_err_and(|e| e.is_away()) {
                    late::page_gone(w);
                }
                late::heard(About::Page);
                if remembered {
                    go_offline(w);
                    // The page that is there is as new, and stays quietly.
                    if refreshing {
                        return;
                    }
                }
                let d = match result {
                    // What is kept with its downloads says more than a list did.
                    Ok(d) if d.partial && !episode_page && (st.get_details_saved() || !refreshing && show_downloaded(&app, w, &d.item.id)) => return,
                    Ok(d) => d,
                    Err(jellyfin::Error::Unauthorized) if st.get_details_saved() => {
                        return report(&app, w, "Couldn't load this title", &jellyfin::Error::Unauthorized);
                    }
                    // Its downloads show, or can: that beats an error.
                    Err(e)
                        if !matches!(e, jellyfin::Error::Unauthorized)
                            && (st.get_details_saved() || (!refreshing && !episode_page && show_downloaded(&app, w, &opened))) =>
                    {
                        log::info!("details, showing the downloads: {e}");
                        if e.is_away() {
                            go_offline(w);
                        }
                        return;
                    }
                    // Offline and only refreshing a page already shown
                    // (e.g. after playing a download): keep it quietly.
                    Err(e) if e.is_away() && refreshing => {
                        if crate::downloads::has_downloads() {
                            go_offline(w);
                        }
                        return;
                    }
                    Err(e) if refreshing && by_itself && missed.is_some() => return log::info!("details, again: {e}"),
                    // Of one that only lists told of, the rest isn't coming then.
                    Err(e) if refreshing && st.get_details_rest().is_empty() => return report(&app, w, "Couldn't load this title", &e),
                    // Said on the page itself, with Try again.
                    Err(e) => {
                        if matches!(e, jellyfin::Error::Unauthorized) {
                            // Not a blank page that reads as loaded.
                            st.set_details_error(library_error_text(&e, &st.get_server_name(), THIS_DEVICE).into());
                            return report(&app, w, "Couldn't load this title", &e);
                        }
                        went_offline(w, &e);
                        let message = library_error_text(&e, &st.get_server_name(), THIS_DEVICE);
                        st.set_details_error(said(&message, missed).into());
                        return;
                    }
                };
                st.set_details_error(SharedString::new());
                // The season it is on already, filled from the downloads. The one that
                // was asked for counts more, unless another was picked meanwhile.
                let was_on = season::picked_number(w).filter(|now| st.get_details_saved() && (d.item.id == opened || filled != Some(*now)));
                st.set_details_saved(false);
                REMEMBERED.store(remembered, Ordering::SeqCst);
                st.set_details_rest(if d.partial { away::REST.into() } else { SharedString::new() });
                if !remembered {
                    leave_offline(&app, w);
                }
                NAMED.take();
                NEXT.set(d.next_up.as_ref().map(|n| (d.item.id.clone(), n.id.clone())));
                let old = st.get_details();
                let keep_images = old.id == d.item.id.as_str();
                // An episode or season was opened: the page is its series now.
                if d.item.id != opened {
                    if episode_page {
                        app.settle_episode_page(&opened, &d.item.id);
                    } else {
                        app.settle_details(w, &opened, &d.item.id);
                    }
                }
                crate::downloads::start_from_downloads(&d.item.id, false);
                // Not on a reload: the page has moved on from it.
                if !refreshing {
                    st.set_episode_target(d.target.as_deref().or(at.as_ref().map(|(e, _)| e.as_str())).unwrap_or_default().into());
                }
                st.set_details_marks(crate::player::mark_rows(&crate::player::show_marks(&app.store, &d.item.id)));
                st.set_details_skips(crate::player::skips_for_ui(kuragari_core::skips::show_skips(&app.store, &d.item.id)));
                let genres = kuragari_core::details::genres_text(&d.item);
                st.set_details(Details {
                    id: d.item.id.as_str().into(),
                    kind: kind_str(d.item.kind).into(),
                    title: d.item.name.as_str().into(),
                    subtitle: d.details.subtitle.as_str().into(),
                    meta: d.details.meta.strip_suffix(genres.as_str()).map_or(d.details.meta.as_str(), |m| m.trim_end_matches(" · ")).into(),
                    genres: genres.into(),
                    filler: filler::of_page(&app, &d.item),
                    overview: d.item.overview.clone().unwrap_or_default().into(),
                    poster: if keep_images { old.poster } else { Default::default() },
                    has_poster: keep_images && old.has_poster,
                    backdrop: if keep_images { old.backdrop } else { Default::default() },
                    wash: if keep_images { old.wash } else { Default::default() },
                    wash_edge: if keep_images { old.wash_edge } else { Default::default() },
                    has_backdrop: keep_images && old.has_backdrop,
                    played: d.item.played(),
                    favourite: crate::favourites::shown(&d.item.id, is_favourite(&d.item)),
                    progress: d.details.progress,
                    progress_label: d.details.progress_label.as_str().into(),
                    safe_progress_label: d.details.safe_progress_label.as_str().into(),
                    play_label: d.details.play_label.as_str().into(),
                    can_play: d.details.can_play,
                    can_restart: d.details.can_restart,
                    can_download: crate::downloads::downloadable(d.item.kind),
                    download_state: Default::default(),
                    download_progress: 0.0,
                    download_newer: Default::default(),
                    wide: d.item.kind == ItemKind::Episode && d.item.image_tag(ImageType::Primary).is_some(),
                    before: if refreshing { old.before } else { Default::default() },
                    after: if refreshing { old.after } else { Default::default() },
                });
                if d.item.kind == ItemKind::Episode {
                    load_neighbours(&app, w, d.item.clone());
                }
                st.set_rewatch_label(d.rewatch_label.into());
                crate::watched::offer(w, d.season_marks);
                show_watched(w, &d.item);
                // A film's button comes with its AniList line (see `extras`).
                if d.item.kind != ItemKind::Movie || !refreshing || !d.item.played() {
                    crate::rewatch::offer(w, d.rewatch_choices);
                }
                if !remembered {
                    crate::downloads::server_user_data(&app, &d.item);
                }
                crate::downloads::decorate_details(w);
                if d.item.kind == ItemKind::Series && !remembered {
                    crate::downloads::load_seasons(&app, w, &d.item.id);
                    crate::download_info::loaded(&app, &d.item);
                }
                // The parts of a page that is only being completed stay up.
                let quiet = by_itself && refreshing;
                again::quietly(quiet, || crate::extras::load(&app, w, &d.item, d.next_up.clone()));
                crate::versions::offer(w, if d.item.kind == ItemKind::Series { d.next_up.as_ref() } else { Some(&d.item) });
                load_details_image(&app, d.item.id.clone(), d.poster_url, true);
                load_details_image(&app, d.item.id.clone(), d.backdrop_url, false);

                // Another may have been picked while it completed the page.
                let season = if quiet && st.get_seasons().row_count() > 0 { Some(st.get_selected_season()) } else { season };
                let seasons = if d.item.kind == ItemKind::Series { season::with_downloaded(d.seasons.clone(), &d.item.id) } else { Vec::new() };
                // Those that only downloads are left of stand among the server's.
                let place = |at: usize| d.seasons.get(at).and_then(|s| seasons.iter().position(|o| o.id == s.id)).unwrap_or(0);
                OPENS_AT.set(place(d.opens_at) as i32);
                let index = was_on
                    .and_then(|number| season::index_numbered(&seasons, number))
                    .or_else(|| season.map(|s| s as usize).filter(|s| *s < seasons.len()))
                    .unwrap_or_else(|| place(d.initial_season));
                let picked = seasons.get(index).cloned();
                season::show_seasons(w, seasons, |_| Some(index));
                let season_id = picked.as_ref().and_then(|s| season_id(w, s));
                crate::matches::load(w, &d.item, d.next_up.clone(), season_id.clone());
                crate::ratings::load(&app, w, crate::ratings::Page::Details, &d.item, season_id, None);
                if let Some(picked) = picked {
                    let ahead = d.episodes.filter(|_| d.seasons.get(d.initial_season).is_some_and(|s| s.id == picked.id));
                    again::quietly(quiet, || load_episodes(&app, w, index as i32, ahead));
                } else {
                    season::clear(w);
                }
            }
        },
    );
}

/// Shows the downloads of the series `id`, or of the one the episode `id` is
/// from, or that of the movie `id`. False when there are none.
fn show_downloaded(app: &AppRef, w: &AppWindow, id: &str) -> bool {
    if let Some(film) = crate::downloads::film_of(id) {
        if film.id != id {
            app.settle_details(w, id, &film.id);
        }
        crate::download_info::show_film(app, w, &film);
        return true;
    }
    let Some(key) = crate::downloads::show_of(id) else { return false };
    if key != id {
        app.settle_details(w, id, &key);
    }
    filler::open(app, &key);
    let shows = crate::download_info::show(app, w, &key);
    // It is one of its episodes.
    if shows
        && key != id
        && let Some(e) = crate::downloads::marked_show(&key).iter().find(|e| e.has_version(id))
    {
        aim(w, &(e.id.clone(), kuragari_core::downloads::season_of(&e.item)));
    }
    shows
}

/// Turns a page that is made of its downloads to one of them: its id and the
/// number of its season.
fn aim(w: &AppWindow, (episode, number): &(String, i32)) {
    let st = w.global::<AppState>();
    st.set_episode_target(episode.as_str().into());
    if let Some(index) = season::index_numbered(&st.get_seasons().iter().collect::<Vec<_>>(), *number) {
        season::set_picked(w, index);
    }
    crate::downloads::decorate_details(w);
}

pub(crate) fn load_details_image(app: &AppRef, id: String, url: Option<String>, poster: bool) {
    let Some(url) = url else { return };
    let ui = app.ui.clone();
    app.images.load(url, move |img| {
        if let Some(w) = ui.upgrade() {
            show_details_image(&w, &id, img, poster);
        }
    });
}

/// Loads the poster that the page of `id` probably has, while the page itself is
/// still loading. What the page says since then counts more: this can be outdated.
pub(crate) fn load_poster_early(app: &AppRef, id: String, url: Option<String>) {
    let Some(url) = url else { return };
    let ui = app.ui.clone();
    app.images.load(url, move |img| {
        if let Some(w) = ui.upgrade()
            && !w.global::<AppState>().get_details().has_poster
        {
            show_details_image(&w, &id, img, true);
        }
    });
}

fn show_details_image(w: &AppWindow, id: &str, img: slint::Image, poster: bool) {
    let st = w.global::<AppState>();
    let mut d = st.get_details();
    if d.id != id {
        return;
    }
    // The poster sets the accent; the backdrop only when there is no poster tint.
    let no_tint = st.get_details_tint() == slint::Color::default();
    if (poster || no_tint)
        && let Some(tint) = crate::images::tint_of(&img)
    {
        st.set_details_tint(tint);
    }
    if poster {
        d.poster = img;
        d.has_poster = true;
    } else {
        (d.wash, d.wash_edge) = crate::images::wash(&img);
        d.backdrop = img;
        d.has_backdrop = true;
    }
    st.set_details(d);
}

pub(super) fn select_season(app: &AppRef, w: &AppWindow, index: i32) {
    let st = w.global::<AppState>();
    st.set_selected_season(index);
    load_episodes(app, w, index, None);
    let Some(season) = st.get_seasons().row_data(index.max(0) as usize) else { return };
    if st.get_details_saved() {
        crate::download_info::season_changed(app, w);
        return;
    }
    crate::downloads::load_seasons_if_missing(app, w, &st.get_details().id);
    // Rate and Fix match are about the season on show.
    if let Some(id) = season_id(w, &season).filter(|id| !crate::matches::is_about(id)) {
        crate::matches::season_changed(&id);
        let first = crate::downloads::first_of_season(w, &id);
        crate::ratings::season_changed(app, w, id, first);
    }
}

/// The server's id of the picked season `season`. Its downloads know it where the
/// server has lost it.
fn season_id(w: &AppWindow, season: &Season) -> Option<String> {
    if season::is_here(&season.id) { crate::downloads::open_show_parts(w)?.season_id } else { Some(season.id.to_string()) }
}

pub(super) struct EpisodeData {
    pub(super) id: String,
    number: Option<i32>,
    home: season::Home,
    title: String,
    safe_title: String,
    overview: String,
    runtime: String,
    pub(super) thumb_url: Option<String>,
    progress: f32,
    played: bool,
    /// "Mark watched up to here" on a later one marks it.
    left: bool,
    /// A special listed inside a regular season.
    apart: bool,
    /// The same, and not the other way round.
    special: bool,
}

/// `specials`: it is the season of Specials.
pub(super) async fn fetch_episodes(app: &AppRef, client: &Client, series: &str, season: &str, specials: bool) -> jellyfin::Result<Vec<EpisodeData>> {
    let mut eps = crate::versions::episodes(client, series, Some(season)).await?;
    crate::downloads::show_kept_marks(app, &mut eps);
    Ok(eps
        .iter()
        .map(|e| EpisodeData {
            id: e.id.clone(),
            number: e.index_number,
            home: season::Home { number: e.parent_index_number, id: e.season_id.clone() },
            title: e.name.clone(),
            special: crate::watched::is_special(e) && !specials,
            safe_title: name_in_season(e.index_number, crate::watched::is_special(e) && !specials),
            overview: e.overview.clone().unwrap_or_default(),
            runtime: e.runtime_secs().map(format_duration).unwrap_or_default(),
            thumb_url: e.image_tag(ImageType::Primary).map(|tag| {
                client.image_url(&e.id, ImageType::Primary, Some(EPISODE_W), Some(tag))
            }),
            progress: progress_of(e),
            played: e.played(),
            left: crate::watched::left_to_mark(e, specials),
            apart: crate::watched::is_special(e) != specials,
        })
        .collect())
}

/// `ahead`: those of the season, if they are there already.
fn load_episodes(app: &AppRef, w: &AppWindow, index: i32, ahead: Option<Vec<EpisodeData>>) {
    let st = w.global::<AppState>();
    let Some(season) = st.get_seasons().row_data(index.max(0) as usize) else {
        return;
    };
    filler::open(app, &st.get_details().id);
    let client = app.jf().filter(|_| !season::is_here(&season.id));
    let Some(client) = client else {
        // Only its downloads are known.
        next_gen(&GEN.episodes);
        st.set_episodes_error(SharedString::new());
        st.set_episodes_loading(false);
        return season::list_here(w, season);
    };
    let series_id = st.get_details().id.to_string();
    let season_id = season.id.to_string();
    let specials = crate::watched::is_specials(&season_id);
    let by_itself = again::begin(app, Part::Episodes);
    let generation = next_gen(&GEN.episodes);
    if !by_itself {
        st.set_episodes_error(SharedString::new());
        st.set_episodes_rest(SharedString::new());
        // Its downloads show until the server answers: at once while it is away,
        // or already where the page was opened from them.
        let known = client.remembers_episodes(&series_id, Some(&season_id));
        let here = if st.get_offline() && !known && !season::is_of(&season) && season::has_here(w, &season) {
            season::list_here(w, season.clone());
            true
        } else {
            season::is_of(&season) && st.get_episodes_local()
        };
        if !here {
            st.set_episodes_emptying(false);
        }
        st.set_episodes_loading(!here);
    }
    let away = st.get_offline();
    let app2 = app.clone();
    let series = series_id.clone();
    app.spawn(
        async move {
            match ahead {
                Some(episodes) => (Ok(episodes), false),
                None => {
                    let ask = |client: Client| {
                        let (app, series, season) = (app2.clone(), series_id.clone(), season_id.clone());
                        async move { fetch_episodes(&app, &client, &series, &season, specials).await }
                    };
                    away::or_remembered(&client, away, ask).await
                }
            }
        },
        {
            let app = app.clone();
            let shown = season.clone();
            let arrive = move |w: &AppWindow, (result, remembered): (jellyfin::Result<Vec<EpisodeData>>, bool)| {
                if !is_current(&GEN.episodes, generation) {
                    return;
                }
                let st = w.global::<AppState>();
                st.set_episodes_loading(false);
                st.set_episodes_emptying(false);
                let missed = if remembered { jellyfin::Error::NotRemembered.again() } else { result.as_ref().err().and_then(Passes::again) };
                again::settle(&app, Part::Episodes, missed, move |app, w| {
                    if is_current(&GEN.episodes, generation) {
                        load_episodes(app, w, index, None);
                    }
                });
                let eps = match result {
                    Ok(e) => {
                        st.set_episodes_error(SharedString::new());
                        st.set_episodes_rest(SharedString::new());
                        if remembered {
                            go_offline(w);
                        } else {
                            leave_offline(&app, w);
                        }
                        e
                    }
                    Err(e) => {
                        if matches!(e, jellyfin::Error::Unauthorized) {
                            return report(&app, w, "Couldn't load episodes", &e);
                        }
                        // The rest of the page is there: only this season waits.
                        let away = e.is_away() && !e.is_certificate();
                        if away {
                            go_offline(w);
                        }
                        if by_itself && missed.is_some() && st.get_episodes().row_count() > 0 {
                            log::info!("episodes, again: {e}");
                            return;
                        }
                        // What is downloaded of it plays all the same.
                        if season::has_here(w, &season) {
                            season::set_season(w, &season, None);
                            if away {
                                return;
                            }
                        } else {
                            season::clear(w);
                            if away {
                                st.set_episodes_rest(away::REST.into());
                                return;
                            }
                        }
                        st.set_episodes_rest(SharedString::new());
                        // Said above the grid, with Try again.
                        let message = library_error_text(&e, &st.get_server_name(), THIS_DEVICE);
                        st.set_episodes_error(said(&message, missed).into());
                        return;
                    }
                };
                let ids = eps.iter().map(|e| e.id.clone()).collect();
                // An episode before it is still to be watched.
                let mut behind = crate::watched::left_before(&season.id);
                let rows = eps
                    .into_iter()
                    .map(|e| season::Listed {
                        row: Episode {
                            id: e.id.as_str().into(),
                            number: number_in_season(e.number, e.special).into(),
                            title: e.title.as_str().into(),
                            safe_title: e.safe_title.as_str().into(),
                            overview: e.overview.as_str().into(),
                            runtime: e.runtime.as_str().into(),
                            progress: e.progress,
                            played: e.played,
                            behind: {
                                let was = behind && !e.apart;
                                behind |= e.left;
                                was
                            },
                            ..Default::default()
                        },
                        number: e.number,
                        home: e.home,
                        apart: e.apart,
                        still: e.thumb_url,
                    })
                    .collect();
                // The same episodes again keep their cards and stills, so
                // ones that are still arriving aren't cut short.
                season::set_season(w, &season, Some(rows));
                if let Some(client) = app.jf() {
                    filler::look(&app, client, series, ids);
                }
                crate::downloads::decorate_details(w);
            };
            move |w, result| {
                if !is_current(&GEN.episodes, generation) {
                    return;
                }
                // The season before, still there and dimmed, fades out first.
                let st = w.global::<AppState>();
                if season::is_of(&shown) || st.get_episodes().row_count() == 0 {
                    return arrive(w, result);
                }
                st.set_episodes_emptying(true);
                let ui = w.as_weak();
                slint::Timer::single_shot(season::LEAVE, move || {
                    if let Some(w) = ui.upgrade() {
                        arrive(&w, result);
                    }
                });
            }
        },
    );
}

/// Fills in the episode page's previous and next ones, once the page is up:
/// in its season, or its show's next season. Without an answer the page does
/// without.
fn load_neighbours(app: &AppRef, w: &AppWindow, episode: Item) {
    let Some(client) = client_for_page(app, w) else { return };
    app.spawn(
        async move {
            let found = beside(&client, &episode).await;
            (episode.id, found)
        },
        |w, (id, found)| {
            // No answer: what was known stays.
            let Some((before, after)) = found else { return };
            let st = w.global::<AppState>();
            let mut d = st.get_details();
            if d.id == id.as_str() {
                d.before = before.unwrap_or_default().into();
                d.after = after.unwrap_or_default().into();
                st.set_details(d);
            }
        },
    );
}

async fn beside(client: &jellyfin::Client, episode: &Item) -> Option<(Option<String>, Option<String>)> {
    let series = episode.series_id.as_ref()?;
    // Its own season first: a long show has thousands.
    let mut near = None;
    if let Some(season) = &episode.season_id
        && let Ok(list) = client.episodes(series, Some(season)).await
    {
        let found = around(&list, episode);
        if let (Some(_), Some(_)) = &found {
            return Some(found);
        }
        near = Some(found).filter(|(before, after)| before.is_some() || after.is_some());
    }
    match client.episodes(series, None).await {
        Ok(all) => Some(around(&all, episode)),
        Err(e) => {
            log::warn!("the episodes beside {}: {e}", episode.id);
            near
        }
    }
}

/// Specials are apart: from one you go to another.
fn around(all: &[Item], episode: &Item) -> (Option<String>, Option<String>) {
    let special = crate::watched::is_special(episode);
    let list: Vec<&Item> = all.iter().filter(|e| crate::watched::is_special(e) == special && crate::player::has_file(e)).collect();
    let Some(at) = list.iter().position(|e| e.id == episode.id) else { return (None, None) };
    let id = |i: Option<usize>| i.and_then(|i| list.get(i)).map(|e| e.id.clone());
    (id(at.checked_sub(1)), id(Some(at + 1)))
}

pub(super) fn toggle_played(app: &AppRef, w: &AppWindow, id: String) {
    let Some(client) = app.jf() else { return };
    let st = w.global::<AppState>();
    let currently = if st.get_details().id == id.as_str() {
        st.get_details().played
    } else {
        season::episode_shown(&id).is_some_and(|e| e.played)
    };
    let target = !currently;
    // Marking watched clears the resume point: with one, the toast has Undo.
    let left_off = target && progress_shown(w, &id) > 0.0;
    let title = if left_off { shown_title(w, &id) } else { String::new() };
    // Optimistic update; refreshed from the server below.
    let progress = progress_shown(w, &id);
    let on_calendar = set_played_everywhere(w, &id, target);
    let marked = id.clone();
    let app2 = app.clone();
    // Without the resume point there would be no way back.
    let place = if left_off { Place::Needed } else { Place::Goes };
    app.spawn_change(
        async move { change::mark_one(&app2, client, id, target, place, 0).await },
        {
            let app = app.clone();
            move |w, result| match result {
                Ok(MarkedOne::Later(kept)) => {
                    let app2 = app.clone();
                    crate::watched::offer_undo_later(&app, w, kept.message.clone(), kept, move |w, stays| {
                        if !stays {
                            if let Some(was) = on_calendar {
                                crate::calendar::put_back(&app2, &marked, was);
                            }
                            set_played_everywhere(w, &marked, !target);
                            show_progress(w, &marked, progress);
                        }
                    });
                }
                Ok(MarkedOne::Now(before)) => {
                    if target && before.resumes() {
                        crate::card_menu::offer_undo_watched(&app, &title, before);
                    }
                    if target {
                        crate::downloads::finished::check_after_undo(&app);
                    } else {
                        crate::downloads::finished::unmark_now();
                    }
                    crate::favourites::mark_home_behind();
                    refresh_current(&app, w)
                }
                Err(e) => {
                    if let Some(was) = on_calendar {
                        crate::calendar::put_back(&app, &marked, was);
                    }
                    // As it was, whether or not the server can say so.
                    set_played_everywhere(w, &marked, !target);
                    show_progress(w, &marked, progress);
                    watched_mark_undone(&app, w);
                    report(&app, w, if target { "Couldn't mark it watched" } else { "Couldn't mark it unwatched" }, &e);
                    refresh_current(&app, w);
                }
            }
        },
    );
}

/// The title's own cards on the pages behind this one: a film watched since,
/// or a series' episodes marked here, change their check, count and progress.
fn show_watched(w: &AppWindow, item: &Item) {
    let left = unplayed_count(item);
    let show = |m: &ModelRc<Card>, played: bool, progress: f32| {
        update_rows(
            m,
            |c| c.id == item.id.as_str() && (c.played != played || c.unplayed_count != left || c.progress != progress),
            |c| {
                c.played = played;
                c.unplayed_count = left;
                c.progress = progress;
            },
        );
    };
    // The wide cards go on with a title, also with one that is watched again.
    let (rows, others): (Vec<_>, Vec<_>) = w.global::<AppState>().get_home_rows().iter().partition(|r| r.wide);
    for r in rows {
        show(&r.cards, done_with(item), resume_progress(item));
    }
    let search = w.global::<AppState>().get_search_library();
    for m in others.into_iter().map(|r| r.cards).chain(library_models(w)).chain([search]) {
        show(&m, item.played(), progress_of(item));
    }
}

/// How far the title or episode `id` on the details page has been watched.
fn progress_shown(w: &AppWindow, id: &str) -> f32 {
    let st = w.global::<AppState>();
    let d = st.get_details();
    if d.id == id { d.progress } else { season::episode_shown(id).map_or(0.0, |e| e.progress) }
}

/// Puts back what [`progress_shown`] said.
fn show_progress(w: &AppWindow, id: &str, progress: f32) {
    let st = w.global::<AppState>();
    let mut d = st.get_details();
    if d.id == id {
        d.progress = progress;
        st.set_details(d);
    }
    season::update_episodes(w, |e| e.id == id, |e| e.progress = progress);
}

/// What the details page calls the title or episode `id`.
fn shown_title(w: &AppWindow, id: &str) -> String {
    let st = w.global::<AppState>();
    let d = st.get_details();
    if d.id == id {
        return d.title.to_string();
    }
    season::episode_shown(id).map(|e| e.title.to_string()).unwrap_or_default()
}

/// Returns what the Calendar showed, for when the server says no.
pub(crate) fn set_played_everywhere(w: &AppWindow, id: &str, played: bool) -> Option<crate::calendar::Marks> {
    crate::person::set_played(id, played);
    crate::downloads::show_marked(w, &[id.to_owned()], played);
    let on_calendar = crate::calendar::mark(id, |m| m.set_played(played));
    let st = w.global::<AppState>();
    let mut d = st.get_details();
    if d.id == id {
        d.played = played;
        if played {
            d.progress = 0.0;
        }
        st.set_details(d);
    }
    season::update_episodes(
        w,
        |e| e.id == id,
        |e| {
            e.played = played;
            if played {
                e.progress = 0.0;
            }
        },
    );
    for m in home_models(w)
        .into_iter()
        .chain(library_models(w))
        .chain([st.get_search_library(), st.get_person_library()])
    {
        update_rows(&m, |c| c.id == id, |c| c.played = played);
    }
    on_calendar
}
