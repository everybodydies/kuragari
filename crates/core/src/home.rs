//! What Home's rows hold, and the rules for the user's order of them.

use jellyfin::{Client, Item, ItemFilter, ItemKind, ItemsQuery, SortBy, SortOrder};
use serde::{Deserialize, Serialize};

use crate::arrange::Arrangement;
use crate::cards::{self, CardData, HeroData};
use crate::discover::SEERR;

pub const CONTINUE: &str = "continue";
pub const NEXT_UP: &str = "next-up";
pub const AIRING: &str = "airing";
pub const FAVOURITES: &str = "favourites";
/// Jellyfin's own rows and AniList's, in their usual order; the libraries'
/// follow, then Seerr's.
const FIRST: [&str; 4] = [CONTINUE, NEXT_UP, AIRING, FAVOURITES];
/// The key of a library's Recently Added row.
pub fn latest_key(library_id: &str) -> String {
    format!("latest:{library_id}")
}

/// How many titles the banner goes through.
pub const HEROES: u32 = 5;

/// The newest films and shows that weren't watched, for a banner without
/// anything to go on with. No episodes: a new one isn't where a show starts.
pub async fn new_titles(client: &Client) -> jellyfin::Result<Vec<Item>> {
    let query = ItemsQuery::new()
        .types([ItemKind::Movie, ItemKind::Series])
        .recursive(true)
        .filter(ItemFilter::IsUnplayed)
        .sort([SortBy::DateCreated], SortOrder::Descending)
        .limit(HEROES);
    client.items(&query).await.map(|p| p.items)
}

/// The library a Recently Added row is of.
pub fn library_of(key: &str) -> Option<&str> {
    key.strip_prefix("latest:")
}

pub fn is_seerr(key: &str) -> bool {
    key.starts_with("seerr:")
}

pub fn shows_any_seerr(a: &Arrangement) -> bool {
    SEERR.iter().any(|(k, _)| a.shows(k))
}

pub fn hide_seerr(a: &mut Arrangement) {
    for (key, _) in SEERR {
        a.set_shown(key, false);
    }
}

/// Moves the row `key` to where the row `target` is. `listed`: the rows
/// Settings lists, in their usual order.
pub fn move_row(a: &mut Arrangement, listed: &[String], key: &str, target: &str) {
    a.move_to(listed, &with_known(listed), key, target);
}

/// `listed` plus the rows that need a connection, where they usually go, so
/// a saved order places those too before they are ever connected.
fn with_known(listed: &[String]) -> Vec<String> {
    let mut out: Vec<String> = FIRST.map(String::from).to_vec();
    out.extend(listed.iter().filter(|k| !is_seerr(k) && !FIRST.contains(&k.as_str())).cloned());
    out.extend(SEERR.iter().map(|(k, _)| k.to_string()));
    out
}

/// Every key in the usual order: what Settings lists (`listed`) and the rows
/// `loaded`. Placing rows by all of them, not just the loaded ones, keeps
/// Home in the order Settings shows.
pub fn usual_order(listed: &[String], loaded: &[String]) -> Vec<String> {
    let mut all = listed.to_vec();
    all.extend(loaded.iter().filter(|k| k.starts_with("latest:") && !listed.contains(k)).cloned());
    let mut out = with_known(&all);
    // The downloads' rows (offline) follow Continue Watching.
    let downloads = loaded.iter().filter(|k| k.starts_with("downloads:")).cloned();
    out.splice(1..1, downloads);
    out
}

/// Whether a library holds films or shows, rather than music or books.
pub fn is_media_library(view: &Item) -> bool {
    use jellyfin::CollectionType as C;
    matches!(
        view.collection_type,
        Some(C::Movies | C::TvShows | C::BoxSets | C::HomeVideos | C::MusicVideos | C::Folders)
            | None
    ) && view.kind != ItemKind::Unknown
}

/// Next Up without what's already in Continue Watching: neither the same item
/// nor another episode of a show in progress there (its next episode is a
/// click away from the one being watched).
pub fn next_up_beside<'a>(next_up: &'a [Item], resume: &[Item]) -> Vec<&'a Item> {
    next_up
        .iter()
        .filter(|i| !resume.iter().any(|r| r.id == i.id || (i.series_id.is_some() && r.series_id == i.series_id)))
        .collect()
}

/// `items` for going on with, with what was watched here since
/// ([`crate::downloads::Downloads::with_unsent`]). What was seen to its end
/// meanwhile isn't among them any more.
pub fn go_on_with(items: Vec<Item>, with_unsent: impl Fn(Item) -> Item) -> Vec<Item> {
    let now = |was: Item| {
        let before = cards::done_with(&was);
        let now = with_unsent(was);
        (before || !cards::done_with(&now)).then_some(now)
    };
    items.into_iter().filter_map(now).collect()
}

/// Puts the rows that didn't load (`missing`, by key) back as they were in
/// `old`. `order` has every row that is asked for, from the top. What Next Up
/// has no room for any more is up to [`OnHome::next_up_beside`].
pub fn keep_missing<R: Clone>(rows: &mut Vec<R>, old: &[R], missing: &[String], order: &[String], key: impl Fn(&R) -> &str) {
    let place = |r: &R| order.iter().position(|k| k == key(r));
    rows.retain(|r| !missing.iter().any(|k| k == key(r)));
    rows.extend(old.iter().filter(|r| missing.iter().any(|k| k == key(r)) && place(r).is_some()).cloned());
    rows.sort_by_key(|r| place(r).unwrap_or(order.len()));
}

/// The titles on Home as the server last sent them. What was watched here
/// since is compared with these: another device may have got further.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OnHome(Vec<Item>);

impl OnHome {
    /// Adds those that aren't there yet.
    pub fn add(&mut self, items: &[Item]) {
        for item in items {
            if !self.0.iter().any(|i| i.id == item.id) {
                self.0.push(item.clone());
            }
        }
    }

    /// Those that rows which didn't load go on showing.
    pub fn keep(&mut self, old: &OnHome) {
        self.add(&old.0);
    }

    /// Whether Next Up has room for `id` beside `resume`, by the rule of
    /// [`next_up_beside`]. For rows from two different loads.
    pub fn next_up_beside(&self, id: &str, resume: &[&str]) -> bool {
        let series = |id: &str| self.0.iter().find(|i| i.id == id).and_then(|i| i.series_id.as_deref());
        let of = series(id);
        !resume.iter().any(|r| *r == id || of.is_some() && series(r) == of)
    }

    /// What was watched here that the server hadn't heard of.
    pub fn unsent(&self, client: &Client, with_unsent: impl Fn(Item) -> Item) -> Vec<Unsent> {
        let news = |was: &Item| {
            let now = with_unsent(was.clone());
            (now.user_data != was.user_data).then(|| Unsent {
                wide: cards::wide_card(client, &now),
                poster: cards::poster_card(client, &now),
                hero: cards::hero_from(client, &now),
                over: cards::done_with(&now) && !cards::done_with(was),
            })
        };
        self.0.iter().filter_map(news).collect()
    }
}

/// A title as Home shows it once it was watched here, for a Home that was
/// loaded before.
pub struct Unsent {
    wide: CardData,
    poster: CardData,
    pub hero: HeroData,
    /// It was watched to its end: nothing to go on with.
    over: bool,
}

impl Unsent {
    /// The one that the card `id` is of.
    pub fn find<'a>(all: &'a [Unsent], id: &str) -> Option<&'a Unsent> {
        all.iter().find(|u| u.wide.id == id)
    }

    /// Its card in a row of `wide` ones or of posters.
    pub fn card(&self, wide: bool) -> &CardData {
        if wide { &self.wide } else { &self.poster }
    }

    /// Whether the card `id` leaves the row `key`.
    pub fn leaves(all: &[Unsent], key: &str, id: &str) -> bool {
        [CONTINUE, NEXT_UP].contains(&key) && Unsent::find(all, id).is_some_and(|u| u.over)
    }

    /// Takes what is over out of the banner, whose titles have the id `of`.
    pub fn leave_banner<H>(all: &[Unsent], heroes: &mut Vec<H>, of: impl Fn(&H) -> &str) {
        let over = |h: &H| Unsent::find(all, of(h)).is_some_and(|u| u.over);
        // What to go on with instead isn't known: rather this than no banner.
        if !heroes.iter().all(over) {
            heroes.retain(|h| !over(h));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::discover::{POPULAR, TRENDING};
    use super::*;

    #[test]
    fn next_up_makes_room_for_rows_of_another_load() {
        let item = |id: &str, series: Option<&str>| Item { id: id.into(), series_id: series.map(Into::into), ..Default::default() };
        let mut sent = OnHome::default();
        sent.add(&[item("e1", Some("s")), item("e2", Some("s")), item("other", Some("t")), item("film", None), item("film2", None)]);
        let room = |id: &str| sent.next_up_beside(id, &["e1", "film"]);
        assert!(!room("e1") && !room("e2") && !room("film"));
        assert!(room("other") && room("film2") && room("unknown"));
    }

    #[test]
    fn a_row_that_didnt_load_stays_once_in_its_place() {
        let order = [CONTINUE, NEXT_UP, FAVOURITES, "a", "b"].map(String::from);
        let old = [CONTINUE, NEXT_UP, "off", FAVOURITES, "a", "b"].map(|k| (k, "old"));
        let after = |fresh: &[&'static str], missing: &[&str]| {
            let mut rows: Vec<(&str, &str)> = fresh.iter().map(|k| (*k, "new")).collect();
            let missing: Vec<String> = missing.iter().map(|k| k.to_string()).collect();
            keep_missing(&mut rows, &old, &missing, &order, |r| r.0);
            rows
        };
        // A show watched again fills Next Up on its own: not a second row.
        assert_eq!(after(&[CONTINUE, NEXT_UP, "a"], &[NEXT_UP]), [(CONTINUE, "new"), (NEXT_UP, "old"), ("a", "new")]);
        assert_eq!(after(&[NEXT_UP, "a"], &[CONTINUE]), [(CONTINUE, "old"), (NEXT_UP, "new"), ("a", "new")]);
        assert_eq!(after(&[CONTINUE, "b"], &[FAVOURITES, "a"]), [(CONTINUE, "new"), (FAVOURITES, "old"), ("a", "old"), ("b", "new")]);
        // Gone, not missing.
        assert_eq!(after(&[CONTINUE], &[]), [(CONTINUE, "new")]);
        // Turned off since.
        assert_eq!(after(&[CONTINUE], &["off"]), [(CONTINUE, "new")]);
    }

    #[test]
    fn next_up_leaves_out_shows_in_progress() {
        let ep = |id: &str, series: Option<&str>| Item {
            id: id.into(),
            series_id: series.map(Into::into),
            ..Item::default()
        };
        let resume = [ep("a5", Some("a")), ep("film", None)];
        let next = [ep("a6", Some("a")), ep("b1", Some("b")), ep("film", None), ep("other", None)];
        let ids: Vec<&str> = next_up_beside(&next, &resume).iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["b1", "other"]);
    }

    fn k(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|k| k.to_string()).collect()
    }

    const ALL: [&str; 6] = [CONTINUE, NEXT_UP, "latest:a", "latest:b", TRENDING, POPULAR];

    #[test]
    fn moves_land_where_dropped() {
        for from in 0..ALL.len() {
            for to in 0..ALL.len() {
                let mut a = Arrangement::default();
                move_row(&mut a, &k(&ALL), ALL[from], ALL[to]);
                let mut want = k(&ALL);
                let moved = want.remove(from);
                want.insert(to, moved);
                assert_eq!(a.sorted(&k(&ALL)), want, "{from} to {to}");
            }
        }
    }

    #[test]
    fn a_new_library_follows_the_one_before_it() {
        let mut a = Arrangement::default();
        move_row(&mut a, &k(&ALL), ALL[2], ALL[0]);
        assert_eq!(
            a.sorted(&k(&[CONTINUE, NEXT_UP, "latest:a", "latest:new", "latest:b"])),
            k(&["latest:a", "latest:new", CONTINUE, NEXT_UP, "latest:b"])
        );
    }

    #[test]
    fn rows_that_connect_later_take_their_usual_place() {
        // Reordered without AniList or Seerr, the library moved to the top.
        let mut a = Arrangement::default();
        move_row(&mut a, &k(&[CONTINUE, NEXT_UP, "latest:a"]), "latest:a", CONTINUE);
        assert_eq!(
            a.sorted(&k(&[CONTINUE, NEXT_UP, AIRING, "latest:a", TRENDING, POPULAR])),
            k(&["latest:a", CONTINUE, NEXT_UP, AIRING, TRENDING, POPULAR])
        );
    }
}
