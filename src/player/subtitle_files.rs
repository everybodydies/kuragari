//! Adds the subtitle files of a video that just loaded. mpv fetches each one
//! first, and a server that takes them out of the video can need minutes, so
//! nothing on the UI thread waits for it.

use std::collections::VecDeque;

use jellyfin::ExternalSubtitle;

use super::*;

/// The files still to add, in the order the menu lists them.
struct Adding {
    left: VecDeque<ExternalSubtitle>,
    /// The one to show once it's there (its [`ExternalSubtitle::index`]).
    show: Option<i32>,
    /// How often the first one was asked for already.
    tries: u32,
    generation: u64,
    round: u64,
}

/// mpv gives up on a server that is silent for a minute, but one that takes
/// subtitles out of a large video goes on, and has them ready later. A file
/// that failed only after `SLOW` is asked for again.
const TRIES: u32 = 5;
const SLOW: Duration = Duration::from_secs(10);

thread_local! {
    /// Subtitles were picked by hand for what plays, so none is picked by
    /// itself any more.
    static PICKED: Cell<bool> = const { Cell::new(false) };
    /// Counts the streams that files are added to. The same video can go on in
    /// another one.
    static ROUND: Cell<u64> = const { Cell::new(0) };
}

/// The video goes on in another stream, which gets the files once it has
/// loaded. Returns whether subtitles were still to be chosen.
pub(super) fn starts_over(w: &AppWindow) -> bool {
    ROUND.set(ROUND.get() + 1);
    w.global::<AppState>().get_subtitles_loading() && !PICKED.get()
}

/// Someone picked subtitles, or turned them off.
pub(super) fn picked() {
    PICKED.set(true);
}

/// Adds `files` to the video that just loaded, one after the other.
pub(super) fn add(app: &AppRef, w: &AppWindow, mpv: &'static Mpv, files: &[ExternalSubtitle], show: Option<i32>) {
    PICKED.set(false);
    ROUND.set(ROUND.get() + 1);
    let st = w.global::<AppState>();
    st.set_subtitles_loading(false);
    if files.is_empty() {
        return;
    }
    // Replies to its own commands only.
    match mpv.create_client(Some("subtitles")) {
        Ok(client) => {
            st.set_subtitles_loading(true);
            let generation = PLAY_GEN.with(Cell::get);
            next(app, w, mpv, client, Adding { left: files.to_vec().into(), show, tries: 0, generation, round: ROUND.get() });
        }
        Err(e) => log::warn!("no connection to mpv for the subtitle files: {e}"),
    }
}

fn next(app: &AppRef, w: &AppWindow, mpv: &'static Mpv, client: Mpv, mut adding: Adding) {
    let Some(file) = adding.left.pop_front() else {
        w.global::<AppState>().set_subtitles_loading(false);
        // Only now all that could have been picked before are there.
        if !PICKED.get() {
            if prefs::get().remember_tracks {
                restore_subtitles(app, mpv);
            }
            follow_audio(app, mpv);
            refresh_tracks(w, mpv);
        }
        return;
    };
    let before = track_count(mpv);
    let asked = Instant::now();
    if !ask_for(&client, &file) {
        return next(app, w, mpv, client, adding);
    }
    let app2 = app.clone();
    let waiting = move || (wait(&client), client);
    app.spawn(
        async move { tokio::task::spawn_blocking(waiting).await },
        move |w, waited| {
            let Ok((added, client)) = waited else { return };
            // Another video, or none: mpv gave this file up.
            if !is_current_gen(adding.generation) || adding.round != ROUND.get() || SESSION.with(|s| s.borrow().is_none()) {
                return;
            }
            adding.tries += 1;
            if added.is_err() && asked.elapsed() >= SLOW && adding.tries < TRIES {
                adding.left.push_front(file);
                return next(&app2, w, mpv, client, adding);
            }
            adding.tries = 0;
            match added {
                Ok(()) => note_added(w, mpv, &file, before, adding.show),
                // Not the URL: it carries the access token.
                Err(e) => log::warn!("couldn't add the subtitle \"{}\" ({:?}): {e}", file.title, file.language),
            }
            next(&app2, w, mpv, client, adding);
        },
    );
}

/// `before`: how many tracks there were. The new ones are the last.
fn note_added(w: &AppWindow, mpv: &Mpv, file: &ExternalSubtitle, before: i64, show: Option<i32>) {
    let new: Vec<i64> = (before..track_count(mpv)).filter_map(|i| track_id(mpv, i)).collect();
    if file.is_forced {
        SESSION.with(|s| {
            if let Some(s) = s.borrow_mut().as_mut() {
                s.forced_files.extend(&new);
            }
        });
    }
    if show == Some(file.index)
        && !PICKED.get()
        && let Some(id) = new.first()
    {
        try_set(mpv, "sid", *id);
    }
    refresh_tracks(w, mpv);
}

/// Tells mpv to add `file` without showing it. Returns whether it took that;
/// [`wait`] says how it went.
pub(super) fn ask_for(client: &Mpv, file: &ExternalSubtitle) -> bool {
    watch::send_on(client, &["sub-add", &file.url, "auto", &file.title, file.language.as_deref().unwrap_or("")])
}

/// Until mpv has added the file, or given up as something else plays.
pub(super) fn wait(client: &Mpv) -> Result<(), libmpv2::Error> {
    loop {
        match client.wait_event(-1.0) {
            Some(Ok(Event::CommandReply(_) | Event::Shutdown)) => return Ok(()),
            Some(Err(e)) => return Err(e),
            _ => {}
        }
    }
}
