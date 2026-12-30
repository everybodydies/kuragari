//! Which button of a pair comes first, and what the keys do on the desktop.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use regex::Regex;

use crate::source::{DESKTOP, File, IPHONE, file, none};

/// The way out is left, the way on right.
const PAIRS: [(&str, &str); 3] = [
    ("Decline", "Approve"),
    ("No thanks", "Request"),
    ("Cancel", "Delete"),
];

/// Buttons of a pair that stand the wrong way round. Two belong together when they are
/// siblings, or close by in the code.
fn swapped(file: &File) -> Vec<String> {
    let named = |name: &str| -> Vec<usize> {
        let same = file
            .texts
            .iter()
            .filter(|t| t.text.eq_ignore_ascii_case(name));
        // The name of a button, not of what it asks or does.
        same.filter(|t| {
            let before = file.code[..t.at].trim_end();
            // iOS itself puts the buttons of a question in their places.
            let asked = file.code[t.at..]
                .lines()
                .next()
                .is_some_and(|l| l.contains("role: .cancel"));
            !asked
                && (before.ends_with("text:")
                    || before.ends_with("Button(")
                    || before.ends_with("button("))
        })
        .map(|t| t.at)
        .collect()
    };
    let mut wrong = Vec::new();
    for (out, on) in PAIRS {
        let outs = named(out);
        for at in named(on) {
            // Out of the button into what holds it, and a little further.
            let mut around = at..at;
            for _ in 0..4 {
                around = block(&file.code, around);
                let near: Vec<_> = outs.iter().filter(|o| around.contains(o)).collect();
                if let Some(&&o) = near.first() {
                    if near.iter().all(|&&o| o > at) {
                        wrong.push(format!(
                            "{} “{on}” comes before “{out}” ({})",
                            file.place(at),
                            file.place(o)
                        ));
                    }
                    break;
                }
            }
        }
    }
    wrong
}

/// The brackets around `inside`, and what is in them.
fn block(code: &str, inside: Range<usize>) -> Range<usize> {
    let code = code.as_bytes();
    let (mut start, mut end) = (inside.start, inside.end);
    let mut deep = 0;
    while start > 0 && deep >= 0 {
        start -= 1;
        deep += match code[start] {
            b'}' | b')' | b']' => 1,
            b'{' | b'(' | b'[' => -1,
            _ => 0,
        };
    }
    deep = 0;
    while end < code.len() && deep >= 0 {
        deep += match code[end] {
            b'{' | b'(' | b'[' => 1,
            b'}' | b')' | b']' => -1,
            _ => 0,
        };
        end += 1;
    }
    start..end
}

#[test]
fn the_way_out_is_left_of_the_way_on() {
    none(
        DESKTOP
            .iter()
            .chain(IPHONE.iter())
            .flat_map(swapped)
            .collect(),
        "In a pair of buttons the way out is left and the way on right (docs/DESIGN.md).",
    );
}

#[test]
fn finds_a_pair_the_wrong_way_round() {
    let read = |src: &str| swapped(&File::new("x", src, crate::source::Lang::Slint)).len();
    assert_eq!(
        read(r#"Button { text: "Approve"; } Button { text: "Decline"; }"#),
        1
    );
    assert_eq!(
        read(r#"Button { text: "Decline"; } Button { text: "Approve"; }"#),
        0
    );
    let long = "a = 1; ".repeat(90);
    let (approve, decline) = (r#"{ text: "Approve"; "#, r#"{ text: "Decline"; "#);
    // Only its own pair counts, however far it is and whatever stands next to it.
    assert_eq!(
        read(&format!(
            "row {{ b {decline} }} b {approve} }} }} row {{ b {decline} }} }}"
        )),
        0
    );
    assert_eq!(
        read(&format!(
            "row {{ b {decline} }} }} row {{ b {approve} {long} }} b {decline} }} }}"
        )),
        1
    );
}

/// What the pill with the keys says after each key, and where else it says something else.
fn hints() -> Vec<(String, String, String)> {
    let hint = Regex::new(r"(?s)KeyHint \{.*?\btext: (.*?);\n").unwrap();
    let mut found = Vec::new();
    for file in DESKTOP.iter() {
        for c in hint.captures_iter(&file.code) {
            let range = c.get(1).unwrap().range();
            let all: Vec<&str> = file
                .texts
                .iter()
                .filter(|t| range.contains(&t.at))
                .map(|t| t.text.as_str())
                .collect();
            let place = file.place(range.start);
            assert!(
                all.concat().ends_with("? all keys"),
                "{place}: the key hint ends with “? all keys”"
            );
            for part in all.iter().flat_map(|t| t.split(" · ")) {
                if let Some((key, what)) = part
                    .trim()
                    .split_once(' ')
                    .filter(|(k, w)| !k.is_empty() && !w.is_empty())
                {
                    found.push((key.into(), what.into(), place.clone()));
                }
            }
        }
    }
    found
}

#[test]
fn the_key_hints_use_the_same_words() {
    let mut by_key: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (key, what, place) in hints() {
        // Search has a field to go back to, and on Home's tabs Space opens too.
        if !["goes to the field", "or Space opens"].contains(&what.as_str()) {
            by_key.entry(key).or_default().entry(what).or_insert(place);
        }
    }
    assert!(
        by_key.len() >= 6,
        "the key hints are written in another way now: {by_key:?}"
    );
    let two = by_key.iter().filter(|(_, whats)| whats.len() > 1);
    none(
        two.map(|(key, whats)| format!("{key}: {whats:?}"))
            .collect(),
        "The key hints say different things about one key (docs/DESIGN.md).",
    );
}

/// Pages where nothing comes from a server that could be asked again.
const NOTHING_TO_RELOAD: [(&str, &str); 4] = [
    ("signin", "asks when you press the button"),
    ("search", "asks with every letter"),
    ("settings", "is on this computer"),
    ("player", "F5 would stop the video"),
];

#[test]
fn every_page_reloads_with_f5() {
    let state = &file(&DESKTOP, "ui/state.slint").code;
    let pages = state
        .split_once("enum Screen {")
        .unwrap()
        .1
        .split_once('}')
        .unwrap()
        .0;
    let app = &file(&DESKTOP, "ui/app.slint").code;
    let screen = Regex::new(r"Screen\.([a-z]+)").unwrap();
    let reload: BTreeSet<&str> = app
        .lines()
        .filter(|l| l.contains("KeyLayout.is-reload("))
        .flat_map(|l| screen.captures_iter(l))
        .map(|c| c.get(1).unwrap().as_str())
        .collect();
    let mut wrong = Vec::new();
    for page in pages.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let nothing = NOTHING_TO_RELOAD.iter().any(|(p, _)| *p == page);
        if reload.contains(page) == nothing {
            wrong.push(format!(
                "{page}: {}",
                if nothing {
                    "reloads now, take it out of NOTHING_TO_RELOAD"
                } else {
                    "F5 and Ctrl+R do nothing there (ui/app.slint)"
                }
            ));
        }
    }
    none(
        wrong,
        "F5 and Ctrl+R load every page again that comes from a server (docs/DESIGN.md).",
    );
}
