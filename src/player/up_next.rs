//! Previous and next episode, and the up-next countdown.

use super::*;

/// Width of the still on the up-next card (shown at 160 px, sharp on HiDPI).
const UP_NEXT_IMAGE_W: u32 = 400;

/// Previous-episode button and P key.
pub(super) fn play_previous(app: &AppRef, w: &AppWindow) {
    let previous =
        SESSION.with(|s| s.borrow().as_ref().and_then(|s| s.previous.as_ref().map(|p| p.id.clone())));
    // In a Watch Together group the whole group moves.
    if crate::syncplay::request_previous(app, w, previous.clone()) {
        return;
    }
    if let Some(id) = previous {
        go_on(w);
        // From where it was left: N pressed by mistake is taken back with P.
        play(app, w, id, true);
    }
}

/// Next-episode button, N key and "Play now".
pub(super) fn play_next(app: &AppRef, w: &AppWindow) {
    let pending = UP_NEXT.with(|u| u.borrow().as_ref().map(|u| (u.next_id.clone(), u.at)));
    if let Some((_, at)) = pending
        && at != CardAt::Ended
    {
        end_early(app, at);
    }
    let pending = pending.map(|(id, _)| id);
    let next = pending.or_else(|| {
        let offline = w.global::<AppState>().get_offline();
        // With none there, playing the first says why it can't.
        SESSION.with(|s| s.borrow().as_ref().and_then(|s| s.next_there(offline).or(s.next()).map(|n| n.id.clone())))
    });
    if crate::syncplay::request_next(app, w, next.clone()) {
        clear_up_next(w);
        return;
    }
    if let Some(id) = next {
        go_on(w);
        // A started one goes on where it was left, as from its card.
        play(app, w, id, true);
    }
}

/// An episode picked in the queue: from where it was left, like playing it
/// from its card. In a Watch Together group it plays for everyone.
pub fn play_from_queue(app: &AppRef, w: &AppWindow, id: String) {
    if crate::syncplay::request_play(app, w, id.clone(), true) {
        return;
    }
    // Picked under the card, while the episode still plays: it ends as it
    // does with "Play now".
    let at = UP_NEXT.with(|u| u.borrow().as_ref().map(|u| u.at));
    if let Some(at) = at.filter(|at| *at != CardAt::Ended) {
        end_early(app, at);
    }
    go_on(w);
    play(app, w, id, true);
}

/// Autoplay switched off during the up-next countdown of an episode that has
/// already ended: leave, as it would have.
pub fn autoplay_off(app: &AppRef, w: &AppWindow) {
    if app.route() == Route::Player && UP_NEXT.with(|u| u.borrow().as_ref().is_some_and(|u| u.at == CardAt::Ended)) {
        clear_up_next(w);
        leave_player(app, w);
    }
}

/// "When this ends" picked during the up-next countdown of an episode that
/// has already ended: stop now.
pub fn sleep_if_ended(app: &AppRef, w: &AppWindow) {
    if UP_NEXT.with(|u| u.borrow().as_ref().is_some_and(|u| u.at == CardAt::Ended)) {
        play_options::clear_sleep(w);
        sleep_now(app, w);
    }
}

/// The sleep timer ran out: pause, or leave if nothing plays any more (the
/// up-next countdown) or a group would be paused along with it.
pub fn sleep_now(app: &AppRef, w: &AppWindow) {
    if app.route() != Route::Player {
        return;
    }
    let playing = SESSION.with(|s| s.borrow().is_some());
    if !playing || crate::syncplay::playing_for_group() {
        crate::syncplay::on_local_stop(app);
        stop(app, w);
        app.toast_info("The sleep timer stopped playback");
        return;
    }
    let Some(mpv) = mpv() else { return };
    if !mpv.get_property::<bool>("pause").unwrap_or(false) {
        try_set(mpv, "pause", true);
        app.toast_info("The sleep timer paused playback");
    }
}

/// Reads from what is playing: the item, how the server sends it, and
/// whether it is a download.
pub fn with_playing<R>(f: impl FnOnce(&Item, &PlaybackStart, bool) -> R) -> Option<R> {
    SESSION.with(|s| s.borrow().as_ref().map(|s| f(&s.item, &s.start, s.local)))
}

/// The playing audio or subtitle track, as the track menu names it.
pub fn selected_track(mpv: &Mpv, kind: &str) -> Option<String> {
    track_list(mpv).iter().find(|t| t.kind == kind && t.selected).map(describe_track)
}

/// Episode to episode, the video dips to dark (180 ms) and comes back up
/// once the next file has loaded (260 ms), with the title line fading
/// through it; a 120 ms fade with Reduce motion on. The player panel draws
/// the dark; this only says when.
pub(super) fn dip(w: &AppWindow, on: bool) {
    GOES_ON.set(false);
    let st = w.global::<AppState>();
    if st.get_player_dip() != on {
        st.set_player_dip(on);
    }
}

thread_local! {
    /// The dip is for another episode, and not for more of the same one.
    static GOES_ON: Cell<bool> = const { Cell::new(false) };
}

/// The dip to another episode.
fn go_on(w: &AppWindow) {
    dip(w, true);
    GOES_ON.set(true);
}

/// The file has loaded: the dip ends, and another episode shows its name for
/// a moment (`player-name-seq`).
pub(super) fn arrive(w: &AppWindow) {
    let goes_on = GOES_ON.get();
    dip(w, false);
    if goes_on {
        let st = w.global::<AppState>();
        st.set_player_name_seq(st.get_player_name_seq().wrapping_add(1));
    }
}

/// "Hide spoilers" keeps the next episode's name and picture back.
fn hides_next(next: &Item) -> bool {
    prefs::get().hide_spoilers && crate::library::not_started(next)
}

/// The next episode's still for the up-next card, blurred with "Hide
/// spoilers" on until you've started that episode. The one saved with a
/// download shows without the server.
fn load_up_next_image(app: &AppRef, next: &Item) {
    let blur = hides_next(next);
    let (ui, next_id) = (app.ui.clone(), next.id.clone());
    let show = move |img: slint::Image| {
        let still_shown = UP_NEXT.with(|u| u.borrow().as_ref().is_some_and(|u| u.next_id == next_id));
        if let (true, Some(w)) = (still_shown, ui.upgrade()) {
            let st = w.global::<AppState>();
            st.set_up_next_image(if blur { crate::images::blurred(&img) } else { img });
            st.set_up_next_has_image(true);
        }
    };
    if let Some(saved) = crate::downloads::saved_picture(&next.id) {
        return crate::images::load_saved(&app.rt, saved, show);
    }
    let Some(client) = app.jf() else { return };
    let art = next
        .image_tag(jellyfin::ImageType::Primary)
        .map(|tag| (jellyfin::ImageType::Primary, next.id.as_str(), tag))
        .or_else(|| next.thumb());
    let Some((kind, id, tag)) = art else { return };
    let url = client.image_url(id, kind, Some(UP_NEXT_IMAGE_W), Some(tag));
    app.images.load(url, show);
}

pub(super) fn clear_up_next(w: &AppWindow) {
    // Dropping the timer stops it.
    let card = UP_NEXT.with(|u| u.borrow_mut().take());
    if card.is_some_and(|u| u.timer.is_none() && u.at == CardAt::Ended) {
        // Set by `stop_countdown`; nothing plays that could be paused.
        w.set_paused(false);
    }
    let st = w.global::<AppState>();
    st.set_up_next_title("".into());
    st.set_up_next_seconds(0);
    st.set_up_next_total(0);
    st.set_up_next_note("".into());
    st.set_up_next_has_image(false);
    st.set_up_next_at_credits(false);
    st.set_up_next_ending(false);
    st.set_up_next_skipped("".into());
    crate::next_season::leave_the_end(w);
}

/// Asks for the show's next season on the up-next card, if it is up and
/// there is one to ask for.
pub fn show_next_season(app: &AppRef, w: &AppWindow) {
    if UP_NEXT.with(|u| u.borrow().is_none()) {
        return;
    }
    let id = SESSION.with(|s| s.borrow().as_ref().map(|s| s.item.id.clone())).or_else(|| LAST_ENDED.with(|l| l.borrow().clone()));
    crate::next_season::show_over_the_end(app, w, id.as_deref().unwrap_or_default());
}

/// Pausing stops the up-next countdown: the card stays, and the next
/// episode waits for "Play now". Returns whether one was running.
pub(super) fn stop_countdown(w: &AppWindow) -> bool {
    let ended = UP_NEXT.with(|u| {
        let mut u = u.borrow_mut();
        let up = u.as_mut()?;
        up.timer.take()?;
        Some(up.at == CardAt::Ended)
    });
    let Some(ended) = ended else { return false };
    w.global::<AppState>().set_up_next_seconds(0);
    if ended {
        // Nothing plays, but the controls should say "Play".
        w.set_paused(true);
    }
    show_hud_low(w, "Countdown stopped");
    true
}

/// Play / pause on the up-next card of an episode that has ended: the first
/// press stops the countdown, the next one plays. False when no such card
/// is up.
pub(super) fn toggle_ended(app: &AppRef, w: &AppWindow) -> bool {
    if !UP_NEXT.with(|u| u.borrow().as_ref().is_some_and(|u| u.at == CardAt::Ended)) {
        return false;
    }
    if !stop_countdown(w) {
        play_next(app, w);
    }
    true
}

/// "Watch credits" on the up-next card, after an automatic skip of the
/// credits ended the episode: plays it again from where it skipped.
pub(super) fn watch_skipped_end(app: &AppRef, w: &AppWindow) {
    let Some(skipped) = UP_NEXT.with(|u| u.borrow_mut().as_mut().and_then(|u| u.skipped.take())) else { return };
    // Its countdown mustn't go on if this can't play.
    clear_up_next(w);
    // The way it was played, transcoded or not.
    let transcode = LAST_PLAY.with(|l| l.borrow().as_ref().is_some_and(|(_, _, transcode)| *transcode));
    dip(w, true);
    play_with(app, w, skipped.id, Start::Unskipped(skipped.from), transcode);
}

/// Ends the episode that the up-next card is over before the next one
/// starts: at the credits as watched, in the last seconds if they are past
/// the mark for that (a long countdown can start before it).
fn end_early(app: &AppRef, at: CardAt) {
    let Some(session) = SESSION.with(|s| s.borrow_mut().take()) else { return };
    if let Some(mpv) = mpv() {
        try_command(mpv, "stop", &[]);
    }
    LAST_ENDED.with(|l| *l.borrow_mut() = Some(session.item.id.clone()));
    let watched = at == CardAt::Credits || watched_enough(&session);
    finish(app, session, watched);
}

/// Whether the up-next countdown waits. Over the credits the episode still
/// plays: pausing it holds the countdown, so it can't end the episode while
/// paused. An open menu or the seek bar's preview hides the card (`aside`),
/// and what's hidden mustn't act.
pub(super) fn countdown_held(at_credits: bool, paused: bool, aside: bool) -> bool {
    aside || (at_credits && paused)
}

/// Whether a countdown still comes once the episode has ended. Only two things
/// bring one up: an automatic skip that ended it (`skipped`), for the way back
/// to what it passed, and a menu or the seek bar's preview, which hid the card
/// over the last seconds.
pub(super) fn counts_after_end(p: &Prefs, skipped: bool, aside: bool) -> bool {
    p.up_next_countdown > 0 && !p.up_next_only_while_playing && (skipped || aside)
}

/// The episode has ended: plays `next` straight away, from where it was left,
/// unless [`counts_after_end`] says otherwise.
pub(super) fn after_the_end(app: &AppRef, w: &AppWindow, next: Item, skipped: Option<SkippedEnd>) {
    if counts_after_end(&prefs::get(), skipped.is_some(), w.global::<PlayOpts>().get_cards_aside()) {
        start_up_next(app, w, next, CardAt::Ended, skipped);
        return;
    }
    clear_up_next(w);
    go_on(w);
    play(app, w, next.id, true);
}

/// The up-next card over the last seconds: brings it up, or moves its
/// countdown on.
pub(super) fn show_ending(app: &AppRef, w: &AppWindow, next: Item, seconds: u32) {
    if !UP_NEXT.with(|u| u.borrow().as_ref().is_some_and(|u| u.at == CardAt::Ending)) {
        start_up_next(app, w, next, CardAt::Ending, None);
    }
    UP_NEXT.with(|u| {
        if let Some(up) = u.borrow_mut().as_mut() {
            up.seconds_left = seconds;
        }
    });
    let st = w.global::<AppState>();
    if st.get_up_next_seconds() != seconds as i32 {
        st.set_up_next_seconds(seconds as i32);
    }
}

/// Shows the up-next card and plays `next` when the countdown ends.
/// `skipped`: the credits an automatic skip passed to end the episode.
pub(super) fn start_up_next(
    app: &AppRef,
    w: &AppWindow,
    next: Item,
    at: CardAt,
    skipped: Option<SkippedEnd>,
) {
    let seconds = prefs::get().up_next_countdown;
    w.set_status_text("".into());
    let (title, mut subtitle) = crate::library::player_titles(&next);
    if hides_next(&next) {
        subtitle = crate::library::episode_code(&next).into();
    }
    let st = w.global::<AppState>();
    st.set_up_next_title(if subtitle.is_empty() { title } else { subtitle });
    st.set_up_next_seconds(seconds as i32);
    st.set_up_next_total(seconds as i32);
    st.set_up_next_has_image(false);
    st.set_up_next_at_credits(at == CardAt::Credits);
    st.set_up_next_ending(at == CardAt::Ending);
    st.set_up_next_skipped(skipped.as_ref().map(|s| s.label.as_str()).unwrap_or_default().into());
    st.set_skip_label("".into());

    let timer = (at != CardAt::Ending).then(slint::Timer::default);
    let app2 = app.clone();
    let tick = move || {
        let Some(w) = app2.ui.upgrade() else { return };
        let aside = w.global::<PlayOpts>().get_cards_aside();
        let paused = SESSION.with(|s| s.borrow().as_ref().is_some_and(|s| s.paused));
        let due = UP_NEXT.with(|u| {
            let mut u = u.borrow_mut();
            let up = u.as_mut()?;
            if countdown_held(up.at == CardAt::Credits, paused, aside) {
                return None;
            }
            up.seconds_left = up.seconds_left.saturating_sub(1);
            Some((up.seconds_left, up.next_id.clone(), up.at))
        });
        match due {
            Some((0, id, at)) => {
                // Stop the countdown first: if `play` returns early (no
                // download and no server) it would fire again every second.
                clear_up_next(&w);
                if at == CardAt::Credits {
                    end_early(&app2, at);
                }
                if app2.route() == Route::Player {
                    go_on(&w);
                    play(&app2, &w, id, true);
                }
            }
            Some((left, _, _)) => w.global::<AppState>().set_up_next_seconds(left as i32),
            None => {}
        }
    };
    if let Some(timer) = &timer {
        timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), tick);
    }
    UP_NEXT.with(|u| {
        *u.borrow_mut() = Some(UpNext {
            next_id: next.id.clone(),
            seconds_left: seconds,
            at,
            timer,
            skipped,
        })
    });
    load_up_next_image(app, &next);
    show_next_season(app, w);
}
