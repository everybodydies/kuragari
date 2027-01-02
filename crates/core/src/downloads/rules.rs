//! What applies to a download: its show's own rules, else the settings; and
//! what the clean-up rules take.

use super::*;

/// What happens to a download once it is watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cleanup {
    #[default]
    Keep,
    RightAway,
    /// Delete this many days after watching.
    AfterDays(u32),
    /// The same in hours, for what isn't whole days. Made by
    /// [`after_hours`](Self::after_hours).
    AfterHours(u32),
    /// Keep the most recently watched few of each show (of all movies).
    KeepLast(u32),
}

impl Cleanup {
    /// Deleted this many hours after watching: in days if they are whole.
    pub fn after_hours(hours: u32) -> Self {
        match hours.max(1) {
            h if h % 24 == 0 => Cleanup::AfterDays(h / 24),
            h => Cleanup::AfterHours(h),
        }
    }

    /// From the Settings controls: mode 0 keep, 1 right away, 2 after
    /// `hours`, 3 keep the last `keep`.
    pub fn from_parts(mode: i32, hours: u32, keep: u32) -> Self {
        match mode {
            1 => Cleanup::RightAway,
            2 => Cleanup::after_hours(hours),
            3 => Cleanup::KeepLast(keep.max(1)),
            _ => Cleanup::Keep,
        }
    }

    /// (mode, hours, keep) for the controls; `fallback` fills the value the
    /// mode doesn't use, so switching modes shows a sensible number.
    pub fn parts(self, fallback: Cleanup) -> (i32, i32, i32) {
        let mode = match self {
            Cleanup::Keep => 0,
            Cleanup::RightAway => 1,
            Cleanup::AfterDays(_) | Cleanup::AfterHours(_) => 2,
            Cleanup::KeepLast(_) => 3,
        };
        let hours = self.hours().or(fallback.hours()).unwrap_or(7 * 24);
        let keep = match (self, fallback) {
            (Cleanup::KeepLast(k), _) | (_, Cleanup::KeepLast(k)) => k,
            _ => 2,
        };
        (mode, hours as i32, keep as i32)
    }

    /// How long after watching it deletes, if it goes by time.
    fn hours(self) -> Option<u32> {
        match self {
            Cleanup::AfterDays(d) => Some(d.saturating_mul(24)),
            Cleanup::AfterHours(h) => Some(h),
            Cleanup::Keep | Cleanup::RightAway | Cleanup::KeepLast(_) => None,
        }
    }

    /// One sentence for the Sync menu and its toast.
    pub fn sentence(self) -> String {
        match self {
            Cleanup::Keep => "Watched episodes are kept.".into(),
            Cleanup::RightAway => "Watched episodes are deleted right away.".into(),
            Cleanup::AfterDays(d) => format!("Watched episodes are deleted {} after watching.", days_text(d)),
            Cleanup::AfterHours(h) => format!("Watched episodes are deleted {} after watching.", hours_text(h)),
            Cleanup::KeepLast(1) => "Only the last watched episode is kept.".into(),
            Cleanup::KeepLast(n) => format!("Only the last {n} watched episodes are kept."),
        }
    }

    /// "Delete 1 week after watching", for the show page.
    pub fn describe(self) -> String {
        match self {
            Cleanup::Keep => "Keep watched episodes".into(),
            Cleanup::RightAway => "Delete right after watching".into(),
            Cleanup::AfterDays(d) => format!("Delete {} after watching", days_text(d)),
            Cleanup::AfterHours(h) => format!("Delete {} after watching", hours_text(h)),
            Cleanup::KeepLast(n) => format!("Keep the last {n}"),
        }
    }
}

/// The longest a watched download can be set to stay, in hours: 365 days.
pub const MAX_CLEANUP_HOURS: u32 = 365 * 24;

/// The time in hours from the settings `delete_watched_days` and
/// `delete_watched_hours`. The hours count unless they are 0.
pub fn cleanup_hours(days: u32, hours: u32) -> u32 {
    if hours == 0 { days.saturating_mul(24) } else { hours }
}

/// Those two settings for a time in hours. What isn't whole days also has the
/// days rounded up, for a Kuragari that doesn't know the hours.
pub fn cleanup_settings(hours: u32) -> (u32, u32) {
    (hours.div_ceil(24), if hours.is_multiple_of(24) { 0 } else { hours })
}

fn hours_text(h: u32) -> String {
    if h == 1 { "1 hour".into() } else { format!("{h} hours") }
}

fn days_text(d: u32) -> String {
    match d {
        1 => "1 day".into(),
        7 => "1 week".into(),
        14 => "2 weeks".into(),
        30 => "1 month".into(),
        d if d % 7 == 0 => format!("{} weeks", d / 7),
        d => format!("{d} days"),
    }
}

/// A show's own download settings, by group key (the series id).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShowRule {
    /// The series name, for Settings' list of synced shows.
    pub title: String,
    /// Keep this many unwatched episodes downloaded; 0 = off.
    pub sync: u32,
    /// Set to "as in Settings": `sync` is the number there, or 0 while a
    /// Watching list has the show, which then goes by the list
    /// ([`follow_settings`] keeps it so).
    pub as_in_settings: bool,
    /// `None`: as in Settings.
    pub cleanup: Option<Cleanup>,
    /// Mbit/s of new downloads, 0 for the original file; `None`: as in
    /// Settings.
    pub quality: Option<u32>,
    /// Why the last check for episodes failed, if it did.
    pub error: Option<String>,
    /// Not auto-downloaded even while it is on a Watching list.
    pub left_out: bool,
    /// Who turned auto-download on, if the app keeps that apart: it's for
    /// what they have watched.
    pub synced_by: Option<Account>,
}

impl ShowRule {
    /// Everything as in Settings: nothing worth keeping.
    pub fn is_default(&self) -> bool {
        self.sync == 0 && self.cleanup.is_none() && self.quality.is_none() && !self.left_out && !self.as_in_settings
    }

    /// How many episodes this keeps downloaded for `account`: none if somebody
    /// else turned it on.
    pub fn sync_for(&self, account: Option<&Account>) -> u32 {
        if self.is_for(account) { self.sync } else { 0 }
    }

    fn is_for(&self, account: Option<&Account>) -> bool {
        self.synced_by.is_none() || self.synced_by.as_ref() == account
    }

    /// The rule as it is for `account`, without what somebody else turned on.
    pub fn seen_by(self, account: Option<&Account>) -> ShowRule {
        let own = self.is_for(account);
        ShowRule { sync: self.sync_for(account), as_in_settings: self.as_in_settings && own, ..self }
    }
}

/// Gives the shows set to "as in Settings" the number there now, and none to
/// those a Watching list has (`listed`). Whether that changed any.
pub fn follow_settings(rules: &mut HashMap<String, ShowRule>, next: u32, listed: &HashSet<String>) -> bool {
    let mut changed = false;
    for (key, r) in rules.iter_mut().filter(|(_, r)| r.as_in_settings) {
        let now = if listed.contains(key) { 0 } else { next.max(1) };
        changed |= r.sync != now;
        r.sync = now;
    }
    changed
}

/// The rules as they are for `account`, without the numbers of others.
pub fn rules_for(rules: &HashMap<String, ShowRule>, account: Option<&Account>) -> HashMap<String, ShowRule> {
    let own = |(key, r): (&String, &ShowRule)| (key.clone(), r.clone().seen_by(account));
    rules.iter().map(own).collect()
}

/// Reads the show rules rule by rule, like [`parse_list`].
pub fn parse_rules(raw: serde_json::Value) -> (HashMap<String, ShowRule>, serde_json::Map<String, serde_json::Value>) {
    let mut rules = HashMap::new();
    let mut unreadable = serde_json::Map::new();
    if let serde_json::Value::Object(map) = raw {
        for (k, v) in map {
            match serde_json::from_value::<ShowRule>(v.clone()) {
                Ok(r) => {
                    rules.insert(k, r);
                }
                Err(err) => {
                    log::warn!("a show's download settings can't be read and are kept as they are: {err}");
                    unreadable.insert(k, v);
                }
            }
        }
    }
    (rules, unreadable)
}

/// The cleanup that applies to a download: its show's own, else Settings'.
pub fn cleanup_for(e: &Entry, rules: &HashMap<String, ShowRule>, global: Cleanup) -> Cleanup {
    if e.item.kind != ItemKind::Episode {
        return global;
    }
    rules.get(&group_key(&e.item)).and_then(|r| r.cleanup).unwrap_or(global)
}

/// Ids of watched downloads their cleanup says to delete now. "Keep the
/// last N" counts per show, and all movies together.
pub fn due_for_cleanup(list: &[Entry], now: i64, cleanup_of: impl Fn(&Entry) -> Cleanup) -> Vec<String> {
    let watched: Vec<&Entry> = list.iter().filter(|e| e.state == State::Done && !e.removed && e.seen()).collect();
    let bucket = |e: &Entry| match e.item.kind {
        ItemKind::Episode => group_key(&e.item),
        _ => String::new(),
    };
    let mut out = Vec::new();
    for e in &watched {
        let due = match cleanup_of(e) {
            Cleanup::Keep => false,
            Cleanup::RightAway => true,
            Cleanup::AfterDays(d) => e.watched_at.unwrap_or(now) + i64::from(d) * DAY <= now,
            Cleanup::AfterHours(h) => e.watched_at.unwrap_or(now) + i64::from(h) * DAY / 24 <= now,
            Cleanup::KeepLast(n) => {
                // Newer: watched later, or the same time and further along.
                let order = |x: &Entry| (x.watched_at.unwrap_or(now), season_of(&x.item), x.item.index_number.unwrap_or(0));
                let newer = watched
                    .iter()
                    .filter(|o| o.id != e.id && bucket(o) == bucket(e) && order(o) > order(e))
                    .count();
                newer >= n as usize
            }
        };
        if due {
            out.push(e.id.clone());
        }
    }
    out
}

/// A cleanup change that would delete downloads now, kept until the user
/// says yes (or undone).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Revert {
    /// Settings' cleanup before the change.
    Settings(Cleanup),
    /// A show's own cleanup before the change.
    Show(String, Option<Cleanup>),
}

/// Adds a change to those not answered yet. Of one setting changed twice the
/// first stays: Cancel goes back to how it was before either.
pub fn note_change(waiting: &mut Vec<Revert>, change: Revert) {
    let same = |w: &Revert| match (w, &change) {
        (Revert::Settings(_), Revert::Settings(_)) => true,
        (Revert::Show(a, _), Revert::Show(b, _)) => a == b,
        _ => false,
    };
    if !waiting.iter().any(same) {
        waiting.push(change);
    }
}

/// `stop_sync` on the rules themselves. A show's own cleanup stays.
pub fn stop_rules(rules: &mut HashMap<String, ShowRule>, keys: &HashSet<String>) -> Vec<(String, ShowRule)> {
    let mut stopped = Vec::new();
    for key in keys {
        let Some(r) = rules.get_mut(key).filter(|r| r.sync > 0) else { continue };
        stopped.push((key.clone(), r.clone()));
        r.sync = 0;
        r.as_in_settings = false;
        r.error = None;
        if r.is_default() {
            rules.remove(key);
        }
    }
    stopped
}

/// Undo of `stop_rules`. A show set to auto-download again meanwhile keeps
/// its new setting, and so does a cleanup changed meanwhile.
pub fn resume_rules(rules: &mut HashMap<String, ShowRule>, stopped: Vec<(String, ShowRule)>) {
    for (key, was) in stopped {
        match rules.get_mut(&key) {
            Some(r) if r.sync > 0 || r.as_in_settings => {}
            Some(r) => {
                r.sync = was.sync;
                r.as_in_settings = was.as_in_settings;
                r.left_out = was.left_out;
                r.synced_by = was.synced_by;
                r.error = was.error;
                if r.is_default() {
                    rules.remove(&key);
                }
            }
            // Its own cleanup was cleared meanwhile, or it had none.
            None => {
                let r = ShowRule { cleanup: None, quality: None, ..was };
                if !r.is_default() {
                    rules.insert(key, r);
                }
            }
        }
    }
}

/// The end of a delete's toast: which shows no longer auto-download.
pub fn stopped_text(stopped: &[(String, ShowRule)]) -> String {
    match stopped {
        [] => String::new(),
        [(_, r)] if !r.title.is_empty() => format!(" and turned off auto-download for {}", r.title),
        [_] => " and turned off auto-download for the series".into(),
        many => format!(" and turned off auto-download for {} series", many.len()),
    }
}

/// The quality new downloads get: their show's own, else Settings'.
pub struct Qualities {
    pub rules: HashMap<String, ShowRule>,
    pub global: u32,
}

impl Qualities {
    pub fn of(&self, item: &Item) -> u32 {
        if item.kind != ItemKind::Episode {
            return self.global;
        }
        self.rules.get(&group_key(item)).and_then(|r| r.quality).unwrap_or(self.global)
    }
}

/// Leaves these shows out of the Watching list's auto-download. Returns the
/// rules it changed, as they were, for [`resume_rules`]. `titles`: by key, for
/// rules without one.
pub fn leave_out_rules(rules: &mut HashMap<String, ShowRule>, keys: &[&String], titles: &HashMap<String, String>) -> Vec<(String, ShowRule)> {
    let mut out = Vec::new();
    for &key in keys {
        let r = rules.entry(key.clone()).or_default();
        if r.left_out {
            continue;
        }
        if r.title.is_empty() {
            r.title = titles.get(key).cloned().unwrap_or_default();
        }
        out.push((key.clone(), r.clone()));
        r.left_out = true;
        r.as_in_settings = false;
    }
    out
}

/// `cleanup_of`, but nothing of the shows in `keep` goes.
fn kept_of(keep: &HashSet<String>, cleanup_of: impl Fn(&Entry) -> Cleanup) -> impl Fn(&Entry) -> Cleanup {
    move |e| if keep.contains(&group_key(&e.item)) { Cleanup::Keep } else { cleanup_of(e) }
}

impl Downloads {
    /// Changes a show's rule and drops it once it says nothing. `title`: its
    /// name, looked up in its downloads if empty.
    pub fn change_rule(&self, key: &str, title: &str, change: impl FnOnce(&mut ShowRule)) {
        self.with_rules(|rules| {
            let r = rules.entry(key.to_string()).or_default();
            if !title.is_empty() {
                r.title = title.to_string();
            }
            if r.title.is_empty() {
                r.title = self
                    .with_entries(|es| es.iter().find(|e| group_key(&e.item) == key).and_then(|e| e.item.series_name.clone()))
                    .flatten()
                    .unwrap_or_default();
            }
            change(r);
            if r.is_default() {
                rules.remove(key);
            }
        });
    }

    /// Notes how the checks for episodes went (show, why it failed). Returns
    /// the shows that just began to fail, and whether anything changed.
    pub fn note_checks(&self, checks: Vec<(String, Option<String>)>) -> (Vec<String>, bool) {
        self.with_rules(|rules| {
            let (mut failed, mut changed) = (Vec::new(), false);
            for (key, why) in checks {
                if let Some(r) = rules.get_mut(&key)
                    && r.error != why
                {
                    if why.is_some() && r.error.is_none() {
                        failed.push(r.title.clone());
                    }
                    r.error = why;
                    changed = true;
                }
            }
            (failed, changed)
        })
        .unwrap_or_default()
    }

    /// What [`clean_up`](Self::clean_up) would delete: (downloads, bytes).
    /// `set`: a show that would get a rule of its own.
    pub fn would_clean_up(&self, now: i64, set: Option<&str>, cleanup_of: impl Fn(&Entry) -> Cleanup) -> (usize, u64) {
        let mut unreadable = self.unreadable_rules();
        unreadable.retain(|k| Some(k.as_str()) != set);
        self.with_entries(|es| {
            let due = due_for_cleanup(es, now, kept_of(&unreadable, cleanup_of));
            let bytes = es.iter().filter(|e| due.contains(&e.id)).map(Entry::size).sum();
            (due.len(), bytes)
        })
        .unwrap_or_default()
    }

    /// The shows whose saved rule can't be read, unless they were set anew.
    /// Each may be one to keep.
    pub fn unreadable_rules(&self) -> HashSet<String> {
        let saved = self.rules_unreadable.keys();
        self.with_rules(|r| saved.filter(|k| !r.contains_key(*k)).cloned().collect()).unwrap_or_default()
    }

    /// Marks the watched downloads that are due as removed and returns them,
    /// for [`discard`](Self::discard), and whether the list changed in another
    /// way. One that plays, as it's seen again, stays until it is over.
    /// `keep`: delete nothing for now, as a rule change waits for a yes.
    pub fn clean_up(&self, now: i64, cleanup_of: impl Fn(&Entry) -> Cleanup, keep: impl FnOnce() -> bool) -> (Vec<Entry>, bool) {
        // Before the list is locked, as the rules come first.
        let unreadable = self.unreadable_rules();
        self.with_entries(|es| {
            // Watched before this was tracked: the clock starts now.
            let mut stamped = false;
            for e in es.iter_mut().filter(|e| e.seen() && e.watched_at.is_none()) {
                e.watched_at = Some(now);
                stamped = true;
            }
            let due = if keep() { Vec::new() } else { due_for_cleanup(es, now, kept_of(&unreadable, cleanup_of)) };
            let removed = es
                .iter_mut()
                .filter(|e| due.contains(&e.id) && !self.keeps_still(e) && !self.plays(e))
                .map(|e| {
                    e.removed = true;
                    let gone = e.clone();
                    e.old = None;
                    gone
                })
                .collect();
            (removed, stamped)
        })
        .unwrap_or_default()
    }

    /// Marks these downloads as removed, watched or not, and returns them for
    /// [`discard`](Self::discard).
    pub fn remove(&self, ids: &[String]) -> Vec<Entry> {
        self.with_entries(|es| {
            es.iter_mut()
                .filter(|e| ids.contains(&e.id) && !e.removed)
                .map(|e| {
                    e.removed = true;
                    let gone = e.clone();
                    e.old = None;
                    gone
                })
                .collect()
        })
        .unwrap_or_default()
    }
}
