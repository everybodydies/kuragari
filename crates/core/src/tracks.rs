//! Audio and subtitle tracks: telling them apart, finding one again in the
//! next episode, and picking one by language.

use jellyfin::{ExternalSubtitle, Item, MediaStream, PlayMethod, PlaybackStart};
use serde::{Deserialize, Serialize};

use crate::language::{all_codes, same_language};

/// Where the choice for a show or film is saved: `tracks.<id>`.
const KEY_PREFIX: &str = "tracks.";

/// Choices are kept per show (episodes) or per film.
pub fn choice_key(item: &Item) -> String {
    let id = item.series_id.as_deref().filter(|id| !id.is_empty()).unwrap_or(&item.id);
    format!("{KEY_PREFIX}{id}")
}

/// A track as mpv lists it.
#[derive(Debug, Clone, Default)]
pub struct Track {
    pub id: i64,
    /// The server's number, where the file alone doesn't tell.
    pub index: Option<i32>,
    pub kind: String,
    pub lang: Option<String>,
    pub title: Option<String>,
    pub codec: Option<String>,
    pub channels: Option<i64>,
    pub external: bool,
    pub forced: bool,
    /// The file marks it as the one to play. Only subtitles need it.
    pub default: bool,
    pub selected: bool,
}

/// Identifies a track in the same file and across episodes. Language and title
/// come first; the rest tells apart tracks that have those in common.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackKey {
    pub lang: Option<String>,
    pub title: Option<String>,
    /// `None` here and below: saved before the app kept it.
    pub forced: Option<bool>,
    pub external: Option<bool>,
    /// Its place among the tracks that share all of the above.
    pub nth: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackChoice {
    pub audio: Option<TrackKey>,
    pub subtitle: Option<TrackKey>,
    /// Turned off by hand. Its own field because a `null` subtitle also means
    /// that none was picked.
    pub subtitles_off: bool,
}

/// An audio track as the server lists it, by its number there.
impl From<&MediaStream> for Track {
    fn from(s: &MediaStream) -> Self {
        Track {
            id: s.index.into(),
            index: Some(s.index),
            kind: "audio".into(),
            lang: s.language.clone(),
            title: s.title.clone(),
            codec: s.codec.clone(),
            channels: s.channels.map(Into::into),
            ..Track::default()
        }
    }
}

impl TrackChoice {
    /// Notes the selected track of `kind` ("audio" / "sub").
    pub fn note(&mut self, tracks: &[Track], kind: &str) {
        // Nothing to pick from (none in this file, or still loading) says
        // nothing about what is wanted.
        if !tracks.iter().any(|t| t.kind == kind) {
            return;
        }
        let selected = tracks.iter().find(|t| t.kind == kind && t.selected).map(|t| key_of(tracks, t));
        if kind == "audio" {
            self.audio = selected;
        } else {
            self.subtitles_off = selected.is_none();
            self.subtitle = selected;
        }
    }

    /// Notes the audio track `index` (the server's number) out of `streams`.
    pub fn note_stream(&mut self, streams: &[&MediaStream], index: i32) {
        let tracks: Vec<Track> =
            streams.iter().map(|s| Track { selected: s.index == index, ..Track::from(*s) }).collect();
        self.note(&tracks, "audio");
    }

    /// The audio track in `tracks` that was picked.
    pub fn audio_in(&self, tracks: &[Track]) -> Option<i64> {
        find_track(tracks, "audio", self.audio.as_ref()?).map(|t| t.id)
    }

    /// `langs` ("ja,jpn"), the preferred ones, with the language of the picked
    /// audio before them. mpv chooses by it as it opens a video, and which
    /// subtitles belong to it depends on what is heard. `None`: as they are.
    pub fn audio_languages(&self, langs: &str) -> Option<String> {
        let picked = all_codes(self.audio.as_ref()?.lang.as_deref()?);
        let all = [picked.as_str(), langs];
        Some(all.into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join(","))
    }

    /// The subtitles in `tracks` that were picked, `Some(None)` when they
    /// were turned off, `None` when there is nothing to change.
    pub fn subtitle_in(&self, tracks: &[Track]) -> Option<Option<i64>> {
        if self.subtitles_off {
            return Some(None);
        }
        find_track(tracks, "sub", self.subtitle.as_ref()?).map(|t| Some(t.id))
    }
}

/// A subtitle file's title is made up by Jellyfin, so it doesn't count.
fn own_title(t: &Track) -> Option<&str> {
    t.title.as_deref().filter(|_| !t.external)
}

/// How Jellyfin calls the formats of subtitles in the names it makes up.
const FORMATS: [&str; 15] = [
    "SUBRIP", "SRT", "ASS", "SSA", "WEBVTT", "VTT", "TTML", "SMI", "SUB", "MOV_TEXT", "PGSSUB", "HDMV_PGS_SUBTITLE", "DVDSUB", "DVD_SUBTITLE",
    "DVBSUB",
];

/// The names of a video's subtitles without their format: "German" instead of
/// "German - SUBRIP", unless two would look the same then.
pub fn subtitle_names(names: &[String]) -> Vec<String> {
    let short = |name: &String| {
        let mut parts = name.split(" - ");
        let first = parts.next().unwrap_or_default();
        let rest = parts.filter(|p| !FORMATS.iter().any(|f| f.eq_ignore_ascii_case(p)));
        std::iter::once(first).chain(rest).collect::<Vec<_>>().join(" - ")
    };
    let all: Vec<String> = names.iter().map(short).collect();
    names.iter().zip(&all).map(|(name, s)| if all.iter().filter(|o| *o == s).count() > 1 { name } else { s }.clone()).collect()
}

pub fn key_of(tracks: &[Track], t: &Track) -> TrackKey {
    let alike = |o: &&Track| {
        o.kind == t.kind
            && o.lang == t.lang
            && own_title(o) == own_title(t)
            && o.forced == t.forced
            && o.external == t.external
    };
    TrackKey {
        lang: t.lang.clone(),
        title: own_title(t).map(Into::into),
        forced: Some(t.forced),
        external: Some(t.external),
        nth: tracks.iter().filter(alike).position(|o| o.id == t.id),
    }
}

/// Best match for `want`: same language and title, else same language. Among
/// several, the one that is forced (or not) as `want` was; no title on either
/// side doesn't outweigh that. Then the one with the same code for the language
/// (a Matroska file can say "ja" where Jellyfin says "jpn"), the one from a file
/// or not, and the one in the same place.
pub fn find_track<'a>(tracks: &'a [Track], kind: &str, want: &TrackKey) -> Option<&'a Track> {
    let differs = |want: Option<bool>, is: bool| want.is_some_and(|w| w != is);
    tracks
        .iter()
        .filter(|t| t.kind == kind)
        .filter(|t| match (&t.lang, &want.lang) {
            (Some(is), Some(want)) => same_language(is, want),
            (None, None) => own_title(t) == want.title.as_deref(),
            _ => false,
        })
        .min_by_key(|t| {
            let same_title = own_title(t) == want.title.as_deref();
            (
                !(same_title && want.title.is_some()),
                differs(want.forced, t.forced),
                !same_title,
                t.lang != want.lang,
                differs(want.external, t.external),
                want.nth.is_some() && key_of(tracks, t).nth != want.nth,
            )
        })
}

/// The audio to play from `audio`: what was `picked` for the show, else the
/// first of the preferred `langs` ("ja,jpn,en"). `None`: the file's own.
pub fn choose_audio(audio: &[&MediaStream], picked: Option<&TrackKey>, langs: &str) -> Option<i32> {
    let tracks: Vec<Track> = audio.iter().map(|s| Track::from(*s)).collect();
    if let Some(track) = picked.and_then(|want| find_track(&tracks, "audio", want)) {
        return track.index;
    }
    let speaks = |s: &MediaStream, lang: &str| s.language.as_deref().is_some_and(|l| same_language(l, lang));
    langs.split(',').map(str::trim).filter(|l| !l.is_empty()).find_map(|lang| {
        let same = || audio.iter().filter(|s| speaks(s, lang));
        same().find(|s| s.is_default).or_else(|| same().next()).map(|s| s.index)
    })
}

/// The audio tracks to choose from in a video the server converts. That has
/// only one of them, so another means asking for the video again. Empty for any
/// other video, and with nothing to choose.
pub fn audio_to_ask_for(start: &PlaybackStart) -> Vec<&MediaStream> {
    if start.play_method != PlayMethod::Transcode {
        return Vec::new();
    }
    let all: Vec<_> = start.audio_streams().filter(|s| !s.is_external).collect();
    if all.len() > 1 { all } else { Vec::new() }
}

/// The tracks that `langs` asks for beside the one that is `kept` (`None`: the
/// video's first): one for each language that one doesn't speak.
pub fn more_audio(audio: &[&MediaStream], kept: Option<i32>, langs: &str) -> Vec<i32> {
    let kept = audio.iter().find(|s| Some(s.index) == kept).or(audio.first());
    let mut have: Vec<&MediaStream> = kept.into_iter().copied().collect();
    for lang in langs.split(',').map(str::trim).filter(|l| !l.is_empty()) {
        if have.iter().any(|s| s.language.as_deref().is_some_and(|l| same_language(l, lang))) {
            continue;
        }
        let found = choose_audio(audio, None, lang);
        have.extend(audio.iter().find(|s| Some(s.index) == found));
    }
    have.iter().skip(1).map(|s| s.index).collect()
}

/// The track (the server's number) to play of a download with audio files
/// beside it. The player picks when it opens the video, before those are
/// added, so its rules are followed here. `None`: there are none, or what
/// plays may stay.
pub fn audio_to_play(start: &PlaybackStart, picked: Option<&TrackKey>, langs: &str) -> Option<i32> {
    if start.more_audio.is_empty() {
        return None;
    }
    let own = start.media_source.default_audio_stream_index;
    let here = |s: &&MediaStream| Some(s.index) == own || start.more_audio.iter().any(|a| a.index == s.index);
    choose_audio(&start.audio_streams().filter(here).collect::<Vec<_>>(), picked, langs)
}

/// The subtitle to show from those that were inside the video but come as
/// files. Files next to the video are left for the user to turn on. `langs`:
/// the preferred ones, `mode`: as in [`subtitles::languages`], `heard`: the
/// language of the audio.
///
/// [`subtitles::languages`]: crate::subtitles::languages
pub fn choose_subtitle(subs: &[ExternalSubtitle], langs: &str, mode: u8, heard: Option<&str>) -> Option<i32> {
    let inside = subs.iter().filter(|s| s.inside_video);
    let inside = inside.map(|s| Subtitle { of: s.index, lang: s.language.as_deref(), forced: s.is_forced, default: s.is_default });
    choose(&inside.collect::<Vec<_>>(), langs, mode, heard)
}

/// The subtitles for another audio track that was picked while the video
/// plays, `Some(None)` for off. `None`: they stay as they are, as only those
/// for audio in another language (`mode` 1) depend on it, or there are none.
/// Not to be asked once someone picked subtitles or turned them off. The rest
/// as in [`choose_subtitle`].
pub fn subtitle_for_audio(tracks: &[Track], langs: &str, mode: u8, heard: Option<&str>) -> Option<Option<i64>> {
    let inside = tracks.iter().filter(|t| t.kind == "sub" && !t.external);
    let inside: Vec<_> = inside.map(|t| Subtitle { of: t.id, lang: t.lang.as_deref(), forced: t.forced, default: t.default }).collect();
    (mode == 1 && !inside.is_empty()).then(|| choose(&inside, langs, mode, heard))
}

struct Subtitle<'a, T> {
    of: T,
    lang: Option<&'a str>,
    forced: bool,
    default: bool,
}

/// By the rules mpv follows when it opens a video.
fn choose<T: Copy>(inside: &[Subtitle<T>], langs: &str, mode: u8, heard: Option<&str>) -> Option<T> {
    // Off.
    if mode == 2 {
        return None;
    }
    let langs: Vec<&str> = langs.split(',').map(str::trim).filter(|l| !l.is_empty()).collect();
    let speaks = |s: &Subtitle<T>, lang: &str| s.lang.is_some_and(|l| same_language(l, lang));
    // "Only when the audio is in another language": just the forced ones
    // (signs) otherwise.
    let understood = mode == 1 && heard.is_some_and(|h| langs.iter().any(|l| same_language(h, l)));
    let by_language = langs.iter().find_map(|lang| {
        let same = || inside.iter().filter(|s| speaks(s, lang) && s.forced == understood);
        same()
            .find(|s| s.default)
            .or_else(|| same().next())
            // Only a forced one in this language is better than none.
            .or_else(|| inside.iter().find(|s| speaks(s, lang) && s.forced))
    });
    if understood {
        return by_language.map(|s| s.of);
    }
    by_language
        .or_else(|| inside.iter().find(|s| s.default))
        .or_else(|| inside.first().filter(|_| mode == 0))
        .map(|s| s.of)
}

#[cfg(test)]
mod tests {
    use jellyfin::StreamKind;

    use super::*;

    #[test]
    fn subtitles_say_their_format_only_when_two_look_the_same() {
        let names = |all: &[&str]| subtitle_names(&all.iter().map(ToString::to_string).collect::<Vec<_>>());
        assert_eq!(names(&["German - SUBRIP", "English - Default - PGSSUB", "SRT", ""]), ["German", "English - Default", "SRT", ""]);
        assert_eq!(names(&["German - SUBRIP", "German - ASS", "English - ASS"]), ["German - SUBRIP", "German - ASS", "English"]);
        assert_eq!(names(&["German - SUBRIP - External"]), ["German - External"]);
    }

    #[test]
    fn remembered_tracks_match_by_language_then_title() {
        let t = |id, lang: &str, title: Option<&str>| Track {
            id,
            kind: "sub".into(),
            lang: Some(lang.into()),
            title: title.map(Into::into),
            ..Track::default()
        };
        let tracks = [t(1, "eng", Some("Signs & Songs")), t(2, "eng", Some("Full")), t(3, "jpn", None)];
        let want = TrackKey { lang: Some("eng".into()), title: Some("Full".into()), ..TrackKey::default() };
        assert_eq!(find_track(&tracks, "sub", &want).map(|t| t.id), Some(2));
        let want = TrackKey { lang: Some("eng".into()), title: Some("Dialogue".into()), ..TrackKey::default() };
        assert_eq!(find_track(&tracks, "sub", &want).map(|t| t.id), Some(1));
        // Another code for the same language.
        let want = TrackKey { lang: Some("en".into()), title: Some("Dialogue".into()), ..TrackKey::default() };
        assert_eq!(find_track(&tracks, "sub", &want).map(|t| t.id), Some(1));
        let want = TrackKey { lang: Some("ger".into()), ..TrackKey::default() };
        assert_eq!(find_track(&tracks, "sub", &want).map(|t| t.id), None);
    }

    #[test]
    fn a_picked_track_is_found_again_in_the_same_file() {
        let t = |id, kind: &str, lang: Option<&str>, title: Option<&str>, forced, external| Track {
            id,
            kind: kind.into(),
            lang: lang.map(Into::into),
            title: title.map(Into::into),
            forced,
            external,
            ..Track::default()
        };
        let tracks = [
            t(1, "audio", Some("eng"), None, false, false),
            t(2, "audio", Some("eng"), None, false, false),
            t(3, "audio", None, None, false, false),
            t(4, "audio", None, None, false, false),
            t(1, "sub", Some("eng"), None, true, false),
            t(2, "sub", Some("eng"), None, false, false),
            t(3, "sub", Some("eng"), Some("SDH"), false, false),
            t(4, "sub", Some("eng"), Some("English - SUBRIP - External"), false, true),
            t(5, "sub", Some("eng"), Some("English - Forced - SUBRIP - External"), true, true),
            t(6, "sub", Some("eng"), Some("English - ASS - External"), false, true),
        ];
        for t in &tracks {
            // Through the store, as when the episode is started again.
            let saved = serde_json::to_string(&key_of(&tracks, t)).unwrap();
            let want: TrackKey = serde_json::from_str(&saved).unwrap();
            assert_eq!(find_track(&tracks, &t.kind, &want).map(|f| f.id), Some(t.id), "{} {}", t.kind, t.id);
        }
        // An episode with its tracks in another order: still the full subtitles.
        let next = [t(1, "sub", Some("eng"), None, false, false), t(2, "sub", Some("eng"), None, true, false)];
        assert_eq!(find_track(&next, "sub", &key_of(&tracks, &tracks[5])).map(|f| f.id), Some(1));
        // Or with a title for the full ones only: no title isn't a match for the
        // forced ones.
        let next = [t(1, "sub", Some("eng"), None, true, false), t(2, "sub", Some("eng"), Some("Dialogue"), false, false)];
        assert_eq!(find_track(&next, "sub", &key_of(&tracks, &tracks[5])).map(|f| f.id), Some(2));
        assert_eq!(find_track(&next, "sub", &key_of(&tracks, &tracks[7])).map(|f| f.id), Some(2));
    }

    #[test]
    fn a_converted_videos_other_audio_can_be_asked_for() {
        let stream = |index, lang: &str| MediaStream { index, kind: StreamKind::Audio, language: Some(lang.into()), ..MediaStream::default() };
        let start = |play_method, media_streams| PlaybackStart {
            item_id: String::new(),
            stream_url: String::new(),
            play_session_id: String::new(),
            media_source_id: String::new(),
            play_method,
            media_source: jellyfin::MediaSource { media_streams, ..Default::default() },
            external_subtitles: Vec::new(),
            more_audio: Vec::new(),
        };
        let both = || vec![stream(1, "jpn"), stream(2, "eng")];
        let converted = start(PlayMethod::Transcode, both());
        let streams = audio_to_ask_for(&converted);
        assert_eq!(streams.iter().map(|s| s.index).collect::<Vec<_>>(), [1, 2]);
        assert!(audio_to_ask_for(&start(PlayMethod::DirectPlay, both())).is_empty(), "it has both");
        assert!(audio_to_ask_for(&start(PlayMethod::Transcode, vec![stream(1, "jpn")])).is_empty());
        // The next episode comes with it as well.
        let mut choice = TrackChoice::default();
        choice.note_stream(&streams, 2);
        assert_eq!(choose_audio(&streams, choice.audio.as_ref(), "ja"), Some(2));
        // Also where language and title don't tell the tracks apart, or there
        // are none, as a video that plays as it is has it.
        let unknown = |index| MediaStream { index, kind: StreamKind::Audio, ..MediaStream::default() };
        let all = [stream(1, "eng"), stream(2, "eng"), unknown(3), unknown(4)];
        let streams: Vec<_> = all.iter().collect();
        for index in 1..=4 {
            choice.note_stream(&streams, index);
            assert_eq!(choose_audio(&streams, choice.audio.as_ref(), "en"), Some(index));
        }
    }

    #[test]
    fn the_picked_audio_goes_before_the_preferred_languages() {
        let picked = |lang: Option<&str>| {
            let audio = Some(TrackKey { lang: lang.map(Into::into), ..TrackKey::default() });
            TrackChoice { audio, ..TrackChoice::default() }
        };
        assert_eq!(picked(Some("eng")).audio_languages("ja,jpn").as_deref(), Some("en,eng,ja,jpn"));
        assert_eq!(picked(Some("eng")).audio_languages("").as_deref(), Some("en,eng"));
        // Nobody knows what it speaks, or none was picked.
        assert_eq!(picked(None).audio_languages("ja"), None);
        assert_eq!(TrackChoice::default().audio_languages("ja"), None);
    }

    #[test]
    fn subtitles_turned_off_stay_off() {
        let sub = |selected| [Track { id: 1, kind: "sub".into(), lang: Some("eng".into()), selected, ..Track::default() }];
        let saved = |c: &TrackChoice| -> TrackChoice { serde_json::from_str(&serde_json::to_string(c).unwrap()).unwrap() };
        let mut choice = TrackChoice::default();
        choice.note(&sub(false), "audio");
        assert!(!saved(&choice).subtitles_off, "only the audio was picked");
        choice.note(&sub(false), "sub");
        assert!(saved(&choice).subtitles_off);
        choice.note(&sub(true), "sub");
        assert!(!saved(&choice).subtitles_off && saved(&choice).subtitle.is_some());
        // S in an episode without subtitles, or before they have loaded.
        choice.note(&[], "sub");
        assert!(!saved(&choice).subtitles_off && saved(&choice).subtitle.is_some());
        // Saved by an older version, which wrote the same for "off" and "not picked".
        let old: TrackChoice = serde_json::from_str(r#"{"audio":{"lang":"jpn","title":null},"subtitle":null}"#).unwrap();
        assert!(!old.subtitles_off && old.audio.is_some_and(|a| a.lang.as_deref() == Some("jpn")));
    }

    #[test]
    fn a_smaller_download_keeps_the_audio_you_would_hear() {
        let t = |index, lang: &str, title: Option<&str>, is_default| MediaStream {
            index,
            kind: StreamKind::Audio,
            language: Some(lang.into()),
            title: title.map(Into::into),
            is_default,
            ..Default::default()
        };
        let (en, commentary, ja) = (t(1, "eng", None, true), t(2, "eng", Some("Commentary"), false), t(3, "jpn", None, false));
        let audio = [&en, &commentary, &ja];
        let key = |lang: &str, title: Option<&str>| TrackKey { lang: Some(lang.into()), title: title.map(Into::into), ..TrackKey::default() };
        assert_eq!(choose_audio(&audio, None, ""), None);
        assert_eq!(choose_audio(&audio, None, "ja,eng"), Some(3));
        assert_eq!(choose_audio(&audio, None, "fre, en"), Some(1));
        assert_eq!(choose_audio(&audio, None, "fre"), None);
        // What was picked for the show comes first.
        assert_eq!(choose_audio(&audio, Some(&key("eng", Some("Commentary"))), "jpn"), Some(2));
        assert_eq!(choose_audio(&audio, Some(&key("ger", None)), "jpn"), Some(3));
    }

    #[test]
    fn a_smaller_download_gets_one_track_for_each_other_language() {
        let t = |index, lang: &str, is_default| MediaStream {
            index,
            kind: StreamKind::Audio,
            language: Some(lang.into()).filter(|l: &String| !l.is_empty()),
            is_default,
            ..Default::default()
        };
        let all = [t(1, "eng", false), t(2, "jpn", false), t(3, "jpn", true), t(4, "ger", false), t(5, "", false)];
        let audio: Vec<_> = all.iter().collect();
        assert_eq!(more_audio(&audio, Some(1), "ja,en,fre,de"), [3, 4]);
        // By either code, and once.
        assert_eq!(more_audio(&audio, Some(4), "eng,en,de"), [1]);
        assert!(more_audio(&audio, None, "en").is_empty(), "the server keeps the first");
        assert_eq!(more_audio(&audio, Some(5), "en"), [1], "nobody knows what it speaks");
        assert!(more_audio(&audio, Some(1), "").is_empty() && more_audio(&[], None, "en").is_empty());
    }

    #[test]
    fn subtitles_of_a_smaller_download_show_like_those_inside_a_video() {
        let s = |index, lang: &str, is_default, is_forced| ExternalSubtitle {
            index,
            url: String::new(),
            codec: None,
            language: Some(lang.into()),
            title: String::new(),
            is_default,
            is_forced,
            inside_video: true,
        };
        let (mut mode, mut langs) = (0, "ja,eng");
        let subs = [s(3, "eng", true, false), s(4, "jpn", false, true), s(5, "jpn", false, false)];
        assert_eq!(choose_subtitle(&subs, langs, mode, Some("jpn")), Some(5));
        // Hidden while the audio is in a preferred language, but for the signs.
        mode = 1;
        assert_eq!(choose_subtitle(&subs, langs, mode, Some("ja")), Some(4));
        assert_eq!(choose_subtitle(&subs[..1], langs, mode, Some("eng")), None);
        assert_eq!(choose_subtitle(&subs, langs, mode, Some("fre")), Some(5));
        // No language matches: the default one, or any when always shown.
        langs = "fre";
        assert_eq!(choose_subtitle(&subs, langs, mode, None), Some(3));
        assert_eq!(choose_subtitle(&subs[1..], langs, mode, None), None);
        mode = 0;
        assert_eq!(choose_subtitle(&subs[1..], langs, mode, None), Some(4));
        mode = 2;
        assert_eq!(choose_subtitle(&subs, langs, mode, None), None);
        mode = 0;
        // Files next to the video are left for the user to turn on.
        let beside = ExternalSubtitle { inside_video: false, ..subs[0].clone() };
        assert_eq!(choose_subtitle(&[beside], langs, mode, None), None);
    }

    #[test]
    fn subtitles_follow_the_audio_only_for_other_languages() {
        let t = |id, lang: &str, forced, default| Track { id, kind: "sub".into(), lang: Some(lang.into()), forced, default, ..Track::default() };
        let tracks = [t(1, "eng", false, false), t(2, "ger", false, false), t(3, "deu", false, true), t(4, "ger", true, false)];
        let langs = "de,deu,ger";
        assert_eq!(subtitle_for_audio(&tracks, langs, 1, Some("jpn")), Some(Some(3)));
        assert_eq!(subtitle_for_audio(&tracks, langs, 1, Some("ger")), Some(Some(4)), "only the signs");
        assert_eq!(subtitle_for_audio(&tracks[..3], langs, 1, Some("ger")), Some(None));
        assert_eq!(subtitle_for_audio(&tracks, langs, 0, Some("ger")), None, "always on");
        assert_eq!(subtitle_for_audio(&tracks, langs, 2, Some("jpn")), None, "never on");
        let beside = [Track { external: true, ..t(5, "ger", false, false) }];
        assert_eq!(subtitle_for_audio(&beside, langs, 1, Some("jpn")), None, "a file next to the video");
    }
}
