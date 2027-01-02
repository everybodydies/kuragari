//! Skipping intros, credits and other marked parts. What is skipped, taken
//! back and offered is up to [`Skipping`], for both apps; this shows it and
//! seeks.

use kuragari_core::skipping::{Moment, Offer};
use kuragari_core::skips::save_show_skips;
use kuragari_core::songs::Beside;

use super::*;

/// For the page's menu.
pub fn skips_for_ui(skips: ShowSkips) -> crate::ShowSkips {
    let v = |mode: Option<u8>| mode.map_or(-1, i32::from);
    crate::ShowSkips { intro: v(skips.intro), recap: v(skips.recap), credits: v(skips.credits), preview: v(skips.preview) }
}

/// A choice in the skipping menu of a series page.
pub(super) fn choose_show_skip(app: &AppRef, w: &AppWindow, series_id: &str, part: i32, mode: i32) {
    let mut skips = show_skips(&app.store, series_id);
    skips.choose(part, mode);
    if let Err(e) = save_show_skips(&app.store, series_id, skips) {
        app.toast(format!("Couldn't save that: {e}"), true);
        return;
    }
    let st = w.global::<AppState>();
    if st.get_details().id == series_id {
        st.set_details_skips(skips_for_ui(skips));
    }
    SESSION.with(|s| {
        if let Some(session) = s.borrow_mut().as_mut().filter(|s| s.item.series_id.as_deref() == Some(series_id)) {
            session.show_skips = skips;
            session.settle_segments(&prefs::get());
        }
    });
    refresh_parts(w);
}

/// Seeks to `to`, where a part ends. Credits that run to the end finish the
/// episode.
fn seek_past(mpv: &Mpv, to: f64, duration: f64) {
    // What the server converts may be shorter so far than the whole video.
    let to = if duration > 0.0 { to.min(duration) } else { to };
    if duration > 0.0 && to >= duration - 1.0 {
        jump::to_end(mpv, duration);
    } else {
        jump::by_player(mpv, to);
    }
}

/// How long "Skipped intro · Go back" stays up after an automatic skip.
const WAY_BACK_TIME: Duration = Duration::from_secs(6);

/// What the cards about skipping say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SkipCards {
    /// The skip button's words, or with `done` what was just skipped.
    pub label: String,
    /// Until it skips by itself; 0: it doesn't.
    pub seconds_left: u32,
    pub done: bool,
    /// What was skipped before the part counting down ("the recap"), which has a
    /// button of its own to go back to it.
    pub back: String,
}

/// Credits (or another part) whose automatic skip ended the file, for the
/// up-next card's way back to them.
pub(super) struct SkippedEnd {
    pub id: String,
    pub from: f64,
    pub label: String,
}

pub(super) fn skipped_end(session: &Session) -> Option<SkippedEnd> {
    let step = session.skipping.skipped_end(eof_duration(session))?;
    Some(SkippedEnd { id: session.item.id.clone(), from: step.from, label: session.season_marks.watch_label(step.kinds.first().copied()?) })
}

impl Session {
    /// Works out the parts to skip once both the server's markers and the
    /// file's chapters are here, whichever came first. Again after each change
    /// to what the show skips and where. `p`: the settings without the show's
    /// own choices.
    pub(super) fn settle_segments(&mut self, p: &Prefs) {
        if self.file_chapters.is_none() || self.marked.is_none() {
            return;
        }
        let duration = eof_duration(self);
        let spans = marks::spans(self.chapters(), duration);
        let segments = self.season_marks.apply(&self.found_segments(p.skip_by_chapters), &spans, duration);
        let changed_at = (!self.segments_loading).then_some(self.position);
        self.skipping.set_parts(segments, changed_at);
        self.segments_loading = false;
    }

    /// What the server marked and, with `by_chapters`, what chapter names say.
    pub(super) fn found_segments(&self, by_chapters: bool) -> Vec<MediaSegment> {
        let chapters = if by_chapters { self.chapters() } else { &[] };
        jellyfin::fill_segments(self.marked.as_deref().unwrap_or_default(), chapters, eof_duration(self))
    }

    /// The file's own chapters, else the server's list of them. That one is
    /// for the item's own file, not for another version of it.
    pub(super) fn chapters(&self) -> &[jellyfin::Chapter] {
        match &self.file_chapters {
            Some(own) if !own.is_empty() => own,
            _ if self.start.media_source_id == self.item.id => &self.item.chapters,
            _ => &[],
        }
    }

    /// The cards for the part at the position, whose button says `label`.
    pub(super) fn skip_cards(&self, label: Option<String>, seconds_left: u32) -> SkipCards {
        let skipped = self.skipping.way_back().map(|step| step.kinds.as_slice());
        match skipped {
            // The countdown needs the button's place.
            Some(kinds) if seconds_left > 0 => SkipCards {
                label: label.unwrap_or_default(),
                seconds_left,
                done: false,
                back: self.season_marks.phrases(kinds),
            },
            Some(kinds) => {
                let label = self.season_marks.skipped_label(kinds);
                SkipCards { label, seconds_left, done: true, back: String::new() }
            }
            None => SkipCards { label: label.unwrap_or_default(), seconds_left, done: false, back: String::new() },
        }
    }

    /// Takes back the last skip: where to, and the part to ask about.
    pub(super) fn go_back(&mut self) -> Option<(f64, Option<SegmentKind>)> {
        let marks = &self.season_marks;
        let (to, ask) = self.skipping.go_back(|kind| marks.get(kind).is_some_and(Mark::is_doubtful))?;
        // A jump may have been too early: its button comes back.
        self.jumped.retain(|(_, from)| *from < to);
        Some((to, ask))
    }
}

/// Cancels the countdown to an automatic skip and says so. `paused`: by
/// pausing.
fn cancel_countdown(w: &AppWindow, paused: bool) -> bool {
    let cancelled = SESSION.with(|s| s.borrow_mut().as_mut().is_some_and(|s| s.skipping.cancel()));
    if cancelled {
        w.global::<AppState>().set_skip_seconds(0);
        // The others' players count down too, and would skip for everyone:
        // a pause cancels it for all of them.
        let everyone = !paused && crate::syncplay::pause_group();
        show_hud_low(w, if everyone { "Paused to cancel the skip for everyone" } else { "Skip cancelled" });
    }
    cancelled
}

/// Pausing calls off what was about to happen by itself: the automatic skip
/// or the next episode. Their buttons stay.
pub(super) fn pause_cancels(w: &AppWindow) {
    if !cancel_countdown(w, true) {
        stop_countdown(w);
    }
}

/// "Cancel" beside the skip button, "Go back" after an automatic skip.
pub(super) fn cancel_skip(w: &AppWindow, mpv: &Mpv) {
    if !cancel_countdown(w, false) {
        go_back(w, mpv);
    }
}

/// "Go back", also while the next part counts down.
pub(super) fn go_back(w: &AppWindow, mpv: &Mpv) {
    let Some(((from, ask), cards)) = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let session = s.as_mut()?;
        Some((session.go_back()?, session.skip_cards(None, 0)))
    }) else {
        return;
    };
    // At once, so the button stays put for going back once more.
    show_cards(w, &cards, &cards.label);
    if let Some(kind) = ask {
        ask_where(w, kind);
    }
    jump::by_player(mpv, from);
}

fn show_cards(w: &AppWindow, cards: &SkipCards, label: &str) {
    let st = w.global::<AppState>();
    st.set_skip_done(cards.done);
    st.set_skip_seconds(cards.seconds_left as i32);
    if st.get_skip_back() != cards.back {
        st.set_skip_back(cards.back.as_str().into());
    }
    if st.get_skip_label() != label {
        st.set_skip_label(label.into());
    }
}

/// What to do at each kind of part, for [`Skipping`]. `p`: with the show's own
/// choices.
pub(super) fn modes(marks: &SeasonMarks, p: &Prefs) -> impl Fn(SegmentKind) -> u8 + Copy {
    let skips = p.skips();
    move |kind| marks.mode(skips, kind)
}

/// Shows the skip button, skips automatically or brings up the up-next card
/// over the credits or the last seconds. Runs on every poll. `held`: paused,
/// buffering or a menu open, which holds the wait before an automatic skip.
pub(super) fn update_segments(app: &AppRef, w: &AppWindow, mpv: &Mpv, position: f64, held: bool) {
    if setting_parts(w) {
        hold_segments(w);
        return;
    }
    let p = prefs::get();
    let in_group = crate::syncplay::playing_for_group();
    let sleeping = play_options::sleep_at_end();
    let st = w.global::<AppState>();
    let pointed = st.get_skip_pointed();
    let offline = st.get_offline();
    let asking = w.global::<crate::SkipParts>().get_asking() >= 0;
    // Not the setting: holding Space plays faster too.
    let speed = watch::get().speed;
    let credits_left = UP_NEXT.with(|u| {
        let u = u.borrow();
        u.as_ref().filter(|u| u.at == CardAt::Credits && u.timer.is_some()).map(|u| u.seconds_left)
    });
    let Some((offer, cards, ahead, next, skip, ask, old)) = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let session = s.as_mut()?;
        let p = p.with_skips(session.show_skips);
        let next = session.next_there(offline).cloned();
        let now = Moment {
            position,
            length: eof_duration(session),
            passed: POLL_INTERVAL,
            held,
            way_back_held: pointed,
            way_back_for: WAY_BACK_TIME,
            button_covered: asking,
            delay: p.skip_delay,
            joined: p.skip_joined,
            in_group,
            group_paused: in_group && session.paused_by_hand,
            next_in: (p.autoplay_next && !sleeping && next.is_some()).then_some(p.up_next_countdown),
            speed: Some(speed),
            credits_left,
        };
        let turn = session.skipping.follow(&now, modes(&session.season_marks, &p));
        let (label, seconds) = match turn.offer {
            Offer::Skip { seconds, .. } => {
                let kinds: Vec<_> = session.skipping.offered().map(|part| part.kind).collect();
                (Some(session.season_marks.skip_label(&kinds)), seconds)
            }
            _ => (None, 0),
        };
        let moving = (turn.offer == Offer::Nothing).then(|| session.moving_part(&p, position)).flatten();
        let ahead = moving.map(|part| (session.season_marks.skip_label(&[part.kind]), part));
        let old = session.skipping.hides_button(p.hide_skip_after);
        let skip = turn.jump.map(|to| (to, session.duration));
        let cards = session.skip_cards(label, seconds);
        let beside = if seconds > 0 {
            Beside::Countdown
        } else if cards.done || !cards.label.is_empty() && !old || turn.offer == Offer::Next {
            Beside::Button
        } else {
            Beside::Nothing
        };
        let skipped = session.skipping.way_back().map(|step| step.kinds.as_slice()).unwrap_or_default();
        let passed = if held { Duration::ZERO } else { POLL_INTERVAL };
        crate::songs::follow(app, w, position, session.skipping.parts(), skipped, beside, passed);
        Some((turn.offer, cards, ahead, next, skip, turn.ask, old))
    }) else {
        return;
    };
    if let Some((to, duration)) = skip {
        seek_past(mpv, to, duration);
    }
    let shown = UP_NEXT.with(|u| u.borrow().as_ref().map(|u| u.at));
    match (offer, next) {
        (Offer::Next, Some(next)) if shown != Some(CardAt::Credits) => {
            start_up_next(app, w, next, CardAt::Credits, None);
        }
        (Offer::Next, _) => {}
        (Offer::Ending(left), Some(next)) => show_ending(app, w, next, left),
        _ if shown.is_some_and(|at| at != CardAt::Ended) => clear_up_next(w),
        _ => {}
    }
    if let Some(kind) = ask {
        ask_where(w, kind);
    }
    // The offer to go back comes before the next part's button, which has
    // longer, but not before its countdown.
    let ahead = ahead.filter(|_| !cards.done);
    st.set_skip_ahead(ahead.is_some());
    // "Skipped recap" in that place has a time of its own.
    st.set_skip_old(old && !cards.done);
    match &ahead {
        Some((label, part)) => {
            let length = marks::clock(part.end_secs - part.start_secs);
            show_cards(w, &cards, &format!("{label} · {length} ahead"));
        }
        None => show_cards(w, &cards, &cards.label),
    }
}

/// While parts are being set nothing is skipped and no card comes up: it
/// would take playback away from the spot being looked for.
fn hold_segments(w: &AppWindow) {
    SESSION.with(|s| {
        if let Some(session) = s.borrow_mut().as_mut() {
            session.skipping.hold();
        }
    });
    if UP_NEXT.with(|u| u.borrow().as_ref().is_some_and(|u| u.at != CardAt::Ended)) {
        clear_up_next(w);
    }
    let st = w.global::<AppState>();
    st.set_skip_seconds(0);
    if !st.get_skip_label().is_empty() {
        st.set_skip_label("".into());
    }
}

impl Session {
    /// The part that moves around whose button belongs at `position`, where
    /// it was marked. The start of it can't be known, so the button is there
    /// all through the half of the episode the part is in, once.
    pub(super) fn moving_part(&self, p: &Prefs, position: f64) -> Option<MediaSegment> {
        self.season_marks.moving_at(p.skips(), self.skipping.parts(), &self.jumped, eof_duration(self), position)
    }

    /// Jumps over that part from `position`: where to.
    pub(super) fn jump(&mut self, part: &MediaSegment, position: f64) -> f64 {
        let to = marks::jump_target(part, position, eof_duration(self));
        self.jumped.retain(|(kind, _)| *kind != part.kind);
        self.jumped.push((part.kind, position));
        self.skipping.jumped_over(part.kind, position, to);
        to
    }
}

/// The skip button / Enter key.
pub(super) fn skip_current_segment(w: &AppWindow, mpv: &Mpv) {
    let p = prefs::get();
    let target = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let session = s.as_mut()?;
        let p = p.with_skips(session.show_skips);
        let to = match session.skipping.skip(eof_duration(session)) {
            Some(to) => to,
            None => {
                let part = session.moving_part(&p, session.position)?;
                session.jump(&part, session.position)
            }
        };
        Some((to, session.duration))
    });
    if let Some((to, duration)) = target {
        seek_past(mpv, to, duration);
        w.global::<AppState>().set_skip_label("".into());
    }
}
