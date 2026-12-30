//! The iPhone's shared parts and colours. The desktop's colours and spacing are checked by
//! `src/own_values.rs`.

use regex::Regex;

use crate::source::{File, IPHONE, Lang, none};

/// What only the shared part writes, where that is, and what to use elsewhere.
const PARTS: &[(&str, &str, &str)] = &[
    (
        r"\.contextMenu\b|\bcontextMenu \{",
        "ios/Kuragari/Shared/HoldMenu.swift",
        "holdMenu, or its symbols take the accent",
    ),
    (
        r"\bColor\.(red|green|yellow)\b|[(:?] ?\.(red|green|yellow)\b",
        "ios/Kuragari/Shared/Theme.swift",
        "Theme.danger, Theme.success or Theme.warning",
    ),
];

fn own(files: &[File]) -> Vec<String> {
    let mut found = Vec::new();
    for (pattern, home, instead) in PARTS {
        let pattern = Regex::new(pattern).unwrap();
        for file in files.iter().filter(|f| f.path != *home) {
            found.extend(
                pattern
                    .find_iter(&file.code)
                    .map(|m| format!("{}: use {instead}", file.place(m.start()))),
            );
        }
    }
    found
}

#[test]
fn the_iphone_uses_its_shared_parts() {
    none(
        own(&IPHONE),
        "A copy of what ios/Kuragari/Shared already has.",
    );
}

#[test]
fn finds_a_menu_and_a_colour_of_its_own() {
    let count = |src: &str| own(&[File::new("x", src, Lang::Swift)]).len();
    assert_eq!(count("x.contextMenu { a }"), 1);
    assert_eq!(
        count("x.holdMenu { a }.contentShape(.contextMenuPreview, b)"),
        0
    );
    assert_eq!(count(".tint(.red)"), 1);
    assert_eq!(count("on ? .green : .primary"), 1);
    assert_eq!(count(".tint(Theme.danger)"), 0);
}
