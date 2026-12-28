//! Finds sections a page forgets when it works out how far it scrolls.
//!
//! In Slint an element with a `y` of its own doesn't count towards its
//! parent's height. A layout that rises into place sets one, so its parent
//! has to take the height by name (`preferred-height: sections.preferred-height`).
//! Without it the page ends too early and what is below can't be reached: the
//! details page once stopped at "Written by".

use crate::own_values::{code_only, is_word, ui_dir};

/// The lines of `src` where a layout sets its own `y` but nothing gives its
/// height: it has none itself, and no one asks for its preferred height.
fn lost_heights(src: &str) -> Vec<usize> {
    let code = code_only(src);
    let mut found = Vec::new();
    for (at, open) in code.match_indices("Layout {") {
        let body = &code[at + open.len()..];
        if !(sets(body, "y") && !sets(body, "height")) {
            continue;
        }
        let kind = code[..at].rfind(|c: char| !is_word(c)).map_or(0, |p| p + 1);
        let name = code[..kind].trim_end().strip_suffix(":=").map(str::trim_end).map(|b| &b[b.rfind(|c: char| !is_word(c)).map_or(0, |p| p + 1)..]);
        let asked = name.is_some_and(|n| {
            code.match_indices(&format!("{n}.preferred-height")).any(|(p, _)| !code[..p].ends_with(|c: char| is_word(c) || c == '.'))
        });
        if !asked {
            found.push(code[..at].matches('\n').count() + 1);
        }
    }
    found
}

/// Whether the element whose `body` this is sets `property` itself, not
/// something inside it.
fn sets(body: &str, property: &str) -> bool {
    let mut depth = 0;
    let mut start = 0;
    for (i, c) in body.char_indices() {
        match c {
            ':' if depth == 0 && body[start..i].trim() == property => return true,
            '{' => depth += 1,
            '}' if depth == 0 => return false,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 && matches!(c, ';' | '}') {
            start = i + 1;
        }
    }
    false
}

#[test]
fn every_moving_section_counts_in_its_page() {
    let mut said = Vec::new();
    for entry in std::fs::read_dir(ui_dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "slint") {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            said.extend(lost_heights(&std::fs::read_to_string(&path).unwrap()).iter().map(|line| format!("ui/{name}:{line}")));
        }
    }
    assert!(
        said.is_empty(),
        "\nThese layouts set their own `y`, so what holds them has no height and the page\n\
         stops scrolling too early. Name the layout, and on its parent set\n\
         `min-height: name.min-height; preferred-height: name.preferred-height;`.\n{}",
        said.join("\n")
    );
}

#[test]
fn finds_a_layout_whose_height_is_lost() {
    let rising = "y: root.arrived ? 0px : 8px; animate y { duration: 1ms; } Text { height: 1px; }";
    for (src, lost) in [
        (format!("Rectangle {{\n VerticalLayout {{ {rising} }} }}"), vec![2]),
        (format!("Rectangle {{ col := VerticalLayout {{ {rising} }} }}"), vec![1]),
        (format!("Rectangle {{ height: other-col.preferred-height; col := VerticalLayout {{ {rising} }} }}"), vec![1]),
        (format!("Rectangle {{ preferred-height: col.preferred-height; col := VerticalLayout {{ {rising} }} }}"), vec![]),
        (format!("VerticalLayout {{ {rising} height: self.preferred-height; }}"), vec![]),
        ("VerticalLayout { spacing: 1px; Rectangle { y: 1px; } }".into(), vec![]),
    ] {
        assert_eq!(lost_heights(&src), lost, "{src}");
    }
}
