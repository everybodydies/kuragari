//! Keeps the screens on the shared design values. The test below fails when
//! a file in `ui/` gains a colour, spacing, corner size, animation time or
//! easing curve of its own instead of one from `ui/theme.slint`.
//!
//! The values that were there before are counted in `ui/own-values.txt`, for
//! all of `ui/` together, so moving code between files changes nothing. The
//! counts may only go down: after replacing some, run
//! `OWN_VALUES=lower cargo test --bin kuragari own_values`.
//!
//! A line that needs its own value says why: `// own value: <reason>`, at
//! its end or alone on the line above.
//!
//! What it can't be sure about (sizes, positions, a gap kept in a property)
//! it leaves alone: a miss is better than a false alarm.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const LIST: &str = "own-values.txt";
const MARK: &str = "own value:";

/// The curves the design uses. `ease-out-quint` is
/// cubic-bezier(0.22, 1, 0.36, 1), docs/design/motion.md's "out quint".
const CURVES: [&str; 4] = ["ease-out", "ease-in", "ease-in-out", "ease-out-quint"];
/// The colour names someone might reach for (`transparent` is fine).
const NAMED_COLOURS: [&str; 12] =
    ["black", "white", "red", "green", "blue", "yellow", "orange", "purple", "pink", "cyan", "gray", "grey"];

/// One value written out in a screen file.
#[derive(Debug, PartialEq)]
struct Own {
    kind: &'static str,
    value: String,
    line: usize,
}

/// `src` with comments and strings blanked out, byte for byte, so positions
/// and line numbers stay right. The code in a string's `\{…}` never holds a
/// design value, so it goes too, with any strings inside it.
pub(crate) fn code_only(src: &str) -> String {
    enum In {
        Text,
        Inserted,
        Line,
        Block,
    }
    let b = src.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    // What we're inside of, innermost last; empty in plain code.
    let mut inside: Vec<In> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let two = b.get(i..i + 2).unwrap_or_default();
        let mut len = 1;
        let mut push = None;
        match inside.last() {
            None | Some(In::Inserted) => {
                match b[i] {
                    b'/' if two == b"//" => push = Some(In::Line),
                    b'/' if two == b"/*" => (push, len) = (Some(In::Block), 2),
                    b'"' => push = Some(In::Text),
                    b'{' if !inside.is_empty() => push = Some(In::Inserted),
                    b'}' if !inside.is_empty() => drop(inside.pop()),
                    c if inside.is_empty() => {
                        out.push(c);
                        i += 1;
                        continue;
                    }
                    _ => {}
                }
            }
            Some(In::Text) if two == b"\\{" => (push, len) = (Some(In::Inserted), 2),
            Some(In::Text) if b[i] == b'\\' => len = 2,
            Some(In::Text) if b[i] == b'"' => drop(inside.pop()),
            Some(In::Line) if b[i] == b'\n' => drop(inside.pop()),
            // Slint's block comments nest.
            Some(In::Block) if two == b"/*" => (push, len) = (Some(In::Block), 2),
            Some(In::Block) if two == b"*/" => {
                inside.pop();
                len = 2;
            }
            _ => {}
        }
        inside.extend(push);
        for &c in &b[i..(i + len).min(b.len())] {
            out.push(if c == b'\n' { b'\n' } else { b' ' });
        }
        i += len;
    }
    String::from_utf8(out).expect("only whole characters are blanked or kept")
}

pub(crate) fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// The numbers with `unit` in `expr`, with where they start. A width it is
/// compared with (`root.width < 760px`) isn't a value it sets.
fn numbers<'a>(expr: &'a str, units: &[&str]) -> Vec<(usize, &'a str)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = expr[from..].find(|c: char| c.is_ascii_digit()).map(|p| p + from) {
        let end = expr[at..].find(|c: char| !c.is_ascii_alphanumeric() && c != '.').map_or(expr.len(), |p| p + at);
        from = end;
        let word = &expr[at..end];
        let unit = word.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
        let before = expr[..at].trim_end();
        // Part of a name (`sp-2`, `h2`, `#1c1c1c`), or compared with.
        let named = expr[..at].ends_with(|c: char| is_word(c) && c != '-' || c == '#' || c == '.')
            || expr[..at].strip_suffix('-').is_some_and(|b| b.ends_with(is_word));
        let compared = before.ends_with(['<', '>'])
            || ["<=", ">=", "==", "!="].iter().any(|op| before.ends_with(op))
            || expr[end..].trim_start().starts_with(['<', '>'])
            || ["==", "!="].iter().any(|op| expr[end..].trim_start().starts_with(op));
        if units.contains(&unit) && !named && !compared {
            found.push((at, word));
        }
    }
    found
}

/// Every whole word of `code` with where it starts, except members (`.name`).
fn words(code: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    code.split(|c: char| !is_word(c)).filter_map(move |w| {
        let start = at;
        at += w.len() + 1;
        (!w.is_empty() && !code[..start].ends_with(['.', '#'])).then_some((start, w))
    })
}

/// Every `name: value;` whose name passes `wanted`, as (start, value). Not
/// the `:` of a choice (`on ? root.radius : 10px`).
fn bindings<'a>(code: &'a str, wanted: impl Fn(&str) -> bool) -> Vec<(usize, &'a str)> {
    let mut found = Vec::new();
    for (colon, _) in code.match_indices(':') {
        let name_end = code[..colon].trim_end().len();
        let name_start = code[..name_end].rfind(|c: char| !is_word(c)).map_or(0, |p| p + 1);
        let before = code[..name_start].trim_end();
        let declares = before.is_empty() || before.ends_with([';', '{', '}', '>']);
        if !declares || !wanted(&code[name_start..name_end]) {
            continue;
        }
        let end = code[colon..].find([';', '{', '}']).map_or(code.len(), |p| p + colon);
        found.push((colon + 1, &code[colon + 1..end]));
    }
    found
}

fn is_spacing(name: &str) -> bool {
    ["spacing", "padding"].iter().any(|p| name.strip_prefix(p).is_some_and(|r| r.is_empty() || r.starts_with('-')))
}

fn is_radius(name: &str) -> bool {
    name == "radius" || (name.starts_with("border-") && name.ends_with("-radius"))
}

/// The values `src` writes out itself, except on lines that say why.
fn own_values(src: &str) -> Vec<Own> {
    let code = code_only(src);
    let mut found = Vec::new();
    let mut add = |kind, at: usize, value: &str| {
        found.push(Own { kind, value: value.to_ascii_lowercase(), line: code[..at].matches('\n').count() + 1 });
    };

    for (at, _) in code.match_indices('#') {
        let len = code[at + 1..].find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(code.len() - at - 1);
        if [3, 4, 6, 8].contains(&len) {
            add("colour", at, &code[at..=at + len]);
        }
    }
    for (at, w) in words(&code) {
        let after = &code[at + w.len()..];
        let made = ["rgb", "rgba", "hsv", "oklch"].contains(&w) && after.starts_with('(');
        let named = NAMED_COLOURS.contains(&w) && !after.trim_start().starts_with(':');
        if made || named || (w == "Colors" && after.starts_with('.')) {
            let end = after.find([';', ')', ',', '}', '\n']).unwrap_or(after.len());
            let value: String = code[at..at + w.len() + if named { 0 } else { end }].split_whitespace().collect();
            add("colour", at, &value);
        }
    }
    for (kind, wanted) in [("spacing", is_spacing as fn(&str) -> bool), ("corner", is_radius)] {
        for (start, value) in bindings(&code, wanted) {
            for (at, n) in numbers(value, &["px"]) {
                if n.trim_end_matches("px").parse::<f32>() != Ok(0.0) {
                    add(kind, start + at, n);
                }
            }
        }
    }
    // A Timer's interval is behaviour, not motion. 0 and 1 ms mean "at once".
    let waits: Vec<_> = bindings(&code, |n| n == "interval").iter().map(|(s, v)| *s..s + v.len()).collect();
    for (at, n) in numbers(&code, &["ms", "s"]) {
        if !["0ms", "1ms", "0s"].contains(&n) && !waits.iter().any(|w| w.contains(&at)) {
            add("time", at, n);
        }
    }
    for (at, w) in words(&code) {
        if ["cubic-bezier", "spring"].contains(&w) && code[at + w.len()..].starts_with('(') {
            let end = code[at..].find(')').map_or(code.len(), |p| at + p + 1);
            let curve: String = code[at..end].split_whitespace().collect();
            add("curve", at, &curve);
        } else if (w == "ease" || w.starts_with("ease-")) && !CURVES.contains(&w) {
            add("curve", at, w);
        }
    }

    // The marker is read from the source: `code` has no comments left.
    let lines: Vec<&str> = src.lines().collect();
    let explains = |l: &str| {
        l.split_once("//").and_then(|(_, c)| c.split_once(MARK)).is_some_and(|(_, why)| !why.trim().is_empty())
    };
    found.retain(|o| {
        let above = o.line.checked_sub(2).map_or("", |i| lines[i]);
        !explains(lines[o.line - 1]) && !(above.trim_start().starts_with("//") && explains(above))
    });
    found
}

type Counts = BTreeMap<(String, String), usize>;

fn read_list(text: &str) -> Counts {
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with("//"))
        .map(|l| {
            let mut w = l.split(' ');
            match (w.next(), w.next(), w.next().and_then(|n| n.parse().ok()), w.next()) {
                (Some(kind), Some(value), Some(n), None) => ((kind.into(), value.into()), n),
                _ => panic!("ui/{LIST}: expected `kind value count`, found `{l}`"),
            }
        })
        .collect()
}

fn write_list(counts: &Counts) -> String {
    let mut out = String::from(
        "// Values the screens write out themselves instead of using ui/theme.slint,\n\
         // and how often. Checked by src/own_values.rs. Never raise a number or add\n\
         // a line; `OWN_VALUES=lower cargo test --bin kuragari own_values` lowers them.\n",
    );
    for ((kind, value), n) in counts {
        let _ = writeln!(out, "{kind} {value} {n}");
    }
    out
}

/// What to use instead: the Theme values with the same value where there are
/// any, else the ones of that kind.
fn instead(kind: &str, value: &str, theme: &str) -> String {
    let (ty, wanted): (&str, fn(&str) -> bool) = match kind {
        "colour" => ("<color>", |_| true),
        "spacing" => ("<length>", |n| n.starts_with("sp-")),
        "corner" => ("<length>", |n| n.starts_with("radius-")),
        "time" => ("<duration>", |_| true),
        _ => return "ease-out-quint for movement, ease-out for fades, ease-in for leaving".into(),
    };
    let tokens: Vec<(&str, &str)> = theme
        .lines()
        .filter_map(|l| l.trim().strip_prefix("out property ")?.strip_prefix(ty)?.split_once(';'))
        .filter_map(|(l, _)| l.split_once(':'))
        .map(|(n, v)| (n.trim(), v.trim()))
        .filter(|(n, _)| wanted(n))
        .collect();
    let same: Vec<_> = tokens.iter().filter(|(_, v)| *v == value).map(|(n, _)| format!("Theme.{n}")).collect();
    if !same.is_empty() {
        return format!("{}, the same value", same.join(" or "));
    }
    let names = || tokens.iter().map(|(n, _)| format!("Theme.{n}")).collect::<Vec<_>>().join(", ");
    let values = || tokens.iter().map(|(n, v)| format!("Theme.{n} ({v})")).collect::<Vec<_>>().join(", ");
    match kind {
        "colour" => "a colour from ui/theme.slint, or one of them with .with-alpha()".into(),
        "time" => names(),
        "corner" => format!("{}, or self.height / 2 for round ends", values()),
        _ => values(),
    }
}

pub(crate) fn ui_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("ui")
}

#[test]
fn screens_add_no_design_values_of_their_own() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(ui_dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "slint") && !p.ends_with("theme.slint"))
        .collect();
    files.sort();
    let mut places: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for path in &files {
        let name = path.file_name().unwrap().to_string_lossy();
        for o in own_values(&std::fs::read_to_string(path).unwrap()) {
            places.entry((o.kind.into(), o.value)).or_default().push(format!("ui/{name}:{}", o.line));
        }
    }
    let now: Counts = places.iter().map(|(k, v)| (k.clone(), v.len())).collect();

    let list = ui_dir().join(LIST);
    let lower = std::env::var("OWN_VALUES").is_ok_and(|v| v == "lower");
    // Without a list, lowering starts one from what is there now.
    let mut allowed = if lower && !list.exists() { now.clone() } else { read_list(&std::fs::read_to_string(&list).unwrap()) };
    if lower {
        for (k, n) in &mut allowed {
            *n = (*n).min(now.get(k).copied().unwrap_or(0));
        }
        allowed.retain(|_, n| *n > 0);
        std::fs::write(&list, write_list(&allowed)).unwrap();
    }

    let theme = std::fs::read_to_string(ui_dir().join("theme.slint")).unwrap();
    let mut said = String::new();
    for (key, at) in &places {
        let (kind, value) = key;
        let had = allowed.get(key).copied().unwrap_or(0);
        if at.len() > had {
            let _ = writeln!(said, "\n{kind} {value}: {} more than before. Use {}.", at.len() - had, instead(kind, value, &theme));
            if had > 0 {
                let _ = writeln!(said, "  Yours is one of these; `git diff origin/main -- ui` shows which:");
            }
            let _ = writeln!(said, "  {}", at.join(" "));
        }
    }
    assert!(
        said.is_empty(),
        "\nA screen has a design value of its own. Use the one in ui/theme.slint, or the\n\
         shared part that already has it (ui/components.slint). If this one really must\n\
         differ, end its line with `// own value: <why>`.\n{said}"
    );
}

fn found(src: &str) -> Vec<(&'static str, String)> {
    own_values(src).into_iter().map(|o| (o.kind, o.value)).collect()
}

#[test]
fn finds_values_a_screen_writes_out() {
    let one = |src: &str, kind, value: &str| assert_eq!(found(src), [(kind, value.to_string())], "{src}");
    one("background: #1C1C1C;", "colour", "#1c1c1c");
    one("background: root.on ? Theme.bg : #fff;", "colour", "#fff");
    one("padding-left: 10px;", "spacing", "10px");
    one("spacing: root.narrow\n  ? Theme.sp-2 : 14px;", "spacing", "14px");
    one("border-top-left-radius: 7px;", "corner", "7px");
    one("animate x { duration: Theme.ms(170ms); easing: ease-out-quint; }", "time", "170ms");
    one("in property <duration> fade: 0.3s;", "time", "0.3s");
    one("background: black;", "colour", "black");
    one("color: rgb(255, 0, 0);", "colour", "rgb(255");
    one("color: Colors.red;", "colour", "colors.red");
    one("easing: ease-out-bounce;", "curve", "ease-out-bounce");
    one("easing: spring(1, 0.5);", "curve", "spring(1,0.5)");
    one("border-radius: root.on ? root.radius : 10px;", "corner", "10px");
    one("animate x { duration: Theme.fast; easing: cubic-bezier(0.22, 1, 0.36, 1); }", "curve", "cubic-bezier(0.22,1,0.36,1)");
}

#[test]
fn leaves_everything_else_alone() {
    for src in [
        "padding: Theme.sp-3; border-radius: Theme.radius-card; background: Theme.surface;",
        "padding-top: 0px; spacing: 0px;",
        "padding-left: root.width < 760px ? Theme.sp-2 : Theme.sp-5;",
        "border-radius: self.height / 2;",
        "background: transparent; color: Theme.accent.with-alpha(0.4);",
        "width: 240px; x: 14px; height: 1px; drop-shadow-blur: 20px; border-width: 1px;",
        "// was #ff0000, spacing: 10px, 200ms",
        "/* padding: 3px; /* 90ms */ #123456 */",
        "text: \"Issue #123456 took 200ms\"; title: \"\\\"#fff\\\"\";",
        "text: \"\\{root.n} of 12s\";",
        r##"text: "\{root.a ? "5s left" : "#fff"} spacing: 3px"; x: 1px;"##,
        "width: root.on ? root.radius : 10px;",
        "background: Prefs.black-background ? transparent : Theme.bg; if root.white : Rectangle { }",
        "easing: linear; ease-in-out",
        "Timer { interval: 400ms; running: true; }",
        "animate x { duration: root.on ? Theme.ms(Theme.slow) : 0ms; delay: 0ms; easing: ease-in; }",
        "row2s := Rectangle { } h2 := Text { }",
        "background: #1c1c1c; // own value: matches the video frame",
        "// own value: the player's own ground\nbackground: #1c1c1c;",
    ] {
        assert_eq!(found(src), [], "{src}");
    }
}

#[test]
fn an_exception_needs_a_reason_and_covers_one_line() {
    assert_eq!(found("spacing: 10px; // own value:").len(), 1);
    assert_eq!(found("spacing: 10px; // own value: fits the ring\npadding: 10px;").len(), 1);
}

#[test]
fn names_the_line_and_the_replacement() {
    assert_eq!(own_values("a;\n\nspacing: 1px +\n 10px;").iter().map(|o| o.line).collect::<Vec<_>>(), [3, 4]);
    let theme = "    out property <length> sp-2: 8px;\n    out property <length> size-body: 8px;\n    out property <color> bg: #070707;  // ground\n";
    assert_eq!(instead("spacing", "8px", theme), "Theme.sp-2, the same value");
    assert_eq!(instead("spacing", "9px", theme), "Theme.sp-2 (8px)");
    assert_eq!(instead("colour", "#070707", theme), "Theme.bg, the same value");
}
