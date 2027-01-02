//! The names of the opening and ending of downloads, for the player without
//! internet.

use super::*;
use crate::songs::Heard;

/// Seconds until they are looked for again.
const FIRST_WAIT: i64 = 60 * 60;

/// The longest wait: most that are missing never come.
const LONGEST_WAIT: i64 = 30 * 24 * 60 * 60;

/// It stops after so many errors in a row: there is no connection, or too much
/// was asked.
const TRIES: usize = 3;

impl Entry {
    fn lacks_songs(&self) -> bool {
        self.state == State::Done && !self.removed && !self.songs.as_ref().is_some_and(Heard::is_whole)
    }

    fn songs_due(&self, now: i64) -> bool {
        // Unless the clock was set back.
        !(0..self.songs_wait).contains(&(now - self.songs_asked))
    }
}

impl Downloads {
    /// Those saved with the download of a title.
    pub fn songs_of(&self, id: &str) -> Heard {
        self.with_entry(id, |e| e.songs.clone()).flatten().unwrap_or_default()
    }

    /// Looks for the songs of the finished downloads of `account` that lack one,
    /// with `heard`, those of a series together. Whether the list is to be saved. `go_on`: whether it may
    /// still ask.
    pub async fn fill_songs<F>(&self, account: &Account, now: i64, go_on: impl Fn() -> bool, heard: impl Fn(Item) -> F) -> bool
    where
        F: Future<Output = Result<Heard, String>>,
    {
        let mut due: Vec<(String, Item)> = self
            .with_entries(|es| {
                let due = es.iter().filter(|e| e.belongs_to(account) && e.lacks_songs() && e.songs_due(now));
                due.map(|e| (e.id.clone(), e.item.clone())).collect()
            })
            .unwrap_or_default();
        due.sort_by(|(_, a), (_, b)| a.series_id.cmp(&b.series_id));
        let (mut changed, mut errors) = (false, 0);
        for (id, item) in due {
            if errors == TRIES || !go_on() {
                break;
            }
            let found = heard(item).await;
            match &found {
                Ok(_) => errors = 0,
                Err(why) => {
                    log::debug!("songs of {id}: {why}");
                    errors += 1;
                }
            }
            changed |= self.with_entries(|es| {
                let Some(e) = es.iter_mut().find(|e| e.id == id && e.lacks_songs()) else { return false };
                e.songs_asked = now;
                e.songs_wait = match found {
                    // It isn't anime, or not all are known yet.
                    Ok(found) => {
                        e.songs = Some(found.or(e.songs.take().unwrap_or_default()));
                        (e.songs_wait * 2).clamp(FIRST_WAIT, LONGEST_WAIT)
                    }
                    Err(_) => e.songs_wait.max(FIRST_WAIT),
                };
                true
            }) == Some(true);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::songs::Song;
    use std::cell::RefCell;

    const HOUR: i64 = 60 * 60;

    fn finished(id: &str) -> Entry {
        let (server_id, user_id) = ("server".into(), "me".into());
        Entry { id: id.into(), item: Item { id: id.into(), ..Item::default() }, state: State::Done, server_id, user_id, ..Entry::default() }
    }

    fn list(entries: Vec<Entry>) -> Downloads {
        Downloads::new((entries, Vec::new()), Default::default())
    }

    fn named(title: &str) -> Option<Song> {
        Some(Song { title: title.into(), ..Song::default() })
    }

    fn song() -> Heard {
        Heard { opening: named("Haru"), ending: named("Suisei") }
    }

    async fn fill(list: &Downloads, now: i64, answer: Result<Heard, String>) -> Vec<String> {
        let asked = RefCell::new(Vec::new());
        list.fill_songs(&("server".into(), "me".into()), now, || true, |item| {
            asked.borrow_mut().push(item.id);
            std::future::ready(answer.clone())
        })
        .await;
        asked.into_inner()
    }

    #[tokio::test]
    async fn they_are_looked_for_once() {
        let rest = [
            Entry { user_id: "someone".into(), ..finished("another") },
            Entry { state: State::Queued, ..finished("queued") },
            Entry { songs: Some(song()), ..finished("has") },
        ];
        let list = list([finished("e")].into_iter().chain(rest).collect());
        assert_eq!(fill(&list, 1_000_000, Ok(song())).await, ["e"]);
        assert_eq!(list.with_entry("e", |e| e.songs.clone()), Some(Some(song())));
        assert!(fill(&list, 1_000_000 + 9000 * HOUR, Ok(song())).await.is_empty());
    }

    #[tokio::test]
    async fn an_ending_that_becomes_known_later_is_added() {
        let list = list(vec![finished("e")]);
        fill(&list, 1_000_000, Ok(Heard { ending: None, ..song() })).await;
        assert!(fill(&list, 1_000_001, Ok(song())).await.is_empty());
        // What was known stays.
        fill(&list, 1_000_000 + HOUR, Ok(Heard { opening: None, ..song() })).await;
        assert_eq!(list.songs_of("e"), song());
    }

    #[tokio::test]
    async fn one_that_never_gets_any_is_asked_about_less_and_less() {
        let list = list(vec![finished("e")]);
        let mut asked = 0;
        // Every hour for 60 days.
        for hour in 0..60 * 24 {
            asked += fill(&list, 1_000_000 + hour * HOUR, Ok(Heard::default())).await.len();
        }
        assert!((8..=14).contains(&asked), "{asked}");
    }

    #[tokio::test]
    async fn without_a_connection_it_gives_up_and_goes_on_later() {
        let list = list((0..10).map(|i| finished(&i.to_string())).collect());
        assert_eq!(fill(&list, 1_000_000, Err("away".into())).await, ["0", "1", "2"]);
        // One that always fails doesn't keep the others waiting.
        assert_eq!(fill(&list, 1_000_001, Ok(song())).await.len(), 7);
        assert_eq!(fill(&list, 1_000_000 + HOUR, Ok(song())).await.len(), 3);
    }
}
