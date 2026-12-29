//! The details page: facts, seasons, episodes and watched marks.

use std::cell::RefCell;

use kuragari_core::again::{Passes, note, noting, said};
use kuragari_core::marking::change::{self, MarkedOne, Place};

use super::*;
use crate::again::{self, Part};

const EPISODE_W: u32 = 480;

pub(super) struct DetailsData {
    pub(super) item: Item,
    details: DetailsText,
    pub(super) poster_url: Option<String>,
    pub(super) backdrop_url: Option<String>,
    pub(super) seasons: Vec<(String, String, bool, i32)>,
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

/// A show's page after a mark that waits for the server, or its Undo: it names
/// the episode that Play starts now, as far as that is known here.
pub(crate) fn name_next_here(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let mut d = st.get_details();
    let Some(named) = next_named(&d.id) else { return };
    if crate::downloads::waits_watched(app, &named) {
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
    st.set_details_loading(true);
    st.set_details_saved(false);
    st.set_details(Details {
        id: id.into(),
        ..Default::default()
    });
    st.set_seasons(model(Vec::new()));
    st.set_episodes(model(Vec::new()));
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
        let mut s = s.inspect_err(note)?;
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
    let poster_url = item
        .poster()
        .map(|(id, tag)| client.image_url(id, ImageType::Primary, Some(480), Some(tag)));
    let backdrop_url = item
        .backdrop()
        .map(|(id, tag)| client.image_url(id, ImageType::Backdrop, Some(BACKDROP_W), Some(tag)));
    Ok(DetailsData {
        seasons: seasons
            .iter()
            .map(|s| (s.id.clone(), s.name.clone(), s.played(), unplayed_count(s)))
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
        // It may have been opened for its other side.
        crate::downloads::decorate_details(w);
    }
    if !refreshing {
        // From Downloads, or without the server: what is kept of it, at once.
        if !episode_page && (st.get_offline() || client.is_none() || crate::downloads::is_on_downloads(&id)) {
            show_downloaded(app, w, &id);
        }
    }
    // One filled from the downloads has no seasons to stay on.
    let season = season.filter(|_| st.get_seasons().row_count() > 0);
    let Some(client) = client.filter(|_| crate::downloads::is_on_server(&id)) else { return };
    // Not a page that was there: it is loaded again for what changed.
    let ahead = if refreshing || episode_page || st.get_offline() { None } else { super::ahead::take(&client, &id) };
    let by_itself = again::begin(app, Part::Details);
    let app2 = app.clone();
    app.spawn(
        noting(async move {
            match ahead {
                Some(page) => Ok(page),
                None => fetch_details(&app2, &client, &id, episode_page).await,
            }
        }),
        {
            let app = app.clone();
            move |w, (result, missed)| {
                if !is_current(&GEN.details, generation) {
                    return;
                }
                let st = w.global::<AppState>();
                let page = result.as_ref().map_or_else(|_| opened.clone(), |d| d.item.id.clone());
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
                let d = match result {
                    Ok(d) => d,
                    Err(jellyfin::Error::Unauthorized) if st.get_details_saved() => {
                        return report(&app, w, "Couldn't load details", &jellyfin::Error::Unauthorized);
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
                    Err(e) if refreshing => return report(&app, w, "Couldn't load details", &e),
                    // Said on the page itself, with Try again.
                    Err(e) => {
                        if matches!(e, jellyfin::Error::Unauthorized) {
                            // Not a blank page that reads as loaded.
                            st.set_details_error(library_error_text(&e, &st.get_server_name(), THIS_DEVICE).into());
                            return report(&app, w, "Couldn't load details", &e);
                        }
                        went_offline(w, &e);
                        let message = library_error_text(&e, &st.get_server_name(), THIS_DEVICE);
                        st.set_details_error(said(&message, missed).into());
                        return;
                    }
                };
                st.set_details_error(SharedString::new());
                st.set_details_saved(false);
                leave_offline(&app, w);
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
                        // One episode or season of it was asked for, here or not.
                        crate::downloads::remember_side(&d.item.id, false);
                    }
                }
                // Not on a reload: the page has moved on from it.
                if !refreshing {
                    st.set_episode_target(d.target.as_deref().unwrap_or_default().into());
                }
                st.set_details_marks(crate::player::mark_rows(&crate::player::show_marks(&app.store, &d.item.id)));
                st.set_details_skips(crate::player::skips_for_ui(kuragari_core::skips::show_skips(&app.store, &d.item.id)));
                let genres = kuragari_core::details::genres_text(&d.item);
                st.set_details(Details {
                    id: d.item.id.as_str().into(),
                    kind: kind_str(d.item.kind).into(),
                    title: d.item.name.as_str().into(),
                    safe_title: episode_name(d.item.index_number).into(),
                    subtitle: d.details.subtitle.as_str().into(),
                    meta: d.details.meta.strip_suffix(genres.as_str()).map_or(d.details.meta.as_str(), |m| m.trim_end_matches(" · ")).into(),
                    genres: genres.into(),
                    overview: d.item.overview.clone().unwrap_or_default().into(),
                    poster: if keep_images { old.poster } else { Default::default() },
                    poster_blurred: if keep_images { old.poster_blurred } else { Default::default() },
                    has_poster: keep_images && old.has_poster,
                    backdrop: if keep_images { old.backdrop } else { Default::default() },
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
                    load_neighbours(&app, d.item.clone());
                }
                st.set_rewatch_label(d.rewatch_label.into());
                crate::watched::offer(w, d.season_marks);
                show_watched(w, &d.item);
                // A film's button comes with its AniList line (see `extras`).
                if d.item.kind != ItemKind::Movie || !refreshing || !d.item.played() {
                    crate::rewatch::offer(w, d.rewatch_choices);
                }
                crate::downloads::server_user_data(&app, &d.item);
                crate::downloads::decorate_details(w);
                if d.item.kind == ItemKind::Series {
                    crate::downloads::load_seasons(&app, w, &d.item.id);
                    crate::download_info::loaded(&app, &d.item);
                }
                // The parts of a page that is only being completed stay up.
                let quiet = by_itself && refreshing;
                again::quietly(quiet, || crate::extras::load(&app, w, &d.item, d.next_up.clone()));
                crate::versions::offer(w, if d.item.kind == ItemKind::Series { d.next_up.as_ref() } else { Some(&d.item) });
                let still = d.item.kind == ItemKind::Episode && d.item.image_tag(ImageType::Primary).is_some();
                load_details_image(&app, d.item.id.clone(), d.poster_url, true, still);
                load_details_image(&app, d.item.id.clone(), d.backdrop_url, false, false);

                let seasons: Vec<Season> = d
                    .seasons
                    .iter()
                    .map(|(id, name, played, unplayed)| Season {
                        id: id.as_str().into(),
                        name: name.as_str().into(),
                        played: *played,
                        unplayed: *unplayed,
                    })
                    .collect();
                let has_seasons = !seasons.is_empty();
                // Another may have been picked while it completed the page.
                let season = if quiet && st.get_seasons().row_count() > 0 { Some(st.get_selected_season()) } else { season };
                OPENS_AT.set(d.opens_at as i32);
                // The one its Downloaded side is on first: without the server
                // it may have gone to another than all episodes are on.
                let index = crate::downloads::season_to_open(w)
                    .and_then(|id| seasons.iter().position(|s| s.id == id.as_str()))
                    .or_else(|| season.map(|s| s as usize).filter(|s| *s < seasons.len()))
                    .unwrap_or(d.initial_season);
                let season_id = has_seasons.then(|| seasons[index].id.to_string());
                if let Some(new) = sync_model(&st.get_seasons(), seasons, |s| s.id.clone()) {
                    st.set_seasons(new);
                }
                crate::matches::load(w, &d.item, d.next_up.clone(), season_id.clone());
                if let Some(id) = &season_id {
                    crate::downloads::season_picked(w, id);
                }
                crate::ratings::load(&app, w, crate::ratings::Page::Details, &d.item, season_id, None);
                // The Downloaded side can be on one that the server lost.
                if let Some(id) = crate::downloads::season_to_open(w) {
                    about_season(&app, w, &id);
                }
                if has_seasons {
                    st.set_selected_season(index as i32);
                    let ahead = d.episodes.filter(|_| index == d.initial_season);
                    again::quietly(quiet, || load_episodes(&app, w, index as i32, ahead));
                } else {
                    st.set_episodes(model(Vec::new()));
                }
            }
        },
    );
}

/// Shows the downloads of the series `id`, or of the one the episode `id` is
/// from. False when there are none.
fn show_downloaded(app: &AppRef, w: &AppWindow, id: &str) -> bool {
    let Some(key) = crate::downloads::show_of(id) else { return false };
    if key != id {
        app.settle_details(w, id, &key);
    }
    crate::download_info::show(app, w, &key)
}

/// `still`: the poster is an episode's own picture, which "Hide spoilers" blurs.
pub(crate) fn load_details_image(app: &AppRef, id: String, url: Option<String>, poster: bool, still: bool) {
    let Some(url) = url else { return };
    let ui = app.ui.clone();
    app.images.load(url, move |img| {
        let Some(w) = ui.upgrade() else { return };
        let st = w.global::<AppState>();
        let mut d = st.get_details();
        if d.id != id.as_str() {
            return;
        }
        // The poster sets the accent; the backdrop only when there is no poster tint.
        let no_tint = st.get_details_tint() == slint::Color::default();
        if (poster || no_tint)
            && let Some(tint) = crate::images::tint_of(&img) {
                st.set_details_tint(tint);
            }
        if poster {
            d.poster_blurred = if still { crate::images::blurred(&img) } else { Default::default() };
            d.poster = img;
            d.has_poster = true;
        } else {
            d.backdrop = img;
            d.has_backdrop = true;
        }
        st.set_details(d);
    });
}

pub(super) fn select_season(app: &AppRef, w: &AppWindow, index: i32) {
    let st = w.global::<AppState>();
    st.set_selected_season(index);
    load_episodes(app, w, index, None);
    crate::downloads::load_seasons_if_missing(app, w, &st.get_details().id);
    if let Some(season) = st.get_seasons().row_data(index.max(0) as usize) {
        crate::downloads::season_picked(w, &season.id);
        about_season(app, w, &season.id);
    }
}

/// Selects the season with this id on the server, if the page lists it and it
/// isn't selected already. Without the server its episodes wouldn't load:
/// what is there stays, and only Rate and Fix match follow.
pub(crate) fn select_season_by_id(app: &AppRef, w: &AppWindow, id: Option<&str>) {
    let st = w.global::<AppState>();
    let at = st.get_seasons().iter().position(|s| Some(s.id.as_str()) == id).map(|i| i as i32);
    if let Some(index) = at.filter(|i| *i != st.get_selected_season() && !st.get_offline()) {
        select_season(app, w, index);
    } else if let Some(id) = id.filter(|_| !st.get_details_saved()) {
        // Also for one that is gone from the server.
        about_season(app, w, id);
    }
}

/// Rate and Fix match are about the season `id`, the one on show.
fn about_season(app: &AppRef, w: &AppWindow, id: &str) {
    if !crate::matches::is_about(id) {
        crate::matches::season_changed(id);
        crate::ratings::season_changed(app, w, id.to_string(), crate::downloads::first_of_season(id));
    }
}

pub(super) struct EpisodeData {
    pub(super) id: String,
    number: String,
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
}

/// `specials`: it is the season of Specials.
pub(super) async fn fetch_episodes(app: &AppRef, client: &Client, series: &str, season: &str, specials: bool) -> jellyfin::Result<Vec<EpisodeData>> {
    let mut eps = crate::versions::episodes(client, series, Some(season)).await?;
    crate::downloads::show_kept_marks(app, &mut eps);
    Ok(eps
        .iter()
        .map(|e| EpisodeData {
            id: e.id.clone(),
            number: e.index_number.map(|n| format!("E{n}")).unwrap_or_default(),
            title: e.name.clone(),
            safe_title: episode_name(e.index_number),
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
    let Some(client) = app.jf() else { return };
    let st = w.global::<AppState>();
    let series_id = st.get_details().id.to_string();
    let Some(season) = st.get_seasons().row_data(index.max(0) as usize) else {
        return;
    };
    let season_id = season.id.to_string();
    let specials = crate::watched::is_specials(&season_id);
    let by_itself = again::begin(app, Part::Episodes);
    let generation = next_gen(&GEN.episodes);
    if !by_itself {
        st.set_episodes_error(SharedString::new());
        st.set_episodes_emptying(false);
        st.set_episodes_loading(true);
    }
    let app2 = app.clone();
    app.spawn(
        async move {
            match ahead {
                Some(episodes) => Ok(episodes),
                None => fetch_episodes(&app2, &client, &series_id, &season_id, specials).await,
            }
        },
        {
            let app = app.clone();
            let arrive = move |w: &AppWindow, result: Result<Vec<EpisodeData>, jellyfin::Error>| {
                if !is_current(&GEN.episodes, generation) {
                    return;
                }
                let st = w.global::<AppState>();
                st.set_episodes_loading(false);
                st.set_episodes_emptying(false);
                let missed = result.as_ref().err().and_then(Passes::again);
                again::settle(&app, Part::Episodes, missed, move |app, w| {
                    if is_current(&GEN.episodes, generation) {
                        load_episodes(app, w, index, None);
                    }
                });
                let eps = match result {
                    Ok(e) => {
                        st.set_episodes_error(SharedString::new());
                        leave_offline(&app, w);
                        e
                    }
                    Err(e) => {
                        if matches!(e, jellyfin::Error::Unauthorized) {
                            return report(&app, w, "Couldn't load episodes", &e);
                        }
                        went_offline(w, &e);
                        if by_itself && missed.is_some() && st.get_episodes().row_count() > 0 {
                            log::info!("episodes, again: {e}");
                            return;
                        }
                        // Said in place of the grid, with Try again.
                        st.set_episodes(model(Vec::new()));
                        st.set_episode_mark(-1);
                        let message = library_error_text(&e, &st.get_server_name(), THIS_DEVICE);
                        st.set_episodes_error(said(&message, missed).into());
                        return;
                    }
                };
                // An episode before it is still to be watched.
                let mut behind = crate::watched::left_before(&season.id);
                let mut rows: Vec<Episode> = eps
                    .iter()
                    .map(|e| Episode {
                        id: e.id.as_str().into(),
                        number: e.number.as_str().into(),
                        title: e.title.as_str().into(),
                        safe_title: e.safe_title.as_str().into(),
                        overview: e.overview.as_str().into(),
                        runtime: e.runtime.as_str().into(),
                        thumb: Default::default(),
                        thumb_blurred: Default::default(),
                        has_thumb: false,
                        progress: e.progress,
                        played: e.played,
                        behind: {
                            let was = behind && !e.apart;
                            behind |= e.left;
                            was
                        },
                        download_state: crate::downloads::state_of(&e.id).0,
                        download_progress: crate::downloads::state_of(&e.id).1,
                        ..Default::default()
                    })
                    .collect();
                let target = st.get_episode_target();
                let mark = rows.iter().position(|r| !target.is_empty() && r.id == target);
                // The same episodes again keep their cards and stills, so
                // ones that are still arriving aren't cut short.
                let shown = st.get_episodes();
                for (old, new) in shown.iter().zip(&mut rows).filter(|(old, new)| old.id == new.id) {
                    new.thumb = old.thumb;
                    new.thumb_blurred = old.thumb_blurred;
                    new.has_thumb = old.has_thumb;
                }
                if let Some(new) = sync_model(&shown, rows, |e| e.id.clone()) {
                    st.set_episodes(new);
                }
                st.set_episode_mark(mark.map_or(-1, |i| i as i32));
                crate::downloads::decorate_details(w);
                for e in eps {
                    let Some(url) = e.thumb_url else { continue };
                    let ui = app.ui.clone();
                    let id = e.id;
                    app.images.load(url, move |img| {
                        let Some(w) = ui.upgrade() else { return };
                        let blurred = crate::images::blurred(&img);
                        update_rows(
                            &w.global::<AppState>().get_episodes(),
                            |r| r.id == id.as_str(),
                            |r| {
                                r.thumb = img.clone();
                                r.thumb_blurred = blurred.clone();
                                r.has_thumb = true;
                            },
                        );
                    });
                }
            };
            move |w, result| {
                if !is_current(&GEN.episodes, generation) {
                    return;
                }
                // The season before, still there and dimmed, fades out first.
                let st = w.global::<AppState>();
                let same = matches!(&result, Ok(eps) if st.get_episodes().iter().map(|e| e.id).eq(eps.iter().map(|e| SharedString::from(&e.id))));
                if same || st.get_episodes().row_count() == 0 {
                    return arrive(w, result);
                }
                st.set_episodes_emptying(true);
                let ui = w.as_weak();
                slint::Timer::single_shot(LEAVE, move || {
                    if let Some(w) = ui.upgrade() {
                        arrive(&w, result);
                    }
                });
            }
        },
    );
}

/// `Theme.leave`, and a frame.
const LEAVE: Duration = Duration::from_millis(150);

/// Fills in the episode page's previous and next ones, once the page is up:
/// in its season, or its show's next season. Without an answer the page does
/// without.
fn load_neighbours(app: &AppRef, episode: Item) {
    let Some(client) = app.jf() else { return };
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
        episode_shown(w, &id).is_some_and(|e| e.played)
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

/// The episode `id` on the side of the page that shows, or on its other.
fn episode_shown(w: &AppWindow, id: &str) -> Option<Episode> {
    let st = w.global::<AppState>();
    let (all, here) = (st.get_episodes(), st.get_download_show_episodes());
    let sides = if st.get_details_local() { [here, all] } else { [all, here] };
    sides.iter().find_map(|side| side.iter().find(|e| e.id == id))
}

/// How far the title or episode `id` on the details page has been watched.
fn progress_shown(w: &AppWindow, id: &str) -> f32 {
    let st = w.global::<AppState>();
    let d = st.get_details();
    if d.id == id { d.progress } else { episode_shown(w, id).map_or(0.0, |e| e.progress) }
}

/// Puts back what [`progress_shown`] said.
fn show_progress(w: &AppWindow, id: &str, progress: f32) {
    let st = w.global::<AppState>();
    let mut d = st.get_details();
    if d.id == id {
        d.progress = progress;
        st.set_details(d);
    }
    update_rows(&st.get_episodes(), |e| e.id == id, |e| e.progress = progress);
}

/// What the details page calls the title or episode `id`.
fn shown_title(w: &AppWindow, id: &str) -> String {
    let st = w.global::<AppState>();
    let d = st.get_details();
    if d.id == id {
        return d.title.to_string();
    }
    episode_shown(w, id).map(|e| e.title.to_string()).unwrap_or_default()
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
    update_rows(
        &st.get_episodes(),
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
