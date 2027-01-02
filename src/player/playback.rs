//! Starting and stopping an item, and reporting it to Jellyfin.

use kuragari_core::progress;

use super::*;
use crate::versions::Which;

/// Where playback starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Start {
    Beginning,
    /// From the saved resume point.
    Resume,
    /// Paused at this position (seconds), for Watch Together: the group
    /// unpauses everyone together.
    GroupPaused(f64),
    /// From this position (seconds): "Try again" after playback broke off.
    At(f64),
    /// From this position, in a segment that isn't to be skipped by itself:
    /// back to credits whose automatic skip ended the file, or "Try again"
    /// where a skip was cancelled.
    Unskipped(f64),
}

/// Plays `id`. A series plays its next-up episode, a season its first
/// unwatched one. `resume`: start from the saved position.
pub(super) fn play(app: &AppRef, w: &AppWindow, id: String, resume: bool) {
    play_with(app, w, id, if resume { Start::Resume } else { Start::Beginning }, false);
}

/// Plays `id` paused at `position` for a Watch Together group.
pub fn play_for_group(app: &AppRef, w: &AppWindow, id: String, position: f64) {
    play_with(app, w, id, Start::GroupPaused(position), false);
}

/// The Jellyfin id of the item in the player, if any.
pub fn current_item_id() -> Option<String> {
    SESSION.with(|s| s.borrow().as_ref().map(|s| s.item.id.clone()))
}

pub fn playing_item() -> Option<Item> {
    SESSION.with(|s| s.borrow().as_ref().map(|s| s.item.clone()))
}

/// The poster of the item in the player, as (item id, image tag): for an
/// episode its show's or season's, never its own still.
pub fn current_poster() -> Option<(String, String)> {
    SESSION.with(|s| {
        let s = s.borrow();
        let item = &s.as_ref()?.item;
        let (id, tag) = if item.kind == ItemKind::Episode {
            let show = item.series_id.as_deref().zip(item.series_primary_image_tag.as_deref());
            let season =
                item.parent_primary_image_item_id.as_deref().zip(item.parent_primary_image_tag.as_deref());
            show.or(season)?
        } else {
            item.poster()?
        };
        Some((id.to_string(), tag.to_string()))
    })
}

/// `transcode`: ask the server to transcode even if the file could play
/// directly ("Try with transcoding").
pub(super) fn play_with(app: &AppRef, w: &AppWindow, id: String, start_at: Start, transcode: bool) {
    // Started over, it ends first: that can delete the download it plays from.
    if current_item_id().as_deref() == Some(id.as_str()) {
        stop_session(app);
    }
    // Before the episode that plays now ends: that can make this download due
    // for deleting.
    crate::downloads::note_playing(&id);
    let client = app.jf();
    let in_player = app.route() == Route::Player;
    // Going on from another episode, or trying again, isn't starting a show.
    let may_ask = !in_player && !transcode && matches!(start_at, Start::Beginning | Start::Resume);
    LAST_PLAY.with(|l| {
        let other = l.borrow().as_ref().is_none_or(|(last, _, _)| *last != id);
        MOVED_ON.with(|m| m.set(if in_player { m.get() || other } else { false }));
        *l.borrow_mut() = Some((id.clone(), start_at, transcode));
    });
    // A downloaded copy plays from disk: always without a server, and by
    // default also with one.
    let which = if matches!(start_at, Start::GroupPaused(_)) { Which::Main } else { Which::Picked };
    // Of a show, only the server knows which episode is next.
    let without = client.is_none() || w.global::<AppState>().get_offline();
    let find = if without { crate::downloads::local_playback_at } else { crate::downloads::local_playback };
    let local = find(app, &id).filter(|_| !transcode && (client.is_none() || prefs::get().prefer_downloads));
    // Another version was picked since, or may have been: the server says.
    let local = local.filter(|local| {
        without
            // Only the server knows where this account stopped in another's.
            || !crate::downloads::is_anothers(app, &local.item.id)
                && crate::versions::is_wanted(app, &local.item, &local.start.media_source_id, which)
    });
    if let Some(local) = local {
        let generation = open_player(app, w);
        crate::downloads::note_playing(&local.item.id);
        // Its library may have languages of its own; usually it's known
        // from when it was downloaded.
        // Nor does it wait for a server that didn't answer lately.
        let client = client.filter(|c| !w.global::<AppState>().get_offline() && !c.is_silent());
        if let Some(client) = client {
            let wanted = crate::item_library::is_wanted(app, &local.item);
            // The download may not have heard yet that it was watched elsewhere.
            let asks = may_ask && (local.item.played() || local.item.index_number == Some(1));
            if !wanted {
                crate::item_library::refresh(app, &client, &local.item);
            }
            if !wanted && !asks {
                begin(app, w, local.item, local.start, start_at, generation, Some(local.segments));
                return;
            }
            let app = app.clone();
            app.clone().spawn(
                async move {
                    let mut local = local;
                    let lookup = wanted.then(|| crate::item_library::start_look_up(&app, &client, &local.item));
                    let offer = if asks { local_offer(&app, &client, &mut local.item).await } else { None };
                    if let Some(lookup) = lookup {
                        let _ = tokio::time::timeout(crate::item_library::PATIENCE, lookup).await;
                    }
                    (app, local, offer)
                },
                move |w, (app, local, offer)| {
                    if app.route() == Route::Player && is_current_gen(generation) {
                        let ready = Ready { item: local.item, start: local.start, start_at, generation, local: Some(local.segments) };
                        ask_or_begin(&app, w, ready, offer);
                    }
                },
            );
            return;
        }
        begin(app, w, local.item, local.start, start_at, generation, Some(local.segments));
        return;
    }
    let Some(client) = client else {
        // Up next counted down after the session ended: say why nothing
        // plays rather than leave a black player.
        if app.route() == Route::Player {
            let detail = format!("It isn't downloaded, and you aren't signed in to {}.", server_name(w));
            show_error(w, "Can't play this", &detail);
            w.global::<AppState>().set_player_error_kind("signed-out".into());
        }
        return;
    };
    let generation = open_player(app, w);

    let mut opts = stream_options(prefs::get().max_bitrate_bps(), transcode);
    let picked = stream_audio::to_play(&id, start_at);
    let requested = id.clone();
    let lookup_app = app.clone();
    app.spawn(
        async move {
            let item = resolve_playable(&lookup_app, &client, &id).await?;
            let offer = ask_first(&lookup_app, &client, &item, may_ask);
            let item = crate::versions::settle(&lookup_app, &client, item, which).await;
            let item = crate::downloads::with_unsent(&lookup_app, item);
            // Only now it's known which episode of a show or season plays, or
            // which version: that one may be downloaded.
            if !transcode
                && prefs::get().prefer_downloads
                && let Some(local) = crate::downloads::local_playback_of(&lookup_app, &item)
                && (!crate::versions::has_versions(&item)
                    || item.media_sources.first().is_some_and(|s| s.id == local.start.media_source_id))
            {
                if crate::item_library::is_wanted(&lookup_app, &local.item) {
                    let lookup = crate::item_library::start_look_up(&lookup_app, &client, &local.item);
                    let _ = tokio::time::timeout(crate::item_library::PATIENCE, lookup).await;
                } else {
                    crate::item_library::refresh(&lookup_app, &client, &local.item);
                }
                return Ok((local.item, local.start, Some(local.segments), answered(offer).await));
            }
            // The first is the one chosen.
            opts.media_source_id = item.media_sources.first().filter(|_| item.media_sources.len() > 1).map(|s| s.id.clone());
            let info = client.playback_info_with(&item.id, &opts);
            let start = if crate::item_library::is_wanted(&lookup_app, &item) {
                // Side by side, and only the first time for a show or movie.
                let mut lookup = crate::item_library::start_look_up(&lookup_app, &client, &item);
                let mut info = std::pin::pin!(info);
                tokio::select! {
                    start = &mut info => {
                        let start = start?;
                        let _ = tokio::time::timeout(crate::item_library::PATIENCE, lookup).await;
                        start
                    }
                    _ = &mut lookup => info.await?,
                }
            } else {
                crate::item_library::refresh(&lookup_app, &client, &item);
                info.await?
            };
            let start = settle_stream(&client, start, opts, |source| picked.or_else(|| audio_to_keep(&lookup_app, &item, source))).await;
            Ok::<_, jellyfin::Error>((item, start, None, answered(offer).await))
        },
        {
            let app = app.clone();
            move |w, result| {
                // The user may have left the player, or started something
                // else, while this loaded.
                if app.route() != Route::Player || !is_current_gen(generation) {
                    return;
                }
                let (item, start, local, offer) = match result {
                    Ok(v) => v,
                    Err(e) => {
                        // The server can't be reached, or doesn't have it for
                        // this account: play the download instead.
                        let lacks_it = !matches!(e, jellyfin::Error::Unauthorized)
                            && !transcode
                            && prefs::get().prefer_downloads
                            && crate::downloads::is_anothers(&app, &requested);
                        if (e.is_away() || lacks_it)
                            && let Some(local) = crate::downloads::local_playback_at(&app, &requested)
                        {
                            crate::downloads::note_playing(&local.item.id);
                            begin(&app, w, local.item, local.start, start_at, generation, Some(local.segments));
                            return;
                        }
                        // A group mustn't wait for us.
                        crate::syncplay::on_playback_failed(&app);
                        if matches!(e, jellyfin::Error::Unauthorized) {
                            leave_player(&app, w);
                            crate::library::report(&app, w, "Can't play this", &e);
                        } else {
                            show_error(w, "Couldn't start playback", &crate::library::sentence(&e));
                        }
                        return;
                    }
                };
                ask_or_begin(&app, w, Ready { item, start, start_at, generation, local }, offer);
            }
        },
    );
}

// ----- "Start a rewatch?" ---------------------------------------------------------

/// How long playback waits to know whether to ask, with nothing else left to
/// wait for.
const ASK_PATIENCE: Duration = Duration::from_secs(2);

/// How long the server gets to say where a download was watched to. Once it
/// took longer, nothing waits for it until it answers again.
const ITEM_WAIT: Duration = Duration::from_secs(1);

/// What is about to play, as [`begin`] takes it.
struct Ready {
    item: Item,
    start: PlaybackStart,
    start_at: Start,
    generation: u64,
    local: Option<Vec<MediaSegment>>,
}

impl Ready {
    fn begin(self, app: &AppRef, w: &AppWindow) {
        begin(app, w, self.item, self.start, self.start_at, self.generation, self.local);
    }
}

thread_local! {
    /// What waits for the answer (UI thread).
    static ASKING: RefCell<Option<(Ready, crate::rewatch::Offer)>> = const { RefCell::new(None) };
}

type Asked = tokio::task::JoinHandle<Option<crate::rewatch::Offer>>;

/// Finds out, beside whatever else is looked up, whether to ask for a rewatch
/// before `item` plays. `None` when it's clear that it won't.
fn ask_first(app: &AppRef, client: &jellyfin::Client, item: &Item, may_ask: bool) -> Option<Asked> {
    if !may_ask || item.kind != ItemKind::Episode || !item.played() {
        return None;
    }
    let (app2, client, item) = (app.clone(), client.clone(), item.clone());
    Some(app.rt.spawn(async move { crate::rewatch::offer_at(&app2, &client, &item).await }))
}

async fn answered(asked: Option<Asked>) -> Option<crate::rewatch::Offer> {
    tokio::time::timeout(ASK_PATIENCE, asked?).await.ok()?.ok()?
}

/// The same for a download, once `item` has from the server where to resume
/// and whether it was watched. All of it within [`ASK_PATIENCE`].
async fn local_offer(app: &AppRef, client: &jellyfin::Client, item: &mut Item) -> Option<crate::rewatch::Offer> {
    let until = tokio::time::Instant::now() + ASK_PATIENCE;
    if let Some(Ok(told)) = client.item_within(&item.id, ITEM_WAIT).await
        && let Some(fresh) = crate::downloads::local_playback_of(app, &told)
    {
        item.user_data = fresh.item.user_data;
    }
    if client.is_silent() {
        return None;
    }
    let asked = ask_first(app, client, item, true)?;
    tokio::time::timeout_at(until, asked).await.ok()?.ok()?
}

/// Plays `ready`, or asks first and holds it until the answer.
fn ask_or_begin(app: &AppRef, w: &AppWindow, ready: Ready, offer: Option<crate::rewatch::Offer>) {
    let Some(offer) = offer else { return ready.begin(app, w) };
    crate::library::show_player_titles(w, &ready.item);
    w.set_status_text("".into());
    let st = w.global::<AppState>();
    st.set_rewatch_ask_seasons(offer.choices.len() > 1);
    st.set_rewatch_ask(offer.detail().into());
    ASKING.set(Some((ready, offer)));
}

pub(super) fn clear_ask(w: &AppWindow) {
    ASKING.set(None);
    w.global::<AppState>().set_rewatch_ask("".into());
}

/// `choice`: the row of the offer to start over, below 0 to just play.
pub(super) fn answer_ask(app: &AppRef, w: &AppWindow, choice: i32) {
    let Some((ready, mut offer)) = ASKING.take() else { return };
    clear_ask(w);
    if app.route() != Route::Player || !is_current_gen(ready.generation) {
        return;
    }
    // A group was joined from the player meanwhile: it plays for everyone there.
    let group = |app: &AppRef, w: &AppWindow, resume: bool| {
        let last = LAST_PLAY.with(|l| l.borrow().clone()).filter(|_| crate::syncplay::active());
        let Some((id, ..)) = last else { return false };
        stop(app, w);
        crate::syncplay::request_play(app, w, id, resume)
    };
    w.set_status_text("Loading…".into());
    let resume = ready.start_at == Start::Resume;
    let row = usize::try_from(choice).ok().filter(|i| *i < offer.choices.len());
    let (Some(row), Some(client)) = (row, app.jf()) else {
        if !group(app, w, resume) {
            ready.begin(app, w);
        }
        return;
    };
    let choice = offer.choices.swap_remove(row);
    crate::rewatch::start_show(app, client, offer.series, offer.title, choice, move |app, w, worked| {
        if app.route() != Route::Player || !is_current_gen(ready.generation) {
            return;
        }
        if group(app, w, resume && !worked) {
            return;
        }
        // Asked for again, as the server and the download now have it: unwatched.
        let last = LAST_PLAY.with(|l| l.borrow().clone()).filter(|_| worked);
        match last {
            Some((id, ..)) => play_with(app, w, id, Start::Beginning, false),
            None => ready.begin(app, w),
        }
    });
}

/// Clears the player and shows it. Returns the new play generation.
fn open_player(app: &AppRef, w: &AppWindow) -> u64 {
    clear_error(w);
    clear_trickplay(w);
    clear_up_next(w);
    stop_session(app);
    let generation = bump_gen();
    let st = w.global::<AppState>();
    w.set_status_text("Loading…".into());
    // Moving to another episode, the last frame stays under the dip to
    // dark (see [`dip`]) instead of cutting away.
    if !st.get_player_dip() {
        w.set_video_frame(slint::Image::default());
    }
    w.set_media_title("".into());
    w.set_position(0.0);
    w.set_duration(0.0);
    w.set_buffered(0.0);
    st.set_player_subtitle("".into());
    st.set_player_safe_subtitle("".into());
    st.set_audio_tracks(model(Vec::new()));
    st.set_subtitle_tracks(model(Vec::new()));
    st.set_chapters(model(Vec::new()));
    st.set_skip_label("".into());
    close_parts(w);
    st.set_has_next(false);
    // From one episode to another, the button most likely comes back.
    st.set_previous_pending(st.get_previous_pending() || st.get_has_previous());
    st.set_has_previous(false);
    app.push(w, Route::Player);
    crate::library::forget_target(w);
    if prefs::get().start_fullscreen && !w.window().is_fullscreen() {
        set_fullscreen(w, true);
    }
    generation
}

async fn resolve_playable(app: &AppRef, client: &jellyfin::Client, id: &str) -> jellyfin::Result<Item> {
    let item = client.item(id).await?;
    // Jellyfin looks past a season that is being watched again.
    let next = match item.kind {
        ItemKind::Series => crate::rewatch::shown(app, client, &item.id).await.next,
        _ => None,
    };
    kuragari_core::play::playable(client, item, next, |i| crate::downloads::show_kept_marks(app, [i])).await
}

/// The episode to go on with after `item`, see [`neighbours`].
pub(super) async fn next_episode(app: &AppRef, client: &jellyfin::Client, item: &Item) -> Option<Item> {
    let again = rewatched_next(app, client, item).await;
    let eps = client.episodes(item.series_id.as_deref()?, None).await.ok()?;
    let eps: Vec<Item> = eps.into_iter().map(|e| crate::downloads::with_unsent(app, e)).collect();
    neighbours(&eps, &item.id, again.as_ref().map(|e| e.id.as_str())).1.into_iter().next()
}

/// After the special `item`: where its show goes on, if it is being watched
/// again.
pub(crate) async fn rewatched_next(app: &AppRef, client: &jellyfin::Client, item: &Item) -> Option<Item> {
    let series = item.series_id.as_deref().filter(|_| is_special(item))?;
    crate::rewatch::shown(app, client, series).await.next
}

/// How long the server's markers wait for its list of chapters.
const CHAPTERS_PATIENCE: Duration = Duration::from_secs(3);

/// Whether a download plays on through the downloaded episodes after it:
/// not when the server (if it answered) knows of one in between.
pub(super) fn keeps_to_downloads(downloaded: &[Item], all: &[Item]) -> bool {
    let next = |eps: &[Item]| eps.first().map(|e| e.id.clone());
    !downloaded.is_empty() && (all.is_empty() || next(downloaded) == next(all))
}

/// See [`reads_before`]: for the stream about to load.
pub(super) fn read_before(mpv: &Mpv, p: &Prefs, start: &PlaybackStart) {
    if !rebuffer::is_users(p, READS_BEFORE) {
        try_set(mpv, READS_BEFORE, reads_before(start));
    }
}

/// `local`: a downloaded file, with the intro / credits markers saved with it.
fn begin(
    app: &AppRef,
    w: &AppWindow,
    item: Item,
    start: PlaybackStart,
    start_at: Start,
    generation: u64,
    local: Option<Vec<MediaSegment>>,
) {
    let Some(mpv) = mpv() else { return };
    stop_session(app);
    // Events still queued now belong to earlier files (the one just
    // stopped, or one that was still loading): drop them, so its
    // `StartFile` can't count as this file's. Anything mpv sends for them
    // from here on comes before this file's `StartFile`, which
    // `Session::file_started` waits for.
    while let Some(event) = mpv.wait_event(0.0) {
        // mpv doesn't report these again.
        if let Ok(Event::PropertyChange { name, change, .. }) = event {
            watch::note(name, &change);
        }
    }
    if local.is_some() {
        crate::downloads::note_playing(&item.id);
    }
    let p = use_library_of(app, mpv, &item);
    crate::library::show_player_titles(w, &item);
    let st = w.global::<AppState>();
    st.set_previous_pending(false);

    let group = matches!(start_at, Start::GroupPaused(_));
    let resume_at = match start_at {
        Start::Beginning => 0.0,
        Start::Resume => resume_position(ticks_to_secs(item.resume_position_ticks()), p.rewind_on_resume),
        // Not at the end, where it would be over for everyone.
        Start::GroupPaused(at) => at.min(item.runtime_secs().map_or(f64::MAX, |all| all - 5.0)).max(0.0),
        Start::At(at) | Start::Unskipped(at) => at.max(0.0),
    };
    // `start` applies to the next file; it's reset once the file has loaded.
    try_set(mpv, "start", if resume_at > 0.0 { format!("{resume_at:.3}") } else { "none".into() });
    watch::forget_step();
    // A group starts paused; the server unpauses everyone together.
    try_set(mpv, "pause", group || LEFT.get() == PLAY_GEN.get());
    // Track picks made on the last file must not carry over.
    try_set(mpv, "aid", "auto");
    try_set(mpv, "sid", if p.sub_mode == 2 { "no" } else { "auto" });
    if !p.keep_speed {
        KEPT_SPEED.set(1.0);
    }
    // A group always plays at normal speed.
    let speed = if group { 1.0 } else { KEPT_SPEED.get() };
    // The same speed is left alone: one from an mpv line, or held at 2x.
    if !p.keep_speed || group || st.get_speed() != speed {
        set_speed(mpv, f64::from(speed));
        st.set_speed(speed);
    }
    let rebuffer = Rebuffer::begin(mpv, &p);
    read_before(mpv, &p, &start);
    if let Err(e) = mpv.command("loadfile", &[&start.stream_url, "replace"]) {
        log::warn!("loadfile: {e}");
        crate::syncplay::on_playback_failed(app);
        let detail = format!("The video player couldn't open the stream from {}.", server_name(w));
        show_error(w, "Couldn't start playback", &detail);
        return;
    }
    let duration = item.runtime_secs().unwrap_or(0.0);
    let item_id = item.id.clone();
    let versions: Vec<String> = std::iter::once(&item.id).chain(item.media_sources.iter().map(|s| &s.id)).cloned().collect();
    let markers_of = crate::versions::file_id(&item, &start.media_source_id).to_owned();
    let begun = item.clone();
    let series_id = (item.kind == ItemKind::Episode).then(|| item.series_id.clone()).flatten();
    let season_marks = series_id.as_deref().map(|id| marks_of(&app.store, id, &item)).unwrap_or_default();
    let show_skips = series_id.as_deref().map(|id| show_skips(&app.store, id)).unwrap_or_default();
    // Also for a show that skips what Settings leaves alone. An episode's
    // parts are listed in the player even with nothing to skip.
    let uses_segments = series_id.is_some() || p.uses_segments();
    let is_local = local.is_some();
    // A download brings its own markers, unless the server had none yet when
    // it was made.
    let asks_server = uses_segments && app.jf().is_some() && local.as_ref().is_none_or(Vec::is_empty);
    // A converted video has lost its chapters, so they come from the server.
    // `item` has them unless it came from a list.
    let asks_chapters = asks_server
        && (p.skip_by_chapters || series_id.is_some())
        && start.play_method == jellyfin::PlayMethod::Transcode
        && start.media_source_id == item.id
        && item.chapters.is_empty();
    // A download plays on through the other downloaded episodes.
    let local_following: Vec<Item> = if is_local {
        std::iter::successors(crate::downloads::next_downloaded(app, &item), |i| crate::downloads::next_downloaded(app, i)).collect()
    } else {
        Vec::new()
    };
    st.set_has_next(!local_following.is_empty());
    play_options::on_begin(w, mpv, &item);
    let looks_up = app.jf().is_some() && series_id.as_ref().is_some_and(|s| !s.is_empty());
    let known = if !local_following.is_empty() || !looks_up {
        play_options::Following::Known(&local_following)
    } else {
        play_options::Following::Loading
    };
    play_options::set_queue(app, w, &item, known);
    SESSION.with(|s| {
        *s.borrow_mut() = Some(Session {
            item,
            start,
            started: false,
            last_report: Instant::now(),
            cut_short: None,
            paused: matches!(start_at, Start::GroupPaused(_)),
            position: resume_at,
            duration,
            skipping: Skipping::new(if let Start::Unskipped(at) = start_at { Some(at) } else { None }),
            segments_loading: uses_segments,
            marked: if asks_server { None } else { Some(local.unwrap_or_default()) },
            file_chapters: None,
            show_skips,
            season_marks,
            jumped: Vec::new(),
            paused_by_hand: false,
            starts_here: true,
            following: local_following,
            previous: None,
            local: is_local,
            file_started: false,
            forced_files: Vec::new(),
            audio: None,
            subtitles_picked: false,
            audio_picked: false,
            switching: None,
            rebuffer,
            landing: None,
            held_skip: None,
        })
    });
    close_parts(w);
    refresh_parts(w);
    if let Some(item) = playing_item() {
        crate::songs::now_playing(app, w, &item);
    }
    setup_trickplay(app, w, generation);

    let Some(client) = app.jf() else { return };
    // Intro, credits and other markers.
    if asks_server {
        let (client, id) = (client.clone(), markers_of);
        let found = async move {
            let chapters = async {
                if !asks_chapters {
                    return Vec::new();
                }
                // Not for long: the server's markers wait for them.
                match tokio::time::timeout(CHAPTERS_PATIENCE, client.item(&id)).await {
                    Ok(Ok(item)) => item.chapters,
                    Ok(Err(e)) => {
                        log::warn!("chapters: {e}");
                        Vec::new()
                    }
                    Err(_) => {
                        log::warn!("chapters: no answer in time");
                        Vec::new()
                    }
                }
            };
            tokio::join!(client.media_segments(&id), chapters)
        };
        app.spawn(found, move |w, (segments, chapters)| {
            if !is_current_gen(generation) {
                return;
            }
            let segments = segments.unwrap_or_else(|e| {
                log::warn!("media segments: {e}");
                Vec::new()
            });
            SESSION.with(|s| {
                if let Some(session) = s.borrow_mut().as_mut() {
                    session.marked = Some(segments);
                    if !chapters.is_empty() {
                        session.item.chapters = chapters;
                    }
                    session.settle_segments(&prefs::get());
                }
            });
            refresh_parts(w);
        });
    }
    // The episodes around this one, for the previous / next buttons, the
    // P / N keys and the up-next card.
    if let Some(series_id) = series_id.filter(|s| !s.is_empty()) {
        w.global::<AppState>().set_previous_pending(true);
        let app2 = app.clone();
        app.spawn(
            async move {
                let again = rewatched_next(&app2, &client, &begun).await;
                let found = crate::versions::episodes(&client, &series_id, None).await.map(|eps| {
                    let eps: Vec<Item> = eps.into_iter().map(|e| crate::downloads::with_unsent(&app2, e)).collect();
                    // A download may be known by another version's id.
                    let listed = eps.iter().find(|e| versions.contains(&e.id)).map_or(&item_id, |e| &e.id);
                    neighbours(&eps, listed, again.as_ref().map(|e| e.id.as_str()))
                });
                found.inspect_err(|e| log::debug!("episodes around this one: {e}")).ok()
            },
            {
                let app = app.clone();
                move |w, found| {
                    if !is_current_gen(generation) {
                        return;
                    }
                    let st = w.global::<AppState>();
                    st.set_previous_pending(false);
                    SESSION.with(|s| {
                        let mut s = s.borrow_mut();
                        let Some(session) = s.as_mut() else { return };
                        let failed = found.is_none();
                        let (previous, following) = found.unwrap_or_default();
                        // After a special, none is an answer: all are watched.
                        let knows = !failed && is_special(&session.item);
                        if knows || !keeps_to_downloads(&session.following, &following) {
                            session.following = following;
                        }
                        session.previous = previous;
                        st.set_has_next(session.next().is_some());
                        st.set_has_previous(session.previous.is_some());
                        let known = if failed && session.following.is_empty() {
                            play_options::Following::Failed
                        } else {
                            play_options::Following::Known(&session.following)
                        };
                        play_options::set_queue(&app, w, &session.item, known);
                    });
                }
            },
        );
    }
}

/// Stops playback (if any), reports it and leaves the player.
pub fn stop(app: &AppRef, w: &AppWindow) {
    bump_gen();
    clear_up_next(w);
    stop_session(app);
    if app.route() == Route::Player {
        leave_player(app, w);
    }
}

pub(super) fn leave_player(app: &AppRef, w: &AppWindow) {
    if w.window().is_fullscreen() && prefs::get().exit_fullscreen_on_close {
        set_fullscreen(w, false);
    }
    w.set_status_text("".into());
    clear_error(w);
    clear_trickplay(w);
    dip(w, false);
    play_options::on_leave(w);
    crate::songs::stopped(w);
    let st = w.global::<AppState>();
    st.set_skip_label("".into());
    st.set_chapters(model(Vec::new()));
    st.set_has_next(false);
    st.set_has_previous(false);
    st.set_previous_pending(false);
    app.pop(w);
    refresh_once_reported(app);
}

/// How long the page behind the player waits for the server to have the end
/// of what was played.
const REPORT_WAIT: Duration = Duration::from_secs(3);

/// Refreshes the resume points once the last report has reached the server.
/// When that takes long, now and again after it.
fn refresh_once_reported(app: &AppRef) {
    let mut reported = REPORTED.with(|r| r.borrow().clone());
    let app2 = app.clone();
    let mut later = reported.clone();
    app.spawn(async move { is_reported(&mut reported, REPORT_WAIT).await }, move |w, in_time| {
        crate::library::refresh_current(&app2, w);
        if !in_time {
            let app3 = app2.clone();
            // It always ends, if only after its last try.
            app2.spawn(async move { while later.changed().await.is_ok() {} }, move |w, ()| {
                crate::library::refresh_current(&app3, w);
            });
        }
    });
}

/// Stays open while a report is on its way.
pub(super) type Reported = tokio::sync::watch::Receiver<()>;

/// Whether the report behind `reported` is over within `limit`.
async fn is_reported(reported: &mut Reported, limit: Duration) -> bool {
    // It closes when the report's task ends, however that ends.
    let over = async { while reported.changed().await.is_ok() {} };
    tokio::time::timeout(limit, over).await.is_ok()
}

/// Ends the current session: reports the final position to Jellyfin and,
/// when the item was (nearly) finished, hands it to the trackers.
pub(super) fn stop_session(app: &AppRef) {
    let Some(session) = SESSION.with(|s| s.borrow_mut().take()) else {
        return;
    };
    if let Some(mpv) = mpv() {
        try_command(mpv, "stop", &[]);
    }
    let watched = watched_enough(&session);
    finish(app, session, watched);
}

/// Whether the position is past the "count as watched" mark, judged
/// against the same length as an EOF (so a transcode mpv only knows part
/// of can't count as watched early). The last few seconds always count.
pub(super) fn watched_enough(session: &Session) -> bool {
    past_mark(&prefs::get(), session)
}

pub(super) fn past_mark(p: &Prefs, session: &Session) -> bool {
    progress::past_mark(p.watched_rule(), session.known_segments(), session.position, eof_duration(session))
}

/// Where playback that stops by itself counts as the end of the file. While
/// the credits may still turn out to be marked, only the end itself.
pub(super) fn stop_mark(p: &Prefs, session: &Session, duration: f64) -> f64 {
    progress::end_mark(p.watched_rule(), session.known_segments(), duration)
}

/// The position to report to Jellyfin while the item isn't watched yet.
pub(super) fn reported_position(session: &Session) -> f64 {
    progress::reported_position(&session.item, session.position, eof_duration(session))
}

/// The length to judge an EOF against.
pub(super) fn eof_duration(session: &Session) -> f64 {
    progress::playing_length(&session.start, &session.item, session.duration, session.local)
}

impl Session {
    /// Where to play on after a pause, `None` for right there. The whole way
    /// after every pause, however short a time it played.
    pub(super) fn play_on_from(&self, rewind: u32) -> Option<f64> {
        if !self.started || self.starts_here {
            return None;
        }
        let at = self.heading();
        Some(self.skipping.play_on_from(at, rewind)).filter(|target| *target < at)
    }

    /// Before going back to `target`: what is over already isn't skipped by
    /// itself now that it comes again, and "Go back" stays for its time.
    pub(super) fn plays_again_from(&mut self, target: f64) {
        let at = self.heading();
        self.skipping.plays_again(at, target);
    }
}

/// Plays on after a pause, from a little earlier with "Rewind when
/// resuming". False when there is nothing to rewind: then nothing was done.
pub(super) fn play_on(w: &AppWindow, mpv: &Mpv) -> bool {
    // While a part is marked, playback stays where it was put.
    !setting_parts(w) && rewind_and_play(mpv, prefs::get().rewind_on_resume)
}

pub(super) fn rewind_and_play(mpv: &Mpv, rewind: u32) -> bool {
    if !watch::get().paused {
        return false;
    }
    let target = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let session = s.as_mut()?;
        let target = session.play_on_from(rewind)?;
        session.plays_again_from(target);
        Some(target)
    });
    let Some(target) = target else { return false };
    jump::by_player(mpv, target);
    // The way the seek went, or it would play on before that.
    watch::send(mpv, &["set", "pause", "no"])
}

/// Whether it was watched before this time.
fn seen(app: &AppRef, item: &Item) -> bool {
    crate::downloads::is_played(app, &item.id).unwrap_or_else(|| item.played())
}

/// Whether it is part of a rewatch.
fn watched_again(app: &AppRef, item: &Item) -> bool {
    item.series_id.as_deref().is_some_and(|id| crate::rewatch::is_active(app, id))
}

/// Finds out in time whether there is a season to ask for by the end.
pub(super) fn look_for_next_season(app: &AppRef, session: &Session) {
    if session.started && session.position * 2.0 > eof_duration(session) {
        next_season::look(app, &session.item, || seen(app, &session.item) || watched_again(app, &session.item));
    }
}

/// Reports the end of `session`. `finished`: it counts as watched.
pub(super) fn finish(app: &AppRef, mut session: Session, finished: bool) {
    // Closed while another audio track was on its way.
    session.started |= session.goes_on();
    let item_id = session.item.id.clone();
    // Whether the download keeps the progress until the server has it.
    let local = session.local && !crate::downloads::is_anothers(app, &item_id);
    let seen_before = seen(app, &session.item);
    if finished && session.started {
        crate::downloads::finished::mark_now(&item_id);
    }
    if session.started {
        // Keep the download's resume point; for a local file also until the
        // server has it. Not where another cut was left.
        if finished || local || crate::downloads::same_cut(&item_id, &session.start.media_source_id) {
            crate::downloads::note_progress(app, &item_id, secs_to_ticks(session.position), finished, local);
        }
    }
    // A stream's too, from the start: the app may be closed before the
    // server has answered.
    let ticks = secs_to_ticks(session.position);
    let account = crate::downloads::account(app);
    let kept = local || session.started && crate::downloads::keep_streamed(app, &session.item, &session.start.media_source, ticks, finished);
    if session.started {
        crate::downloads::playback_stopped(app, &item_id);
        // Home may have to wait long for the server.
        app.on_ui({
            let app = app.clone();
            move |w| crate::library::show_unsent(&app, w)
        });
    }
    if session.started
        && let Some(client) = app.jf()
    {
        // Watched: report the full runtime so the server marks it played,
        // also when the credits start before the server's own mark.
        let position = if finished { eof_duration(&session).max(session.position) } else { reported_position(&session) };
        // The report was held back: the real resume point goes separately.
        let resume_at = (!finished && position < session.position).then(|| secs_to_ticks(session.position));
        let progress = session.report(position, session.paused);
        let (app2, app3) = (app.clone(), app.clone());
        let (id, id2) = (item_id.clone(), item_id.clone());
        let place = crate::versions::file_id(&session.item, &session.start.media_source_id).to_owned();
        let reporting = crate::elsewhere::reporting(&app.store, &session.item);
        let account2 = account.clone();
        let ended = move |told: bool| {
            if kept {
                crate::downloads::stop_reported(&app2, &id2, account.as_ref(), ticks, finished, told);
            }
        };
        // After any progress report still in flight, so a late one can't
        // overwrite the final position.
        send_report(app, Report::Stopped, async move {
            let _reporting = reporting;
            // The final position matters most (resume point, watched state),
            // so retry a few times through network blips.
            for attempt in 0..4u32 {
                let may = async {
                    if finished || !local { Ok(true) } else { crate::downloads::may_report(&client, account2.as_ref(), &id, ticks).await }
                };
                let told = match may.await {
                    Ok(true) => client.report_stopped(&progress).await,
                    // The sync pass settles it.
                    Ok(false) => return ended(false),
                    Err(e) => Err(e),
                };
                match told {
                    Ok(()) => {
                        // Without this the resume point is a little early.
                        if let Some(ticks) = resume_at
                            && let Err(e) = kuragari_core::play::send_resume_point(&client, &place, ticks).await
                        {
                            log::info!("resume point of {id} is a little early: {e}");
                            return ended(false);
                        }
                        return ended(!(local && kuragari_core::play::is_gone(&client, &id).await));
                    }
                    // Until this account signs in again.
                    Err(jellyfin::Error::Unauthorized) => return ended(false),
                    Err(e) if e.is_transient() && attempt < 3 => {
                        tokio::time::sleep(Duration::from_secs(2u64.pow(attempt + 1))).await;
                    }
                    // Offline: the progress is kept and sent when the server
                    // is back. A download says so itself.
                    Err(e) => {
                        log::info!("progress of {id} will sync later: {e}");
                        let why = crate::library::sentence(&e);
                        if kept && !local && e.is_transient() {
                            app3.toast_info(format!("{why} Where you stopped is sent once it's back."));
                        } else if !local {
                            app3.toast(format!("Couldn't save your progress on the server: {why}"), true);
                        }
                        return ended(false);
                    }
                }
            }
        });
    } else if session.started && kept {
        crate::downloads::stop_reported(app, &item_id, account.as_ref(), ticks, finished, false);
    }
    cut_short::closed(&app.store, &mut session.cut_short);
    if finished && session.started {
        crate::ratings::offer(app, &session.item);
        next_season::finished(app, &session.item, seen_before || watched_again(app, &session.item));
        crate::downloads::finished::note(app, &session.item, seen_before);
        crate::tracking::on_finished(app, session.item);
    } else if session.started {
        crate::elsewhere::stopped_here(app, &session.item);
    }
}

/// How long a report waits for the one sent before it, so they reach the
/// server in order. After that it goes anyway (the earlier one keeps
/// running: a "stopped" report may still be retrying).
const REPORT_ORDER_WAIT: Duration = Duration::from_secs(5);
/// How long a report waits for a start or stopped report before it.
const REPORT_ORDER_WAIT_FINAL: Duration = Duration::from_secs(45);

/// Which playback report [`send_report`] is sending.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Report {
    Start,
    Progress,
    Stopped,
}

/// Sends a playback report after the one before it has finished, so they
/// reach the server in the order they were made. A progress report still
/// hanging after [`REPORT_ORDER_WAIT`] is stale: it is aborted rather than
/// raced, so it can't land after a newer report and move the resume point
/// back. Start and stopped reports are waited for (up to
/// [`REPORT_ORDER_WAIT_FINAL`]). UI thread only.
pub(super) fn send_report(app: &AppRef, kind: Report, report: impl Future<Output = ()> + Send + 'static) {
    let previous = LAST_REPORT.with(|r| r.borrow_mut().take());
    let (reporting, reported) = tokio::sync::watch::channel(());
    REPORTED.with(|r| *r.borrow_mut() = reported);
    let task = app.rt.spawn(async move {
        let _reporting = reporting;
        if let Some((mut previous, previous_kind)) = previous {
            if previous_kind == Report::Progress {
                if tokio::time::timeout(REPORT_ORDER_WAIT, &mut previous).await.is_err() {
                    previous.abort();
                }
            } else {
                // Not aborted, but not waited for forever either.
                let _ = tokio::time::timeout(REPORT_ORDER_WAIT_FINAL, &mut previous).await;
            }
        }
        report.await;
    });
    LAST_REPORT.with(|r| *r.borrow_mut() = Some((task, kind)));
}

/// Called after the window closes: reports the final position (and hands a
/// finished item to the trackers) before mpv stops. `main` then waits a
/// while for those reports (see [`crate::app::App::keep_until_exit`]).
pub fn shutdown(app: &AppRef, mpv: &'static Mpv) {
    save_volume_now(app);
    now_playing::clear();
    stop_session(app);
    try_command(mpv, "stop", &[]);
    // The last report is the "stopped" one (it waits for the others).
    if let Some((task, _)) = LAST_REPORT.with(|r| r.borrow_mut().take()) {
        app.keep_until_exit(task);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_report_is_over_when_its_task_ends() {
        let (reporting, mut reported) = tokio::sync::watch::channel(());
        let soon = Duration::from_millis(20);
        assert!(!is_reported(&mut reported, soon).await, "still on its way");
        drop(reporting);
        assert!(is_reported(&mut reported, soon).await);
        // And for a page that asks later.
        assert!(is_reported(&mut reported, soon).await);
    }
}
