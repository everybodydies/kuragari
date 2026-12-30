//! AniList often splits a show that Simkl keeps in one piece. Its page then
//! opens at the part the user is at.

use super::picks::Pick;

/// Parts of a show followed on AniList.
const PARTS: usize = 6;

const FIRST_PART: &str = "AniList splits this series into parts. This is the first.";
const YOUR_PART: &str = "AniList splits this series into parts. This is the one you're at.";
const A_PART: &str = "AniList splits this series into parts. This is one of them.";

/// How long an entry is, and the shows that go on from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub episodes: Option<u32>,
    /// Their ids and lengths.
    pub sequels: Vec<(u64, Option<u32>)>,
}

impl Part {
    /// `related`: the cards of its page, which start with how.
    pub fn of(main: &Pick, related: &[Pick]) -> Part {
        // An OVA between two seasons is no part of the show.
        let show = |p: &&Pick| p.lead.as_deref() == Some("Sequel") && matches!(p.format.as_deref(), Some("TV" | "TV_SHORT" | "ONA"));
        let sequels = related.iter().filter(show).filter_map(|p| Some((p.entry.anilist()?, p.episodes))).collect();
        Part { episodes: main.episodes, sequels }
    }

    /// The part after the first `before` episodes, if an entry of `total` has
    /// it too: its id and length.
    fn next(&self, total: u32, before: u32) -> Option<(u64, u32)> {
        self.sequels.iter().filter_map(|(id, n)| Some((*id, (*n)?))).find(|(_, n)| *n > 0 && before > 0 && before + n <= total)
    }
}

/// The page to open for an entry of Simkl's with `total` episodes whose first
/// part on AniList is `first`, and a line about it or "". `watched` is only
/// asked when there are parts, `read` gives the page of another one.
pub async fn at_users<T, F>(
    first: (u64, Part, T),
    total: Option<u32>,
    watched: impl Future<Output = usize>,
    read: impl Fn(u64) -> F,
) -> (u64, T, &'static str)
where
    F: Future<Output = Result<(Part, T), String>>,
{
    let (mut id, mut at, mut page) = first;
    let total = total.unwrap_or(0);
    let mut before = at.episodes.unwrap_or(0);
    if at.next(total, before).is_none() {
        return (id, page, "");
    }
    // Boxed: a page is a lot to hold on the stack here too.
    let watched = Box::pin(watched).await;
    let mut note = FIRST_PART;
    for _ in 0..PARTS {
        let Some((next, n)) = at.next(total, before).filter(|_| watched >= before as usize) else { break };
        match Box::pin(read(next)).await {
            Ok(p) => (at, page) = p,
            // The part before it is better than nothing.
            Err(e) => {
                log::warn!("couldn't read a later part from AniList: {e}");
                note = A_PART;
                break;
            }
        }
        id = next;
        before += n;
        note = YOUR_PART;
    }
    (id, page, note)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(sequels: &[(u64, Option<u32>)]) -> Part {
        Part { episodes: Some(12), sequels: sequels.to_vec() }
    }

    #[test]
    fn a_show_in_one_piece_has_its_second_part() {
        assert_eq!(part(&[(2, Some(12))]).next(24, 12), Some((2, 12)));
        assert_eq!(part(&[(2, Some(12))]).next(12, 12), None, "the next season is its own");
        assert_eq!(part(&[(2, Some(12))]).next(25, 24), None, "a special more isn't a part");
        assert_eq!(part(&[(3, None), (2, Some(12))]).next(24, 12), Some((2, 12)));
        assert_eq!(part(&[(2, Some(12))]).next(24, 0), None);
    }

    /// Of a show of 36 episodes in three parts, 1 to 3.
    async fn opens(total: u32, watched: usize, fails: bool) -> (u64, &'static str) {
        let read = |id: u64| async move {
            match fails {
                true => Err("AniList is down".to_owned()),
                false => Ok((part(if id == 2 { &[(3, Some(12))] } else { &[] }), id)),
            }
        };
        let (id, page, note) = at_users((1, part(&[(2, Some(12))]), 1), Some(total), async { watched }, read).await;
        assert_eq!(id, page);
        (id, note)
    }

    #[tokio::test]
    async fn it_opens_at_the_part_the_user_is_at() {
        assert_eq!(opens(12, 12, false).await, (1, ""));
        assert_eq!(opens(36, 3, false).await, (1, FIRST_PART));
        assert_eq!(opens(36, 12, false).await, (2, YOUR_PART));
        assert_eq!(opens(36, 30, false).await, (3, YOUR_PART));
        assert_eq!(opens(36, 12, true).await, (1, A_PART));
    }
}
