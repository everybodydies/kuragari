//! Another audio track for a video the server converts. That has only the one
//! that was asked for, so the video is asked for again with another, and goes
//! on in the new stream where the old one was. The session stays: its speed,
//! its pause, what was skipped and the episodes after it.

use kuragari_core::play::with_audio;
use kuragari_core::tracks::{TrackChoice, audio_to_ask_for, choice_key};

use super::poll::retry_from;
use super::*;

impl Session {
    /// The audio tracks the server could put into the video, if it isn't there
    /// with all of them.
    fn audio_to_ask_for(&self) -> Vec<&jellyfin::MediaStream> {
        if self.local { Vec::new() } else { audio_to_ask_for(&self.start) }
    }

    /// It has played, and goes on in another stream that is still loading.
    pub(super) fn goes_on(&self) -> bool {
        matches!(self.switching, Some(Switching::Loads { .. }))
    }

    /// Notes that the track `index` was picked. True: the server is to be asked
    /// for it now.
    pub(super) fn picks_audio(&mut self, index: i32) -> bool {
        let plays = self.start.media_source.default_audio_stream_index == Some(index);
        let wanted = (!plays).then_some(index);
        if let Some(Switching::Loads { then, .. }) = &mut self.switching {
            *then = wanted;
            return false;
        }
        // Back to the one that plays: the answer isn't wanted any more.
        self.switching = wanted.map(Switching::Asked);
        wanted.is_some()
    }

    /// The one that plays, or is on its way.
    fn asked_audio(&self) -> Option<i32> {
        match self.switching {
            Some(Switching::Asked(index) | Switching::Loads { then: Some(index), .. }) => Some(index),
            _ => self.start.media_source.default_audio_stream_index,
        }
    }

    /// The one after that, for the A key.
    pub(super) fn next_audio(&self) -> Option<i32> {
        let all = self.audio_to_ask_for();
        let at = all.iter().position(|s| Some(s.index) == self.asked_audio()).map_or(0, |at| at + 1);
        all.get(at % all.len().max(1)).map(|s| s.index)
    }

    /// The video goes on in `start`, from the same place. That is returned.
    pub(super) fn switch_to(&mut self, start: PlaybackStart, subtitles: Option<Option<i32>>) -> f64 {
        self.position = self.heading();
        (self.landing, self.held_skip) = (None, None);
        self.start = start;
        self.audio = None;
        self.forced_files.clear();
        self.switching = Some(Switching::Loads { subtitles, then: None });
        // Until it has loaded, what mpv says is about the old one.
        (self.started, self.file_started) = (false, false);
        self.position
    }
}

thread_local! {
    /// The track that was asked for last, and the video it is in.
    static PICKED: RefCell<Option<(String, i32)>> = const { RefCell::new(None) };
    /// Whether the menu was made for a group, which has other numbers in it.
    static FOR_GROUP: Cell<bool> = const { Cell::new(false) };
}

/// The track to play `id` with when it is tried again after it broke off, also
/// if picks aren't remembered.
pub(super) fn to_play(id: &str, start_at: playback::Start) -> Option<i32> {
    use playback::Start::{At, Unskipped};
    PICKED.with_borrow_mut(|picked| {
        picked.take_if(|(of, _)| of != id || !matches!(start_at, At(_) | Unskipped(_)));
        picked.as_ref().map(|(_, index)| *index)
    })
}

/// Makes the menu again once a group was joined or left.
pub(super) fn follow_group(w: &AppWindow, mpv: &Mpv) {
    let now = crate::syncplay::active();
    if FOR_GROUP.replace(now) != now && SESSION.with(|s| s.borrow().as_ref().is_some_and(|s| s.started)) {
        refresh_tracks(w, mpv);
    }
}

/// The audio tracks for the menu, by the server's numbers. Empty for a video
/// that has all of its own.
pub(super) fn menu() -> Vec<Track> {
    // A group's players would wait for this one.
    if crate::syncplay::active() {
        return Vec::new();
    }
    SESSION.with(|s| {
        let s = s.borrow();
        let Some(session) = s.as_ref() else { return Vec::new() };
        let plays = session.start.media_source.default_audio_stream_index;
        let row = |s: &&jellyfin::MediaStream| Track {
            id: s.index,
            label: menu_label(&MpvTrack::from(*s)).0.into(),
            forced: false,
            selected: Some(s.index) == plays,
        };
        session.audio_to_ask_for().iter().map(row).collect()
    })
}

/// The A key. False: the player has the tracks itself.
pub(super) fn pick_next(app: &AppRef, w: &AppWindow, mpv: &'static Mpv) -> bool {
    let next = SESSION.with(|s| s.borrow().as_ref().and_then(Session::next_audio));
    next.is_some_and(|index| pick(app, w, mpv, index))
}

/// Asks the server for the video with the audio track `index` of [`menu`].
/// False: the player has the tracks itself.
pub(super) fn pick(app: &AppRef, w: &AppWindow, mpv: &'static Mpv, index: i32) -> bool {
    let tracks = menu();
    let Some(track) = tracks.iter().find(|t| t.id == index) else { return !tracks.is_empty() };
    let Some(client) = app.jf() else { return true };
    let asked = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let session = s.as_mut().filter(|s| s.started || s.goes_on())?;
        remember(app, session, index);
        session.picks_audio(index).then(|| session.start.clone())
    });
    show_hud(w, &format!("Audio: {}", track.label));
    let Some(start) = asked else { return true };
    // Converted again, even if the quality in Settings now allows the original.
    let options = stream_options(prefs::get().max_bitrate_bps(), true);
    let generation = PLAY_GEN.with(Cell::get);
    let app2 = app.clone();
    app.spawn(async move { with_audio(&client, &start, options, index).await }, move |w, answer| {
        // Something else was picked or played meanwhile.
        let wanted = SESSION.with(|s| s.borrow().as_ref().is_some_and(|s| s.started && s.switching == Some(Switching::Asked(index))));
        if !wanted || !is_current_gen(generation) {
            return;
        }
        // Not once a group was joined: its players would wait for this one.
        let failed = match answer {
            Ok(start) if !crate::syncplay::active() => return go_on(&app2, w, mpv, start, index),
            answer => answer.err(),
        };
        SESSION.with(|s| {
            if let Some(session) = s.borrow_mut().as_mut() {
                session.switching = None;
            }
        });
        if let Some(e) = failed {
            crate::library::report(&app2, w, "Couldn't switch the audio", &e);
        }
    });
    true
}

/// Saves the pick for this show, if picks are remembered.
fn remember(app: &AppRef, session: &Session, index: i32) {
    if !prefs::get().remember_tracks {
        return;
    }
    let key = choice_key(&session.item);
    let mut choice = app.store.get::<TrackChoice>(&key).ok().flatten().unwrap_or_default();
    choice.note_stream(&session.audio_to_ask_for(), index);
    if let Err(e) = app.store.set(&key, &choice) {
        log::warn!("couldn't save the track choice: {e}");
    }
}

/// Goes on in the stream `start`, which has the track `index`, where the video
/// is now.
fn go_on(app: &AppRef, w: &AppWindow, mpv: &'static Mpv, start: PlaybackStart, index: i32) {
    let file = mpv.get_property::<String>("current-tracks/sub/external-filename").ok();
    let url = start.stream_url.clone();
    // Then they are chosen for the new track once it has loaded.
    let follow = subtitles_follow(app, mpv);
    let switched = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let session = s.as_mut()?;
        let shown = session.start.external_subtitles.iter().find(|s| Some(&s.url) == file.as_ref()).map(|s| s.index);
        let undecided = subtitle_files::starts_over(w) && shown.is_none() || follow;
        PICKED.set(Some((session.item.id.clone(), index)));
        let old = session.start.play_session_id.clone();
        playback::read_before(mpv, &prefs::get(), &start);
        let at = session.switch_to(start, (!undecided).then_some(shown));
        // "Try again" is for this place, should it not load.
        LAST_PLAY.with(|l| {
            if let Some((last, start, _)) = l.borrow_mut().as_mut() {
                (*last, *start) = (session.item.id.clone(), retry_from(session));
            }
        });
        session.rebuffer = Rebuffer::begin(mpv, &prefs::get());
        // The server hears of the place in case the player is closed before the
        // new stream has loaded.
        Some((at, old, session.report(playback::reported_position(session), session.paused)))
    });
    let Some((at, old, progress)) = switched else { return };
    w.set_status_text("Loading…".into());
    try_set(mpv, "start", format!("{at:.3}"));
    try_set(mpv, "aid", "auto");
    // The one that was shown comes as a file again.
    try_set(mpv, "sid", "no");
    if let Err(e) = mpv.command("loadfile", &[&url, "replace"]) {
        log::warn!("loadfile: {e}");
        poll::broke_off(app, w);
        return;
    }
    let Some(client) = app.jf() else { return };
    send_report(app, Report::Progress, async move {
        if let Err(e) = client.report_progress(&progress).await {
            log::debug!("report progress: {e}");
        }
        if let Err(e) = client.stop_converting(&old).await {
            log::debug!("stop converting: {e}");
        }
    });
}
