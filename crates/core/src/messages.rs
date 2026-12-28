//! Which of the short messages inside the app the user can turn off.

/// What a message is about, for its switch in Settings. A message has one only
/// if it says that something went as it should: what is refused, held up or
/// needs an answer is always shown, and so is anything with a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageGroup {
    /// What was watched arrived at Simkl, AniList or Jellyfin.
    Sync,
    /// Lists, ratings and matches on Simkl and AniList were changed.
    Lists,
    /// Seerr requests were answered or deleted.
    Requests,
    /// Downloads were started or deleted, also by themselves.
    Downloads,
}

/// What a message is about, so that a new one about the same takes the place
/// of the one that still shows instead of stacking on it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub what: String,
    /// The things it tells of. Those of both messages are counted together,
    /// each once.
    pub items: Vec<String>,
    /// What it says for more than one of them: `{}` is how many.
    pub several: String,
}

impl About {
    /// The newest word on `what` replaces the one before.
    pub fn latest(what: impl Into<String>) -> Self {
        About { what: what.into(), ..About::default() }
    }

    /// Updates of `items` arrived at the services.
    pub fn synced(items: Vec<String>) -> Self {
        About { what: "sync".into(), items, several: SYNCED.into() }
    }

    /// Takes in the items of the message this one replaces. Returns what to
    /// say now, `None` if that stays as it is.
    pub fn take_in(&mut self, before: &About) -> Option<String> {
        let mut items = before.items.clone();
        items.extend(self.items.iter().filter(|i| !before.items.contains(i)).cloned());
        // Not for another word on the same things, or one on none of them.
        let grew = !self.items.is_empty() && items.len() > self.items.len();
        self.items = items;
        grew.then(|| said_of(&self.several, self.items.len()))
    }
}

const SYNCED: &str = "Synced {} watched items to your trackers";

fn said_of(several: &str, n: usize) -> String {
    several.replacen("{}", &n.to_string(), 1)
}

pub(crate) fn synced(n: usize) -> String {
    said_of(SYNCED, n)
}

/// What to say of downloads that failed: their names, and why.
pub fn failed_downloads(failed: &[(String, String)]) -> Option<(String, About)> {
    let (name, why) = failed.first()?;
    let several = format!("{{}} downloads failed: {why}");
    let message = match failed.len() {
        1 => format!("Download of {name} failed: {why}"),
        n => said_of(&several, n),
    };
    Some((message, About { what: "failed downloads".into(), items: failed.iter().map(|f| f.0.clone()).collect(), several }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|i| i.to_string()).collect()
    }

    #[test]
    fn what_was_said_before_is_counted_once() {
        let mut new = About::synced(ids(&["b", "c"]));
        assert_eq!(new.take_in(&About::synced(ids(&["a", "b"]))).as_deref(), Some("Synced 3 watched items to your trackers"));
        assert_eq!(new.items, ids(&["a", "b", "c"]));
        // The other service followed for the same episode.
        assert_eq!(About::synced(ids(&["a"])).take_in(&About::synced(ids(&["a"]))), None);
        // "Sending waiting updates" is said, and doesn't lose the count.
        let mut sending = About::synced(Vec::new());
        assert_eq!(sending.take_in(&About::synced(ids(&["a"]))), None);
        assert_eq!(sending.items, ids(&["a"]));
        assert_eq!(About::latest("settings").take_in(&About::latest("settings")), None);
    }

    #[test]
    fn failed_downloads_say_why() {
        let failed = |name: &str, why: &str| (name.to_owned(), why.to_owned());
        assert_eq!(failed_downloads(&[]), None);
        let (message, first) = failed_downloads(&[failed("Dune", "no {} space")]).unwrap();
        assert_eq!(message, "Download of Dune failed: no {} space");
        let (message, mut both) = failed_downloads(&[failed("Up", "x {}"), failed("Cars", "y")]).unwrap();
        assert_eq!(message, "2 downloads failed: x {}");
        assert_eq!(both.take_in(&first).as_deref(), Some("3 downloads failed: x {}"));
    }
}
