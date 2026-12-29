//! The settings file that Export settings writes and Import settings reads,
//! described in docs/SETTINGS-FILE.md. Both apps write the same one, so a file
//! can move from one to the other: each takes the settings it knows by name.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

/// Goes up when an older Kuragari would read a file wrongly. New settings
/// don't need it: one that isn't known is skipped.
const FORMAT: u64 = 1;

/// Far more than any settings file: a video picked by mistake isn't read.
pub const MAX_BYTES: u64 = 1024 * 1024;

/// An app's settings, by their names in the file.
pub trait Settings: Serialize + DeserializeOwned + Clone {
    /// Settings that only fit the device they were made on. They aren't
    /// exported, and an import leaves them as they are.
    const THIS_DEVICE: &'static [&'static str] = &[];

    /// Every number brought to the nearest one that can be chosen.
    fn in_range(self) -> Self;

    /// As the app keeps them: a value that means nothing beside the others
    /// is let go, so it isn't counted as a change.
    fn kept(self) -> Self {
        self
    }

    /// Whether watched downloads are deleted where they weren't `before`.
    fn deletes_more(&self, before: &Self) -> bool;

    /// These settings from a file, without what a stranger could do harm with,
    /// and what was left out, by name. What is the same in `now` stays.
    fn harmless(self, _now: &Self) -> (Self, Vec<String>) {
        (self, Vec::new())
    }

    /// The person's own mpv options, by name.
    fn mpv_options(&self) -> Vec<(String, String)> {
        Vec::new()
    }
}

/// The settings a file changes.
#[derive(Debug, PartialEq)]
pub struct Plan<S> {
    pub new: S,
    /// How many settings differ from the ones now.
    pub changes: usize,
    /// How many settings in the file have a value this version can't use.
    pub unusable: usize,
    /// What the file has that no file may bring in ([`Settings::harmless`]).
    pub left_out: Vec<String>,
}

fn fields<S: Settings>(settings: &S) -> Map<String, Value> {
    match serde_json::to_value(settings) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

/// The file for these settings. `version`: the app's.
pub fn to_file<S: Settings>(settings: &S, version: &str) -> String {
    let mut settings = fields(settings);
    settings.retain(|k, _| !S::THIS_DEVICE.contains(&k.as_str()));
    let file = json!({
        "app": "kuragari",
        "format": FORMAT,
        "version": version,
        "settings": settings,
    });
    format!("{file:#}\n")
}

/// "kuragari-settings-2026-12-24.json"
pub fn file_name() -> String {
    format!("kuragari-settings-{}.json", crate::dates::today())
}

/// The settings in a file, or what is wrong with it, to follow its name.
pub fn from_file(text: &str) -> Result<Map<String, Value>, String> {
    // Some editors put a byte order mark in front.
    let file: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
    if file["app"] != "kuragari" {
        return Err("isn't a Kuragari settings file".into());
    }
    match file["format"].as_u64() {
        Some(FORMAT) => {}
        Some(newer) if newer > FORMAT => return Err("comes from a newer Kuragari. Update this one first".into()),
        _ => return Err("is damaged".into()),
    }
    match &file["settings"] {
        Value::Object(m) => Ok(m.clone()),
        _ => Err("is damaged".into()),
    }
}

/// `value` as this version saves setting `key`; `None` when it has the wrong
/// type or is out of range.
fn usable<S: Settings>(before: &Map<String, Value>, key: &str, value: &Value) -> Option<Value> {
    let mut with = before.clone();
    with.insert(key.to_string(), value.clone());
    let settings: S = serde_json::from_value(Value::Object(with)).ok()?;
    let read = fields(&settings).remove(key)?;
    (fields(&settings.in_range()).get(key) == Some(&read)).then_some(read)
}

/// Lays the settings of a file over the ones now. What the file lacks, can't
/// be used or belongs to this device stays as it is.
pub fn plan<S: Settings>(now: &S, file: &Map<String, Value>) -> Plan<S> {
    let before = fields(now);
    let mut after = before.clone();
    let mut unusable = 0;
    for (key, value) in file {
        if S::THIS_DEVICE.contains(&key.as_str()) || !before.contains_key(key) {
            continue;
        }
        match usable::<S>(&before, key, value) {
            Some(v) => {
                after.insert(key.clone(), v);
                // From before there were hours: the ones set now would count
                // instead of these days.
                if key == "delete_watched_days" && !file.contains_key("delete_watched_hours") {
                    after.insert("delete_watched_hours".into(), json!(0));
                }
            }
            None => unusable += 1,
        }
    }
    let new = serde_json::from_value(Value::Object(after)).map_or_else(|_| now.clone(), S::kept);
    let (new, left_out) = new.harmless(now);
    let after = fields(&new);
    let changes = before.iter().filter(|(k, v)| after.get(*k) != Some(v)).count();
    Plan { new, changes, unusable, left_out }
}

fn settings_count(n: usize) -> String {
    format!("{n} setting{}", if n == 1 { "" } else { "s" })
}

/// Names what an import leaves out. `None`: nothing.
pub fn left_out<S>(plan: &Plan<S>) -> Option<String> {
    let names = &plan.left_out;
    let them = if names.len() == 1 { "it" } else { "them" };
    (!names.is_empty()).then(|| format!("Left out, as a file can do harm with {them}: {}. You can add {them} yourself under mpv options.", names.join(", ")))
}

/// What to say before the import of `file` is confirmed.
pub fn question<S: Settings>(file: &str, now: &S, plan: &Plan<S>) -> String {
    let mut text = format!("{file} changes {}", settings_count(plan.changes));
    // Their question comes only when a download would go right now.
    if plan.new.deletes_more(now) {
        text += ", including when watched downloads are deleted";
    }
    text += ".";
    // The file may be someone else's: all of them, to be read first.
    let options = plan.new.mpv_options();
    if options != now.mpv_options() && !options.is_empty() {
        let lines: Vec<_> = options.iter().map(|(name, value)| format!("{name}={value}")).collect();
        text += &format!(" Its mpv options: {}.", lines.join(", "));
    }
    if let Some(left_out) = left_out(plan) {
        text += &format!(" {left_out}");
    }
    if plan.unusable > 0 {
        let stay = if plan.unusable == 1 { "stays" } else { "stay" };
        text += &format!(" {} in it can't be used here and {stay} as now.", settings_count(plan.unusable));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_files_are_refused() {
        for (text, says) in [
            ("", "isn't a Kuragari"),
            ("[1, 2]", "isn't a Kuragari"),
            ("{\"app\": \"plex\", \"format\": 1}", "isn't a Kuragari"),
            ("{\"app\": \"kuragari\", \"format\": 2, \"settings\": {}}", "newer Kuragari"),
            ("{\"app\": \"kuragari\", \"settings\": {}}", "damaged"),
            ("{\"app\": \"kuragari\", \"format\": 1, \"settings\": []}", "damaged"),
        ] {
            let e = from_file(text).unwrap_err();
            assert!(e.contains(says), "{text}: {e}");
        }
        assert!(from_file("\u{feff}{\"app\": \"kuragari\", \"format\": 1, \"settings\": {}}").is_ok());
    }
}
