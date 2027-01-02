//! Audio and subtitle tracks: the menus, and choices remembered per show.

use jellyfin::{MediaSource, MediaStream, StreamKind};
use kuragari_core::tracks::{TrackChoice, audio_to_play, choice_key, choose_audio, choose_subtitle, subtitle_for_audio};
pub(super) use kuragari_core::tracks::Track as MpvTrack;

use super::*;

pub(super) fn track_count(mpv: &Mpv) -> i64 {
    mpv.get_property::<i64>("track-list/count").unwrap_or(0)
}

/// The id of the track at `i` in mpv's list.
pub(super) fn track_id(mpv: &Mpv, i: i64) -> Option<i64> {
    mpv.get_property::<i64>(&format!("track-list/{i}/id")).ok()
}

thread_local! {
    /// File and title of the subtitles that were inside the playing video
    /// before the server converted it, and whether they were its default. They
    /// count as tracks of the video.
    static FROM_INSIDE: RefCell<Vec<(String, String, bool)>> = const { RefCell::new(Vec::new()) };
    /// The audio tracks of a download that has some in files of their own, by
    /// file. The one in the video, which doesn't say what it is, has none.
    static AUDIO: RefCell<Vec<(Option<String>, MediaStream)>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn set_from_inside(start: &PlaybackStart) {
    let files = start.external_subtitles.iter().filter(|s| s.inside_video);
    FROM_INSIDE.set(files.map(|s| (s.url.clone(), s.title.clone(), s.is_default)).collect());
    let stream = |index: Option<i32>| start.audio_streams().find(|s| Some(s.index) == index).cloned();
    let own = stream(start.media_source.default_audio_stream_index).filter(|_| !start.more_audio.is_empty());
    let beside = start.more_audio.iter().filter_map(|a| Some((Some(a.url.clone()), stream(Some(a.index))?)));
    AUDIO.set(own.map(|s| (None, s)).into_iter().chain(beside).collect());
}

pub(super) fn track_list(mpv: &Mpv) -> Vec<MpvTrack> {
    let forced_files = SESSION.with(|s| s.borrow().as_ref().map(|s| s.forced_files.clone())).unwrap_or_default();
    (0..track_count(mpv))
        .filter_map(|i| {
            let p = |name: &str| {
                mpv.get_property::<String>(&format!("track-list/{i}/{name}"))
                    .ok()
                    .filter(|v| !v.is_empty())
            };
            let flag = |name: &str| mpv.get_property::<bool>(&format!("track-list/{i}/{name}")).unwrap_or(false);
            let (kind, id) = (p("type")?, track_id(mpv, i).unwrap_or(0));
            let file = p("external-filename");
            let audio = AUDIO.with_borrow(|all| all.iter().find(|(f, _)| kind == "audio" && *f == file).map(|(_, s)| s.clone()));
            let taken_out = file.filter(|_| audio.is_none()).and_then(|file| {
                FROM_INSIDE.with_borrow(|files| files.iter().find(|(f, ..)| *f == file).map(|(_, title, default)| (title.clone(), *default)))
            });
            let default = taken_out.as_ref().map_or_else(|| flag("default"), |(_, default)| *default);
            let inside = match &audio {
                Some(s) => Some(s.title.clone().unwrap_or_default()),
                None => taken_out.map(|(title, _)| title),
            };
            Some(MpvTrack {
                forced: flag("forced") || (kind == "sub" && forced_files.contains(&id)),
                kind,
                id,
                index: audio.as_ref().map(|s| s.index),
                lang: audio.and_then(|s| s.language).or_else(|| p("lang")),
                external: inside.is_none() && flag("external"),
                // mpv calls a file without a title by its file name.
                title: match inside {
                    Some(title) => Some(title).filter(|t| !t.is_empty()),
                    None => p("title"),
                },
                codec: p("codec"),
                channels: mpv.get_property::<i64>(&format!("track-list/{i}/demux-channel-count")).ok(),
                default,
                selected: flag("selected"),
            })
        })
        .collect()
}

fn with_session(change: impl FnOnce(&mut Session)) {
    SESSION.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            change(s);
        }
    });
}

/// Another audio track was picked: with "Only for other languages" the
/// subtitles go by it.
pub(super) fn subtitles_for_audio(app: &AppRef, mpv: &Mpv) {
    with_session(|s| s.audio_picked = true);
    follow_audio(app, mpv);
}

/// Shows the subtitles for the audio that was picked, if they follow it.
pub(super) fn follow_audio(app: &AppRef, mpv: &Mpv) {
    if !SESSION.with(|s| s.borrow().as_ref().is_some_and(|s| s.audio_picked)) || !subtitles_follow(app, mpv) {
        return;
    }
    let tracks = track_list(mpv);
    let heard = tracks.iter().find(|t| t.kind == "audio" && t.selected).and_then(|t| t.lang.as_deref());
    let p = library_prefs();
    match subtitle_for_audio(&tracks, &p.sub_lang, p.sub_mode, heard) {
        Some(Some(id)) => try_set(mpv, "sid", id),
        Some(None) => try_set(mpv, "sid", "no"),
        None => {}
    }
}

/// Whether the subtitles go by the audio: with "Only for other languages",
/// unless some were picked, or turned off, now or for the show before.
pub(super) fn subtitles_follow(app: &AppRef, mpv: &Mpv) -> bool {
    let picked = SESSION.with(|s| s.borrow().as_ref().is_none_or(|s| s.subtitles_picked));
    let p = library_prefs();
    p.sub_mode == 1 && !picked && !(p.remember_tracks && saved_choice(app).is_some_and(|c| c.subtitle_in(&track_list(mpv)).is_some()))
}

/// The settings as they apply to what plays.
fn library_prefs() -> Prefs {
    LIBRARY.with_borrow(|library| prefs::get().for_library(library.as_deref()))
}

/// Where the choice for what plays is saved.
fn saved_at() -> Option<String> {
    SESSION.with(|s| s.borrow().as_ref().map(|s| choice_key(&s.item)))
}

/// Saves the selected track of `kind` ("audio" / "sub") for this show.
pub(super) fn remember_choice(app: &AppRef, mpv: &Mpv, kind: &str) {
    let tracks = track_list(mpv);
    // With none there yet, nothing was picked.
    if kind == "sub" && tracks.iter().any(|t| t.kind == kind) {
        subtitle_files::picked();
        with_session(|s| s.subtitles_picked = true);
    }
    if !prefs::get().remember_tracks {
        return;
    }
    let Some(key) = saved_at() else { return };
    let mut choice = app.store.get::<TrackChoice>(&key).ok().flatten().unwrap_or_default();
    choice.note(&tracks, kind);
    if let Err(e) = app.store.set(&key, &choice) {
        log::warn!("couldn't save the track choice: {e}");
    }
}

/// Picks the remembered tracks for a newly loaded file.
pub(super) fn restore_choice(app: &AppRef, mpv: &Mpv) {
    if let Some(id) = saved_choice(app).and_then(|c| c.audio_in(&track_list(mpv))) {
        try_set(mpv, "aid", id);
    }
    restore_subtitles(app, mpv);
}

/// The tracks picked for the show or film `item` is.
pub(super) fn choice_for(app: &AppRef, item: &Item) -> Option<TrackChoice> {
    app.store.get(&choice_key(item)).ok().flatten()
}

fn saved_choice(app: &AppRef) -> Option<TrackChoice> {
    app.store.get(&saved_at()?).ok().flatten()
}

/// Picks the remembered subtitles from those there are.
pub(super) fn restore_subtitles(app: &AppRef, mpv: &Mpv) {
    let Some(choice) = saved_choice(app) else { return };
    let tracks = track_list(mpv);
    match choice.subtitle_in(&tracks) {
        Some(Some(id)) => try_set(mpv, "sid", id),
        Some(None) => try_set(mpv, "sid", "no"),
        None => {}
    }
}

/// The audio track to keep in a download that can hold only one: what was
/// last picked for the show, else the preferred languages of its library.
/// `None` leaves it to the server (the file's default track).
pub(crate) fn audio_to_keep(app: &AppRef, item: &Item, source: &MediaSource) -> Option<i32> {
    let p = prefs::get();
    let picked = if p.remember_tracks {
        choice_for(app, item).and_then(|c| c.audio)
    } else {
        None
    };
    let library = crate::item_library::known(app, item);
    let audio: Vec<&MediaStream> = source.media_streams.iter().filter(|s| s.kind == StreamKind::Audio).collect();
    choose_audio(&audio, picked.as_ref(), &p.for_library(library.as_deref()).audio_lang)
}

/// The audio file (its stream index) to play of a download that has some:
/// what was picked for the show, else the preferred languages.
pub(super) fn audio_file_to_play(app: &AppRef, start: &PlaybackStart) -> Option<i32> {
    let item = SESSION.with(|s| s.borrow().as_ref().map(|s| s.item.clone()))?;
    let p = prefs::get();
    let picked = if p.remember_tracks { choice_for(app, &item).and_then(|c| c.audio) } else { None };
    let library = crate::item_library::known(app, &item);
    audio_to_play(start, picked.as_ref(), &p.for_library(library.as_deref()).audio_lang)
}

/// Adds a download's audio files, and plays the one that is `heard`.
pub(super) fn add_audio(mpv: &Mpv, start: &PlaybackStart, heard: Option<i32>) {
    for a in &start.more_audio {
        let flag = if heard == Some(a.index) { "select" } else { "auto" };
        if let Err(e) = mpv.command("audio-add", &[&a.url, flag, &a.title, a.language.as_deref().unwrap_or("")]) {
            log::warn!("couldn't add the audio track {}: {e}", a.index);
        }
    }
}

/// The subtitle to show from those that were inside the video but come as
/// files with a converted download. `audio`: the track that plays, if not the
/// one the video comes with. mpv picks tracks when it opens the
/// video, before these are added, so its rules are followed here.
pub(super) fn subtitle_to_show(app: &AppRef, mpv: &Mpv, start: &PlaybackStart, audio: Option<i32>) -> Option<i32> {
    if !start.external_subtitles.iter().any(|s| s.inside_video) || track_list(mpv).iter().any(|t| t.kind == "sub" && t.selected) {
        return None;
    }
    let item = SESSION.with(|s| s.borrow().as_ref().map(|s| s.item.clone()))?;
    let library = crate::item_library::known(app, &item);
    let source = &start.media_source;
    let heard = source
        .media_streams
        .iter()
        .find(|s| s.kind == StreamKind::Audio && Some(s.index) == audio.or(source.default_audio_stream_index))
        .and_then(|s| s.language.as_deref());
    let p = prefs::get();
    if p.remember_tracks && saved_choice(app).is_some_and(|c| c.subtitles_off) {
        return None;
    }
    let p = p.for_library(library.as_deref());
    choose_subtitle(&start.external_subtitles, &p.sub_lang, p.sub_mode, heard)
}

/// A key: the next audio track, with a toast naming it. Never none: silence is
/// the volume's job.
pub(super) fn cycle_audio(app: &AppRef, mpv: &'static Mpv) {
    let Some(w) = app.ui.upgrade() else { return };
    if stream_audio::pick_next(app, &w, mpv) {
        return;
    }
    let tracks = track_list(mpv);
    let next = next_audio(&tracks);
    if let Some(track) = next.filter(|t| !t.selected) {
        try_set(mpv, "aid", track.id);
        subtitles_for_audio(app, mpv);
        rebuffer::reloading(mpv);
        refresh_tracks(&w, mpv);
        remember_choice(app, mpv, "audio");
    }
    show_hud(&w, &format!("Audio: {}", next.map_or_else(|| "None".into(), describe_track)));
}

/// The one after the playing audio track, or the first after the last.
pub(super) fn next_audio(tracks: &[MpvTrack]) -> Option<&MpvTrack> {
    let audio = || tracks.iter().filter(|t| t.kind == "audio");
    audio().skip_while(|t| !t.selected).nth(1).or_else(|| audio().next())
}

/// S key: the next subtitle track or none, with a toast naming it.
pub(super) fn cycle_subtitle(app: &AppRef, mpv: &'static Mpv) {
    let Some(w) = app.ui.upgrade() else { return };
    try_command(mpv, "cycle", &["sid"]);
    refresh_tracks(&w, mpv);
    remember_choice(app, mpv, "sub");
    let tracks = track_list(mpv);
    let label = tracks.iter().find(|t| t.kind == "sub" && t.selected).map_or_else(|| "Off".into(), describe_track);
    show_hud(&w, &format!("Subtitles: {label}"));
}

/// Shows `text` in the player's top HUD.
pub(super) fn show_hud(w: &AppWindow, text: &str) {
    put_hud(w, text, false);
}

/// Shows `text` above the seek bar, where the jumps are told.
pub(crate) fn show_hud_low(w: &AppWindow, text: &str) {
    put_hud(w, text, true);
}

fn put_hud(w: &AppWindow, text: &str, low: bool) {
    let st = w.global::<AppState>();
    st.set_player_hud(text.into());
    st.set_player_hud_low(low);
    st.set_player_hud_seq(st.get_player_hud_seq().wrapping_add(1));
}

/// A track in one line: its label, and "Forced" where that needs saying.
pub(super) fn describe_track(t: &MpvTrack) -> String {
    let (label, forced) = menu_label(t);
    if forced { format!("{label} · Forced") } else { label }
}

/// A track's label in the menu, and whether the row gets the "Forced" badge:
/// not when the track's own title says it already.
pub(super) fn menu_label(t: &MpvTrack) -> (String, bool) {
    let mut title = t.title.as_deref();
    // The badge replaces a title that says nothing else ("English (Forced)").
    if t.forced && title.is_some_and(|title| only_says_forced(title, t.lang.as_deref())) {
        title = None;
    }
    let label = track_label(
        t.lang.as_deref(),
        title,
        t.codec.as_deref(),
        if t.kind == "audio" { t.channels } else { None },
        t.external,
        t.id,
    );
    let forced = t.forced && !words(&label).any(|w| w == "forced");
    (label, forced)
}

fn words(text: &str) -> impl Iterator<Item = String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase)
}

/// Whether `title` is no more than "Forced", with or without the language.
fn only_says_forced(title: &str, lang: Option<&str>) -> bool {
    let lang = lang.map(|l| language_name(l).to_lowercase());
    words(title).any(|w| w == "forced") && words(title).all(|w| w == "forced" || Some(&w) == lang.as_ref())
}

/// The server's index of the audio track playing. mpv lists those inside the
/// video in the same order; `None` when it has others, as in a conversion.
pub(super) fn playing_audio(tracks: &[MpvTrack], streams: &[MediaStream]) -> Option<i32> {
    if let Some(index) = tracks.iter().find(|t| t.kind == "audio" && t.selected).and_then(|t| t.index) {
        return Some(index);
    }
    let here: Vec<_> = tracks.iter().filter(|t| t.kind == "audio" && !t.external).collect();
    let there: Vec<_> = streams.iter().filter(|s| s.kind == StreamKind::Audio && !s.is_external).collect();
    let at = here.iter().position(|t| t.selected).filter(|_| here.len() == there.len())?;
    Some(there[at].index)
}

pub(super) fn refresh_tracks(w: &AppWindow, mpv: &Mpv) {
    let tracks = track_list(mpv);
    SESSION.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.audio = playing_audio(&tracks, &s.start.media_source.media_streams);
        }
    });
    let mut audio = Vec::new();
    let mut subs = Vec::new();
    let mut any_sub_selected = false;
    for t in tracks {
        let (label, forced) = menu_label(&t);
        let track = Track {
            id: t.id as i32,
            label: label.into(),
            forced,
            selected: t.selected,
        };
        match t.kind.as_str() {
            "audio" => audio.push(track),
            "sub" => {
                any_sub_selected |= t.selected;
                subs.push(track);
            }
            _ => {}
        }
    }
    if !subs.is_empty() {
        subs.insert(
            0,
            Track {
                id: -1,
                label: "Off".into(),
                forced: false,
                selected: !any_sub_selected,
            },
        );
    }
    let converted = stream_audio::menu();
    if !converted.is_empty() {
        audio = converted;
    }
    let st = w.global::<AppState>();
    st.set_track_summary(track_summary(&audio, &subs).into());
    st.set_audio_tracks(model(audio));
    st.set_subtitle_tracks(model(subs));
}

/// The playing tracks in short, for the audio and subtitles tooltip:
/// "Japanese · English subtitles", "English · Subtitles off".
pub(super) fn track_summary(audio: &[Track], subs: &[Track]) -> String {
    let first = |t: &Track| t.label.split(" · ").next().unwrap_or_default().to_string();
    let a = audio.iter().find(|t| t.selected).map(first);
    let s = if subs.is_empty() {
        None
    } else {
        Some(match subs.iter().find(|t| t.selected && t.id >= 0) {
            Some(t) => format!("{} subtitles", first(t)),
            None => "Subtitles off".to_string(),
        })
    };
    match (a, s) {
        (Some(a), Some(s)) => format!("{a} · {s}"),
        (Some(a), None) => a,
        (None, Some(s)) => s,
        (None, None) => String::new(),
    }
}

/// "English · AC3 5.1", "Japanese · Commentary · AAC 2.0", "Track 3".
pub(super) fn track_label(
    lang: Option<&str>,
    title: Option<&str>,
    codec: Option<&str>,
    channels: Option<i64>,
    external: bool,
    id: i64,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(l) = lang.filter(|l| !l.is_empty()) {
        parts.push(language_name(l));
    }
    if let Some(t) = title.filter(|t| !t.is_empty() && !(external && t.ends_with("External"))) {
        // Skip titles that only repeat the language.
        if !parts.iter().any(|p| p.eq_ignore_ascii_case(t)) {
            parts.push(t.to_string());
        }
    }
    let mut tech = codec
        .filter(|c| !c.is_empty())
        .map(|c| match c {
            "subrip" => "SRT".to_string(),
            "hdmv_pgs_subtitle" => "PGS".to_string(),
            "eac3" => "E-AC3".to_string(),
            other => other.to_uppercase(),
        })
        .unwrap_or_default();
    if let Some(ch) = channels {
        let layout = match ch {
            1 => "Mono".to_string(),
            2 => "2.0".to_string(),
            6 => "5.1".to_string(),
            8 => "7.1".to_string(),
            n => format!("{n} ch"),
        };
        tech = if tech.is_empty() { layout } else { format!("{tech} {layout}") };
    }
    if !tech.is_empty() {
        parts.push(tech);
    }
    if external {
        parts.push("External".into());
    }
    if parts.is_empty() {
        format!("Track {id}")
    } else {
        parts.join(" · ")
    }
}

/// A track's language in words: "eng", or a tag such as "pt-BR".
pub(super) fn language_name(code: &str) -> String {
    let lower = code.trim().to_ascii_lowercase();
    if lower == "und" {
        return "Unknown".into();
    }
    let mut parts = lower.split(['-', '_']).filter(|p| !p.is_empty());
    let Some(name) = parts.next().and_then(prefs::lang_name) else { return code.trim().to_uppercase() };
    let rest: Vec<_> = parts.collect();
    // "zh-Hant-TW": the first part with a name says enough.
    match rest.iter().find_map(|p| region_name(p)) {
        Some(region) => format!("{name} ({region})"),
        None if rest.is_empty() => name.to_string(),
        None => format!("{name} ({})", rest.join("-").to_uppercase()),
    }
}

/// The region or script part of a language tag, in words.
fn region_name(part: &str) -> Option<&'static str> {
    Some(match part {
        "br" => "Brazil",
        "pt" => "Portugal",
        "es" => "Spain",
        "mx" => "Mexico",
        "419" => "Latin America",
        "us" => "US",
        "gb" | "uk" => "UK",
        "ca" => "Canada",
        "fr" => "France",
        "cn" | "hans" => "Simplified",
        "tw" | "hant" => "Traditional",
        "hk" => "Hong Kong",
        _ => return None,
    })
}
