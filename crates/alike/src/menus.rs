//! The menu of a title is in one order everywhere, and `docs/ACTIONS.md` knows every entry.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use crate::source::{DESKTOP, File, IPHONE, file, is_read, none, root};

/// The order, as in `docs/DESIGN.md`. What fits none may stand anywhere before the deletes.
const ORDER: &[(&str, &str)] = &[
    ("Play", r"^(play|resume)( from( ◦%?)?)?$"),
    ("Play from start", r"^(play from start|rewatch)$"),
    ("Mark watched", r"^mark "),
    ("Add to favourites", r" favourites$"),
    (
        "Open details",
        r"^(open|open details|episode details|show all episodes)$",
    ),
    (
        "the download",
        r"^(download|downloads|download all.*|download again|download .*newer.*|(pause|resume) (download.*|◦)|try again|show in downloads)$",
    ),
    ("what deletes", r"^delete\b"),
];

/// Names of buttons that the iPhone gets from Rust, and what they say.
const FROM_RUST: &[(&str, &str)] = &[("playLabel", "Play")];

/// An entry of a menu.
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    name: String,
    /// Where it is written.
    place: String,
    /// The `else`s around it: the place of each, and whether it is after it.
    sides: Vec<(String, bool)>,
}

impl Entry {
    /// Both are never there at once, as one is in the `else` of the other.
    fn excludes(&self, other: &Entry) -> bool {
        self.sides
            .iter()
            .any(|(at, after)| other.sides.contains(&(at.clone(), !after)))
    }
}

struct Menu {
    /// Where it opens.
    place: String,
    entries: Vec<Entry>,
}

/// After the bracket that closes the one at `open`.
fn closing(code: &str, open: usize) -> usize {
    let mut deep = 0;
    for (at, b) in code.bytes().enumerate().skip(open) {
        match b {
            b'{' | b'(' | b'[' => deep += 1,
            b'}' | b')' | b']' => deep -= 1,
            _ => {}
        }
        if deep == 0 {
            return at + 1;
        }
    }
    code.len()
}

/// Named pieces of code that a menu is put together from: views, their properties and functions.
fn pieces(files: &'static [File]) -> Vec<(String, &'static File, Range<usize>)> {
    static PIECE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"\bstruct (\w+)(?:<[^>\n]*>)?: View \{|\bvar (\w+): (?:some View|String) \{|\bfn (\w+)\([^{;]*\{",
        )
        .unwrap()
    });
    let mut found = Vec::new();
    for file in files {
        for c in PIECE.captures_iter(&file.code) {
            let name = c.iter().skip(1).flatten().next().unwrap().as_str();
            // Of a view only what it shows: its other properties are found by their names.
            let mut open = c.get(0).unwrap().end() - 1;
            let end = closing(&file.code, open);
            if c.get(1).is_some()
                && let Some(body) = file.code[open..end].find("var body: some View {")
            {
                open += body + "var body: some View ".len();
            }
            found.push((name.to_string(), file, open..closing(&file.code, open)));
        }
    }
    found
}

/// Before the bracket that opens what is closed at `close`.
fn opening(code: &str, close: usize) -> usize {
    let mut deep = 0;
    for (at, b) in code
        .bytes()
        .enumerate()
        .take(close + 1)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        match b {
            b'}' | b')' | b']' => deep += 1,
            b'{' | b'(' | b'[' => deep -= 1,
            _ => {}
        }
        if deep == 0 {
            return at;
        }
    }
    0
}

/// Each `else` in `range`: its place, the block before it, and all blocks after it.
fn elses(file: &File, range: Range<usize>) -> Vec<(String, Range<usize>, Range<usize>)> {
    static ELSE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\} else [^{]*\{").unwrap());
    let code = &file.code;
    let mut found = Vec::new();
    for (at, _) in code[range.clone()]
        .match_indices("} else ")
        .map(|(n, s)| (range.start + n, s))
    {
        let mut end = at;
        while let Some(m) = ELSE.find(&code[end..]) {
            end = closing(code, end + m.end() - 1) - 1;
        }
        found.push((file.place(at), opening(code, at)..at, at + 1..end));
    }
    found
}

/// All that `range` offers, with the pieces it uses put in where they stand.
fn entries(
    file: &File,
    range: Range<usize>,
    pieces: &[(String, &'static File, Range<usize>)],
    deep: usize,
) -> Vec<Entry> {
    // A view or function that is called, or a property alone on its line.
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b([A-Z]\w+|[a-z]+_[a-z_]+)[({]|(?:\n|\{) *([a-z]\w+) *(?:\n|\})").unwrap()
    });
    let mut found: Vec<(usize, Vec<Entry>)> = Vec::new();
    for t in file
        .texts
        .iter()
        .filter(|t| range.contains(&t.at) && is_read(&t.text))
    {
        found.push((
            t.at,
            vec![Entry {
                name: t.text.clone(),
                place: file.place(t.at),
                sides: Vec::new(),
            }],
        ));
    }
    for c in NAME
        .captures_iter(&file.code[range.clone()])
        .filter(|_| deep > 0)
    {
        let name = c.get(1).or(c.get(2)).unwrap();
        let at = range.start + name.start();
        // One of this file before one of another. A property or function only here.
        let called =
            |p: &&(String, &File, Range<usize>)| p.0 == name.as_str() && !p.2.contains(&at);
        let own = pieces.iter().filter(|p| p.1.path == file.path).find(called);
        let other = || {
            pieces
                .iter()
                .find(called)
                .filter(|p| p.0.starts_with(char::is_uppercase))
        };
        if let Some((_, there, body)) = own.or_else(other) {
            found.push((at, entries(there, body.clone(), pieces, deep - 1)));
        }
    }
    // A button whose name is in a property.
    static LABEL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(?:Button|Label)\((?:\w+\.)?([a-z]\w+),").unwrap());
    for c in LABEL
        .captures_iter(&file.code[range.clone()])
        .filter(|_| deep > 0)
    {
        let (name, at) = (&c[1], range.start + c.get(1).unwrap().start());
        let own = pieces.iter().filter(|p| p.1.path == file.path);
        if let Some((_, there, body)) = own.into_iter().find(|p| p.0 == name) {
            found.push((at, entries(there, body.clone(), pieces, 0)));
        } else if let Some((_, says)) = FROM_RUST.iter().find(|(n, _)| *n == name) {
            let name = says.to_string();
            found.push((
                at,
                vec![Entry {
                    name,
                    place: file.place(at),
                    sides: Vec::new(),
                }],
            ));
        }
    }
    for (place, before, after) in elses(file, range) {
        for (at, entries) in &mut found {
            if before.contains(at) || after.contains(at) {
                entries
                    .iter_mut()
                    .for_each(|e| e.sides.push((place.clone(), after.contains(at))));
            }
        }
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().flat_map(|(_, e)| e).collect()
}

/// Every menu that opens by holding, and the "…" of the pages.
fn on_iphone() -> Vec<Menu> {
    let opens = Regex::new(r#"\.holdMenu \{|\bMenu\("More"[^)]*\) \{"#).unwrap();
    let pieces = pieces(&IPHONE);
    let mut found = Vec::new();
    for file in IPHONE.iter() {
        for m in opens.find_iter(&file.code) {
            let open = m.end() - 1;
            found.push(Menu {
                place: file.place(m.start()),
                entries: entries(file, open..closing(&file.code, open), &pieces, 5),
            });
        }
    }
    found
}

/// The menus of a cover, of a card in Downloads and of an episode.
fn on_desktop() -> Vec<Menu> {
    let actions = file(&DESKTOP, "src/downloads/actions.rs");
    let pieces = pieces(std::slice::from_ref(actions));
    let mut found = Vec::new();
    for name in ["menu_rows", "episode_rows"] {
        let (_, _, body) = pieces
            .iter()
            .find(|p| p.0 == name)
            .unwrap_or_else(|| panic!("{name} is gone: correct crates/alike"));
        found.push(Menu {
            place: format!("{} {name}", actions.path),
            entries: entries(actions, body.clone(), &pieces, 2),
        });
    }
    // Its rows are numbered, and named in a function that goes by the number.
    let card = file(&DESKTOP, "ui/card-menu.slint");
    let start = card
        .code
        .find("function label(")
        .expect("card-menu.slint names its rows in label()");
    let end = closing(&card.code, start + card.code[start..].find('{').unwrap());
    let row = Regex::new(r"i == (\d+)\s*\?").unwrap();
    let starts: Vec<(u32, usize)> = row
        .captures_iter(&card.code[start..end])
        .map(|c| (c[1].parse().unwrap(), start + c.get(0).unwrap().end()))
        .collect();
    let mut rows = Vec::new();
    for (i, (number, from)) in starts.iter().enumerate() {
        let to = starts.get(i + 1).map_or(end, |s| s.1);
        for t in card
            .texts
            .iter()
            .filter(|t| (*from..to).contains(&t.at) && is_read(&t.text))
        {
            // The last one has no number of its own.
            let last = i + 1 == starts.len() && card.code[*from..t.at].contains(" : \"");
            rows.push((
                if last { u32::MAX } else { *number },
                Entry {
                    name: t.text.clone(),
                    place: card.place(t.at),
                    sides: Vec::new(),
                },
            ));
        }
    }
    rows.sort_by_key(|(number, _)| *number);
    found.push(Menu {
        place: card.path.clone(),
        entries: rows.into_iter().map(|(_, e)| e).collect(),
    });
    found
}

/// What stands after something that belongs below it.
fn misplaced(entries: &[Entry]) -> Vec<String> {
    static RULES: LazyLock<Vec<Regex>> =
        LazyLock::new(|| ORDER.iter().map(|(_, r)| Regex::new(r).unwrap()).collect());
    let places: Vec<_> = entries
        .iter()
        .map(|e| {
            RULES
                .iter()
                .position(|r| r.is_match(&e.name.trim().to_lowercase()))
        })
        .collect();
    let deletes = Some(ORDER.len() - 1);
    let mut wrong = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let below = |&n: &usize| {
            places[n] > places[i]
                && (places[i].is_some() || places[n] == deletes)
                && !entry.excludes(&entries[n])
        };
        if let Some(n) = (0..i).find(below) {
            wrong.push(format!(
                "{} “{}” comes after “{}”",
                entry.place, entry.name, entries[n].name
            ));
        }
    }
    wrong
}

#[test]
fn every_menu_has_the_same_order() {
    let (iphone, desktop) = (on_iphone(), on_desktop());
    assert!(
        iphone.len() > 10 && iphone.iter().any(|m| m.entries.len() > 15),
        "the iPhone's menus are written in another way now"
    );
    let held = iphone
        .iter()
        .find(|m| m.place.contains("DownloadsView"))
        .map(|m| {
            m.entries
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>()
        });
    assert!(
        held.as_ref()
            .is_some_and(|names| names.starts_with(&["Play", "Play from Start"])
                && names.iter().any(|n| n.starts_with("Mark "))),
        "a download's menu is read as {held:?}"
    );
    for menu in &desktop {
        assert!(
            menu.entries.len() > 8,
            "{}: only {:?}",
            menu.place,
            menu.entries
        );
    }
    let wrong: BTreeSet<String> = iphone
        .iter()
        .chain(&desktop)
        .flat_map(|m| misplaced(&m.entries))
        .collect();
    let order: Vec<_> = ORDER.iter().map(|o| o.0).collect();
    none(
        wrong.into_iter().collect(),
        &format!("A title's menu goes {} (docs/DESIGN.md).", order.join(", ")),
    );
}

#[test]
fn finds_a_menu_in_another_order() {
    let wrong = |names: &[&str]| {
        misplaced(
            &names
                .iter()
                .map(|n| Entry {
                    name: n.to_string(),
                    place: String::new(),
                    sides: Vec::new(),
                })
                .collect::<Vec<_>>(),
        )
        .len()
    };
    assert_eq!(
        wrong(&[
            "Play",
            "Play from Start",
            "Mark Watched",
            "Add to Favourites",
            "Open Details",
            "Request",
            "Download",
            "Delete Download"
        ]),
        0
    );
    assert_eq!(wrong(&["Play", "Open Details", "Mark Watched"]), 1);
    assert_eq!(wrong(&["Play from start", "Resume from "]), 1);
    assert_eq!(
        wrong(&["Pause Download", "Delete Download", "Open in AniList"]),
        1
    );
}

/// Entries that `docs/ACTIONS.md` names in other words. (entry, how it is there)
const OTHER_WORDS: &[(&str, &str)] = &[
    ("Resume from ", "Resume"),
    ("Delete downloads", "Delete"),
    ("Mark episodes ◦", "Mark watched"),
    ("Resume from ◦%", "Resume"),
    ("Download ◦ newer file◦", "newer files"),
];
/// What a menu says beside its entries, and in the question that follows one.
const NO_ENTRY: &[&str] = &[
    // The end of "Pause Downloads".
    "Downloads",
    "Your copy is deleted first",
    "Downloads by itself soon. Your copy is deleted first",
    "Cancel",
    "Set",
    "◦ isn't possible. ◦",
];

/// The first cell of each row of the tables under `## app`.
fn rows(app: &str) -> Vec<Vec<String>> {
    let doc = std::fs::read_to_string(root().join("docs/ACTIONS.md")).unwrap();
    let part = doc
        .split("\n## ")
        .find(|p| p.starts_with(app))
        .unwrap_or_else(|| panic!("docs/ACTIONS.md has no part {app}"));
    part.lines()
        .filter_map(|l| l.strip_prefix('|')?.split('|').next())
        .map(words)
        .collect()
}

fn missing(menus: &[Menu], app: &str) -> BTreeSet<String> {
    let rows = rows(app);
    let mut wrong = BTreeSet::new();
    for Entry { name, place, .. } in menus
        .iter()
        .flat_map(|m| &m.entries)
        .filter(|e| !NO_ENTRY.contains(&e.name.as_str()))
    {
        let named = OTHER_WORDS
            .iter()
            .find(|(n, _)| n == name)
            .map_or(name.as_str(), |(_, there)| there);
        if !rows.iter().any(|r| names(r, named)) {
            wrong.insert(format!("“{name}” {place}"));
        }
    }
    wrong
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .map(Into::into)
        .collect()
}

/// "Remove from Favourites" is in "Add to or Remove from Favourites": its words, in their order.
fn names(row: &[String], entry: &str) -> bool {
    let mut left = row.iter();
    words(entry).iter().all(|w| left.any(|l| l == w))
}

#[test]
fn a_row_names_its_entries_only() {
    let row = words("Download, Pause, Resume, Try Again, Delete Download");
    assert!(names(&row, "Try Again") && names(&row, "Delete Download"));
    assert!(!names(&row, "Delete Title") && !names(&row, "Delete Again"));
}

#[test]
fn actions_md_knows_every_entry() {
    let mut wrong: Vec<String> = missing(&on_iphone(), "iPhone").into_iter().collect();
    wrong.extend(missing(&on_desktop(), "Desktop"));
    none(
        wrong,
        "An entry that docs/ACTIONS.md doesn't name. Add it there, and at each similar place in\nboth apps, or write there why it doesn't fit.",
    );
}

/// What an entry does, where its name isn't the same everywhere. The first that fits counts;
/// an entry that fits none goes by its own name.
const DOES: &[(&str, &str)] = &[
    ("Play", r"^(play|resume|resume from)$"),
    ("Mark watched up to here", r"^mark watched up to here$"),
    ("Mark watched", r"^mark\b|^(episodes|watched|unwatched)$"),
    ("Add to favourites", r" favourites$"),
    (
        "Open details",
        r"^(open|open details|episode details|show all episodes)$",
    ),
    ("Request", r"^request( more)?$"),
    ("Edit the entry on the list", r"^edit( list entry)?$"),
    ("Pause", r"^pause\b"),
    ("Resume the download", r"^(resume downloads?|try again)$"),
    ("Download again", r"^download (again|newer files?)$"),
    ("Auto-download", r"auto-download$|^number$"),
    (
        "Delete download",
        r"^delete( downloads?)?$|^delete download \(\)$",
    ),
];

/// Entries that only one app has in a menu, and why. `docs/ACTIONS.md` says more.
/// (menu, app, entry)
const ONLY_IN: &[(&str, &str, &str)] = &[
    // "Edit entry" does both there.
    ("cover", "iPhone", "add to planning"),
    ("cover", "iPhone", "add to another list"),
    // Nobody has decided yet whether the desktop gets it. The title's page has it.
    ("cover", "iPhone", "open in"),
    // The desktop goes to Downloads for these, with "Show in Downloads".
    ("cover", "iPhone", "Pause"),
    ("cover", "iPhone", "Resume the download"),
    ("cover", "iPhone", "Download again"),
    ("cover", "iPhone", "Delete download"),
    ("cover", "desktop", "show in downloads"),
    // Only the end of "Pause Download".
    ("download", "iPhone", "download"),
    // On the iPhone a button over the list starts it.
    ("download", "desktop", "select"),
    // Nobody has decided yet whether the iPhone gets it.
    ("download", "desktop", "delete watched episodes"),
];

/// What the entries of a menu do.
fn does(menu: &Menu) -> BTreeSet<String> {
    static RULES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
        DOES.iter()
            .map(|(does, r)| (*does, Regex::new(r).unwrap()))
            .collect()
    });
    menu.entries
        .iter()
        .filter(|e| !NO_ENTRY.contains(&e.name.as_str()))
        .map(|e| {
            let name = e.name.to_lowercase().replace(['◦', '%', '…'], "");
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            RULES
                .iter()
                .find(|(_, r)| r.is_match(&name))
                .map_or(name, |(does, _)| does.to_string())
        })
        .collect()
}

/// What only one of the two has: the app and the entry.
fn apart(iphone: &Menu, desktop: &Menu) -> Vec<(&'static str, String)> {
    let (iphone, desktop) = (does(iphone), does(desktop));
    let only = |app, a: &BTreeSet<String>, b: &BTreeSet<String>| {
        a.difference(b)
            .map(|e| (app, e.clone()))
            .collect::<Vec<_>>()
    };
    [
        only("iPhone", &iphone, &desktop),
        only("desktop", &desktop, &iphone),
    ]
    .concat()
}

#[test]
fn both_apps_offer_the_same() {
    let (iphone, desktop) = (on_iphone(), on_desktop());
    let find = |menus: &'_ [Menu], place: &str| {
        menus
            .iter()
            .position(|m| m.place.contains(place))
            .unwrap_or_else(|| panic!("no menu is in {place}: correct crates/alike"))
    };
    let mut wrong = Vec::new();
    let mut left: BTreeSet<_> = ONLY_IN.iter().collect();
    for (menu, there, here) in [
        ("cover", "Shared/Cards.swift", "card-menu.slint"),
        ("download", "Downloads/DownloadsView.swift", "menu_rows"),
        ("episode", "Browse/Episodes.swift", "episode_rows"),
    ] {
        let (there, here) = (
            &iphone[find(&iphone, there)],
            &desktop[find(&desktop, here)],
        );
        for (app, entry) in apart(there, here) {
            match ONLY_IN.iter().find(|o| **o == (menu, app, entry.as_str())) {
                Some(known) => drop(left.remove(known)),
                None => wrong.push(format!(
                    "Only the {app} has “{entry}” in the menu of a {menu}: {} and {}",
                    there.place, here.place
                )),
            }
        }
    }
    wrong.extend(
        left.iter()
            .map(|(menu, app, entry)| format!("Not only the {app} has “{entry}” in the menu of a {menu} any more: take it out of ONLY_IN")),
    );
    none(
        wrong,
        "Both apps offer the same in a menu. Add the entry to the other app too, or say in ONLY_IN\nand in docs/ACTIONS.md why it doesn't fit there.",
    );
}

#[test]
fn finds_an_entry_that_one_app_lacks() {
    let menu = |names: &[&str]| Menu {
        place: String::new(),
        entries: names
            .iter()
            .map(|n| Entry {
                name: n.to_string(),
                place: String::new(),
                sides: Vec::new(),
            })
            .collect(),
    };
    let iphone = menu(&["Resume", "Mark Watched", "Open Details", "Delete Downloads"]);
    let desktop = [
        "Resume from ◦%",
        "Mark ◦",
        "Show all episodes",
        "Delete download (◦)",
    ];
    assert!(apart(&iphone, &menu(&desktop)).is_empty());
    assert_eq!(
        apart(&iphone, &menu(&[&desktop[..], &["Rate"]].concat())),
        [("desktop", "rate".to_string())]
    );
    assert_eq!(
        apart(&iphone, &menu(&desktop[1..])),
        [("iPhone", "Play".to_string())]
    );
}
