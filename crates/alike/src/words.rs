//! One word for one thing, and one way to write it.

use std::collections::BTreeMap;

use regex::Regex;

use crate::source::{DESKTOP, File, HOLE, IPHONE, SHARED, is_read, none};

/// What neither app says, and what it says instead. `docs/DESIGN.md`, "One name, one icon,
/// one part", has the names.
const NOT_SAID: &[(&str, &str)] = &[
    // The verb is fine: "Show more", "Only your downloads show".
    (
        r"(?i)\b(an?|the|this|that|each|every|whole|all|of|your|no|per|popular|other|new|any|unknown|tv|delete|\d+|◦) shows?\b",
        "series",
    ),
    (
        r"^Shows$|^Show ·|\b[Ss]hows? (and|or) movies?\b|\b[Mm]ovies? (and|or|&) shows?\b",
        "series",
    ),
    (
        r"\bOpen on\b|^Open (AniList|MyAnimeList|Simkl|Seerr|◦)$",
        "Open in",
    ),
    (r"(?i)\bopen (its|the) page\b", "Open details"),
    (
        r"(?i)^(clear|delete) (the |your )?(rating|score)$",
        "Remove rating",
    ),
    (r"(?i)\baudio & subtitles\b", "Audio and subtitles"),
    (r"(?i)\bseek ?bar\b", "timeline"),
    (r"(?i)\bfull[ -]screen\b", "fullscreen"),
    (r"(?i)\b(download|storage) limit\b", "Space limit"),
    (
        r"(?i)^nothing (here )?(matches|fits) (these|your) filters|\bmatch(es)? these filters\b",
        "Nothing here matches",
    ),
    (
        r"(?i)^(retry|reload)$",
        "Try again after a failure, Refresh otherwise",
    ),
    (
        r"(?i)^mark (as )?(un)?(seen|played)\b|^mark as (un)?watched$",
        "Mark watched, Mark unwatched",
    ),
    (
        r"(?i)\b(failed to|unable to)\b|^(could not|cannot) ",
        "Couldn't …",
    ),
    (
        r"(?i)\bcouldn't load (the )?details\b",
        "Couldn't load this title",
    ),
    (r"^(Available|On your server)$", "In library"),
    (r"\w\.\.\.$", "…, as one character"),
    (
        r"\b[Ff]avorites?\b|\b[Cc]olors?\b|\b[Nn]ormalize\b",
        "British spelling, as everywhere: favourite, colour, normalise",
    ),
];

/// (file, part of the text, why it may say it)
const MAY_SAY: &[(&str, &str, &str)] = &[
    (
        "ui/rate-sheet.slint",
        "Clear score",
        "only empties the field: the rating goes with Remove rating",
    ),
    (
        "ios/Kuragari/Settings/ServiceView.swift",
        "Open ◦",
        "opens the service's settings for apps, not the page of a title",
    ),
    (
        "crates/core/src/downloads/files.rs",
        "Shows",
        "a folder on disk: another name would leave the downloads behind",
    ),
    (
        "crates/core/src/downloads/files.rs",
        "Unknown show",
        "a folder on disk",
    ),
    (
        "crates/core/src/downloads/list.rs",
        "Shows",
        "a folder on disk",
    ),
    (
        "crates/seerr/src/models.rs",
        "Available",
        "Seerr's own word, which no screen shows",
    ),
    (
        "crates/seerr/src/error.rs",
        "Could not reach Seerr",
        "open: the state of the connection says it",
    ),
    (
        "crates/jellyfin/src/error.rs",
        "cannot play this item",
        "open: what the player couldn't do",
    ),
    (
        "src/main.rs",
        "could not find a home folder",
        "goes to the terminal, before there is a window",
    ),
];

fn said<'a>(
    files: impl Iterator<Item = &'a File>,
    rules: &[(Regex, &str)],
) -> Vec<(&'a File, usize, String)> {
    let mut found = Vec::new();
    for file in files {
        for t in file.texts.iter().filter(|t| is_read(&t.text)) {
            // The words that only the search in Settings knows.
            if file.path.contains("settings_") && t.text.starts_with(char::is_lowercase) {
                continue;
            }
            for (rule, instead) in rules {
                if rule.is_match(t.text.trim()) {
                    found.push((file, t.at, format!("“{}”: say {instead}", t.text)));
                }
            }
        }
    }
    found
}

fn rules() -> Vec<(Regex, &'static str)> {
    NOT_SAID
        .iter()
        .map(|(r, i)| (Regex::new(r).unwrap(), *i))
        .collect()
}

#[test]
fn one_word_for_one_thing() {
    let found = said(
        DESKTOP.iter().chain(IPHONE.iter()).chain(SHARED.iter()),
        &rules(),
    );
    let may = |file: &File, what: &str| {
        MAY_SAY
            .iter()
            .position(|(f, t, _)| *f == file.path && what.contains(t))
    };
    for (i, one) in MAY_SAY.iter().enumerate() {
        assert!(
            found.iter().any(|(f, _, what)| may(f, what) == Some(i)),
            "nothing says {one:?} any more: take it out of MAY_SAY"
        );
    }
    let wrong = found
        .iter()
        .filter(|(f, _, what)| may(f, what).is_none())
        .map(|(f, at, what)| format!("{} {what}", f.place(*at)));
    none(
        wrong.collect(),
        "Another word for what the apps already have a name for (docs/DESIGN.md, \"One name, one icon, one part\").",
    );
}

#[test]
fn finds_the_old_words() {
    let finds = |text: &str| {
        let src = format!("Text(\"{text}\")");
        let file = File::new("x", &src, crate::source::Lang::Swift);
        !said(std::iter::once(&file), &rules()).is_empty()
    };
    for text in [
        "Delete show",
        "Shows",
        "Whole show",
        "Show · 2025",
        "Episodes of each show",
        "No shows match these filters",
        "Popular shows",
        "TV show",
        "Open on AniList",
        "Open AniList",
        "Open Its Page",
        "Clear rating",
        "Audio & subtitles",
        "Show chapters on the seek bar",
        "Download limit reached",
        "Retry",
        "Failed to load",
        "Loading...",
        "Couldn't load details",
        "Mark as watched",
    ] {
        assert!(finds(text), "{text}");
    }
    for text in [
        "Show more",
        "Only your downloads show",
        "Which rows Home shows, and their order.",
        "Show missing titles",
        "What Search shows first.",
        "Empty rows don't show.",
        "Open in AniList",
        "Open Details",
        "Nothing here matches",
        "When something you requested on Seerr is on your server.",
        "Show in Downloads",
        "Show all episodes",
        "Open Simkl again",
    ] {
        assert!(!finds(text), "{text}");
    }
}

/// The names of what a tap does, and headings, on the iPhone.
const LABELS: &str = r#"\b(?:Button|Label|Menu|Section|Toggle|Picker|DisclosureGroup|NavigationLink|DeleteButton|SectionHeading|navigationTitle|LoadFailure|ContentUnavailableView)\(\s*(?:title: |name: )?(?:[^"\n(),]*(?:\([^"\n()]*\)[^"\n(),]*)* \? )?(?P<a>")(?:[^"\n]*" : (?P<b>"))?"#;
/// In sentences. (part of the text, why)
const SENTENCES: &[(&str, &str)] = &[
    (
        "The last check failed: ◦",
        "says what went wrong, in a line of its own",
    ),
    (
        "The episodes couldn't be loaded",
        "says what went wrong, over Try Again",
    ),
    (
        "In other episodes",
        "beside words that aren't in Title Case, on the panel over the video",
    ),
    ("Whose requests", "only VoiceOver says it"),
    ("move around", "open: an answer in the player"),
    ("moves around", "open: an answer in the player"),
];

/// As `titleCased` in `ios/Kuragari/Shared/TitleCase.swift` does it.
fn title_cased(text: &str) -> String {
    const SMALL: [&str; 17] = [
        "a", "an", "the", "and", "or", "of", "in", "on", "for", "to", "with", "at", "as", "per",
        "from", "by", "up",
    ];
    let words: Vec<&str> = text.split(' ').collect();
    let last = words.len() - 1;
    let cased = words.iter().enumerate().map(|(i, word)| {
        if i > 0 && i < last && SMALL.contains(word) || word.chars().skip(1).any(char::is_uppercase)
        {
            return word.to_string();
        }
        let mut letters = word.chars();
        letters.next().map_or(String::new(), |c| {
            c.to_uppercase().collect::<String>() + letters.as_str()
        })
    });
    cased.collect::<Vec<_>>().join(" ")
}

#[test]
fn buttons_and_headings_on_the_iphone_are_in_title_case() {
    let label = Regex::new(LABELS).unwrap();
    let mut wrong = Vec::new();
    let mut used = Vec::new();
    for file in IPHONE.iter() {
        let labels = label.captures_iter(&file.code);
        // Both, where a condition picks one.
        for at in labels.flat_map(|c| [c.name("a"), c.name("b")]).flatten() {
            let at = at.start();
            let text = file.text_at(at).unwrap_or_default();
            // A whole sentence, or one with a stop.
            // "Open in" leads to the names of the services.
            if text == title_cased(text) || text == "Open in" || text.ends_with('.') {
                continue;
            }
            match SENTENCES.iter().find(|(part, _)| text.contains(part)) {
                Some(one) => used.push(one),
                None => wrong.push(format!(
                    "{} “{text}”: write “{}”",
                    file.place(at),
                    title_cased(text)
                )),
            }
        }
    }
    for one in SENTENCES {
        assert!(
            used.contains(&one),
            "nothing says {one:?} any more: take it out of SENTENCES"
        );
    }
    none(
        wrong,
        "Buttons, menus and headings on the iPhone are in Title Case (docs/DESIGN.md, \"On the iPhone\").",
    );
}

/// The same words written in two ways in one app, and why.
const TWO_WAYS: &[(&str, &str)] = &[
    (
        "comingsoon",
        "a row on Home, whose names are in Title Case as Jellyfin's are, and one on Discover",
    ),
    (
        "adb",
        "patterns for dates, with the month short and in full",
    ),
    ("ioerror", "only in the log"),
    ("jsonerror", "only in the log"),
];

/// The text without its signs, and as it is written but for its first letter.
fn spelled(text: &str) -> Option<(String, String)> {
    let written = text.trim_matches(|c: char| !c.is_alphanumeric()).trim();
    let words = written.split(' ').filter(|w| w.len() > 1).count();
    // Keys, and texts that only differ in what is put in.
    if words < 2
        || written.contains([HOLE, '_', '=', '\n'])
        || !is_read(text)
        || !written.chars().any(char::is_lowercase)
    {
        return None;
    }
    let plain: String = written
        .to_lowercase()
        .replace('&', "and")
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    let mut letters = written.chars();
    let first: String = letters.next()?.to_lowercase().collect();
    Some((plain, first + letters.as_str()))
}

#[test]
fn the_desktop_writes_the_same_words_one_way() {
    let mut ways: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for file in DESKTOP
        .iter()
        .chain(SHARED.iter().filter(|f| !f.path.starts_with("crates/ffi/")))
    {
        for t in &file.texts {
            if let Some((plain, written)) = spelled(&t.text) {
                ways.entry(plain)
                    .or_default()
                    .entry(written)
                    .or_insert_with(|| file.place(t.at));
            }
        }
    }
    let twice: Vec<_> = ways.iter().filter(|(_, w)| w.len() > 1).collect();
    for one in TWO_WAYS {
        assert!(
            twice.iter().any(|(plain, _)| *plain == one.0),
            "{one:?} is written one way now: take it out of TWO_WAYS"
        );
    }
    let wrong = twice
        .iter()
        .filter(|(plain, _)| !TWO_WAYS.iter().any(|(p, _)| p == plain));
    none(
        wrong
            .map(|(_, ways)| {
                ways.iter()
                    .map(|(w, at)| format!("“{w}” {at}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .collect(),
        "The same words, written in two ways.",
    );
}
