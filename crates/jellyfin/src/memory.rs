//! What the server said since the app was started, so pages that were open
//! before open again while it is away ([`Client::remembered`](crate::Client::remembered)).
//!
//! Whole answers are kept for pages, up to [`ROOM`]. Of every title in a list
//! what the list told is kept too, for a page that was never opened. Nothing is
//! written to disk, and another account starts with nothing.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};

use crate::models::{Item, ItemKind, ItemsPage, UserData};

/// Bytes of answers: a page of a title is some 50 kB.
const ROOM: usize = 24 * 1024 * 1024;
/// Titles known from lists, about 2 kB each.
const TITLES: usize = 4000;
/// Titles of which it is known how far they were watched.
const STATES: usize = 20_000;
/// The share of a title at which Jellyfin starts to keep a position, and from
/// which it counts as watched, unless its owner changed them. The server's
/// next word corrects this.
const RESUMES: std::ops::Range<f64> = 0.05..0.9;

/// An answer with titles in it.
pub(crate) trait Titles {
    fn titles(&mut self) -> &mut [Item];
    /// Leaves out what `gone` says of. A title by itself stays.
    fn leave_out(&mut self, _gone: impl Fn(&Item) -> bool) {}
}

impl Titles for Item {
    fn titles(&mut self) -> &mut [Item] {
        std::slice::from_mut(self)
    }
}

impl Titles for Vec<Item> {
    fn titles(&mut self) -> &mut [Item] {
        self
    }

    fn leave_out(&mut self, gone: impl Fn(&Item) -> bool) {
        self.retain(|title| !gone(title));
    }
}

impl Titles for ItemsPage {
    fn titles(&mut self) -> &mut [Item] {
        &mut self.items
    }

    fn leave_out(&mut self, gone: impl Fn(&Item) -> bool) {
        let before = self.items.len();
        self.items.leave_out(gone);
        self.total_record_count = self.total_record_count.saturating_sub((before - self.items.len()) as u32);
    }
}

struct Answer {
    body: String,
    at: u64,
}

/// How far a title was watched, by the newest answer that told.
struct State {
    data: UserData,
    at: u64,
    /// It was marked or played here.
    set: bool,
}

#[derive(Default)]
struct Kept {
    /// Counts what was asked and told, to say which of two is newer.
    now: u64,
    /// By path and query, which has the user.
    answers: HashMap<String, Answer>,
    /// The oldest first. One asked for again stands at its end.
    order: VecDeque<String>,
    bytes: usize,
    titles: HashMap<String, Item>,
    titles_order: VecDeque<String>,
    states: HashMap<String, State>,
    /// Series and seasons marked as a whole: when, and as what.
    marked: HashMap<String, (u64, bool)>,
    /// Deleted from the server, which older lists don't know: when.
    gone: HashMap<String, u64>,
}

#[derive(Default)]
pub(crate) struct Memory(Mutex<Kept>);

impl Memory {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A request goes out. Its answer is as old as that: what was marked while
    /// it was on its way counts more.
    pub(crate) fn ask(&self) -> u64 {
        let mut kept = self.kept();
        kept.now += 1;
        kept.now
    }

    /// The server answered `key` with `body`, `asked` then.
    pub(crate) fn keep(&self, key: String, body: String, asked: u64) {
        self.kept().keep(key, body, asked, ROOM);
    }

    /// The server told of these in some answer.
    pub(crate) fn tell(&self, titles: &[Item], asked: u64) {
        self.kept().tell(titles, asked);
    }

    /// The server listed much of the library at once, to work something out: its
    /// films and shows are remembered as far as there is room, or they would
    /// push out what was on screen.
    pub(crate) fn tell_library(&self, titles: &[Item], asked: u64) {
        let mut kept = self.kept();
        for title in titles {
            let shown = matches!(title.kind, ItemKind::Movie | ItemKind::Series);
            if shown && kept.states.len() < STATES || kept.states.contains_key(&title.id) {
                kept.tell_state(title, asked);
            }
            if shown && kept.titles.len() < TITLES {
                kept.add(title);
            }
        }
    }

    /// The user marked `id`, and the server has it.
    pub(crate) fn mark(&self, id: &str, data: &UserData) {
        let mut kept = self.kept();
        let at = kept.set(id, data);
        kept.marked.insert(id.to_owned(), (at, data.played));
    }

    /// What the server has of `id` alone, such as its heart: its episodes don't
    /// share it.
    pub(crate) fn set(&self, id: &str, data: &UserData) {
        self.kept().set(id, data);
    }

    /// The server heard that `id` played up to `position`. It doesn't answer
    /// what it made of that.
    pub(crate) fn played_to(&self, id: &str, position: i64) {
        let mut kept = self.kept();
        let mut title = kept.titles.get(id).cloned().unwrap_or_default();
        if let Some(state) = kept.states.get(id) {
            title.user_data = Some(state.data.clone());
            let at = state.at;
            title.id = id.to_owned();
            kept.bring_up_to_date(&mut title, at);
        }
        let mut data = title.user_data.unwrap_or_default();
        let share = title.run_time_ticks.filter(|all| *all > 0).map(|all| position as f64 / all as f64);
        data.played |= share.is_some_and(|share| share >= RESUMES.end);
        let resumes = share.is_none_or(|share| RESUMES.contains(&share));
        data.playback_position_ticks = if resumes { position.max(0) } else { 0 };
        data.played_percentage = share.filter(|_| resumes).map(|share| share * 100.0);
        kept.set(id, &data);
    }

    /// What it answered to `key` last, as `read` makes it.
    pub(crate) fn answer<T: Titles, E>(&self, key: &str, read: impl FnOnce(&str) -> Result<T, E>) -> Option<Result<T, E>> {
        let kept = self.kept();
        let answer = kept.answers.get(key)?;
        Some(read(&answer.body).map(|mut said| {
            said.leave_out(|title| kept.is_gone(title));
            said.titles().iter_mut().for_each(|title| kept.bring_up_to_date(title, answer.at));
            said
        }))
    }

    /// The page `key` asks for, out of answers that were longer, shorter or
    /// began elsewhere. It ends where nothing more is known.
    pub(crate) fn part(&self, key: &str) -> Option<ItemsPage> {
        let (list, start, limit) = place_of(key);
        let kept = self.kept();
        let mut page = kept.piece(&list, start, limit)?;
        while let left @ 1.. = limit - page.items.len() as u32
            && let Some(more) = kept.piece(&list, start + page.items.len() as u32, left)
        {
            page.items.extend(more.items);
        }
        page.leave_out(|title| kept.is_gone(title));
        Some(page)
    }

    /// What lists told of the title `id`.
    pub(crate) fn title(&self, id: &str) -> Option<Item> {
        let kept = self.kept();
        let mut title = kept.titles.get(id)?.clone();
        kept.bring_up_to_date(&mut title, 0);
        Some(title)
    }

    pub(crate) fn has(&self, key: &str) -> bool {
        self.kept().answers.contains_key(key)
    }

    /// `id` is gone from the server.
    pub(crate) fn forget(&self, id: &str) {
        let mut kept = self.kept();
        kept.now += 1;
        let now = kept.now;
        kept.gone.insert(id.to_owned(), now);
        kept.titles.remove(id);
        kept.titles_order.retain(|t| t != id);
        let about: Vec<String> = kept.answers.keys().filter(|key| key.contains(id)).cloned().collect();
        about.iter().for_each(|key| kept.drop_answer(key));
    }

    /// Somebody else signs in.
    pub(crate) fn clear(&self) {
        *self.kept() = Kept::default();
    }
}

impl Kept {
    /// What one answer has of `list` from `start` on, the newest that has any.
    fn piece(&self, list: &str, start: u32, limit: u32) -> Option<ItemsPage> {
        let holds = |other: &str| {
            let (of, from, most) = place_of(other);
            of == list && (from..from.saturating_add(most)).contains(&start)
        };
        let mut found: Vec<(&String, &Answer)> = self.answers.iter().filter(|(other, _)| holds(other)).collect();
        found.sort_by_key(|(_, answer)| std::cmp::Reverse(answer.at));
        found.into_iter().find_map(|(other, answer)| {
            let mut page: ItemsPage = serde_json::from_str(&answer.body).ok()?;
            page.items = page.items.into_iter().skip((start - place_of(other).1) as usize).take(limit as usize).collect();
            page.start_index = start;
            page.items.iter_mut().for_each(|title| self.bring_up_to_date(title, answer.at));
            (!page.items.is_empty()).then_some(page)
        })
    }

    /// Whether it was deleted, by itself or with its season or show.
    fn is_gone(&self, title: &Item) -> bool {
        let with = [&title.series_id, &title.season_id].into_iter().flatten();
        with.chain([&title.id]).any(|id| self.gone.contains_key(id))
    }

    /// What the server has of `id` from now on, and when that was.
    fn set(&mut self, id: &str, data: &UserData) -> u64 {
        self.now += 1;
        self.states.insert(id.to_owned(), State { data: data.clone(), at: self.now, set: true });
        self.now
    }

    fn keep(&mut self, key: String, body: String, asked: u64, room: usize) {
        self.drop_answer(&key);
        if body.len() > room / 4 {
            return;
        }
        self.bytes += body.len();
        self.order.push_back(key.clone());
        self.answers.insert(key, Answer { body, at: asked });
        while self.bytes > room {
            let Some(oldest) = self.order.front().cloned() else { break };
            self.drop_answer(&oldest);
        }
    }

    fn drop_answer(&mut self, key: &str) {
        if let Some(old) = self.answers.remove(key) {
            self.bytes -= old.body.len();
            self.order.retain(|k| k != key);
        }
    }

    fn tell_state(&mut self, title: &Item, asked: u64) {
        // An answer from before it was deleted doesn't bring it back.
        if self.gone.get(&title.id).is_some_and(|at| *at < asked) {
            self.gone.remove(&title.id);
        }
        let Some(data) = title.user_data.as_ref().filter(|_| !title.id.is_empty()) else { return };
        if self.states.get(&title.id).is_none_or(|known| known.at <= asked) {
            self.states.insert(title.id.clone(), State { data: data.clone(), at: asked, set: false });
        }
    }

    /// Drops the older half of what the server told. What was marked here
    /// stays: no answer may have it.
    fn forget_states(&mut self) {
        let mut told: Vec<u64> = self.states.values().filter(|s| !s.set).map(|s| s.at).collect();
        told.sort_unstable();
        if let Some(half) = told.get(told.len() / 2).copied() {
            self.states.retain(|_, s| s.set || s.at > half);
        }
    }

    fn tell(&mut self, titles: &[Item], asked: u64) {
        if self.states.len() > STATES {
            self.forget_states();
        }
        for title in titles.iter().filter(|t| !t.id.is_empty()) {
            self.tell_state(title, asked);
            if let Some(show) = show_of(title).filter(|show| !self.titles.contains_key(&show.id)) {
                self.add(&show);
            }
            self.add(title);
        }
        while self.titles.len() > TITLES {
            let Some(oldest) = self.titles_order.pop_front() else { break };
            self.titles.remove(&oldest);
        }
    }

    fn add(&mut self, title: &Item) {
        if title.id.is_empty() || title.name.is_empty() {
            return;
        }
        let mut new = title.clone();
        match self.titles.remove(&title.id) {
            Some(known) => fill_in(&mut new, known),
            None => self.titles_order.push_back(title.id.clone()),
        }
        self.titles.insert(title.id.clone(), new);
    }

    /// How far `title`, told `at` that time, was watched by now.
    fn bring_up_to_date(&self, title: &mut Item, mut at: u64) {
        if let Some(state) = self.states.get(&title.id).filter(|s| s.at > at) {
            title.user_data = Some(state.data.clone());
            at = state.at;
        }
        let whole = [&title.series_id, &title.season_id].into_iter().flatten().filter_map(|id| self.marked.get(id));
        if let Some((_, played)) = whole.filter(|(marked, _)| *marked > at).max_by_key(|(marked, _)| *marked) {
            let data = title.user_data.get_or_insert_default();
            (data.played, data.playback_position_ticks, data.played_percentage) = (*played, 0, None);
            // A season's: how many it has isn't known here.
            data.unplayed_item_count = played.then_some(0);
        }
    }
}

/// What an episode tells of its show, which its page opens.
fn show_of(episode: &Item) -> Option<Item> {
    let (id, name) = episode.series_id.clone().zip(episode.series_name.clone())?;
    let poster = episode.series_primary_image_tag.iter().map(|tag| ("Primary".to_owned(), tag.clone())).collect();
    let backdrops = if episode.parent_backdrop_item_id.as_ref() == Some(&id) { episode.parent_backdrop_image_tags.clone() } else { Vec::new() };
    Some(Item { id, name, kind: ItemKind::Series, is_folder: true, image_tags: poster, backdrop_image_tags: backdrops, ..Item::default() })
}

/// Lists ask for different things: what `new` wasn't told stays as `known`.
fn fill_in(new: &mut Item, known: Item) {
    fn or<T>(new: &mut Option<T>, known: Option<T>) {
        if new.is_none() {
            *new = known;
        }
    }
    fn or_list<T>(new: &mut Vec<T>, known: Vec<T>) {
        if new.is_empty() {
            *new = known;
        }
    }
    or(&mut new.overview, known.overview);
    or(&mut new.original_title, known.original_title);
    or(&mut new.production_year, known.production_year);
    or(&mut new.run_time_ticks, known.run_time_ticks);
    or(&mut new.community_rating, known.community_rating);
    or(&mut new.official_rating, known.official_rating);
    or(&mut new.parent_id, known.parent_id);
    or(&mut new.user_data, known.user_data);
    or_list(&mut new.genres, known.genres);
    or_list(&mut new.backdrop_image_tags, known.backdrop_image_tags);
    if new.provider_ids.is_empty() {
        new.provider_ids = known.provider_ids;
    }
    if new.image_tags.is_empty() {
        new.image_tags = known.image_tags;
    }
}

/// The list that `key` is a page of, where that begins and how long it may be.
fn place_of(key: &str) -> (String, u32, u32) {
    let (path, query) = key.split_once('?').unwrap_or((key, ""));
    let (mut list, mut start, mut limit) = (path.to_owned(), 0, u32::MAX);
    for pair in query.split('&') {
        match pair.split_once('=') {
            Some(("startIndex", n)) => start = n.parse().unwrap_or(0),
            Some(("limit", n)) => limit = n.parse().unwrap_or(u32::MAX),
            _ => {
                list.push('&');
                list.push_str(pair);
            }
        }
    }
    (list, start, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: &str) -> Result<ItemsPage, serde_json::Error> {
        serde_json::from_str(body)
    }

    fn episode(played: bool) -> Item {
        Item {
            id: "e1".into(),
            name: "One".into(),
            series_id: Some("s".into()),
            user_data: Some(UserData { played, ..Default::default() }),
            ..Default::default()
        }
    }

    fn played(item: &Item) -> bool {
        item.user_data.as_ref().is_some_and(|d| d.played)
    }

    const EPISODES: &str = r#"{"Items":[{"Id":"e1","Name":"One","SeriesId":"s","UserData":{"Played":false}}]}"#;

    #[test]
    fn the_oldest_answers_make_room() {
        let mut kept = Kept::default();
        for key in ["a", "b", "c", "d"] {
            kept.keep(key.into(), "x".repeat(25), 1, 100);
        }
        // Asked for again, it is the newest.
        kept.keep("a".into(), "y".repeat(25), 1, 100);
        kept.keep("e".into(), "x".repeat(25), 1, 100);
        let mut left: Vec<&str> = kept.answers.keys().map(String::as_str).collect();
        left.sort_unstable();
        assert_eq!(left, ["a", "c", "d", "e"]);
        assert_eq!((kept.bytes, kept.order.len()), (100, 4));
        // One that would push out most of the others isn't kept.
        kept.keep("c".into(), "z".repeat(26), 1, 100);
        assert!(!kept.answers.contains_key("c"));
        assert_eq!(kept.bytes, 75);
    }

    #[test]
    fn an_older_answer_has_the_newest_watched_state() {
        let memory = Memory::default();
        memory.keep("season".into(), EPISODES.into(), memory.ask());
        let shown = || played(&memory.answer("season", read).unwrap().unwrap().items[0]);
        assert!(!shown());
        // Home heard later that it was watched.
        memory.tell(&[episode(true)], memory.ask());
        assert!(shown());
        // The show was marked as a whole since.
        memory.mark("s", &UserData { played: false, ..Default::default() });
        assert!(!shown());
        assert!(!played(&memory.title("e1").unwrap()));
        // And the season asked for once more.
        memory.keep("season".into(), EPISODES.replace("false", "true"), memory.ask());
        assert!(shown());
    }

    #[test]
    fn an_answer_that_was_on_its_way_doesnt_undo_a_mark() {
        let memory = Memory::default();
        let asked = memory.ask();
        memory.mark("e1", &UserData { played: true, ..Default::default() });
        memory.tell(&[episode(false)], asked);
        memory.keep("season".into(), EPISODES.into(), asked);
        assert!(played(&memory.title("e1").unwrap()));
        assert!(played(&memory.answer("season", read).unwrap().unwrap().items[0]));
        // One asked for since says how it is by now.
        memory.tell(&[episode(false)], memory.ask());
        assert!(!played(&memory.title("e1").unwrap()));
    }

    #[test]
    fn a_page_is_found_in_a_longer_answer() {
        let memory = Memory::default();
        let body = |ids: std::ops::Range<u32>| {
            let items: Vec<String> = ids.map(|n| format!(r#"{{"Id":"f{n}","Name":"F"}}"#)).collect();
            format!(r#"{{"Items":[{}],"TotalRecordCount":9}}"#, items.join(","))
        };
        memory.keep("/Items?parentId=a&startIndex=0&limit=2&userId=u".into(), body(0..2), memory.ask());
        memory.keep("/Items?parentId=a&startIndex=2&limit=5&userId=u".into(), body(2..7), memory.ask());
        let ids = |list: &str, start: u32, limit: u32| {
            let page = memory.part(&format!("/Items?parentId={list}&startIndex={start}&limit={limit}&userId=u"))?;
            assert_eq!((page.start_index, page.total_record_count), (start, 9));
            Some(page.items.into_iter().map(|t| t.id).collect::<Vec<_>>().join(" "))
        };
        assert_eq!(ids("a", 2, 3).as_deref(), Some("f2 f3 f4"));
        assert_eq!(ids("a", 5, 3).as_deref(), Some("f5 f6"));
        // Of several, as far as they go on.
        assert_eq!(ids("a", 0, 60).as_deref(), Some("f0 f1 f2 f3 f4 f5 f6"));
        assert_eq!((ids("a", 7, 3), ids("b", 0, 3)), (None, None));
    }

    #[test]
    fn a_mark_outlasts_a_library_too_large_to_remember() {
        let memory = Memory::default();
        memory.mark("e1", &UserData { played: true, ..Default::default() });
        let films = |from: usize| -> Vec<Item> {
            (from..from + STATES).map(|n| Item { id: format!("f{n}"), kind: ItemKind::Movie, ..episode(false) }).collect()
        };
        memory.tell(&films(0), memory.ask());
        memory.tell(&films(STATES), memory.ask());
        memory.tell(&[], memory.ask());
        assert!(memory.kept().states.len() <= STATES + 1);
        assert!(memory.kept().states.get("e1").is_some_and(|s| s.data.played));
    }

    #[test]
    fn the_whole_library_tells_how_far_its_titles_are() {
        let memory = Memory::default();
        let film = |played| Item { kind: ItemKind::Movie, ..episode(played) };
        memory.tell(&[film(false)], memory.ask());
        memory.tell_library(&[film(true)], memory.ask());
        assert!(played(&memory.title("e1").unwrap()));
    }

    #[test]
    fn a_show_marked_as_a_whole_has_no_unwatched_episodes_in_its_seasons() {
        let memory = Memory::default();
        let season = Item { id: "a".into(), user_data: Some(UserData { unplayed_item_count: Some(8), ..Default::default() }), ..episode(false) };
        memory.tell(&[season], memory.ask());
        memory.mark("s", &UserData { played: true, ..Default::default() });
        assert_eq!(memory.title("a").unwrap().user_data.unwrap().unplayed_item_count, Some(0));
    }

    #[test]
    fn a_heart_on_a_show_leaves_its_episodes_as_they_were() {
        let memory = Memory::default();
        memory.keep("season".into(), EPISODES.replace("false", "true"), memory.ask());
        memory.set("s", &UserData { is_favorite: true, played: false, ..Default::default() });
        assert!(played(&memory.answer("season", read).unwrap().unwrap().items[0]));
    }

    #[test]
    fn playing_moves_the_position_or_ends_as_watched() {
        let memory = Memory::default();
        let film = Item { run_time_ticks: Some(1000), user_data: Some(UserData { is_favorite: true, ..Default::default() }), ..episode(false) };
        memory.tell(&[film], memory.ask());
        let after = |position| {
            memory.played_to("e1", position);
            let data = memory.title("e1").unwrap().user_data.unwrap();
            assert!(data.is_favorite);
            (data.played, data.playback_position_ticks, data.played_percentage)
        };
        assert_eq!(after(400), (false, 400, Some(40.0)));
        assert_eq!(after(10), (false, 0, None));
        assert_eq!(after(950), (true, 0, None));
        // Watched again.
        assert_eq!(after(500), (true, 500, Some(50.0)));
    }

    #[test]
    fn a_deleted_title_leaves_the_lists_it_was_in() {
        let memory = Memory::default();
        let list = r#"{"Items":[{"Id":"e1","Name":"One","SeriesId":"s"},{"Id":"m","Name":"Dune"}],"TotalRecordCount":90}"#;
        memory.keep("p1".into(), list.into(), memory.ask());
        let shown = || {
            let page = memory.answer("p1", read).unwrap().unwrap();
            (page.items.iter().map(|i| i.id.clone()).collect::<Vec<_>>(), page.total_record_count)
        };
        memory.forget("m");
        assert_eq!(shown(), (vec!["e1".to_owned()], 89));
        // With its show.
        memory.forget("s");
        assert_eq!(shown(), (vec![], 88));
        // It was added once more.
        memory.tell(&[Item { id: "m".into(), name: "Dune".into(), ..Default::default() }], memory.ask());
        assert_eq!(shown(), (vec!["m".to_owned()], 89));
    }

    #[test]
    fn what_one_list_tells_adds_to_the_other() {
        let memory = Memory::default();
        let film = Item { id: "m".into(), name: "Dune".into(), ..Default::default() };
        memory.tell(&[Item { overview: Some("Sand.".into()), ..film.clone() }], memory.ask());
        memory.tell(&[Item { production_year: Some(2021), ..film }], memory.ask());
        let known = memory.title("m").unwrap();
        assert_eq!((known.overview.as_deref(), known.production_year), (Some("Sand."), Some(2021)));
    }

    #[test]
    fn an_episode_tells_of_its_show() {
        let memory = Memory::default();
        let listed = Item { series_name: Some("Dark".into()), series_primary_image_tag: Some("t".into()), ..episode(false) };
        memory.tell(std::slice::from_ref(&listed), memory.ask());
        let show = memory.title("s").unwrap();
        assert_eq!((show.name.as_str(), show.kind, show.poster()), ("Dark", ItemKind::Series, Some(("s", "t"))));
        // What is known of the show itself stays.
        memory.tell(&[Item { overview: Some("Caves.".into()), ..show }], memory.ask());
        memory.tell(&[listed], memory.ask());
        assert_eq!(memory.title("s").unwrap().overview.as_deref(), Some("Caves."));
    }

    #[test]
    fn what_was_deleted_and_another_account_are_forgotten() {
        let memory = Memory::default();
        memory.tell(&[episode(false)], memory.ask());
        memory.keep("/Items/e1?userId=u".into(), "{}".into(), memory.ask());
        memory.keep("/Items/e2?userId=u".into(), "{}".into(), memory.ask());
        memory.forget("e1");
        assert!(memory.title("e1").is_none() && !memory.has("/Items/e1?userId=u") && memory.has("/Items/e2?userId=u"));
        memory.clear();
        assert!(!memory.has("/Items/e2?userId=u"));
    }
}
