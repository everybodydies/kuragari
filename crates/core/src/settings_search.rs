//! What the search field in Settings finds, in both apps. Each app has its
//! own list of settings.

use crate::title_search::fold;

/// The words of one setting.
pub struct Words<'a> {
    pub title: &'a str,
    pub description: &'a str,
    /// The section or page it is on.
    pub place: &'a str,
    /// More that people may search for.
    pub extra: &'a str,
}

/// Those of `all` that hold each word of the query, compared as titles are. Matches in
/// the title come first, then in the order given.
pub fn find<'a, T>(query: &str, all: impl IntoIterator<Item = (T, Words<'a>)>) -> Vec<T> {
    let query = fold(query);
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let holds = |text: &str| words.iter().all(|w| text.contains(w));
    let (mut in_title, mut elsewhere) = (Vec::new(), Vec::new());
    for (setting, w) in all {
        let title = fold(w.title);
        if holds(&title) {
            in_title.push(setting);
        } else if holds(&fold(&[w.title, w.description, w.place, w.extra].join(" "))) {
            elsewhere.push(setting);
        }
    }
    in_title.append(&mut elsewhere);
    in_title
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_come_first_and_every_word_counts() {
        let of = |title, description, extra| (title, Words { title, description, place: "Playback", extra });
        let all = || [of("Countdown", "Before the next episode", "timer"), of("Next Episode", "", ""), of("Credits", "", "outro")];
        assert_eq!(find("EPISODE next", all()), ["Next Episode", "Countdown"]);
        assert_eq!(find("outro playback", all()), ["Credits"]);
        // iOS types ’ for an apostrophe.
        assert_eq!(find("don’t", [of("Don't Download", "", "")]), ["Don't Download"]);
        assert!(find("outro timer", all()).is_empty() && find("  ", all()).is_empty());
    }
}
