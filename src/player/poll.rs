//! Polling mpv: position, end of file, errors, and the OS's "now playing"
//! controls.

use super::*;
use watch::Watched;

/// How often the position is sent to Jellyfin while playing.
const REPORT_INTERVAL: Duration = Duration::from_secs(10);
/// mpv's `MPV_END_FILE_REASON_EOF`.
const END_FILE_EOF: u32 = 0;
/// How long the screen stays on for playback that is about to go on: a lost
/// server or a group's missing member mustn't keep it on all night.
pub(super) const SCREEN_WAIT: Duration = Duration::from_secs(5 * 60);

pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(200);

pub(super) fn start_poll(app: &AppRef, w: &AppWindow, mpv: &'static Mpv) {
    watch::start(mpv);
    let timer = slint::Timer::default();
    let app = app.clone();
    let ui = w.as_weak();
    timer.start(slint::TimerMode::Repeated, POLL_INTERVAL, move || {
        let Some(w) = ui.upgrade() else { return };
        poll(&app, &w, mpv);
        publish_now_playing(&app, &w);
        crate::awake::keep(&app.rt, &w, wants_screen(&app, &w));
    });
    // The timer must live as long as the window.
    std::mem::forget(timer);
}

fn poll(app: &AppRef, w: &AppWindow, mpv: &'static Mpv) {
    let mut loaded = false;
    while let Some(event) = mpv.wait_event(0.0) {
        match event {
            Ok(Event::StartFile) => SESSION.with(|s| {
                if let Some(session) = s.borrow_mut().as_mut() {
                    session.file_started = true;
                }
            }),
            Ok(Event::FileLoaded) => {
                on_file_loaded(app, w, mpv);
                loaded = true;
            }
            Ok(Event::PropertyChange { name, change, .. }) => watch::note(name, &change),
            Ok(Event::Seek) => {
                landing::begun();
                watch::begun();
                rebuffer::reloading(mpv);
            }
            Ok(Event::EndFile(reason)) if reason == END_FILE_EOF => on_eof(app, w),
            Ok(_) => {}
            Err(e) => on_end_file_error(app, w, &e),
        }
    }

    if loaded {
        watch::refresh(mpv);
    }
    watch::show_subtitles(mpv);
    watch::give_up_step(mpv);
    stream_audio::follow_group(w, mpv);

    let active = SESSION.with(|s| s.borrow().as_ref().is_some_and(|s| s.started));
    if !active {
        close_parts(w);
        return;
    }
    let Watched { position: at, duration, loaded_to, paused, buffering, idle, seeking, .. } = watch::get();
    let mut position = at.map(|t| landing::settled(t, seeking));
    if let Some(t) = position {
        w.set_position(t as f32);
    }
    // The parts to skip go by the target at once, except a group's, which may still be refused.
    if crate::syncplay::playing_for_group() {
        position = at;
    }
    // What Jellyfin hears of goes by it once mpv has set off.
    let reported = if landing::waiting() { at } else { position };
    if let Some(d) = duration {
        w.set_duration(d as f32);
    }
    if let Some(c) = loaded_to {
        w.set_buffered(c as f32);
    }
    w.set_paused(paused);
    crate::syncplay::tick(app, mpv, at, paused, buffering, seeking);
    let status = if buffering { "Buffering…" } else { crate::syncplay::player_status() };
    if w.get_status_text() != status {
        w.set_status_text(status.into());
    }

    SESSION.with(|s| {
        if let Some(session) = s.borrow_mut().as_mut() {
            session.rebuffer.tick(mpv, !idle, buffering);
        }
    });

    // Progress reports: every REPORT_INTERVAL and on pause / resume.
    let mut local_progress = None;
    let mut reported_real = true;
    let report = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let session = s.as_mut()?;
        if let Some(t) = reported {
            session.position = t;
        }
        if let Some(d) = duration
            && d > 0.0
        {
            session.duration = d;
        }
        let pause_changed = paused != session.paused;
        session.paused = paused;
        session.starts_here &= idle || session.landing.is_some();
        let forced = FORCE_REPORT.with(|f| f.replace(false));
        if forced || pause_changed || session.last_report.elapsed() >= REPORT_INTERVAL {
            session.last_report = Instant::now();
            if session.local {
                local_progress = Some((session.item.id.clone(), secs_to_ticks(session.position)));
            }
            let enough = watched_enough(session);
            cut_short::follow(&app.store, &mut session.cut_short, enough && session.started, || {
                Some(CutShort::now(&session.item, &session.start.media_source, crate::downloads::account(app)?))
            });
            let at = if enough { session.position } else { reported_position(session) };
            if at != session.position {
                // Held back, so the download still has something to sync.
                reported_real = false;
            }
            Some(session.report(at, paused))
        } else {
            None
        }
    });
    if let Some((id, ticks)) = &local_progress {
        crate::downloads::note_progress(app, id, *ticks, false, true);
    }
    if let Some(t) = position {
        let paused_now = SESSION.with(|s| {
            let mut s = s.borrow_mut();
            let Some(session) = s.as_mut() else { return false };
            let was = session.paused_by_hand;
            // Until it plays on: a seek in a paused group is no new pause.
            session.paused_by_hand = paused && (was || crate::syncplay::paused_by_hand());
            session.paused_by_hand && !was
        });
        if paused_now {
            pause_cancels(w);
        }
        SESSION.with(|s| s.borrow().iter().for_each(|s| look_for_next_season(app, s)));
        // The skip button isn't showing, so its countdown waits too.
        let aside = w.global::<PlayOpts>().get_cards_aside();
        follow_parts(w, mpv, t, paused);
        update_segments(app, w, mpv, t, paused || buffering || aside);
    }
    // It asks mpv, which may be waiting for this thread to draw.
    if !seeking {
        play_options::tick(w, mpv);
    }
    if let Some(progress) = report
        && let Some(client) = app.jf()
    {
        let app2 = app.clone();
        let account = crate::downloads::account(app);
        send_report(app, Report::Progress, async move {
            if let Some((id, ticks)) = &local_progress {
                match crate::downloads::may_report(&client, account.as_ref(), id, *ticks).await {
                    Ok(true) => {}
                    Ok(false) => return log::debug!("another device is further in {id}"),
                    Err(e) => return log::debug!("where the server is: {e}"),
                }
            }
            match client.report_progress(&progress).await {
                Ok(()) => {
                    if let Some((id, _)) = local_progress {
                        crate::downloads::mark_reported(&app2, &id, progress.position_ticks, reported_real);
                    }
                }
                Err(e) => log::debug!("report progress: {e}"),
            }
        });
    }
}

/// Tells the OS what plays. Runs after every poll.
fn publish_now_playing(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let now = SESSION.with(|s| {
        let s = s.borrow();
        let session = s.as_ref().filter(|s| s.started)?;
        let (title, artist) = now_playing_titles(&session.item, prefs::get().hide_spoilers);
        Some(NowPlaying {
            id: session.item.id.clone(),
            title,
            artist,
            // Not mpv's for a transcode: that grows as the server gets on.
            duration: eof_duration(session),
            position: session.position,
            paused: session.paused,
            speed: f64::from(st.get_speed()),
            volume: f64::from(st.get_volume()) / 100.0,
            has_next: st.get_has_next(),
            has_previous: st.get_has_previous(),
        })
    });
    match now {
        Some(now) => now_playing::show(app, now),
        // Between two episodes (loading, or the up-next countdown) the last
        // one stays up, held, so the controls don't vanish and come back.
        None if app.route() == Route::Player && st.get_player_error().is_empty() => now_playing::hold(),
        None => now_playing::clear(),
    }
}

/// Whether the screen should stay on: while something plays, and for a while
/// when it is about to go on by itself.
fn wants_screen(app: &AppRef, w: &AppWindow) -> bool {
    thread_local! {
        static WAITING_SINCE: Cell<Option<Instant>> = const { Cell::new(None) };
    }
    let open = app.route() == Route::Player && w.global::<AppState>().get_player_error().is_empty();
    let state = SESSION.with(|s| s.borrow().as_ref().filter(|s| s.started).map(|s| (s.paused, s.paused_by_hand)));
    let (playing, waiting) = match state {
        _ if !open => (false, false),
        // A Watch Together group also pauses to wait for someone.
        Some((paused, by_hand)) => (!paused, paused && !by_hand),
        // Loading, or the up-next countdown unless it was stopped.
        None => (false, UP_NEXT.with(|u| u.borrow().as_ref().is_none_or(|u| u.timer.is_some()))),
    };
    let mut since = WAITING_SINCE.get();
    let on = stays_on(playing, waiting, &mut since, Instant::now());
    WAITING_SINCE.set(since);
    on
}

/// See [`wants_screen`]. `since`: when the waiting began.
pub(super) fn stays_on(playing: bool, waiting: bool, since: &mut Option<Instant>, now: Instant) -> bool {
    if playing || !waiting {
        *since = None;
        return playing;
    }
    now.saturating_duration_since(*since.get_or_insert(now)) < SCREEN_WAIT
}

/// The two lines the OS shows: an episode's name over its show, or a
/// movie's name over its year.
pub(super) fn now_playing_titles(item: &Item, hide_spoilers: bool) -> (String, String) {
    let (title, mut subtitle) = crate::library::player_titles(item);
    if hide_spoilers {
        subtitle = kuragari_core::play::safe_player_line(item).into();
    }
    if item.kind == ItemKind::Episode && !subtitle.is_empty() {
        (subtitle.into(), title.into())
    } else {
        (title.into(), subtitle.into())
    }
}

/// A button on the OS's controls, or a media key: does what the same
/// control in the player does.
pub fn on_media_command(app: &AppRef, w: &AppWindow, command: Command) {
    // It may arrive after the player was left.
    if app.route() != Route::Player {
        return;
    }
    let st = w.global::<AppState>();
    let playing = SESSION.with(|s| s.borrow().as_ref().is_some_and(|s| s.started));
    match (command, playing) {
        (Command::Next, _) => st.invoke_play_next(),
        (Command::Previous, _) => st.invoke_play_previous(),
        (Command::Stop, _) => st.invoke_stop_playback(),
        #[cfg(all(unix, not(target_os = "macos")))]
        (Command::SetVolume(v), _) => st.invoke_set_volume((v * 100.0) as f32),
        // The up-next countdown after an episode, which the OS shows as paused.
        (Command::Play | Command::Toggle, false) if UP_NEXT.with(|u| u.borrow().is_some()) => st.invoke_play_next(),
        (Command::Pause, false) => {
            stop_countdown(w);
        }
        // The rest needs a file that plays.
        (_, false) => {}
        // Set, not toggled: two devices may ask for the same at once.
        (Command::Play | Command::Pause, true) => {
            let pause = command == Command::Pause;
            if !crate::syncplay::request_pause(app, pause)
                && let Some(mpv) = mpv()
                && (pause || !play_on(w, mpv))
            {
                watch::send(mpv, &["set", "pause", if pause { "yes" } else { "no" }]);
            }
        }
        (Command::Toggle, true) => w.invoke_toggle_pause(),
        (Command::SeekBy(secs), true) => w.invoke_seek_relative(secs as f32, false),
        (Command::SeekTo(secs), true) => w.invoke_seek_absolute(secs as f32, true),
    }
}

/// mpv reached the end of the stream. That is the end of the file only
/// when the position says so (see [`eof_is_end`]); otherwise the stream
/// broke off. An EOF from before this session's file started is stale.
fn on_eof(app: &AppRef, w: &AppWindow) {
    let at_end = SESSION.with(|s| {
        let s = s.borrow();
        let session = s.as_ref().filter(|s| s.file_started)?;
        if !session.started {
            // Ended before it loaded (an empty stream).
            return Some(None);
        }
        let duration = eof_duration(session);
        let mark = stop_mark(&prefs::get(), session, duration);
        // A seek pressed just as the file ended was refused: then it's where
        // mpv was that counts.
        let refused = session.landing.is_some_and(|l| !l.begun) && watch::get().position.is_some_and(|p| eof_is_end(p, duration, duration));
        let end = refused || eof_is_end(session.position, duration, mark);
        if !end {
            log::warn!("stream ended early at {:.0} of {:.0} s", session.position, duration);
        }
        Some(Some(end))
    });
    match at_end {
        Some(Some(true)) => on_end_of_file(app, w),
        Some(Some(false)) => broke_off(app, w),
        Some(None) => {
            log::warn!("the stream ended before it loaded");
            couldnt_open(app, w);
        }
        None => log::debug!("ignoring an end-of-file event from an earlier file"),
    }
}

/// This session's file ended before it loaded.
fn couldnt_open(app: &AppRef, w: &AppWindow) {
    // It had played before another audio track was picked.
    if SESSION.with(|s| s.borrow().as_ref().is_some_and(Session::goes_on)) {
        return broke_off(app, w);
    }
    bump_gen();
    // A server stream that mpv couldn't read directly may play once the
    // server transcodes it: offer that, for the episode that was resolved
    // (a series' next-up could move on), unless it was a transcode already
    // or a group is watching together.
    let local = SESSION.with(|s| s.borrow().as_ref().is_some_and(|s| s.local));
    let transcode_id = SESSION.with(|s| {
        let s = s.borrow();
        let session = s.as_ref()?;
        let offer = !session.local
            && session.start.play_method != jellyfin::PlayMethod::Transcode
            && !crate::syncplay::active();
        offer.then(|| session.item.id.clone())
    });
    stop_session(app);
    crate::syncplay::on_playback_failed(app);
    // Trying again gives the same answer; online, another version may
    // play. (Offline the details page can't load: Back leads, no versions.)
    let offline = w.global::<AppState>().get_offline();
    let detail = couldnt_open_text(&server_name(w), local, offline);
    show_error(w, "Couldn't play this", &detail);
    w.global::<AppState>().set_player_error_kind(if offline { "local" } else { "file" }.into());
    if let Some(id) = transcode_id.filter(|_| !offline && app.jf().is_some()) {
        LAST_PLAY.with(|l| {
            if let Some((last, _, _)) = l.borrow_mut().as_mut() {
                *last = id;
            }
        });
        w.global::<AppState>().set_player_can_transcode(true);
    }
}

/// What to say when the player can't open a file: whose it is, and what may
/// help.
pub(super) fn couldnt_open_text(server: &str, local: bool, offline: bool) -> String {
    if local {
        let again = if offline { "once your server is back" } else { "from its details page" };
        return format!("The downloaded file can't be opened. It may be damaged: delete the download and get it again {again}.");
    }
    let mut chars = server.chars();
    let server: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
    if offline {
        format!("{server} sent something the video player can't open.")
    } else {
        format!("{server} sent something the video player can't open. Another version may play: its details page lists them.")
    }
}

/// mpv ended the file with an error.
fn on_end_file_error(app: &AppRef, w: &AppWindow, e: &libmpv2::Error) {
    let state = SESSION.with(|s| {
        let s = s.borrow();
        let session = s.as_ref().filter(|s| s.file_started)?;
        let duration = eof_duration(session);
        let at_end = duration > 0.0 && session.position >= stop_mark(&prefs::get(), session, duration);
        Some((session.started, at_end))
    });
    match state {
        // Once playback has started this is often an audio-device problem
        // reported at the end: past the end mark it counts as the end.
        Some((true, true)) => {
            log::warn!("playback ended with an error near the end: {e}");
            on_end_of_file(app, w);
        }
        Some((true, false)) => {
            log::warn!("playback stopped: {e}");
            broke_off(app, w);
        }
        Some((false, _)) => {
            log::warn!("playback failed: {e}");
            couldnt_open(app, w);
        }
        None => {}
    }
}

/// Where "Try again" starts after `session` broke off. Inside a segment that
/// isn't to be skipped by itself any more, it stays that way.
pub(super) fn retry_from(session: &Session) -> Start {
    let at = session.position;
    if session.skipping.plays_on_purpose(at) { Start::Unskipped(at) } else { Start::At(at) }
}

/// Playback broke off part-way: save the position (or that it's watched,
/// past the mark for that), and offer "Try again" from there.
pub(super) fn broke_off(app: &AppRef, w: &AppWindow) {
    let Some(session) = SESSION.with(|s| s.borrow_mut().take()) else {
        return;
    };
    // Its countdown goes with the video.
    clear_up_next(w);
    let at = session.position;
    let watched = watched_enough(&session);
    let again = retry_from(&session);
    let local = session.local;
    let id = session.item.id.clone();
    finish(app, session, watched);
    crate::syncplay::on_playback_failed(app);
    if app.route() == Route::Player {
        LAST_PLAY.with(|l| {
            if let Some((last, start, _)) = l.borrow_mut().as_mut() {
                // A show or season was played: that would be its next
                // episode now, if this one counts as watched.
                *last = id;
                *start = again;
            }
        });
        let detail = if local {
            format!("The downloaded file broke off at {}. Check that the drive it's on is still connected.", clock(at))
        } else {
            format!("The stream broke off at {}. Check that {} is still reachable.", clock(at), server_name(w))
        };
        show_error(w, "Playback stopped", &detail);
        w.global::<AppState>().set_player_retry_at(at as f32);
    }
}

/// The file played to the end (or far enough to count as watched): report
/// it, then play the next episode if there is one (and auto-play is on),
/// otherwise leave the player.
fn on_end_of_file(app: &AppRef, w: &AppWindow) {
    let Some(session) = SESSION.with(|s| s.borrow_mut().take()) else {
        return;
    };
    let next_of = (session.item.kind == ItemKind::Episode)
        .then(|| session.item.clone())
        .filter(|item| item.series_id.is_some());
    let known_next = session.next_there(w.global::<AppState>().get_offline()).cloned();
    let skipped = skipped_end(&session);
    // "Stop after this" on the card over the last seconds.
    let stops_here = session.skipping.stops_after_this();
    LAST_ENDED.with(|l| *l.borrow_mut() = Some(session.item.id.clone()));
    finish(app, session, true);
    let st = w.global::<AppState>();
    // Finishing may have deleted the download it played from.
    let skipped = skipped.filter(|s| {
        crate::downloads::local_playback(app, &s.id).is_some() || (app.jf().is_some() && !st.get_offline())
    });
    st.set_skip_label("".into());
    st.set_previous_pending(st.get_has_previous());
    st.set_has_previous(false);
    if app.route() != Route::Player {
        return;
    }
    // The sleep timer was set to the end of this one, or its card was. One
    // set in minutes keeps running.
    let sleeps_here = play_options::sleep_at_end();
    if sleeps_here || (stops_here && !crate::syncplay::playing_for_group()) {
        if sleeps_here {
            play_options::clear_sleep(w);
        }
        clear_up_next(w);
        crate::syncplay::on_local_stop(app);
        leave_player(app, w);
        return;
    }
    // The card over the credits or the last seconds has done its part.
    clear_up_next(w);
    // In a group the server picks the next item for everyone.
    match crate::syncplay::on_end_of_file(app) {
        Some(true) => {
            w.set_status_text("Up next…".into());
            return;
        }
        Some(false) => {
            leave_player(app, w);
            return;
        }
        None => {}
    }
    if !prefs::get().autoplay_next {
        leave_player(app, w);
        return;
    }
    if let Some(next) = known_next {
        after_the_end(app, w, next, skipped);
        return;
    }
    // The lookup in `begin` hasn't answered (or failed): ask again.
    let (Some(item), Some(client)) = (next_of, app.jf()) else {
        leave_player(app, w);
        return;
    };
    w.set_status_text("Up next…".into());
    let generation = PLAY_GEN.with(|g| g.get());
    let app2 = app.clone();
    app.spawn(async move { next_episode(&app2, &client, &item).await }, {
        let app = app.clone();
        move |w, next| {
            if app.route() != Route::Player || !is_current_gen(generation) {
                return;
            }
            match next {
                // Autoplay switched off while the lookup ran.
                Some(_) if !prefs::get().autoplay_next => leave_player(&app, w),
                // Set to "When this ends" while the lookup ran.
                Some(_) if play_options::sleep_at_end() => {
                    play_options::clear_sleep(w);
                    leave_player(&app, w);
                }
                Some(ep) => after_the_end(&app, w, ep, skipped),
                None => leave_player(&app, w),
            }
        }
    });
}

fn on_file_loaded(app: &AppRef, w: &AppWindow, mpv: &'static Mpv) {
    let start = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        // Not this session's file: the previous one loaded just before it.
        let session = s.as_mut().filter(|s| s.file_started)?;
        session.started = true;
        session.last_report = Instant::now();
        Some((session.start.clone(), session.switching.take()))
    });
    let Some((start, switching)) = start else { return };
    try_set(mpv, "start", "none");
    w.set_status_text("".into());
    dip(w, false);

    set_from_inside(&start);
    let heard = audio_file_to_play(app, &start);
    add_audio(mpv, &start, heard);
    let shown = if let Some(Switching::Loads { subtitles: Some(subtitles), .. }) = switching {
        subtitles
    } else {
        if prefs::get().remember_tracks {
            restore_choice(app, mpv);
        }
        subtitle_to_show(app, mpv, &start, heard)
    };
    subtitle_files::add(app, w, mpv, &start.external_subtitles, shown);
    refresh_tracks(w, mpv);
    // The same video goes on after another audio track was picked: its parts
    // are known, and what was skipped or called off stays so.
    if switching.is_none() {
        let chapters = chapter_list(mpv);
        note_chapters(app, w, mpv, &chapters);
        w.global::<AppState>().set_chapters(model(chapters));
    }
    crate::syncplay::on_file_loaded(app);

    if let Some(client) = app.jf() {
        let progress = SESSION
            .with(|s| s.borrow().as_ref().map(|s| s.report(s.position, s.paused)))
            .unwrap_or_else(|| start.progress(0.0, false));
        send_report(app, Report::Start, async move {
            // The server counts how often a video was started.
            let told = if switching.is_some() { client.report_progress(&progress).await } else { client.report_start(&progress).await };
            if let Err(e) = told {
                log::warn!("report start: {e}");
            }
        });
    }
    if let Some(Switching::Loads { then: Some(index), .. }) = switching {
        stream_audio::pick(app, w, mpv, index);
    }
}

/// The chapters of the file that just loaded, for the parts to skip.
fn note_chapters(app: &AppRef, w: &AppWindow, mpv: &Mpv, chapters: &[Chapter]) {
    let chapters: Vec<_> = chapters.iter().map(|c| jellyfin::Chapter::new(c.time.into(), &c.title)).collect();
    let download = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let session = s.as_mut()?;
        // The length of the file itself, which the last chapter runs to.
        if let Ok(duration) = mpv.get_property::<f64>("duration")
            && duration > 0.0
        {
            session.duration = duration;
        }
        session.file_chapters = Some(chapters.clone());
        session.settle_segments(&prefs::get());
        session.local.then(|| session.item.id.clone())
    });
    refresh_parts(w);
    if let Some(id) = download.filter(|_| !chapters.is_empty()) {
        crate::downloads::note_chapters(app, &id, chapters);
    }
}

/// Where PageUp / PageDown goes from `pos` over sorted chapter starts:
/// forward, the next start; back, the start of the current chapter, or the
/// one before it within the first 3 s of a chapter.
pub(super) fn chapter_target(times: &[f64], pos: f64, forward: bool) -> Option<usize> {
    if forward {
        times.iter().position(|&t| t > pos + 0.5)
    } else {
        times.iter().rposition(|&t| t < pos - 3.0)
    }
}

/// Chapters of the loaded file, sorted by start time.
pub(super) fn chapter_list(mpv: &Mpv) -> Vec<Chapter> {
    let count = mpv.get_property::<i64>("chapter-list/count").unwrap_or(0);
    let mut chapters: Vec<Chapter> = (0..count)
        .filter_map(|i| {
            let time = mpv.get_property::<f64>(&format!("chapter-list/{i}/time")).ok()?;
            let title = mpv
                .get_property::<String>(&format!("chapter-list/{i}/title"))
                .unwrap_or_default();
            Some(Chapter { time: time as f32, title: title.into() })
        })
        .collect();
    chapters.sort_by(|a, b| a.time.total_cmp(&b.time));
    chapters
}
