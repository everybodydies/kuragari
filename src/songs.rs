//! Songs (`ui/songs-sheet.slint`): the openings and endings of an anime, from
//! its page and from the player. Which there are and their words are in
//! [`kuragari_core::songs`], which both apps share.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use std::time::Duration;

use jellyfin::{Item, ItemKind, MediaSegment, SegmentKind};
use kuragari_core::songs::{self, Beside, Of, Section, Song, SongCard};
use slint::{ComponentHandle, Model, SharedString};

use crate::app::{AppRef, model};
use crate::library::THIS_DEVICE;
use crate::{AppState, AppWindow, SongPart, SongRow, prefs};

/// Whose songs the sheet shows, with what it is called.
static SHEET: Mutex<Option<(Of, String)>> = Mutex::new(None);
/// Goes up when the sheet opens, closes or asks again.
static SHEET_GEN: AtomicU64 = AtomicU64::new(0);
/// Goes up with each video that plays.
static PLAYING_GEN: AtomicU64 = AtomicU64::new(0);

/// The song in the player.
#[derive(Default)]
struct Playing {
    card: SongCard,
    /// What plays, once it is known to be anime, until AnimeThemes is asked.
    to_ask: Option<Item>,
}

thread_local! {
    static PLAYING: RefCell<Playing> = RefCell::default();
}

fn sheet() -> MutexGuard<'static, Option<(Of, String)>> {
    SHEET.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    {
        let app = app.clone();
        st.on_songs_of_title(move || {
            if let Some(w) = app.ui.upgrade()
                && let Some((of, name)) = title(&w)
            {
                open(&app, &w, of, name);
            }
        });
    }
    {
        let app = app.clone();
        st.on_songs_of_playing(move || {
            let Some(w) = app.ui.upgrade() else { return };
            let Some(item) = crate::player::playing_item() else { return };
            open_playing(&app, &w, item);
        });
    }
    {
        let app = app.clone();
        st.on_song_now_picked(move || {
            let Some(w) = app.ui.upgrade() else { return };
            let song = PLAYING.with(|p| p.borrow().card.last().cloned());
            let st = w.global::<AppState>();
            match song.filter(|_| prefs::get().show_songs) {
                Some(song) => {
                    look_for(&app, prefs::get().song_pick, &song);
                    crate::player::show_hud_low(&w, &format!("Looking for “{}”", song.title));
                }
                None if st.get_playing_has_songs() => st.invoke_songs_of_playing(),
                None => crate::player::show_hud_low(&w, "No song known here"),
            }
        });
    }
    {
        let app = app.clone();
        st.on_song_find(move |song, service| {
            let song = Song { spotify: song.spotify.into(), spotify_app: song.spotify_app.into(), youtube: song.youtube.into(), ..Song::default() };
            look_for(&app, u8::from(service == 1), &song);
        });
    }
    {
        let app = app.clone();
        st.on_songs_retry(move || {
            let again = sheet().clone();
            if let (Some(w), Some((of, name))) = (app.ui.upgrade(), again) {
                open(&app, &w, of, name);
            }
        });
    }
    {
        let ui = app.ui.clone();
        st.on_songs_close(move || {
            if let Some(w) = ui.upgrade() {
                close(&w);
            }
        });
    }
    st.on_is_on_anilist(|id, anilist_id| songs::entry([id.as_str(), &anilist_id]).is_some());
}

/// Searches for `song`, on Spotify in its app if that is installed. `service`:
/// as in the settings. What plays pauses.
fn look_for(app: &AppRef, service: u8, song: &Song) {
    if let Some(w) = app.ui.upgrade() {
        crate::player::pause_to_leave(&w);
    }
    if service == 1 {
        crate::open_url(app, &song.youtube);
        return;
    }
    let (app2, song) = (app.clone(), song.clone());
    app.rt.spawn_blocking(move || {
        if !open_in_spotify(&song.spotify_app) {
            crate::open_url(&app2, &song.spotify);
        }
    });
}

/// Whether Spotify's app took `address` ("spotify:search:haru"). Asked first
/// whether there is one, as the system would say otherwise that nothing opens it.
fn open_in_spotify(address: &str) -> bool {
    use std::process::Command;
    if !address.starts_with("spotify:") {
        return false;
    }
    #[cfg(target_os = "macos")]
    return Command::new("open").arg(address).output().is_ok_and(|o| o.status.success());
    #[cfg(not(target_os = "macos"))]
    {
        #[cfg(windows)]
        let installed = {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let asked = Command::new("reg").args(["query", r"HKCR\spotify"]).creation_flags(CREATE_NO_WINDOW).output();
            asked.is_ok_and(|o| o.status.success())
        };
        #[cfg(not(windows))]
        let installed = {
            let asked = Command::new("xdg-mime").args(["query", "default", "x-scheme-handler/spotify"]).output();
            asked.is_ok_and(|o| !o.stdout.trim_ascii().is_empty())
        };
        installed && open::that_detached(address).is_ok()
    }
}

/// The title of the details page, with the season that is picked.
fn title(w: &AppWindow) -> Option<(Of, String)> {
    let st = w.global::<AppState>();
    let absent = st.get_anime();
    if !absent.id.is_empty() {
        return Some((Of::Entry(songs::entry([absent.id.as_str(), &absent.anilist_id])?), st.get_details().title.into()));
    }
    let item = crate::extras::open_item()?;
    let name = item.name.clone();
    if item.kind == ItemKind::Movie {
        return Some((Of::Movie(item), name));
    }
    let picked = usize::try_from(st.get_selected_season()).ok().and_then(|i| st.get_seasons().row_data(i));
    let season = picked.map(|s| s.id.to_string()).filter(|id| !id.is_empty());
    Some((Of::Season { series: item, season }, name))
}

fn open_playing(app: &AppRef, w: &AppWindow, item: Item) {
    let name = item.series_name.clone().filter(|_| item.kind == ItemKind::Episode).unwrap_or_else(|| item.name.clone());
    open(app, w, Of::Playing(Box::new(item)), name);
}

fn open(app: &AppRef, w: &AppWindow, of: Of, name: String) {
    let generation = SHEET_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let st = w.global::<AppState>();
    st.set_songs_title(name.as_str().into());
    st.set_songs_error(SharedString::new());
    st.set_songs(model(Vec::new()));
    st.set_songs_loading(true);
    st.set_songs_open(true);
    *sheet() = Some((of.clone(), name));
    let app2 = app.clone();
    app.spawn(async move { songs::find(&app2, &of, THIS_DEVICE).await }, move |w, found| {
        if SHEET_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let st = w.global::<AppState>();
        match found {
            Ok(sections) => st.set_songs(model(rows(sections))),
            Err(why) => st.set_songs_error(why.into()),
        }
        st.set_songs_loading(false);
    });
}

/// What it shows stays while it fades out.
fn close(w: &AppWindow) {
    SHEET_GEN.fetch_add(1, Ordering::SeqCst);
    *sheet() = None;
    w.global::<AppState>().set_songs_open(false);
}

/// One list, with the heading on the first song under it.
fn rows(sections: Vec<Section>) -> Vec<SongRow> {
    let mut rows = Vec::new();
    for section in sections {
        let mut heading = section.heading;
        for song in section.songs {
            rows.push(SongRow {
                heading: std::mem::take(&mut heading).into(),
                label: song.label.into(),
                episodes: song.episodes.into(),
                title: song.title.into(),
                artist: song.artist.into(),
                copy: song.copy.into(),
                spotify: song.spotify.into(),
                spotify_app: song.spotify_app.into(),
                youtube: song.youtube.into(),
            });
        }
    }
    rows
}

/// Offers Songs on the page of `item` if it is anime.
pub fn title_shown(w: &AppWindow, item: &Item) {
    w.global::<AppState>().set_title_has_songs(crate::tracking::known_anime(item));
}

/// Offers Songs in the player if what plays is anime, which only its series says.
pub fn now_playing(app: &AppRef, w: &AppWindow, item: &Item) {
    let generation = PLAYING_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    PLAYING.with(|p| {
        let mut p = p.borrow_mut();
        p.card = std::mem::take(&mut p.card).next();
        p.card.set_songs(crate::downloads::songs_of(&item.id));
        p.to_ask = None;
    });
    if item.kind == ItemKind::Movie {
        playing_known(app, w, item, app.jf().is_some() && crate::tracking::known_anime(item));
        return;
    }
    w.global::<AppState>().set_playing_has_songs(false);
    let (Some(client), Some(series), ItemKind::Episode) = (app.jf(), item.series_id.clone(), item.kind) else {
        playing_known(app, w, item, false);
        return;
    };
    let (app2, item) = (app.clone(), item.clone());
    app.spawn(async move { client.item(&series).await }, move |w, series| {
        if PLAYING_GEN.load(Ordering::SeqCst) == generation {
            playing_known(&app2, w, &item, series.is_ok_and(|s| crate::tracking::known_anime(&s)));
        }
    });
}

/// A sheet left open while the next video starts goes on with its songs.
fn playing_known(app: &AppRef, w: &AppWindow, item: &Item, anime: bool) {
    w.global::<AppState>().set_playing_has_songs(anime);
    PLAYING.with(|p| {
        let mut p = p.borrow_mut();
        if anime && app.jf().is_some() && !p.card.songs().is_whole() {
            p.to_ask = Some(item.clone());
        }
    });
    let of_last = matches!(&*sheet(), Some((Of::Playing(last), _)) if last.id != item.id);
    if of_last && anime {
        open_playing(app, w, item.clone());
    } else if of_last {
        close(w);
    }
}

/// Asks once which songs are heard in what plays, unless they are saved with it
/// or the settings say not to.
fn ask(app: &AppRef) {
    let Some(item) = PLAYING.with(|p| p.borrow_mut().to_ask.take()) else { return };
    let generation = PLAYING_GEN.load(Ordering::SeqCst);
    let app2 = app.clone();
    app.spawn(async move { songs::heard_in_anime(&app2, &item, &songs::LastSeries::default(), THIS_DEVICE).await }, move |_, found| match found {
        Ok(found) if PLAYING_GEN.load(Ordering::SeqCst) == generation => PLAYING.with(|p| {
            let card = &mut p.borrow_mut().card;
            card.set_songs(found.or(card.songs().clone()));
        }),
        Ok(_) => {}
        Err(why) => log::debug!("song of what plays: {why}"),
    });
}

/// Shows the song of the part at `position`, or of the one just `skipped`. Runs on
/// every poll. `passed`: since the last one, without pauses.
pub fn follow(app: &AppRef, w: &AppWindow, position: f64, parts: &[MediaSegment], skipped: &[SegmentKind], beside: Beside, passed: Duration) {
    let st = w.global::<AppState>();
    let on = prefs::get().show_songs;
    if on {
        ask(app);
    }
    PLAYING.with(|p| {
        let card = &mut p.borrow_mut().card;
        let at = parts.iter().filter(|s| (s.start_secs..s.end_secs).contains(&position)).map(|s| s.kind);
        card.follow(at, skipped, beside, passed);
        let shown = card.shown().filter(|_| on);
        let name = shown.map(|s| s.song.name()).unwrap_or_default();
        if st.get_song_now() != name {
            st.set_song_now(name.into());
        }
        st.set_song_alone(shown.is_some_and(|s| s.alone));
        let copy = card.last().filter(|_| on).map_or("", |s| s.copy.as_str());
        if st.get_song_copy() != copy {
            st.set_song_copy(copy.into());
        }
        let heard: Vec<_> = card.songs().parts(parts).filter(|_| on).map(|(part, song)| SongPart { from: part.start_secs as f32, to: part.end_secs as f32, name: song.name().into() }).collect();
        if !st.get_song_parts().iter().eq(heard.iter().cloned()) {
            st.set_song_parts(model(heard));
        }
    });
}

/// The player closed.
pub fn stopped(w: &AppWindow) {
    PLAYING_GEN.fetch_add(1, Ordering::SeqCst);
    PLAYING.with(|p| *p.borrow_mut() = Playing::default());
    let st = w.global::<AppState>();
    st.set_song_now(SharedString::new());
    st.set_song_copy(SharedString::new());
    st.set_song_parts(model(Vec::new()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use kuragari_core::songs::Song;

    #[test]
    fn only_the_first_song_has_the_heading() {
        let song = |title: &str| Song { title: title.into(), ..Default::default() };
        let sections = vec![
            Section { heading: "In this episode".into(), songs: vec![song("a"), song("b")] },
            Section { heading: "Other songs".into(), songs: vec![song("c")] },
        ];
        let rows: Vec<_> = rows(sections).into_iter().map(|r| (r.heading.to_string(), r.title.to_string())).collect();
        let row = |heading: &str, title: &str| (heading.to_owned(), title.to_owned());
        assert_eq!(rows, [row("In this episode", "a"), row("", "b"), row("Other songs", "c")]);
    }
}
