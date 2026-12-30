//! Reads the code of both apps: its texts, and the code without its comments.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

/// Stands in a text for what the code puts there, "Open in ◦".
pub const HOLE: char = '◦';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Slint,
    Rust,
    Swift,
}

/// A text in quotes.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    /// Where its first quote is in the code.
    pub at: usize,
    pub text: String,
}

/// A file of an app.
pub struct File {
    /// "ui/home.slint"
    pub path: String,
    /// Without comments, tests and what goes to the log, each blanked out byte for byte.
    pub code: String,
    pub texts: Vec<Text>,
}

impl File {
    pub fn new(path: &str, src: &str, lang: Lang) -> File {
        let mut reader = Reader {
            src,
            lang,
            code: src.as_bytes().to_vec(),
            texts: Vec::new(),
        };
        reader.read();
        let code = String::from_utf8(reader.code).expect("only whole characters are blanked");
        let mut texts = reader.texts;
        texts.sort_by_key(|t| t.at);
        File {
            path: path.into(),
            code,
            texts,
        }
    }

    /// "ui/home.slint:12"
    pub fn place(&self, at: usize) -> String {
        format!(
            "{}:{}",
            self.path,
            self.code[..at].matches('\n').count() + 1
        )
    }

    /// The text that starts at `at`.
    pub fn text_at(&self, at: usize) -> Option<&str> {
        self.texts
            .binary_search_by_key(&at, |t| t.at)
            .ok()
            .map(|i| self.texts[i].text.as_str())
    }
}

struct Reader<'a> {
    src: &'a str,
    lang: Lang,
    code: Vec<u8>,
    texts: Vec<Text>,
}

impl Reader<'_> {
    fn blank(&mut self, from: usize, to: usize) {
        for b in &mut self.code[from..to] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    }

    fn read(&mut self) {
        static TESTS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"#\[cfg\(test\)\]\s*(pub(\(\w+\))? )?mod \w+ \{").unwrap()
        });
        static RAW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r##"^b?r(#*)""##).unwrap());
        static LOG: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^((log::\w+|e?println|panic|debug_assert)!\(|\.expect\()").unwrap()
        });
        // A character in quotes, not a lifetime.
        static CHAR: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^'(\\[^']+|\\'|[^\\'])'").unwrap());

        let src = self.src;
        let mut end = src.len();
        if self.lang == Lang::Rust
            && let Some(tests) = TESTS.find(src)
        {
            // Tests stand at the end of a file.
            end = tests.start();
            self.blank(end, src.len());
        }
        let mut at = 0;
        while at < end {
            let rest = &src[at..];
            if rest.starts_with("//") {
                let to = rest.find('\n').map_or(src.len(), |n| at + n);
                self.blank(at, to);
                at = to;
            } else if rest.starts_with("/*") {
                let to = self.comment(at);
                self.blank(at, to);
                at = to;
            } else if self.lang == Lang::Swift && rest.starts_with("\"\"\"") {
                let to = rest[3..].find("\"\"\"").map_or(src.len(), |n| at + n + 6);
                self.texts.push(Text {
                    at,
                    text: src[at + 3..to - 3].trim().into(),
                });
                at = to;
            } else if rest.starts_with('"') {
                at = self.quoted(at);
            } else if self.lang == Lang::Rust {
                let word = src[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_');
                if let Some(raw) = RAW.captures(rest).filter(|_| !word) {
                    let from = at + raw[0].len();
                    let close = format!("\"{}", &raw[1]);
                    let to = src[from..].find(&close).map_or(src.len(), |n| from + n);
                    at = (to + close.len()).min(src.len());
                } else if let Some(log) = LOG
                    .find(rest)
                    .filter(|l| !word || l.as_str().starts_with('.'))
                {
                    let to = self.closing(at + log.end());
                    self.blank(at, to);
                    self.texts.retain(|t| t.at < at);
                    at = to;
                } else if let Some(c) = CHAR.find(rest) {
                    at += c.end();
                } else {
                    at += rest.chars().next().map_or(1, char::len_utf8);
                }
            } else {
                at += rest.chars().next().map_or(1, char::len_utf8);
            }
        }
    }

    /// After the comment that starts at `at`. They nest.
    fn comment(&self, at: usize) -> usize {
        let (mut at, mut deep) = (at + 2, 1);
        while deep > 0 {
            let Some(next) = self.src[at..].find(['/', '*']).map(|n| at + n) else {
                return self.src.len();
            };
            let two = &self.src.as_bytes()[next..(next + 2).min(self.src.len())];
            (at, deep) = match two {
                b"/*" => (next + 2, deep + 1),
                b"*/" => (next + 2, deep - 1),
                _ => (next + 1, deep),
            };
        }
        at
    }

    /// After the bracket that closes the one before `at`.
    fn closing(&mut self, mut at: usize) -> usize {
        let mut deep = 1;
        while deep > 0 && at < self.src.len() {
            match self.src.as_bytes()[at] {
                b'"' => {
                    at = self.quoted(at);
                    continue;
                }
                b'(' | b'{' => deep += 1,
                b')' | b'}' => deep -= 1,
                _ => {}
            }
            at += 1;
        }
        at
    }

    /// Keeps the text whose first quote is at `start`, and those in its holes.
    fn quoted(&mut self, start: usize) -> usize {
        let src = self.src;
        let mut text = String::new();
        let mut at = start + 1;
        while let Some(c) = src[at..].chars().next() {
            let rest = &src[at..];
            if c == '"' {
                at += 1;
                break;
            }
            // In Rust any text may have a bracket, and only some are filled in.
            let filled = |rest: &str| {
                self.lang != Lang::Rust || rest.find('}') < rest.find('"') && rest.contains('}')
            };
            let opens = match self.lang {
                Lang::Slint => "\\{",
                Lang::Swift => "\\(",
                Lang::Rust => "{",
            };
            if rest.starts_with("{{") && self.lang == Lang::Rust {
                text.push('{');
                at += 2;
            } else if rest.starts_with(opens) && filled(rest) {
                text.push(HOLE);
                at = self.closing(at + opens.len());
            } else if let Some(code) = rest.strip_prefix("\\u{") {
                let (hex, _) = code.split_once('}').unwrap_or((code, ""));
                text.extend(u32::from_str_radix(hex, 16).ok().and_then(char::from_u32));
                at += "\\u{}".len() + hex.len();
            } else if rest.starts_with("\\\n") {
                at += 2;
                at += src[at..].len() - src[at..].trim_start().len();
            } else if c == '\\' {
                let next = rest[1..].chars().next().unwrap_or(' ');
                text.push(if matches!(next, 'n' | 't' | 'r') {
                    ' '
                } else {
                    next
                });
                at += 1 + next.len_utf8();
            } else {
                text.push(c);
                at += c.len_utf8();
            }
        }
        self.texts.push(Text { at: start, text });
        at
    }
}

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn collect(folder: &str, found: &mut Vec<File>) {
    let mut inside: Vec<_> = std::fs::read_dir(root().join(folder))
        .unwrap()
        .map(|e| e.unwrap())
        .collect();
    inside.sort_by_key(|e| e.file_name());
    for entry in inside {
        let name = entry.file_name().into_string().unwrap();
        let path = format!("{folder}/{name}");
        if entry.file_type().unwrap().is_dir() {
            // Made-up data, the previews' own window, and what isn't ours.
            if !["ios/Kuragari/Demo", "src/bin", "crates/alike"].contains(&path.as_str())
                && !["target", "tests", "examples"].contains(&&*name)
            {
                collect(&path, found);
            }
            continue;
        }
        let lang = match name.rsplit_once('.') {
            Some((_, "slint")) => Lang::Slint,
            Some((_, "rs")) => Lang::Rust,
            Some((_, "swift")) => Lang::Swift,
            _ => continue,
        };
        // Files that are only tests.
        if !name.ends_with("tests.rs") && path != "src/own_values.rs" {
            found.push(File::new(
                &path,
                &std::fs::read_to_string(entry.path())
                    .unwrap()
                    .replace("\r\n", "\n"),
                lang,
            ));
        }
    }
}

fn all(folders: &[&str]) -> Vec<File> {
    let mut found = Vec::new();
    folders.iter().for_each(|f| collect(f, &mut found));
    assert!(found.len() > 5, "no code in {folders:?}");
    found
}

/// The desktop app's own code.
pub static DESKTOP: LazyLock<Vec<File>> = LazyLock::new(|| all(&["ui", "src"]));
/// The iPhone app's own code.
pub static IPHONE: LazyLock<Vec<File>> = LazyLock::new(|| all(&["ios/Kuragari"]));
/// What both apps are built on, and the iPhone's side of it.
pub static SHARED: LazyLock<Vec<File>> = LazyLock::new(|| all(&["crates"]));

pub fn file<'a>(files: &'a [File], path: &str) -> &'a File {
    files
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("{path} is gone: correct crates/alike"))
}

/// Whether someone reads it. Keys and names in the code have no space and start small.
pub fn is_read(text: &str) -> bool {
    let text = text.trim();
    text.chars().filter(|c| c.is_alphabetic()).count() > 1
        && (text.starts_with(char::is_uppercase) || text.contains(' '))
}

/// Fails with all of `wrong`, and with the reason why they are.
#[track_caller]
pub fn none(wrong: Vec<String>, why: &str) {
    assert!(wrong.is_empty(), "\n{why}\n\n  {}\n", wrong.join("\n  "));
}

fn read(src: &str, lang: Lang) -> Vec<String> {
    File::new("x", src, lang)
        .texts
        .into_iter()
        .map(|t| t.text)
        .collect()
}

#[test]
fn reads_the_texts_of_each_language() {
    assert_eq!(
        read(
            r#"text: "Open in " + a; // "no"
        b: "\{root.on ? "On" : "Off"} now";"#,
            Lang::Slint
        ),
        ["Open in ", "◦ now", "On", "Off"]
    );
    assert_eq!(
        read(
            r#"Text("Open in \(one.name("x")) now") /* "a" /* "b" */ */ Text("\u{201c}Hi\u{201d}")"#,
            Lang::Swift
        ),
        ["Open in ◦ now", "x", "“Hi”"]
    );
    assert_eq!(read("Text(\"\"\"\n  Two\n  \"\"\")", Lang::Swift), ["Two"]);
    assert_eq!(
        read(
            r##"f("{n} new", '"', r#"raw "x""#); fn a<'a>() { "It's {{" }"##,
            Lang::Rust
        ),
        ["◦ new", "It's {"]
    );
    assert_eq!(read(r#"a("{"); b("Retry")"#, Lang::Rust), ["{", "Retry"]);
    assert_eq!(read("\"one \\\n    two\"", Lang::Rust), ["one two"]);
}

#[test]
fn leaves_out_the_log_and_the_tests() {
    let src = "log::warn!(\"a ({x})\", f(\"b\")); \"c\"\n#[cfg(test)]\nmod tests { \"d\" }";
    assert_eq!(read(src, Lang::Rust), ["c"]);
}

#[test]
fn a_place_is_the_line_in_the_file() {
    let file = File::new("ui/a.slint", "// é\n\ntext: \"Hi\";", Lang::Slint);
    assert_eq!(file.place(file.texts[0].at), "ui/a.slint:3");
    assert_eq!(file.text_at(file.texts[0].at), Some("Hi"));
}
