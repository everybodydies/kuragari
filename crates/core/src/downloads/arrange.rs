//! Sorting and filtering the shows and films on the Downloads screen.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortBy {
    /// The newest download of each.
    #[default]
    Added,
    Title,
    Size,
}

/// How far a show or film has been watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    Unwatched,
    Progress,
    Watched,
}

/// The order, and what shows. `None` lets all of it through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrange {
    pub sort: SortBy,
    pub descending: bool,
    pub watched: Option<Seen>,
    /// Whether it auto-downloads.
    pub auto: Option<bool>,
}

/// What [`Arrange`] looks at for one show or film.
struct Facts {
    key: String,
    title: String,
    /// Unix seconds of its newest download.
    added: i64,
    bytes: u64,
    seen: Seen,
    auto: bool,
    film: bool,
}

fn facts_of(list: &[Entry], auto: impl Fn(&str) -> bool) -> Vec<Facts> {
    screen::grouped(list)
        .into_iter()
        .map(|(key, of)| {
            let film = of[0].item.kind != ItemKind::Episode;
            Facts {
                title: if film { of[0].item.name.clone() } else { of[0].item.series_name.clone().unwrap_or_default() }.to_lowercase(),
                added: of.iter().map(|e| e.added).max().unwrap_or_default(),
                bytes: of.iter().map(|e| e.size()).sum(),
                seen: if of.iter().all(|e| e.played) {
                    Seen::Watched
                } else if of.iter().any(|e| e.played || e.position_ticks > 0) {
                    Seen::Progress
                } else {
                    Seen::Unwatched
                },
                auto: auto(key),
                key: key.to_owned(),
                film,
            }
        })
        .collect()
}

/// The keys ([`group_key`]) of the shows and films in `list` that stay, in
/// order: shows first, then films. `auto`: whether a show auto-downloads.
pub fn arranged(list: &[Entry], how: Arrange, auto: impl Fn(&str) -> bool) -> Vec<String> {
    let mut kept = facts_of(list, auto);
    kept.retain(|f| how.watched.is_none_or(|w| f.seen == w) && how.auto.is_none_or(|a| f.auto == a));
    kept.sort_by(|a, b| {
        let by = match how.sort {
            SortBy::Added => a.added.cmp(&b.added),
            SortBy::Title => a.title.cmp(&b.title),
            SortBy::Size => a.bytes.cmp(&b.bytes),
        };
        let by = if how.descending { by.reverse() } else { by };
        a.film.cmp(&b.film).then(by).then_with(|| a.title.cmp(&b.title))
    });
    kept.into_iter().map(|f| f.key).collect()
}

/// Brings `cards` into the order of `keys` (see [`arranged`]), without those that
/// aren't in it.
pub fn keep_arranged<T>(cards: &mut Vec<T>, keys: &[String], key: impl Fn(&T) -> &str) {
    let at: HashMap<&str, usize> = keys.iter().enumerate().map(|(at, key)| (key.as_str(), at)).collect();
    cards.retain(|c| at.contains_key(key(c)));
    cards.sort_by_key(|c| at[key(c)]);
}
