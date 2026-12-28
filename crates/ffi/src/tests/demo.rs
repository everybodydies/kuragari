//! The iPhone app's made-up server (`ios/Kuragari/Demo`) stands in for all of
//! [`crate::Kuragari`]. There is no object behind it, so the app would crash
//! on a function that it doesn't answer itself.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn files(dir: &Path, kind: &str) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            all.extend(files(&path, kind));
        } else if path.extension().is_some_and(|e| e == kind) {
            all.push(path);
        }
    }
    all
}

/// The name up to its "(".
fn name(code: &str) -> &str {
    code.split(['(', '<']).next().unwrap_or(code).trim()
}

/// `next_airing` is `nextAiring` in Swift.
fn swift(name: &str) -> String {
    let mut parts = name.split('_');
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |all, part| {
        let mut letters = part.chars();
        all + &letters.next().map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_default() + letters.as_str()
    })
}

/// The functions that `src` gives the app on `Kuragari`.
fn given(src: &str) -> Vec<String> {
    let mut names = Vec::new();
    let (mut exported, mut inside) = (false, false);
    for line in src.lines() {
        if inside {
            inside = line != "}";
            let code = line.strip_prefix("    pub ").map(|l| l.strip_prefix("async ").unwrap_or(l));
            names.extend(code.and_then(|l| l.strip_prefix("fn ")).map(|l| swift(name(l))));
        } else if line.starts_with("#[uniffi::export") {
            exported = true;
        } else if !line.starts_with("#[") {
            inside = exported && line == "impl Kuragari {";
            exported = false;
        }
    }
    names
}

#[test]
fn the_demo_answers_everything_the_app_can_ask() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path: &PathBuf| fs::read_to_string(path).expect("a source file");
    let rust: BTreeSet<String> = files(&here.join("src"), "rs").iter().flat_map(|f| given(&read(f))).filter(|n| n != "new").collect();
    assert!(rust.len() > 100, "found only {rust:?}");
    let demo: BTreeSet<String> = files(&here.join("../../ios/Kuragari/Demo"), "swift")
        .iter()
        .flat_map(|f| read(f).lines().filter_map(|l| Some(name(l.trim().strip_prefix("override func ")?).to_owned())).collect::<Vec<_>>())
        .collect();
    let missing: Vec<_> = rust.difference(&demo).collect();
    assert!(missing.is_empty(), "ios/Kuragari/Demo doesn't override {missing:?}, so the demo crashes on them");
}
