//! One icon for one name, and the names of the settings.

use std::collections::BTreeMap;

use regex::Regex;

use crate::source::{DESKTOP, File, IPHONE, SHARED, Text, file, none};

/// Icon by name, with the first place each is at.
type Icons = BTreeMap<String, BTreeMap<String, String>>;

/// Names with two icons, and why.
const TWO_ICONS_IPHONE: &[(&str, &str)] = &[];
const TWO_ICONS_DESKTOP: &[(&str, &str)] = &[];

/// `pattern` has the name's quote as `n` and the icon as `i`. Without one it is the bin.
fn icons(files: &[File], pattern: &str) -> Icons {
    let pattern = Regex::new(pattern).unwrap();
    let mut found = Icons::new();
    for file in files {
        for c in pattern.captures_iter(&file.code) {
            let at = c.name("n").unwrap().start();
            let name = file.text_at(at).unwrap_or_default().to_string();
            found
                .entry(name)
                .or_default()
                .entry(c.name("i").map_or("\"trash\"", |i| i.as_str()).to_string())
                .or_insert_with(|| file.place(at));
        }
    }
    found
}

fn check(found: &Icons, two: &[(&str, &str)]) {
    // A pattern that finds nothing keeps nothing alike.
    assert!(
        found.len() > 15,
        "only {} names with an icon: has the code changed how it writes them?",
        found.len()
    );
    let twice: Vec<_> = found.iter().filter(|(_, icons)| icons.len() > 1).collect();
    for one in two {
        assert!(
            twice.iter().any(|(name, _)| *name == one.0),
            "{one:?} has one icon now: take it out"
        );
    }
    let wrong = twice
        .iter()
        .filter(|(name, _)| !two.iter().any(|(n, _)| n == name));
    let said = wrong.map(|(name, icons)| {
        format!(
            "“{name}”: {}",
            icons
                .iter()
                .map(|(i, at)| format!("{i} {at}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    });
    none(
        said.collect(),
        "The same name has two icons (docs/DESIGN.md, \"One name, one icon, one part\").",
    );
}

const ON_IPHONE: &str =
    r#"\w+\(\s*(?P<n>")[^"\n]*",\s*(?:systemImage|symbol|image):\s*(?P<i>"[^"]+")"#;
/// The shared `DeleteButton` has the bin unless it is given another.
const DELETES: &str = r#"\bDeleteButton\([^")]*(?P<n>")[^"\n]*"\)"#;
/// Rows that Rust gives the desktop's menus, then elements with an icon before or after their name.
const IN_RUST: &str = r#"\bplain\("[^"]*",\s*(?P<i>"[^"]+"),\s*(?:format!\()?(?P<n>")"#;
const IN_SLINT: &str =
    r#"\bicon:\s*(?P<i>"[^"]+");\s*(?:text|label|title|tip):\s*(?P<n>")[^"\n]*";"#;
const IN_SLINT_AFTER: &str =
    r#"\b(?:text|label|title|tip):\s*(?P<n>")[^"\n]*";\s*icon:\s*(?P<i>"[^"]+");"#;

#[test]
fn one_icon_for_one_name_on_the_iphone() {
    let mut found = icons(&IPHONE, ON_IPHONE);
    for (name, more) in icons(&IPHONE, DELETES) {
        found.entry(name).or_default().extend(more);
    }
    check(&found, TWO_ICONS_IPHONE);
}

#[test]
fn one_icon_for_one_name_on_the_desktop() {
    let mut found = icons(&DESKTOP, IN_RUST);
    for pattern in [IN_SLINT, IN_SLINT_AFTER] {
        for (name, more) in icons(&DESKTOP, pattern) {
            found.entry(name).or_default().extend(more);
        }
    }
    check(&found, TWO_ICONS_DESKTOP);
}

/// Settings with another name in each app. (desktop, iPhone, why)
const OTHER_NAME: &[(&str, &str, &str)] = &[
    (
        "Help and about",
        "Version",
        "a page on the iPhone, whose lines are found one by one",
    ),
    ("Clicking an episode", "Tap on an Episode", "a finger taps"),
    (
        "Clicking a Continue Watching card",
        "Tap on Continue Watching",
        "a finger taps",
    ),
    (
        "Streaming quality",
        "On Wi-Fi",
        "the iPhone has one for each network",
    ),
    ("Short skip", "Skip Length", "the desktop has two"),
    (
        "Preferred audio languages",
        "Audio",
        "under the heading Languages",
    ),
    (
        "Preferred subtitle languages",
        "Subtitles",
        "under the heading Languages",
    ),
    (
        "Auto-download your AniList Watching list",
        "Your AniList Watching List",
        "on the page Auto-download",
    ),
    (
        "Auto-download your MyAnimeList Watching list",
        "Your MyAnimeList Watching List",
        "on the page Auto-download",
    ),
    (
        "Auto-download your Simkl Watching list",
        "Your Simkl Watching List",
        "on the page Auto-download",
    ),
    (
        "Show Seerr results in search",
        "In Search",
        "on Seerr's page",
    ),
    ("Log", "Share Log", "the iPhone can't open its folder"),
    // Nobody has decided about these yet.
    ("Up next countdown", "Countdown", "open"),
    ("Skip intros", "Intros", "open"),
    ("Skip recaps", "Recaps", "open"),
    ("Skip previews", "Previews", "open"),
    (
        "Use chapter names when the server has no marks",
        "Use Chapter Names",
        "open",
    ),
    (
        "Remember track choices per series or movie",
        "Remember What You Pick",
        "open",
    ),
    ("Text colour", "Colour", "open"),
    ("Show the banner on Home", "Banner", "open"),
    ("Home rows", "Rows on Home", "open"),
    ("Discover rows", "Rows on Discover", "open"),
    ("What gets updated", "Libraries", "open"),
    (
        "Show missing titles in the library",
        "Missing Seasons on a Series' Page",
        "open",
    ),
    ("Reset settings", "Reset All Settings", "open"),
];

/// On the iPhone too, but not found by its search: they need a watching list switched on.
const NOT_FOUND_ON_IPHONE: &[&str] = &["Episodes in total", "Continue with next season"];

/// Settings that only one app has. `docs/BOTH-APPS.md` says why, or that it is to come.
const ONLY_DESKTOP: &[&str] = &[
    "Jellyfin",
    "Notifications",
    "New versions",
    "Messages in the app",
    "Keyboard shortcuts",
    "Data folder",
    "Skipping",
    "Skip credits",
    "Playback buffer",
    "Long skip",
    "Click the video to play or pause",
    "Maximum volume",
    "Play in fullscreen",
    "Leave fullscreen when the player closes",
    "Use the black bars",
    "Audio output",
    "Even out loudness",
    "Audio passthrough",
    "Hardware decoding",
    "Deinterlacing",
    "Ambient light",
    "Black background",
    "Reduce motion",
    "Show watched checkmarks",
    "Show unwatched episode counts",
    "Download folder",
    "Storage",
    "Delete after",
    "Watched downloads to keep",
    "Series",
    "Ask for the quality of movies",
    "mpv options",
    "Debug logging",
];
const ONLY_IPHONE: &[&str] = &[
    "Sign Out",
    "Open Picture in Picture by Itself",
    "Over Cellular",
    "Auto-download",
    "Report a Problem",
    "Licences",
];

/// The names in the index of a settings search: the first text of each of its lines.
fn settings(file: &File) -> Vec<String> {
    let start = file.code.find("const INDEX").unwrap();
    let end = start + file.code[start..].find("];").unwrap();
    let row = Regex::new(r#"\n    \([\w:]+, (")"#).unwrap();
    let names: Vec<_> = row
        .captures_iter(&file.code[start..end])
        .map(|c| {
            file.text_at(start + c.get(1).unwrap().start())
                .unwrap()
                .to_string()
        })
        .collect();
    assert!(
        names.len() > 50,
        "only {} settings in {}",
        names.len(),
        file.path
    );
    names
}

#[test]
fn a_setting_has_the_same_name_in_both_apps() {
    let desktop = settings(file(&DESKTOP, "src/settings_index.rs"));
    let mut iphone = settings(file(&SHARED, "crates/ffi/src/settings_search.rs"));
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let has = |there: &[String], name: &str| there.iter().any(|t| same(t, name));
    let mut wrong = Vec::new();
    for name in NOT_FOUND_ON_IPHONE {
        let shown = |t: &Text| same(&t.text, name);
        if IPHONE.iter().any(|f| f.texts.iter().any(shown)) {
            iphone.push(name.to_string());
        } else {
            wrong.push(format!("the iPhone doesn't show “{name}”"));
        }
    }
    for (name, there, why) in OTHER_NAME {
        if !has(&desktop, name) || !has(&iphone, there) || same(name, there) {
            wrong.push(format!("“{name}” and “{there}” ({why}): one is gone, or both are the same now. Correct OTHER_NAME"));
        }
    }
    let (desktops, iphones): (Vec<&str>, Vec<&str>) = OTHER_NAME.iter().map(|o| (o.0, o.1)).unzip();
    for (here, there, other, only, app) in [
        (&desktop, &iphone, desktops, ONLY_DESKTOP, "desktop"),
        (&iphone, &desktop, iphones, ONLY_IPHONE, "iPhone"),
    ] {
        for name in only.iter().filter(|n| !has(here, n) || has(there, n)) {
            wrong.push(format!(
                "“{name}” isn't only on the {app} now. Correct crates/alike/src/names.rs"
            ));
        }
        let known = |name: &str| has(there, name) || other.contains(&name) || only.contains(&name);
        wrong.extend(
            here.iter()
                .filter(|h| !known(h))
                .map(|h| format!("“{h}”, {app}")),
        );
    }
    none(
        wrong,
        "A setting that the other app doesn't have under this name. Use its name there,\nor say in crates/alike/src/names.rs why it has another or none.",
    );
}
