//! Export and import of the settings (Settings > Advanced > Backup), as a
//! JSON file described in docs/SETTINGS-FILE.md.
//!
//! The file holds [`Prefs`] and nothing else: no sign-ins, server addresses
//! or client ids, which are kept elsewhere, and not what only fits this
//! computer. What both apps share of it is in
//! `kuragari_core::settings_file`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use kuragari_core::settings_file::{self, MAX_BYTES, Settings, from_file, left_out, plan, question, to_file};
use serde_json::{Map, Value};
use slint::ComponentHandle;
use tokio::io::AsyncReadExt;

use super::{Prefs, custom_option, custom_options_list, get, replace_all};
use crate::app::{AppRef, UNDO_WINDOW};
use crate::downloads::Cleanup;
use crate::{AppState, AppWindow, Prefs as UiPrefs, SettingsSearch};

/// What was read from a file and waits for a yes.
static WAITING: Mutex<Option<Map<String, Value>>> = Mutex::new(None);

impl Settings for Prefs {
    const THIS_DEVICE: &'static [&'static str] = &["download_dir"];

    fn in_range(self) -> Self {
        Prefs::in_range(self)
    }

    fn deletes_more(&self, before: &Self) -> bool {
        (self.delete_when_rated && !before.delete_when_rated) || (self.cleanup() != before.cleanup() && self.cleanup() != Cleanup::Keep)
    }

    fn harmless(mut self, now: &Self) -> (Self, Vec<String>) {
        let from_file = |line: &str| custom_option(line).is_none_or(|(name, value)| only_changes_playback(&name, &value));
        // Those the person added themselves stay, whatever the file has.
        let mut own: Vec<&str> = now.mpv_options.lines().filter(|line| !from_file(line)).collect();
        let mut left_out = Vec::new();
        let mut lines = Vec::new();
        for line in self.mpv_options.lines() {
            if from_file(line) {
                lines.push(line);
            } else if let Some(i) = own.iter().position(|mine| custom_option(mine) == custom_option(line)) {
                own.remove(i);
                lines.push(line);
            } else if let Some((name, _)) = custom_option(line) {
                left_out.push(name);
            }
        }
        if !left_out.is_empty() || !own.is_empty() {
            lines.extend(own);
            self.mpv_options = lines.join("\n");
        }
        (self, left_out)
    }

    fn mpv_options(&self) -> Vec<(String, String)> {
        custom_options_list(&self.mpv_options)
    }
}

/// Whether the mpv option `name=value` does nothing but change how a video
/// looks, sounds or loads. Others can start programs (`input-commands`,
/// `script`, an `af` with a plugin), write files (`log-file`, `audio-device`)
/// or send the access token elsewhere (`http-proxy`), and some values of
/// `profile` replace the outputs. A list of the harmless ones, as mpv gets new
/// options with every version.
fn only_changes_playback(name: &str, value: &str) -> bool {
    // The profiles that come with mpv for speed and quality.
    const PROFILES: [&str; 5] = ["fast", "gpu-hq", "high-quality", "low-latency", "sw-fast"];
    const FAMILIES: [&str; 20] = [
        "sub-back-", "sub-border-", "sub-filter-", "sub-margin-", "sub-outline-", "sub-scale-", "sub-shadow-", "deband-", "dither-", "scale-",
        "cscale-", "dscale-", "tscale-", "hdr-", "hr-seek-", "interpolation-", "replaygain-", "sigmoid-", "temporal-dither-", "tone-mapping-",
    ];
    const NAMES: [&str; 86] = [
        "alang", "audio-buffer", "audio-channels", "audio-delay", "audio-exclusive", "audio-normalize-downmix", "audio-pitch-correction",
        "audio-samplerate", "audio-spdif", "audio-stream-silence", "blend-subtitles", "brightness", "cache", "cache-pause", "cache-pause-initial",
        "cache-pause-wait", "cache-secs", "contrast", "correct-downscaling", "cscale", "deband", "deinterlace", "demuxer-max-back-bytes",
        "demuxer-max-bytes", "demuxer-readahead-secs", "dither", "dscale", "framedrop", "gamma", "gamut-mapping-mode", "hr-seek", "hue", "hwdec",
        "hwdec-codecs", "interpolation", "keepaspect", "linear-downscaling", "linear-upscaling", "network-timeout", "panscan", "pulse-buffer",
        "pulse-latency-hacks", "replaygain", "saturation", "scale", "secondary-sub-ass-override", "secondary-sub-delay", "secondary-sub-pos",
        "secondary-sub-visibility", "slang", "speed", "sub-ass-force-margins", "sub-ass-justify", "sub-ass-override", "sub-ass-scale-with-window",
        "sub-ass-style-overrides", "sub-ass-use-video-data", "sub-ass-video-aspect-override", "sub-ass-vsfilter-color-compat", "sub-blur", "sub-bold",
        "sub-codepage", "sub-color", "sub-delay", "sub-font", "sub-font-size", "sub-gauss", "sub-gray", "sub-italic", "sub-justify", "sub-pos", "sub-scale",
        "sub-spacing", "sub-speed", "sub-use-margins", "sub-visibility", "target-peak", "target-prim", "target-trc", "temporal-dither", "tone-mapping",
        "tscale", "video-aspect-override", "video-sync", "volume", "volume-max",
    ];
    (name == "profile" && PROFILES.contains(&value)) || NAMES.contains(&name) || FAMILIES.iter().any(|family| name.starts_with(family))
}

fn export_text(p: &Prefs) -> String {
    to_file(p, env!("CARGO_PKG_VERSION"))
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

async fn read(path: PathBuf) -> Result<Map<String, Value>, String> {
    let name = name_of(&path);
    let read = async {
        let mut bytes = Vec::new();
        tokio::fs::File::open(&path).await?.take(MAX_BYTES + 1).read_to_end(&mut bytes).await?;
        std::io::Result::Ok(bytes)
    };
    let bytes = read.await.map_err(|e| format!("Couldn't read {name}: {e}."))?;
    let text = if bytes.len() as u64 > MAX_BYTES { String::new() } else { String::from_utf8(bytes).unwrap_or_default() };
    from_file(&text).map_err(|e| format!("{name} {e}."))
}

/// How a file window was left.
enum Picked {
    File(PathBuf),
    Cancelled,
    /// The system has no such window.
    NoWindow,
}

/// Waits for the person's choice in a file window.
async fn picked(choice: impl Future<Output = Option<rfd::FileHandle>>) -> Picked {
    let asked = Instant::now();
    match choice.await {
        Some(f) => Picked::File(f.path().to_path_buf()),
        // rfd doesn't tell a cancel from a Linux system with neither a
        // desktop portal nor zenity, but nobody cancels this fast.
        None if cfg!(target_os = "linux") && asked.elapsed().as_millis() < 300 => Picked::NoWindow,
        None => Picked::Cancelled,
    }
}

const NO_WINDOW: &str = "Couldn't open a file window. Install your desktop's xdg-desktop-portal package, or zenity.";

/// A file window that belongs to Kuragari's. Made on the UI thread, as macOS
/// asks for.
fn file_window(w: &AppWindow, title: &str) -> rfd::AsyncFileDialog {
    rfd::AsyncFileDialog::new().set_title(title).add_filter("Kuragari settings", &["json"]).set_parent(&w.window().window_handle())
}

fn show_import(w: &AppWindow, changes: usize, note: &str, error: bool) {
    let ui = w.global::<UiPrefs>();
    ui.set_import_changes(i32::try_from(changes).unwrap_or(i32::MAX));
    ui.set_import_note(note.into());
    ui.set_import_failed(error);
}

fn wait_for_yes(settings: Option<Map<String, Value>>) {
    if let Ok(mut waiting) = WAITING.lock() {
        *waiting = settings;
    }
}

/// Writes beside the file first, so that a full disk doesn't cost an older
/// backup of the same name.
async fn write(path: &Path, text: String) -> std::io::Result<()> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let written = async {
        tokio::fs::write(&part, text).await?;
        tokio::fs::rename(&part, path).await
    };
    let result = written.await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&part).await;
    }
    result
}

fn export(app: &AppRef, w: &AppWindow) {
    let ui = w.global::<UiPrefs>();
    if ui.get_file_window_open() {
        return;
    }
    ui.set_file_window_open(true);
    let name = settings_file::file_name();
    let choice = file_window(w, "Export settings").set_file_name(name).save_file();
    let done = app.clone();
    app.spawn(
        async move {
            match picked(choice).await {
                Picked::File(path) => {
                    let name = name_of(&path);
                    match write(&path, export_text(&get())).await {
                        Ok(()) => Some(Ok(format!("Settings saved to {name}"))),
                        Err(e) => Some(Err(format!("Couldn't save {name}: {e}"))),
                    }
                }
                Picked::Cancelled => None,
                Picked::NoWindow => Some(Err(NO_WINDOW.to_string())),
            }
        },
        move |w, result| {
            w.global::<UiPrefs>().set_file_window_open(false);
            match result {
                Some(Ok(text)) => done.toast(text, false),
                Some(Err(text)) => done.toast(text, true),
                None => {}
            }
        },
    );
}

fn pick_import(app: &AppRef, w: &AppWindow) {
    let ui = w.global::<UiPrefs>();
    if ui.get_file_window_open() {
        return;
    }
    ui.set_file_window_open(true);
    let choice = file_window(w, "Import settings").pick_file();
    let done = app.clone();
    app.spawn(
        async move {
            match picked(choice).await {
                Picked::File(path) => Some((name_of(&path), read(path).await)),
                Picked::Cancelled => None,
                Picked::NoWindow => Some((String::new(), Err(NO_WINDOW.to_string()))),
            }
        },
        move |w, result| {
            w.global::<UiPrefs>().set_file_window_open(false);
            let Some((name, read)) = result else { return };
            let settings = match read {
                Ok(settings) => settings,
                Err(e) => return show_import(w, 0, &e, true),
            };
            let now = get();
            let plan = plan(&now, &settings);
            if plan.changes > 0 {
                show_import(w, plan.changes, &question(&name, &now, &plan), false);
                wait_for_yes(Some(settings));
            } else if let Some(left_out) = left_out(&plan) {
                show_import(w, 0, &format!("Nothing in {name} was imported. {left_out}"), true);
            } else if plan.unusable > 0 {
                show_import(w, 0, &format!("Nothing in {name} can be used here."), true);
            } else {
                show_import(w, 0, "", false);
                done.toast(format!("Your settings already match {name}"), false);
            }
        },
    );
}

fn import(app: &AppRef, w: &AppWindow) {
    show_import(w, 0, "", false);
    let Some(settings) = WAITING.lock().ok().and_then(|mut waiting| waiting.take()) else { return };
    let old = get();
    // Settings may have changed since the file was read.
    let new = plan(&old, &settings).new;
    // Until Undo is no longer offered: it couldn't bring a download back.
    let keep = Arc::new(crate::downloads::keep_watched());
    if !replace_all(app, w, new) {
        return;
    }
    // Its rule for watched downloads would delete some now: that is asked in
    // Downloads, and taken back without an answer.
    if w.global::<AppState>().get_cleanup_confirm_scope() == "settings" {
        w.global::<SettingsSearch>().invoke_open(super::settings_index::section::DOWNLOADS as i32, "After watching".into());
    }
    app.toast_undo(
        "Settings imported",
        UNDO_WINDOW,
        {
            let keep = keep.clone();
            move |app, w| {
                let _keep = keep;
                if replace_all(app, w, old) {
                    app.toast("Settings restored", false);
                }
            }
        },
        move |_| drop(keep),
    );
}

pub fn init(app: &AppRef, ui: &UiPrefs) {
    let on_window = |act: fn(&AppRef, &AppWindow)| {
        let app = app.clone();
        move || {
            if let Some(w) = app.ui.upgrade() {
                act(&app, &w);
            }
        }
    };
    ui.on_export_settings(on_window(export));
    ui.on_pick_import(on_window(pick_import));
    ui.on_import_settings(on_window(import));
    ui.on_cancel_import(on_window(|_, w| {
        wait_for_yes(None);
        show_import(w, 0, "", false);
    }));
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::prefs::LibraryLangs;

    fn mine() -> Prefs {
        let mut p = Prefs { skip_small: 5, sub_lang: "jpn".into(), download_dir: "/home/me/Videos".into(), mpv_options: "deband=yes".into(), ..Prefs::default() };
        p.library_langs.insert("anime".into(), LibraryLangs { audio: Some("jpn".into()), sub: None, sub_mode: Some(1) });
        p.home_rows.hidden.push("latest:films".into());
        p.discover_rows.hidden.push("simkl:trending-movies".into());
        p.simkl_untracked.push("films".into());
        p
    }

    fn settings(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn an_export_gives_another_computer_the_same_settings() {
        let file = from_file(&export_text(&mine())).unwrap();
        let there = Prefs { download_dir: "D:\\Films".into(), skip_large: 90, ..Prefs::default() };
        let got = plan(&there, &file);
        assert_eq!(got.new, Prefs { download_dir: "D:\\Films".into(), ..mine() });
        assert_eq!(got.unusable, 0);
        // skip_small, skip_large, sub_lang, mpv_options, library_langs, home_rows, discover_rows, simkl_untracked
        assert_eq!(got.changes, 8);
        assert_eq!(plan(&got.new, &file).changes, 0);
    }

    #[test]
    fn the_download_folder_is_neither_written_nor_taken() {
        assert!(!export_text(&mine()).contains("/home/me"));
        let got = plan(&mine(), &settings(json!({ "download_dir": "/etc" })));
        assert_eq!((got.new, got.changes), (mine(), 0));
    }

    #[test]
    fn values_that_cant_be_used_leave_the_setting_alone() {
        let file = settings(json!({
            "skip_small": 0, "download_concurrency": 5000, "accent": 200, "hwdec": "maybe", "sub_size": null,
            "watched_percent": 80, "from_the_future": true,
        }));
        let got = plan(&mine(), &file);
        assert_eq!(got.new, Prefs { watched_percent: 80, ..mine() });
        assert_eq!((got.changes, got.unusable), (1, 5));
    }

    #[test]
    fn a_file_from_an_older_version_keeps_what_it_lacks() {
        let got = plan(&mine(), &settings(json!({ "skip_intro": 2 })));
        assert_eq!(got.new, Prefs { skip_intro: 2, ..mine() });
    }

    #[test]
    fn days_from_a_file_without_hours_count() {
        let now = Prefs { delete_watched: 2, delete_watched_days: 1, delete_watched_hours: 6, ..Prefs::default() };
        assert_eq!(now.cleanup(), Cleanup::AfterHours(6));
        let after = |days: u32| plan(&now, &settings(json!({ "delete_watched_days": days })));
        assert_eq!(after(7).new.cleanup(), Cleanup::AfterDays(7));
        let unusable = after(9999);
        assert_eq!((unusable.new.cleanup(), unusable.changes), (Cleanup::AfterHours(6), 0));
    }

    #[test]
    fn the_question_counts_and_names_mpv_options() {
        let now = Prefs::default();
        let one = plan(&now, &settings(json!({ "skip_small": 5 })));
        assert_eq!(question("a.json", &now, &one), "a.json changes 1 setting.");
        let more = plan(&now, &settings(json!({ "skip_small": 5, "mpv_options": "deband=yes", "accent": 99 })));
        assert_eq!(
            question("a.json", &now, &more),
            "a.json changes 2 settings. Its mpv options: deband=yes. 1 setting in it can't be used here and stays as now."
        );
        let deletes = "a.json changes 1 setting, including when watched downloads are deleted.";
        for rule in [json!({ "delete_when_rated": true }), json!({ "delete_watched": 1 })] {
            assert_eq!(question("a.json", &now, &plan(&now, &settings(rule))), deletes);
        }
    }

    #[test]
    fn a_file_brings_only_harmless_mpv_options() {
        let now = Prefs { mpv_options: "script=/home/me/mine.lua".into(), ..Prefs::default() };
        let file = |lines: &str| settings(json!({ "mpv_options": lines }));
        let got = plan(&now, &file("# Mine\nprofile=high-quality\ndeband=yes\nscript=/home/me/mine.lua\n--input-commands=run x\noptions/log-file=/x\nsub-files-append=x\ntone-mapping-param=1"));
        assert_eq!(got.new.mpv_options, "# Mine\nprofile=high-quality\ndeband=yes\nscript=/home/me/mine.lua\ntone-mapping-param=1");
        assert_eq!(got.left_out, ["input-commands", "options/log-file", "sub-files-append"]);
        assert!(question("a.json", &now, &got).ends_with(
            " Left out, as a file can do harm with them: input-commands, options/log-file, sub-files-append. You can add them yourself under mpv options."
        ));
        for risky in ["audio-device", "script", "scripts", "scripts-append", "include", "input-conf", "input-ipc-client", "af", "vf", "log-file", "stream-record", "http-proxy", "tls-verify", "glsl-shaders", "sub-file-paths", "sub-fonts-dir", "sub-ass-styles", "profile", "tls-ca-file"] {
            let got = plan(&now, &file(&format!("{risky}=x")));
            assert_eq!((got.left_out, got.changes), (vec![risky.to_owned()], 0));
        }
    }

    #[test]
    fn an_import_keeps_the_mpv_options_no_file_may_bring() {
        let now = Prefs { mpv_options: "deband=yes\nscript=/home/me/mine.lua".into(), ..Prefs::default() };
        let after = |lines: &str| plan(&now, &settings(json!({ "mpv_options": lines }))).new.mpv_options;
        assert_eq!(after("volume=50"), "volume=50\nscript=/home/me/mine.lua");
        assert_eq!(after("--script=/home/me/mine.lua\nvolume=50"), "--script=/home/me/mine.lua\nvolume=50");
        assert_eq!(after(""), "script=/home/me/mine.lua");
    }

    #[tokio::test]
    async fn an_export_replaces_an_older_one_and_leaves_nothing_else() {
        let dir = std::env::temp_dir().join(format!("kuragari-export-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("mine.json");
        std::fs::write(&path, "older").unwrap();
        write(&path, export_text(&mine())).await.unwrap();
        assert_eq!(plan(&mine(), &read(path).await.unwrap()).changes, 0);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert!(write(&dir.join("gone/mine.json"), String::new()).await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_file_that_is_too_big_or_missing_says_so() {
        let dir = std::env::temp_dir().join(format!("kuragari-transfer-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("film.json");
        std::fs::write(&big, vec![b' '; MAX_BYTES as usize + 1]).unwrap();
        assert_eq!(read(big).await.unwrap_err(), "film.json isn't a Kuragari settings file.");
        assert!(read(dir.join("gone.json")).await.unwrap_err().starts_with("Couldn't read gone.json: "));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
