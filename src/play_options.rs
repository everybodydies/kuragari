//! The player's settings menu and its queue: zoom, sleep timer, audio and
//! subtitle sync, audio output, shaders, file info, the performance overlay,
//! ambient light, and the list of episodes that follow.
//!
//! Settings that also live in Settings (autoplay, loudness, channels) go
//! through [`crate::prefs`]. Everything here runs on the UI thread, like the
//! rest of the player.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use jellyfin::{Item, ItemKind};
use kuragari_core::facts::{bitrate, file_facts};
use libmpv2::Mpv;
use slint::{ComponentHandle, ModelRc};

use crate::app::{AppRef, model, sync_model, update_rows};
use crate::library::{episode_code, episode_name, format_duration, not_started, player_titles};
use crate::{AppWindow, Fact, Opt, PlayOpts, QueueItem, Track, prefs};

const AUDIO_SYNC_KEY: &str = "player.audio_sync_ms";
const OUTPUT_KEY: &str = "player.audio_output";
const SHADERS_KEY: &str = "player.shaders";
/// Furthest sound or subtitles can be moved, either way.
const SYNC_MAX_MS: i32 = 10_000;
/// Episodes listed in the queue after the one playing.
const QUEUE_MAX: usize = 40;
/// Width of a still in the queue (shown at 96 px).
const QUEUE_IMAGE_W: u32 = 240;
/// The sleep timer's choice for "when this ends".
const SLEEP_AT_END: i32 = -1;
/// Black bars thinner than this share of the window aren't lit.
const MIN_BAR: f32 = 0.004;

/// Where the picture sits in the window, as fractions: x, y, width, height.
pub type VideoRect = [f32; 4];

struct Sleep {
    /// What was picked, for the check mark: minutes, or [`SLEEP_AT_END`].
    choice: i32,
    deadline: Option<Instant>,
    _timer: Option<slint::Timer>,
}

/// An audio output mpv offers.
#[derive(Debug, Clone, PartialEq)]
struct Output {
    name: String,
    label: String,
}

thread_local! {
    static SLEEP: RefCell<Option<Sleep>> = const { RefCell::new(None) };
    /// The show (or movie) the zoom and subtitle sync were set for.
    static SET_FOR: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Subtitle sync something new starts with: 0, or the user's own
    /// `sub-delay` mpv option.
    static SUB_SYNC_START: Cell<i32> = const { Cell::new(0) };
    static OUTPUTS: RefCell<Vec<Output>> = const { RefCell::new(Vec::new()) };
    /// The saved audio output still has to be given to mpv.
    static OUTPUT_PENDING: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The output picked in the app that mpv has now.
    static OUTPUT_GIVEN: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Files in the shader folder, and the picked ones among them.
    static SHADER_FILES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static SHADERS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static AMBIENT: Cell<Option<VideoRect>> = const { Cell::new(None) };
    /// The queue's items whose stills haven't been asked for.
    static QUEUE_ART: RefCell<Vec<Item>> = const { RefCell::new(Vec::new()) };
    static STATS_AT: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub fn init(app: &AppRef, w: &AppWindow, mpv: &'static Mpv) {
    let po = w.global::<PlayOpts>();
    let audio_ms = match app.store.get::<i32>(AUDIO_SYNC_KEY).ok().flatten() {
        Some(ms) => {
            set(mpv, "audio-delay", f64::from(ms) / 1000.0);
            ms
        }
        // Possibly set by the user's own mpv options.
        None => delay_ms(mpv, "audio-delay"),
    };
    po.set_audio_sync(audio_ms);
    let sub_ms = delay_ms(mpv, "sub-delay");
    SUB_SYNC_START.with(|s| s.set(sub_ms));
    po.set_sub_sync(sub_ms);
    OUTPUT_PENDING.with(|p| *p.borrow_mut() = app.store.get::<String>(OUTPUT_KEY).ok().flatten().filter(|n| !n.is_empty()));
    let shaders = app.store.get::<Vec<String>>(SHADERS_KEY).ok().flatten().unwrap_or_default();
    if !shaders.is_empty() {
        let found = shader_files(&shader_dir(app));
        SHADERS.with(|s| *s.borrow_mut() = shaders.into_iter().filter(|n| found.contains(n)).collect());
        apply_shaders(app, mpv);
    }

    {
        let app = app.clone();
        po.on_opened(move || {
            let Some(w) = app.ui.upgrade() else { return };
            crate::player::refresh_parts(&w);
            refresh_outputs(&w, mpv);
            refresh_shaders(&app, &w, mpv);
            w.global::<PlayOpts>().set_info(model(file_info(mpv)));
        });
    }
    {
        let app = app.clone();
        po.on_list_outputs(move || {
            // Listing takes a moment.
            let list = app.rt.spawn_blocking(move || list_outputs(mpv));
            app.spawn(list, move |w, outputs| match outputs {
                Ok(outputs) => show_outputs(w, mpv, outputs),
                Err(e) => log::warn!("listing the audio outputs: {e}"),
            });
        });
    }
    {
        let ui = w.as_weak();
        po.on_set_zoom(move |percent| {
            if let Some(w) = ui.upgrade() {
                set_zoom(&w, mpv, percent);
            }
        });
    }
    {
        let app = app.clone();
        po.on_set_audio_sync(move |ms| {
            let ms = ms.clamp(-SYNC_MAX_MS, SYNC_MAX_MS);
            set(mpv, "audio-delay", f64::from(ms) / 1000.0);
            if let Some(w) = app.ui.upgrade() {
                w.global::<PlayOpts>().set_audio_sync(ms);
            }
            save(&app, AUDIO_SYNC_KEY, &ms);
        });
    }
    {
        let ui = w.as_weak();
        po.on_set_sub_sync(move |ms| {
            if let Some(w) = ui.upgrade() {
                set_sub_sync(&w, mpv, ms);
            }
        });
    }
    {
        let app = app.clone();
        po.on_set_sleep(move |choice| {
            if let Some(w) = app.ui.upgrade() {
                set_sleep(&app, &w, choice);
            }
        });
    }
    {
        let app = app.clone();
        po.on_set_output(move |id| {
            let Some(w) = app.ui.upgrade() else { return };
            let picked = OUTPUTS.with(|o| usize::try_from(id).ok().and_then(|i| o.borrow().get(i).cloned()));
            let Some(output) = picked else { return };
            set(mpv, "audio-device", output.name.as_str());
            OUTPUT_PENDING.with(|p| p.borrow_mut().take());
            OUTPUT_GIVEN.with(|g| *g.borrow_mut() = Some(output.name.clone()));
            save(&app, OUTPUT_KEY, &if output.name == "auto" { String::new() } else { output.name });
            refresh_outputs(&w, mpv);
        });
    }
    {
        let app = app.clone();
        po.on_toggle_shader(move |id| {
            let Some(w) = app.ui.upgrade() else { return };
            let file = SHADER_FILES.with(|f| usize::try_from(id - 1).ok().and_then(|i| f.borrow().get(i).cloned()));
            SHADERS.with(|s| {
                let mut s = s.borrow_mut();
                match file {
                    None => s.clear(),
                    Some(f) if s.contains(&f) => s.retain(|n| *n != f),
                    Some(f) => {
                        s.push(f);
                        // They run in the order the menu lists them.
                        s.sort();
                    }
                }
            });
            apply_shaders(&app, mpv);
            SHADERS.with(|s| save(&app, SHADERS_KEY, &*s.borrow()));
            refresh_shaders(&app, &w, mpv);
        });
    }
    {
        let app = app.clone();
        po.on_open_shader_folder(move || {
            let dir = shader_dir(&app);
            let opened = std::fs::create_dir_all(&dir).and_then(|()| open::that_detached(&dir));
            if let Err(e) = opened {
                app.toast(format!("Couldn't open {}: {e}", dir.display()), true);
            }
        });
    }
    {
        let ui = w.as_weak();
        po.on_stats_changed(move || {
            STATS_AT.with(|s| s.set(None));
            if let Some(w) = ui.upgrade() {
                tick(&w, mpv);
            }
        });
    }
    {
        let app = app.clone();
        po.on_queue_opened(move || load_queue_images(&app));
    }
    {
        let app = app.clone();
        po.on_queue_play(move |id| {
            if let Some(w) = app.ui.upgrade() {
                crate::player::play_from_queue(&app, &w, id.to_string());
            }
        });
    }
}

fn set<T: libmpv2::SetData>(mpv: &Mpv, name: &str, value: T) {
    if let Err(e) = mpv.set_property(name, value) {
        log::warn!("mpv {name}: {e}");
    }
}

fn save<T: serde::Serialize>(app: &AppRef, key: &str, value: &T) {
    if let Err(e) = app.store.set(key, value) {
        log::warn!("couldn't save {key}: {e}");
    }
}

fn delay_ms(mpv: &Mpv, name: &str) -> i32 {
    (mpv.get_property::<f64>(name).unwrap_or(0.0) * 1000.0).round() as i32
}

// ===========================================================================
// Zoom and sync
// ===========================================================================

/// mpv's `video-zoom` is a power of two; 0 % means "fill the window".
fn zoom_values(percent: i32) -> (f64, f64) {
    if percent <= 0 { (0.0, 1.0) } else { ((f64::from(percent.clamp(25, 400)) / 100.0).log2(), 0.0) }
}

fn set_zoom(w: &AppWindow, mpv: &Mpv, percent: i32) {
    let (zoom, panscan) = zoom_values(percent);
    set(mpv, "video-zoom", zoom);
    set(mpv, "panscan", panscan);
    w.global::<PlayOpts>().set_zoom(percent.max(0));
}

fn set_sub_sync(w: &AppWindow, mpv: &Mpv, ms: i32) {
    let ms = ms.clamp(-SYNC_MAX_MS, SYNC_MAX_MS);
    set(mpv, "sub-delay", f64::from(ms) / 1000.0);
    w.global::<PlayOpts>().set_sub_sync(ms);
}

/// A file is about to play. Zoom and subtitle sync carry over from episode
/// to episode of a show, not to something else.
pub fn on_begin(w: &AppWindow, mpv: &Mpv, item: &Item) {
    apply_saved_output(mpv);
    let show = item.series_id.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| item.id.clone());
    let other = SET_FOR.with(|s| s.borrow_mut().replace(show.clone()).is_some_and(|before| before != show));
    if other {
        let po = w.global::<PlayOpts>();
        if po.get_zoom() != 100 {
            set_zoom(w, mpv, 100);
        }
        let sub_ms = SUB_SYNC_START.with(Cell::get);
        if po.get_sub_sync() != sub_ms {
            set_sub_sync(w, mpv, sub_ms);
        }
    }
}

// ===========================================================================
// Sleep timer
// ===========================================================================

fn set_sleep(app: &AppRef, w: &AppWindow, choice: i32) {
    let sleep = (choice != 0).then(|| {
        let deadline = (choice > 0).then(|| Instant::now() + Duration::from_secs(choice as u64 * 60));
        let timer = deadline.map(|deadline| {
            let timer = slint::Timer::default();
            let app = app.clone();
            timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
                let Some(w) = app.ui.upgrade() else { return };
                if Instant::now() < deadline {
                    show_sleep(&w);
                    return;
                }
                clear_sleep(&w);
                crate::player::sleep_now(&app, &w);
            });
            timer
        });
        Sleep { choice, deadline, _timer: timer }
    });
    SLEEP.with(|s| *s.borrow_mut() = sleep);
    show_sleep(w);
    if choice == SLEEP_AT_END {
        crate::player::sleep_if_ended(app, w);
    }
}

pub fn clear_sleep(w: &AppWindow) {
    // Taken out first: dropping the timer inside its own callback is fine,
    // a borrow held meanwhile wouldn't be.
    let old = SLEEP.with(|s| s.borrow_mut().take());
    drop(old);
    show_sleep(w);
}

fn show_sleep(w: &AppWindow) {
    let (choice, label) = SLEEP.with(|s| match s.borrow().as_ref() {
        None => (0, "Off".to_string()),
        Some(s) => match s.deadline {
            None => (s.choice, "When this ends".to_string()),
            Some(at) => (s.choice, sleep_label(at.saturating_duration_since(Instant::now()))),
        },
    });
    let po = w.global::<PlayOpts>();
    if po.get_sleep() != choice {
        po.set_sleep(choice);
    }
    if po.get_sleep_label() != label {
        po.set_sleep_label(label.into());
    }
}

/// "24 min left"; the last minute counts seconds.
fn sleep_label(left: Duration) -> String {
    let secs = left.as_secs_f64().ceil() as u64;
    if secs <= 60 { format!("{secs} s left") } else { format!("{} min left", secs.div_ceil(60)) }
}

/// Whether playback stops when the current file ends.
pub fn sleep_at_end() -> bool {
    SLEEP.with(|s| s.borrow().as_ref().is_some_and(|s| s.choice == SLEEP_AT_END))
}

// ===========================================================================
// Audio output and shaders
// ===========================================================================

/// Outputs in mpv's order. mpv lists "auto" first.
fn list_outputs(mpv: &Mpv) -> Vec<Output> {
    let count = mpv.get_property::<i64>("audio-device-list/count").unwrap_or(0);
    let mut out: Vec<Output> = (0..count)
        .filter_map(|i| {
            let name = mpv.get_property::<String>(&format!("audio-device-list/{i}/name")).ok()?;
            let label = mpv.get_property::<String>(&format!("audio-device-list/{i}/description")).unwrap_or_default();
            let label = if name == "auto" {
                "Automatic".into()
            } else if label.is_empty() {
                name.clone()
            } else {
                label
            };
            Some(Output { name, label })
        })
        .collect();
    if !out.iter().any(|o| o.name == "auto") {
        out.insert(0, Output { name: "auto".into(), label: "Automatic".into() });
    }
    let ao = mpv.get_property::<String>("ao").unwrap_or_default();
    without_doubles(out, &ao)
}

/// On macOS mpv lists each output for both of its ways to play sound there.
/// The one it prefers itself stays, or the one the user's own `ao` option asks
/// for.
fn without_doubles(outputs: Vec<Output>, ao: &str) -> Vec<Output> {
    let (stays, goes) = match ao.starts_with("avfoundation") {
        true => ("avfoundation/", "coreaudio/"),
        false => ("coreaudio/", "avfoundation/"),
    };
    let double = |o: &Output| {
        o.name.strip_prefix(goes).is_some_and(|id| outputs.iter().any(|other| other.name.strip_prefix(stays) == Some(id)))
    };
    outputs.iter().filter(|o| !double(o)).cloned().collect()
}

/// Gives mpv the output picked last time once it is there (unplugged
/// headphones would otherwise mean no sound); until then every file and
/// opening of the menu looks again. Listing outputs takes a moment, so this
/// waits for the first file instead of slowing the start of the app.
fn apply_saved_output(mpv: &Mpv) {
    if OUTPUT_PENDING.with(|p| p.borrow().is_some()) {
        apply_saved_from(mpv, &list_outputs(mpv));
    }
}

fn apply_saved_from(mpv: &Mpv, outputs: &[Output]) {
    let Some(name) = OUTPUT_PENDING.with(|p| p.borrow().clone()) else { return };
    if outputs.iter().any(|o| o.name == name) {
        set(mpv, "audio-device", name.as_str());
        OUTPUT_PENDING.with(|p| p.borrow_mut().take());
        OUTPUT_GIVEN.with(|g| *g.borrow_mut() = Some(name));
    } else {
        log::info!("the audio output {name} isn't there; using the automatic one");
    }
}

/// Goes back to the automatic output when the picked one was unplugged, and
/// waits for it as at the start of the app.
fn let_go_of_unplugged(mpv: &Mpv, outputs: &[Output]) {
    let Some(name) = OUTPUT_GIVEN.with(|g| unplugged(g.borrow().as_deref(), outputs)) else { return };
    log::info!("the audio output {name} is gone; using the automatic one");
    set(mpv, "audio-device", "auto");
    OUTPUT_GIVEN.with(|g| g.borrow_mut().take());
    OUTPUT_PENDING.with(|p| *p.borrow_mut() = Some(name));
}

/// The output mpv was given, if it is no longer among `outputs`.
fn unplugged(given: Option<&str>, outputs: &[Output]) -> Option<String> {
    given.filter(|name| !outputs.iter().any(|o| o.name == *name)).map(str::to_string)
}

fn refresh_outputs(w: &AppWindow, mpv: &Mpv) {
    show_outputs(w, mpv, list_outputs(mpv));
}

/// Lists `outputs` in the player's menu and in Settings, after giving mpv the
/// saved one if it is among them.
fn show_outputs(w: &AppWindow, mpv: &Mpv, outputs: Vec<Output>) {
    let_go_of_unplugged(mpv, &outputs);
    apply_saved_from(mpv, &outputs);
    let current = mpv.get_property::<String>("audio-device").unwrap_or_else(|_| "auto".into());
    let label = outputs.iter().find(|o| o.name == current).map_or(current.clone(), |o| o.label.clone());
    let rows = outputs
        .iter()
        .enumerate()
        .map(|(i, o)| Track { id: i as i32, label: o.label.as_str().into(), forced: false, selected: o.name == current })
        .collect();
    let mut options: Vec<Opt> =
        outputs.iter().enumerate().map(|(i, o)| Opt { label: o.label.as_str().into(), value: i as i32, ..Opt::default() }).collect();
    let picked = outputs.iter().position(|o| o.name == current);
    if picked.is_none() {
        // Named in the user's own mpv options.
        options.push(Opt { label: label.as_str().into(), value: -1, ..Opt::default() });
    }
    let po = w.global::<PlayOpts>();
    po.set_output_options(model(options));
    po.set_output(picked.map_or(-1, |i| i as i32));
    po.set_output_missing(OUTPUT_PENDING.with(|p| p.borrow().is_some()));
    po.set_output_label(label.into());
    set_rows(&po.get_outputs(), rows, |m| po.set_outputs(m));
    OUTPUTS.with(|o| *o.borrow_mut() = outputs);
}

/// Updates a menu's rows in place, so their checks animate.
fn set_rows(current: &ModelRc<Track>, rows: Vec<Track>, replace: impl FnOnce(ModelRc<Track>)) {
    if let Some(new) = sync_model(current, rows, |t| (t.id, t.label.clone())) {
        replace(new);
    }
}

fn shader_dir(app: &AppRef) -> PathBuf {
    app.paths.data_dir.join("shaders")
}

/// The shader files in `dir`, by name.
fn shader_files(dir: &Path) -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| {
            let n = n.to_ascii_lowercase();
            n.ends_with(".glsl") || n.ends_with(".hook")
        })
        .collect();
    files.sort();
    files
}

fn apply_shaders(app: &AppRef, mpv: &Mpv) {
    let dir = shader_dir(app);
    // One at a time: joined into one value, a path with a `:` would split.
    crate::player::try_command(mpv, "change-list", &["glsl-shaders", "clr", ""]);
    SHADERS.with(|s| {
        for name in s.borrow().iter() {
            let path = dir.join(name);
            if let Err(e) = mpv.command("change-list", &["glsl-shaders", "append", &path.to_string_lossy()]) {
                log::warn!("shader {name}: {e}");
            }
        }
    });
}

fn shader_name(file: &str) -> &str {
    file.rsplit_once('.').map_or(file, |(stem, _)| stem)
}

fn refresh_shaders(app: &AppRef, w: &AppWindow, mpv: &Mpv) {
    let files = shader_files(&shader_dir(app));
    let picked = SHADERS.with(|s| s.borrow().clone());
    // Set by the user's own mpv options rather than here.
    let custom = picked.is_empty() && mpv.get_property::<String>("glsl-shaders").is_ok_and(|v| !v.is_empty());
    let label = match picked.as_slice() {
        [] if custom => "From mpv options".to_string(),
        [] => "Off".to_string(),
        [one] => shader_name(one).to_string(),
        more => format!("{} on", more.len()),
    };
    let mut rows = vec![Track { id: 0, label: "Off".into(), forced: false, selected: picked.is_empty() && !custom }];
    rows.extend(files.iter().enumerate().map(|(i, f)| Track {
        id: i as i32 + 1,
        label: shader_name(f).into(),
        forced: false,
        selected: picked.contains(f),
    }));
    let po = w.global::<PlayOpts>();
    po.set_shader_label(label.into());
    set_rows(&po.get_shaders(), rows, |m| po.set_shaders(m));
    SHADER_FILES.with(|s| *s.borrow_mut() = files);
}

// ===========================================================================
// File info, performance overlay, ambient light
// ===========================================================================

fn fact(label: &str, value: impl Into<String>) -> Fact {
    let value: slint::SharedString = value.into().into();
    Fact { label: label.into(), safe_value: value.clone(), value, ..Default::default() }
}

/// Adds a line unless there is nothing to say.
fn push(facts: &mut Vec<Fact>, label: &str, value: String) {
    if !value.is_empty() {
        facts.push(fact(label, value));
    }
}

fn join(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts.into_iter().flatten().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn text(mpv: &Mpv, name: &str) -> Option<String> {
    mpv.get_property::<String>(name).ok().filter(|v| !v.is_empty())
}

fn fps(v: f64) -> Option<String> {
    (v > 0.0).then(|| {
        let s = format!("{v:.3}");
        format!("{} fps", s.trim_end_matches('0').trim_end_matches('.'))
    })
}

fn dynamic_range(gamma: &str) -> &'static str {
    match gamma {
        "pq" => "HDR (PQ)",
        "hlg" => "HDR (HLG)",
        _ => "SDR",
    }
}

fn picture_size(mpv: &Mpv) -> Option<String> {
    let w = mpv.get_property::<i64>("video-params/w").ok()?;
    let h = mpv.get_property::<i64>("video-params/h").ok()?;
    Some(format!("{w}×{h}"))
}

fn file_info(mpv: &Mpv) -> Vec<Fact> {
    let mut facts = Vec::new();
    let known = crate::player::with_playing(|item, start, local| {
        for (label, value) in file_facts(start, &item.name, local) {
            push(&mut facts, label, value);
        }
    });
    if known.is_none() {
        return Vec::new();
    }
    push(&mut facts, "Length", mpv.get_property::<f64>("duration").map(format_duration).unwrap_or_default());
    push(
        &mut facts,
        "Video",
        join([
            picture_size(mpv),
            text(mpv, "video-format").map(|v| v.to_uppercase()),
            mpv.get_property::<f64>("container-fps").ok().and_then(fps),
            text(mpv, "video-params/gamma").map(|g| dynamic_range(&g).to_string()),
        ]),
    );
    for (label, kind) in [("Audio", "audio"), ("Subtitles", "sub")] {
        push(&mut facts, label, crate::player::selected_track(mpv, kind).unwrap_or_default());
    }
    facts
}

fn stats(mpv: &Mpv) -> Vec<Fact> {
    let num = |name: &str| mpv.get_property::<f64>(name).ok();
    let count = |name: &str| mpv.get_property::<i64>(name).unwrap_or(0);
    let mut facts = Vec::new();
    push(
        &mut facts,
        "Video",
        join([
            picture_size(mpv),
            text(mpv, "video-format").map(|v| v.to_uppercase()),
            num("container-fps").and_then(fps),
        ]),
    );
    let decoder = match text(mpv, "hwdec-current").as_deref() {
        None | Some("no") => "Processor (software)".to_string(),
        Some(hw) => format!("Graphics card ({hw})"),
    };
    push(&mut facts, "Decoding", decoder);
    let (w, h) = (count("osd-dimensions/w"), count("osd-dimensions/h"));
    if w > 0 && h > 0 {
        push(&mut facts, "Drawn at", format!("{w}×{h}"));
    }
    let dropped = count("frame-drop-count") + count("decoder-frame-drop-count");
    push(&mut facts, "Dropped", format!("{dropped} frame{}", if dropped == 1 { "" } else { "s" }));
    push(&mut facts, "Bitrate", num("video-bitrate").and_then(bitrate).unwrap_or_default());
    push(
        &mut facts,
        "Audio",
        join([
            text(mpv, "audio-codec-name").map(|v| v.to_uppercase()),
            text(mpv, "audio-params/hr-channels"),
            num("audio-params/samplerate").map(|r| format!("{} kHz", r / 1000.0)),
            num("audio-bitrate").and_then(bitrate),
        ]),
    );
    push(&mut facts, "A/V sync", num("avsync").map(|s| format!("{:.0} ms", s * 1000.0 + 0.0)).unwrap_or_default());
    push(
        &mut facts,
        "Buffer",
        join([
            num("demuxer-cache-duration").map(|s| format!("{s:.0} s")),
            num("cache-speed").filter(|b| *b > 0.0).map(|b| format!("{}/s", crate::downloads::format_bytes(b as u64))),
        ]),
    );
    facts
}

/// Runs on every poll while something plays.
pub fn tick(w: &AppWindow, mpv: &Mpv) {
    let po = w.global::<PlayOpts>();
    let due = STATS_AT.with(|s| s.get().is_none_or(|t| t.elapsed() >= Duration::from_secs(1)));
    if po.get_stats_on() && due {
        STATS_AT.with(|s| s.set(Some(Instant::now())));
        if let Some(new) = sync_model(&po.get_stats(), stats(mpv), |f| f.label.clone()) {
            po.set_stats(new);
        }
    }

    let rect = if prefs::get().ambient_light { video_rect(mpv) } else { None };
    set_ambient(w, rect);
}

fn set_ambient(w: &AppWindow, rect: Option<VideoRect>) {
    if AMBIENT.with(|a| a.replace(rect)) == rect {
        return;
    }
    let po = w.global::<PlayOpts>();
    let [x, y, width, height] = rect.unwrap_or([0.0, 0.0, 1.0, 1.0]);
    po.set_video_x(x);
    po.set_video_y(y);
    po.set_video_w(width);
    po.set_video_h(height);
    po.set_ambient_on(rect.is_some());
    // Paused, mpv has no new frame to make the glow from.
    w.window().request_redraw();
}

/// The player closed: the next video starts without the last one's place.
pub fn on_leave(w: &AppWindow) {
    // "When this ends" was about the video that is gone; minutes keep running.
    if sleep_at_end() {
        clear_sleep(w);
    }
    set_ambient(w, None);
    w.global::<PlayOpts>().set_queue_available(false);
}

/// Where the picture is while ambient light has bars to fill.
pub fn ambient() -> Option<VideoRect> {
    AMBIENT.with(Cell::get)
}

fn video_rect(mpv: &Mpv) -> Option<VideoRect> {
    let v = |name: &str| mpv.get_property::<i64>(&format!("osd-dimensions/{name}")).ok();
    rect_from_margins(v("w")?, v("h")?, [v("ml")?, v("mt")?, v("mr")?, v("mb")?])
}

/// `None` when there are no bars. Margins are negative where the picture
/// runs past the window (zoomed in).
fn rect_from_margins(w: i64, h: i64, margins: [i64; 4]) -> Option<VideoRect> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let [l, t, r, b] = margins.map(|m| m.max(0) as f32);
    let (w, h) = (w as f32, h as f32);
    let rect = [l / w, t / h, (w - l - r) / w, (h - t - b) / h];
    let bars = (1.0 - rect[2]).max(1.0 - rect[3]);
    (bars > MIN_BAR && rect[2] > 0.0 && rect[3] > 0.0).then_some(rect)
}

// ===========================================================================
// Queue
// ===========================================================================

/// What is known about the episodes after the one playing.
pub enum Following<'a> {
    Loading,
    Failed,
    Known(&'a [Item]),
}

/// Lists `item` and what follows it. Movies have no queue.
pub fn set_queue(app: &AppRef, w: &AppWindow, item: &Item, following: Following) {
    let po = w.global::<PlayOpts>();
    po.set_queue_available(item.kind == ItemKind::Episode);
    let (state, items): (&str, &[Item]) = match following {
        Following::Loading => ("loading", &[]),
        Following::Failed => ("failed", &[]),
        Following::Known(items) => ("", items),
    };
    let mut rows = vec![queue_row(item, true)];
    rows.extend(items.iter().take(QUEUE_MAX).map(|i| queue_row(i, false)));
    po.set_queue_state(state.into());
    let more = items.len().saturating_sub(QUEUE_MAX);
    po.set_queue_more(queue_more(more).into());
    po.set_queue(model(rows));
    QUEUE_ART.with(|q| {
        *q.borrow_mut() = std::iter::once(item).chain(items.iter().take(QUEUE_MAX)).cloned().collect();
    });
    // Open already: the stills are wanted now.
    if po.get_queue_open() {
        load_queue_images(app);
    }
}

/// The line under a queue too long to list.
fn queue_more(more: usize) -> String {
    match more {
        0 => String::new(),
        1 => "1 more episode after these".into(),
        n => format!("{} more episodes after these", crate::library::thousands(n as u32)),
    }
}

fn queue_row(item: &Item, current: bool) -> QueueItem {
    let (title, subtitle) = player_titles(item);
    let runtime = item.runtime_secs().filter(|r| *r > 0.0);
    let resume = jellyfin::ticks_to_secs(item.resume_position_ticks());
    QueueItem {
        id: item.id.as_str().into(),
        title: if subtitle.is_empty() { title } else { subtitle },
        safe_title: match episode_code(item) {
            code if code.is_empty() => episode_name(item.index_number).into(),
            code => code.into(),
        },
        meta: runtime.map(format_duration).unwrap_or_default().into(),
        unnamed: not_started(item),
        spoiler: !current && !item.played() && resume <= 0.0,
        progress: match runtime {
            Some(r) if !current => (resume / r) as f32,
            _ => 0.0,
        },
        played: item.played(),
        current,
        ..QueueItem::default()
    }
}

/// Loads the stills the first time the queue opens for these episodes. Those
/// saved with downloads show without the server.
fn load_queue_images(app: &AppRef) {
    let client = app.jf();
    for item in QUEUE_ART.with(|q| std::mem::take(&mut *q.borrow_mut())) {
        let (ui, row_id) = (app.ui.clone(), item.id.clone());
        let show = move |img: slint::Image| {
            let Some(w) = ui.upgrade() else { return };
            update_rows(
                &w.global::<PlayOpts>().get_queue(),
                |r| r.id == row_id.as_str(),
                |r| {
                    if r.spoiler {
                        r.blurred = crate::images::blurred(&img);
                    }
                    r.image = img.clone();
                    r.has_image = true;
                },
            );
        };
        if let Some(saved) = crate::downloads::saved_picture(&item.id) {
            crate::images::load_saved(&app.rt, saved, show);
            continue;
        }
        let art = item
            .image_tag(jellyfin::ImageType::Primary)
            .map(|tag| (jellyfin::ImageType::Primary, item.id.as_str(), tag))
            .or_else(|| item.thumb());
        let Some((client, (kind, id, tag))) = client.as_ref().zip(art) else { continue };
        app.images.load(client.image_url(id, kind, Some(QUEUE_IMAGE_W), Some(tag)), show);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unplugged_output_is_noticed() {
        let out = |name: &str| Output { name: name.into(), label: name.into() };
        let outputs = [out("auto"), out("pipewire/usb")];
        assert_eq!(unplugged(Some("pipewire/usb"), &outputs), None);
        assert_eq!(unplugged(Some("pipewire/usb"), &outputs[..1]).as_deref(), Some("pipewire/usb"));
        assert_eq!(unplugged(Some("auto"), &outputs[..1]), None);
        // Nothing picked in the app: the user's own mpv option stays.
        assert_eq!(unplugged(None, &outputs), None);
    }

    #[test]
    fn an_output_mpv_offers_twice_is_listed_once() {
        let out = |name: &str| Output { name: name.into(), label: name.into() };
        let names = |outputs: Vec<Output>, ao: &str| without_doubles(outputs, ao).into_iter().map(|o| o.name).collect::<Vec<_>>();
        let mac = ["auto", "coreaudio/Speaker", "coreaudio/Teams", "avfoundation/Speaker", "avfoundation/Teams"];
        assert_eq!(names(mac.map(out).into(), ""), ["auto", "coreaudio/Speaker", "coreaudio/Teams"]);
        assert_eq!(names(mac.map(out).into(), "avfoundation,"), ["auto", "avfoundation/Speaker", "avfoundation/Teams"]);
        // One that only the other way has stays, and so does everything elsewhere.
        let others = ["auto", "avfoundation/AirPods", "coreaudio/Speaker", "alsa/Speaker", "pipewire/Speaker"];
        assert_eq!(names(others.map(out).into(), ""), others);
    }

    #[test]
    fn queue_rows_have_a_name_without_spoilers() {
        let ep = |season: Option<i32>, number: Option<i32>| Item {
            name: "Slack Tide".into(),
            kind: jellyfin::ItemKind::Episode,
            series_name: Some("Meridian".into()),
            parent_index_number: season,
            index_number: number,
            ..Item::default()
        };
        let row = queue_row(&ep(Some(2), Some(6)), false);
        assert_eq!((row.title.as_str(), row.safe_title.as_str()), ("S2 · E6 · Slack Tide", "S2 · E6"));
        assert!(row.spoiler && row.unnamed);
        let playing = queue_row(&ep(Some(2), Some(6)), true);
        assert!(playing.unnamed && !playing.spoiler, "its picture is on the screen already");
        assert_eq!(queue_row(&ep(None, None), false).safe_title, "Episode");
    }

    #[test]
    fn zoom_is_a_power_of_two() {
        assert_eq!(zoom_values(100), (0.0, 0.0));
        assert_eq!(zoom_values(200), (1.0, 0.0));
        // Fill the window: no zoom, mpv crops to the window's shape.
        assert_eq!(zoom_values(0), (0.0, 1.0));
    }

    #[test]
    fn sleep_label_rounds_up() {
        assert_eq!(sleep_label(Duration::from_secs(30 * 60)), "30 min left");
        assert_eq!(sleep_label(Duration::from_millis(29 * 60_000 + 1)), "30 min left");
        assert_eq!(sleep_label(Duration::from_secs(61)), "2 min left");
        assert_eq!(sleep_label(Duration::from_millis(59_100)), "60 s left");
    }

    #[test]
    fn bars_only_where_the_picture_ends() {
        // A 2.4:1 film in a 16:9 window.
        let r = rect_from_margins(1920, 1080, [0, 140, 0, 140]).unwrap();
        assert_eq!((r[0], r[2]), (0.0, 1.0));
        assert!((r[1] - 140.0 / 1080.0).abs() < 1e-6 && (r[3] - 800.0 / 1080.0).abs() < 1e-6);
        // Filling it, a rounding pixel, or zoomed past the edges: no bars.
        assert_eq!(rect_from_margins(1920, 1080, [0, 0, 0, 0]), None);
        assert_eq!(rect_from_margins(1920, 1080, [0, 1, 0, 1]), None);
        assert_eq!(rect_from_margins(1920, 1080, [-200, -80, -200, -80]), None);
        // Nothing drawn yet.
        assert_eq!(rect_from_margins(0, 0, [0; 4]), None);
    }

    #[test]
    fn facts_read_naturally() {
        assert_eq!(fps(23.976).as_deref(), Some("23.976 fps"));
        assert_eq!(fps(25.0).as_deref(), Some("25 fps"));
        assert_eq!(fps(0.0), None);
        assert_eq!(bitrate(8_400_000.0).as_deref(), Some("8.4 Mbit/s"));
        assert_eq!(bitrate(192_000.0).as_deref(), Some("192 kbit/s"));
        assert_eq!(join([Some("a".into()), None, Some(String::new()), Some("b".into())]), "a · b");
        assert_eq!(shader_name("Anime4K_Clamp.v2.glsl"), "Anime4K_Clamp.v2");
    }

    #[test]
    fn long_queue_says_how_many_follow() {
        assert_eq!(queue_more(0), "");
        assert_eq!(queue_more(1), "1 more episode after these");
        assert_eq!(queue_more(1114), "1,114 more episodes after these");
    }

    #[test]
    fn shader_folder_lists_only_shaders() {
        let dir = std::env::temp_dir().join(format!("kuragari-shaders-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder.glsl")).unwrap();
        for f in ["b.glsl", "a.GLSL", "c.hook", "notes.txt"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        assert_eq!(shader_files(&dir), ["a.GLSL", "b.glsl", "c.hook"]);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(shader_files(&dir).is_empty());
    }
}
