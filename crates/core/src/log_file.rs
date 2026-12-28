//! The log file that both apps write, so there is something to send when a
//! problem is reported. It holds no tokens and no logins.
//!
//! What was logged before the file got too large is in `kuragari.old.log`.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::address::without_login;

const NAME: &str = "kuragari.log";
const OLD_NAME: &str = "kuragari.old.log";
/// Of each of the two files.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// All that is in the files in `dir`, the oldest first.
pub fn whole(dir: &Path) -> String {
    let read = |name| std::fs::read(dir.join(name)).unwrap_or_default();
    String::from_utf8_lossy(&[read(OLD_NAME), read(NAME)].concat()).into_owned()
}

/// The file, and the one with what came before it.
pub struct LogFile {
    dir: PathBuf,
    file: File,
    len: u64,
    max: u64,
}

impl LogFile {
    /// `max`: bytes, of each of the two.
    pub fn open(dir: &Path, max: u64) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let file = File::options().create(true).append(true).open(dir.join(NAME))?;
        let len = file.metadata()?.len();
        Ok(LogFile { dir: dir.to_owned(), file, len, max })
    }

    /// Adds `record`, without tokens and logins.
    pub fn add(&mut self, record: &str) -> io::Result<()> {
        self.write(without_secrets(record).as_bytes())
    }

    fn write(&mut self, record: &[u8]) -> io::Result<()> {
        if self.len > 0 && self.len + record.len() as u64 > self.max {
            // Where that fails (somebody deleted the file) it goes on in a new one.
            let _ = std::fs::rename(self.dir.join(NAME), self.dir.join(OLD_NAME));
            *self = Self::open(&self.dir, self.max)?;
        }
        self.file.write_all(record)?;
        self.len += record.len() as u64;
        Ok(())
    }
}

/// What comes before a secret, in an address, a header or JSON.
const SECRETS: [&str; 8] = ["apikey", "api_key", "api-key", "token", "authorization", "password", "pw", "secret"];

/// `text` without tokens and logins in addresses. Nothing should log them;
/// this is for what slips through, as the file is made to be sent to others.
pub fn without_secrets(text: &str) -> String {
    let words: String =
        text.split_inclusive(char::is_whitespace).map(|w| if w.contains("://") { without_logins(w) } else { w.to_owned() }).collect();
    let lower = words.to_ascii_lowercase();
    let (mut out, mut done) = (String::new(), 0);
    while let Some(name) = SECRETS.iter().filter_map(|s| Some(lower[done..].find(s)? + done + s.len())).min() {
        let value = secret_after(&lower[name..]).map_or(name..name, |r| name + r.start..name + r.end);
        out.push_str(&words[done..value.start]);
        if !value.is_empty() {
            out.push_str("[removed]");
        }
        done = value.end;
    }
    out + &words[done..]
}

/// Where the secret is in `rest`, which follows its name: after a `=` or `:`,
/// maybe in quotes.
fn secret_after(rest: &str) -> Option<std::ops::Range<usize>> {
    let quote = |c: char| "\"'\\".contains(c);
    let value = rest.trim_start_matches(quote).trim_start().strip_prefix(['=', ':'])?.trim_start_matches([' ', '\t']);
    let value = value.strip_prefix("some(").unwrap_or(value);
    // In quotes it can have anything in it.
    let quoted = value.starts_with(quote);
    let value = value.trim_start_matches(quote);
    // The kind of an Authorization header; what follows it is the secret. (After
    // "MediaBrowser" comes a list with a name for each value.)
    let value = ["bearer ", "basic "].iter().find_map(|kind| value.strip_prefix(kind)).unwrap_or(value);
    let len = value.find(|c: char| quote(c) || !quoted && (c.is_whitespace() || "&,;#<>()[]{}`".contains(c))).unwrap_or(value.len());
    let start = rest.len() - value.len();
    Some(start..start + len)
}

/// [`without_login`] for each address in `word`.
fn without_logins(word: &str) -> String {
    let mut parts = word.split_inclusive("://");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        out.push_str(without_login(&format!("://{part}")).trim_start_matches("://"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_and_logins_stay_out() {
        for (text, safe) in [
            ("GET http://h/a.m3u8?ApiKey=SECRET&x=1 failed\n", "GET http://h/a.m3u8?ApiKey=[removed]&x=1 failed\n"),
            ("(https://me:SECRET@host/a?api_key=SECRET)", "(https://host/a?api_key=[removed])"),
            ("\"http://a\",\"http://me:SECRET@b/c\"", "\"http://a\",\"http://b/c\""),
            ("code?access_token=SECRET\n", "code?access_token=[removed]\n"),
            ("MediaBrowser Client=\"K\", Token=\"SECRET\"", "MediaBrowser Client=\"K\", Token=\"[removed]\""),
            ("Authorization: Bearer SECRET\nnext", "Authorization: Bearer [removed]\nnext"),
            ("authorization: MediaBrowser Token=\"SECRET\"", "authorization: [removed] Token=\"[removed]\""),
            (r#"{"access_token": "SECRET", "n": 1}"#, r#"{"access_token": "[removed]", "n": 1}"#),
            (r#""{\"refresh_token\":\"SECRET\"}""#, r#""{\"refresh_token\":\"[removed]\"}""#),
            (r#"{"Username":"me","Pw":"SECRET"}"#, r#"{"Username":"me","Pw":"[removed]"}"#),
            (r#"{"Pw":"SEC RET&{SECRET}","x":1}"#, r#"{"Pw":"[removed]","x":1}"#),
            ("access_token: Some(\"SECRET\")", "access_token: Some(\"[removed]\")"),
            ("http://h/QuickConnect/Connect?secret=SECRET", "http://h/QuickConnect/Connect?secret=[removed]"),
            ("X-Api-Key: SECRET", "X-Api-Key: [removed]"),
            ("the token has expired: sign in again", "the token has expired: sign in again"),
            ("Tökens ünd mehr, mail@host at http://h/@me", "Tökens ünd mehr, mail@host at http://h/@me"),
            ("token=", "token="),
        ] {
            assert_eq!(without_secrets(text), safe);
        }
    }

    #[test]
    fn a_full_file_makes_room_and_keeps_the_part_before() {
        let dir = std::env::temp_dir().join(format!("kuragari-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let read = |name| std::fs::read_to_string(dir.join(name)).unwrap_or_default();

        let mut log = LogFile::open(&dir, 10).unwrap();
        log.add("longer than all of it\n").unwrap();
        log.add("one\n").unwrap();
        log.add("two\n").unwrap();
        assert_eq!(read(OLD_NAME), "longer than all of it\n");
        drop(log);
        // The next start goes on where this one stopped.
        let mut log = LogFile::open(&dir, 10).unwrap();
        assert_eq!(read(NAME), "one\ntwo\n");
        log.add("three\n").unwrap();
        assert_eq!((read(OLD_NAME).as_str(), read(NAME).as_str()), ("one\ntwo\n", "three\n"));
        // Somebody deleted it: once full, it goes on in a new one.
        std::fs::remove_file(dir.join(NAME)).unwrap();
        log.add("four\n").unwrap();
        log.add("five\n").unwrap();
        assert_eq!(read(NAME), "four\nfive\n");
        assert!(whole(&dir).ends_with("four\nfive\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
