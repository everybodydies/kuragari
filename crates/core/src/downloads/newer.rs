//! What became on the server of the files that were downloaded: replaced by
//! another one, or moved to a new id.
//!
//! Jellyfin makes an item's id from the path of its file. A file replaced under
//! its old name keeps the id and gets another size; one with a new name is a
//! new title to Jellyfin. The download then takes the new id
//! ([`Entry::move_to`]), so its title's page still knows it, auto-download
//! doesn't fetch it a second time, and what is watched of it has a place to go.
//!
//! While a newer file downloads, [`Entry::old`] keeps the copy that is there, so
//! the title goes on playing. It goes once the new one is there
//! ([`Downloads::let_go`]), or before if there isn't room for both.
//!
//! [`Entry::newer`] is a hint, and [`Downloads::download_again`] is what the
//! user does about it. Only with a setting that is off at first does
//! [`Downloads::replace_next`] do that by itself.

use jiff::SignedDuration;

use super::*;
use jellyfin::ItemsQuery;
use crate::play::has_file;
use crate::versions::has_versions;

/// How many downloads are asked about at once.
const PAGE: usize = 50;

/// Search results looked through for a film under its new id.
const RESULTS: u32 = 20;

/// Seconds a newer file has to stay as it is before it replaces a download
/// unasked: it may still be on its way to the server.
const SETTLED: i64 = 5 * 60;

/// Another file than the one downloaded, on the server.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Newer {
    /// Its media source id.
    pub source: String,
    pub bytes: u64,
    /// As long as the downloaded one, so a place in one is the same place in
    /// the other.
    pub same_cut: bool,
    /// Unix seconds: since when it is known like this.
    pub since: i64,
}

impl Entry {
    /// Whether `file` is the one that was downloaded, going by its size.
    /// `None`: that can't be told.
    fn is_file(&self, file: &MediaSource) -> Option<bool> {
        let size = file.size.filter(|b| *b > 0)?;
        // What arrived can be newer than what the server had looked at by then.
        let arrived = self.total.filter(|_| self.quality == 0);
        let known = [self.media_source.as_ref().and_then(|s| s.size), arrived];
        let mut known = known.into_iter().flatten().filter(|b| *b > 0).peekable();
        known.peek()?;
        Some(known.any(|b| b == size))
    }

    /// The file of `item`, its title as the server has it now, that stands
    /// where the downloaded one did. `None`: that one is gone, and only
    /// versions are left that were there beside it.
    fn file_now<'a>(&self, item: &'a Item) -> Option<&'a MediaSource> {
        let own = &self.media_source.as_ref()?.id;
        let files = || item.media_sources.iter().filter(|s| !s.is_remote);
        let beside = |s: &MediaSource| {
            self.beside.contains(&s.id) || self.old_ids.is_empty() && self.item.media_sources.iter().any(|k| k.id == s.id)
        };
        files()
            .find(|s| s.id == *own)
            .or_else(|| files().find(|s| !beside(s) && self.is_file(s) == Some(true)))
            .or_else(|| files().find(|s| !beside(s)))
    }

    /// Compares the download with its title as the server has it now, with its
    /// files. Whether anything changed.
    pub fn compare(&mut self, item: &Item) -> bool {
        if self.state != State::Done || self.removed || item.media_sources.is_empty() {
            return false;
        }
        let mut newer = self.file_now(item).filter(|f| self.is_file(f) == Some(false)).map(|f| Newer {
            source: f.id.clone(),
            bytes: f.size.unwrap_or(0),
            same_cut: self.media_source.as_ref().is_none_or(|own| crate::versions::same_length(own, f)),
            since: now_unix(),
        });
        if let (Some(newer), Some(known)) = (&mut newer, &self.newer)
            && (&newer.source, newer.bytes, newer.same_cut) == (&known.source, known.bytes, known.same_cut)
        {
            newer.since = known.since;
        }
        if self.newer == newer {
            return false;
        }
        if newer.as_ref().is_some_and(|n| !n.same_cut) {
            // Those come from the server, and are of the other file.
            self.item.trickplay.clear();
        }
        self.newer = newer;
        true
    }

    /// The title has a new id on the server: `item`, with its files. The
    /// download is known by that from now on.
    pub(super) fn move_to(&mut self, mut item: Item) {
        if self.old_ids.is_empty() {
            let own = self.media_source.as_ref().map(|s| s.id.as_str());
            let others = self.item.media_sources.iter().map(|s| &s.id).filter(|id| Some(id.as_str()) != own);
            self.beside = others.cloned().collect();
        }
        item.chapters = self.chapters().to_vec();
        // How it was when it was downloaded.
        item.user_data = self.item.user_data.take();
        let length = self.media_source.as_ref().and_then(|s| s.run_time_ticks);
        item.run_time_ticks = length.or(self.item.run_time_ticks).or(item.run_time_ticks);
        let old = std::mem::replace(&mut self.id, item.id.clone());
        self.old_ids.retain(|id| *id != self.id);
        self.old_ids.push(old);
        // The same file under another name.
        let same = self.file_now(&item).filter(|f| self.is_file(f) == Some(true)).map(|f| f.id.clone());
        if let (Some(id), Some(own)) = (same, &mut self.media_source) {
            own.id = id;
        }
        self.newer = None;
        // It had none to give under the old one.
        self.markers_wait = 0;
        self.item = item.clone();
        self.compare(&item);
    }

    /// The media source id the server knows the downloaded file by. For one
    /// that was replaced, that of the file in its place.
    pub fn source_id(&self) -> Option<&str> {
        let own = self.media_source.as_ref().map(|s| s.id.as_str());
        self.newer.as_ref().map(|n| n.source.as_str()).or(own).filter(|id| !id.is_empty())
    }

    /// [`Entry::newer`], while there is a download it can stand in for.
    pub fn newer_file(&self) -> Option<&Newer> {
        self.newer.as_ref().filter(|_| self.state == State::Done && !self.removed)
    }

    /// Progress its title had no place for has one again. Whether there was
    /// any.
    fn place_again(&mut self, there: &Item) -> bool {
        let unsent = self.pending_sync || self.unplaced;
        (self.pending_sync, self.unplaced) = (unsent && !self.played_later(there), false);
        unsent
    }

    /// Whether the server is asked about its file.
    fn is_looked_after(&self) -> bool {
        self.state == State::Done && (!self.removed || self.unplaced)
    }

    /// Whether `there` was played after the download was.
    fn played_later(&self, there: &Item) -> bool {
        self.played_before(there, SignedDuration::ZERO)
    }

    /// The same, by more than `by`.
    pub(super) fn played_before(&self, there: &Item, by: SignedDuration) -> bool {
        let at = |d: Option<&str>| crate::dates::moment(d?);
        let there = at(there.user_data.as_ref().and_then(|u| u.last_played_date.as_deref()));
        there.zip(at(self.last_played.as_deref())).is_some_and(|(there, here)| there - here > by)
    }

    /// Whether a newer file may take its place unasked: it isn't watched, and
    /// the place it was left at holds in the new one.
    fn may_be_replaced(&self) -> bool {
        self.newer_file().is_some_and(|n| n.same_cut || self.position_ticks == 0) && !self.played
    }

    /// Off to the queue once more, for the file the server has now. How far it
    /// was watched stays.
    /// `size`: what to expect of it. `keep`: the copy that is there stays until
    /// then.
    fn start_over(&mut self, size: Option<u64>, keep: bool, now: i64) {
        self.old = keep.then(|| Box::new(Entry { old: None, ..self.clone() }));
        self.queue_again();
        if let Some(newer) = self.newer.take() {
            // The one that was offered, whatever version is picked.
            self.version = Some(newer.source);
            if !newer.same_cut && !keep {
                self.lose_place();
            }
        }
        self.file.clear();
        self.bytes = 0;
        self.total = None;
        self.validator = None;
        self.media_source = None;
        self.subtitles.clear();
        self.more_audio.clear();
        self.segments.clear();
        self.thumb = None;
        self.expected = size.map(|bytes| Expected { quality: 0, bytes });
        self.measured = None;
        self.beside.clear();
        self.auto = false;
        // Watched before, it stays until it is seen again.
        self.added = now;
    }

    /// The new file is another cut: where the old one was left is another scene
    /// in it.
    fn lose_place(&mut self) {
        self.position_ticks = 0;
        self.begun_from = None;
        self.pending_sync &= self.played;
        self.unplaced &= self.played;
    }

    /// The newer file is there, and where the title was left is a place in the old
    /// one.
    pub(super) fn left_in_old_cut(&self) -> bool {
        self.state == State::Done && self.old.as_ref().is_some_and(|old| old.newer.as_ref().is_some_and(|n| !n.same_cut))
    }

    /// Nothing plays from the old copy any more: from here on, a place is one in the
    /// newer file.
    pub(super) fn leave_old_cut(&mut self) {
        if self.left_in_old_cut() {
            self.lose_place();
            (self.open, self.live) = (false, Live::No);
            if let Some(newer) = self.old.as_mut().and_then(|old| old.newer.as_mut()) {
                newer.same_cut = true;
            }
        }
    }

    /// Gives up the copy of the older file, for good.
    fn take_old(&mut self) -> Option<Entry> {
        self.leave_old_cut();
        self.old.take().map(|old| *old)
    }
}

/// Of one that gets its newer file by itself, in tooltips, menus and for screen
/// readers. Cards say "Newer file" with Auto-download's icon.
const COMES: &str = "Newer file, downloads by itself soon";

/// "Newer file on the server · 3.1 GB", or "". `coming`: those that get theirs
/// by themselves ([`Downloads::coming_newer`]).
pub fn newer_text(e: &Entry, coming: &HashSet<String>) -> String {
    let Some(newer) = e.newer_file() else { return String::new() };
    if coming.contains(&e.id) {
        return COMES.into();
    }
    crate::cards::join(&["Newer file on the server".into(), format_bytes(newer.bytes)])
}

/// The same on the card of a show or film, which has less room: "2 newer
/// files", "Newer file · 3.1 GB", or "".
pub fn newer_on_card(group: &Group, coming: &HashSet<String>) -> String {
    let newer: Vec<&Newer> = group.entries.iter().filter_map(|e| e.newer_file()).collect();
    match newer.as_slice() {
        [] => String::new(),
        [_] if newer_comes(group, coming) => COMES.into(),
        [film] if !group.series => crate::cards::join(&["Newer file".into(), format_bytes(film.bytes)]),
        files => format!("{} newer file{}", files.len(), plural(files.len())),
    }
}

/// Whether that is a film's that comes by itself.
pub fn newer_comes(group: &Group, coming: &HashSet<String>) -> bool {
    !group.series && group.entries.iter().any(|e| coming.contains(&e.id))
}

/// What "Download again" says while downloads wait for Wi-Fi: without room for
/// both, the old copy would be gone until then.
pub const AGAIN_HELD: &str = "Downloads wait for Wi-Fi. What you have stays until then.";

/// What a press on "Download again" says. `room`, `disk`: as [`short_of_space_text`]
/// takes them. `name`:
/// as the notices name a download.
pub fn again_text(again: &Again, room: Option<Room>, disk: &str, name: impl Fn(&Entry) -> String) -> Option<String> {
    let of = |list: &[Entry]| match list {
        [one] => name(one),
        more => format!("{} files", more.len()),
    };
    let short = match again.no_room.as_slice() {
        [] => String::new(),
        list => format!("No room for {}{}", of(list), under(room, disk)),
    };
    match again.old.as_slice() {
        [] if short.is_empty() && !again.others.is_empty() => {
            Some(format!("{} was downloaded by another account. Sign in there to download it again.", of(&again.others)))
        }
        [] if short.is_empty() => None,
        [] => Some(format!("{short}. What you have stays.")),
        list => Some([format!("Downloading {} again", of(list)), short].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(". ")),
    }
}

impl Again {
    /// All of them are downloaded again, so the message only confirms it.
    pub fn is_plain(&self) -> bool {
        !self.old.is_empty() && self.no_room.is_empty()
    }
}

/// What became of progress whose title has another id on the server now.
pub(super) enum Moved {
    /// Nothing is left to send.
    Told,
    /// The title, which another device took further.
    Behind(Box<Item>),
    /// The title isn't there.
    Gone,
}

/// Finds titles under their new ids.
pub(super) struct Finder<'a> {
    client: &'a Client,
    /// The episodes of the shows asked about, by the ids they had, and whether
    /// only the show's name led to them.
    shows: HashMap<String, (Vec<Item>, bool)>,
}

impl<'a> Finder<'a> {
    pub(super) fn new(client: &'a Client) -> Self {
        Self { client, shows: HashMap::new() }
    }

    /// The title `gone` was, with its files. `None`: it isn't there any more,
    /// or it never left.
    pub(super) async fn find(&mut self, gone: &Item) -> jellyfin::Result<Option<Item>> {
        let found = match gone.kind {
            ItemKind::Episode => self.episode(gone).await?,
            ItemKind::Movie => self.film(gone).await?,
            _ => None,
        };
        let Some(found) = found else { return Ok(None) };
        // Left out of a list, it may still be there.
        match self.client.item(&gone.id).await {
            Err(jellyfin::Error::NotFound(_)) => {}
            Err(e) => return Err(e),
            Ok(_) => return Ok(None),
        }
        self.client.item(&found).await.map(Some)
    }

    async fn film(&self, gone: &Item) -> jellyfin::Result<Option<String>> {
        // Many titles can have a short name in theirs, so its year's first.
        let mut query = ItemsQuery::new().search(&gone.name).types([ItemKind::Movie]).recursive(true).limit(RESULTS);
        for years in [gone.production_year, None] {
            query.years = years.into_iter().collect();
            let results = self.client.items(&query).await?.items;
            if let Some(film) = results.into_iter().find(|i| i.id != gone.id && has_file(i) && same_film(gone, i)) {
                return Ok(Some(film.id));
            }
        }
        Ok(None)
    }

    async fn episode(&mut self, gone: &Item) -> jellyfin::Result<Option<String>> {
        let number = |e: &Item| Some((e.parent_index_number?, e.index_number?));
        let (Some(series), Some(at)) = (&gone.series_id, number(gone)) else { return Ok(None) };
        if !self.shows.contains_key(series) {
            let mut episodes = self.episodes(series).await?;
            let mut by_name = false;
            if episodes.is_empty()
                && let Some(moved) = self.show(gone.series_name.as_deref().unwrap_or_default()).await?
            {
                episodes = self.episodes(&moved).await?;
                by_name = true;
            }
            self.shows.insert(series.clone(), (episodes, by_name));
        }
        let Some((episodes, by_name)) = self.shows.get(series) else { return Ok(None) };
        // Another show can have the same name.
        let same = |e: &Item| !by_name || same_ids(gone, e).unwrap_or_else(|| same_name(&gone.name, &e.name));
        let there = |e: &&Item| e.id != gone.id && has_file(e) && number(e) == Some(at) && same(e);
        Ok(episodes.iter().find(there).map(|e| e.id.clone()))
    }

    async fn episodes(&self, series: &str) -> jellyfin::Result<Vec<Item>> {
        match self.client.episodes(series, None).await {
            Err(jellyfin::Error::NotFound(_)) => Ok(Vec::new()),
            answer => answer,
        }
    }

    /// The one show called `name`, for a show whose folder got another name.
    async fn show(&self, name: &str) -> jellyfin::Result<Option<String>> {
        if name.is_empty() {
            return Ok(None);
        }
        let results = self.client.search_kinds(name, &[ItemKind::Series], RESULTS).await?;
        let mut same = results.into_iter().filter(|s| same_name(&s.name, name));
        Ok(same.next().filter(|_| same.next().is_none()).map(|s| s.id))
    }
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Whether two titles are the same by the first service that knows both.
fn same_ids(a: &Item, b: &Item) -> Option<bool> {
    let id = |i: &Item, service| i.provider_id(service).filter(|v| !v.is_empty()).map(str::to_owned);
    ["Tmdb", "Imdb", "Tvdb"]
        .into_iter()
        .find_map(|service| Some(id(a, service)? == id(b, service)?))
}

fn same_film(a: &Item, b: &Item) -> bool {
    same_ids(a, b).unwrap_or_else(|| same_name(&a.name, &b.name) && a.production_year == b.production_year)
}

/// What [`Downloads::download_again`] did.
#[derive(Default)]
pub struct Again {
    /// Those that are queued again, as they were.
    pub old: Vec<Entry>,
    /// The files of those there isn't room to keep until the new ones are there,
    /// for [`Downloads::delete`]: they start once those are gone.
    pub files: Option<Going>,
    /// Those whose newer file doesn't fit under the space limit: they stay as
    /// they are.
    pub no_room: Vec<Entry>,
    /// Those of other accounts: only theirs could get them back.
    pub others: Vec<Entry>,
    /// A hint changed on the way, so the list is to be saved.
    pub changed: bool,
}

impl Downloads {
    /// Asks the server about the finished downloads of `account`: which have
    /// another file there now, and which are there under a new id. One that
    /// `plays` keeps its id until it is over. Whether anything changed; an
    /// error ends the look, and what was found by then stays.
    pub async fn look_for_newer(&self, client: &Client, account: &Account, plays: impl Fn(&Entry) -> bool) -> (bool, jellyfin::Result<()>) {
        let mut changed = false;
        let looked = self.look(client, account, plays, &mut changed).await;
        (changed, looked)
    }

    async fn look(&self, client: &Client, account: &Account, plays: impl Fn(&Entry) -> bool, changed: &mut bool) -> jellyfin::Result<()> {
        let ids: Vec<String> = self
            .with_entries(|es| {
                let finished = |e: &&Entry| e.is_looked_after() && e.belongs_to(account);
                es.iter().filter(finished).map(|e| e.id.clone()).collect()
            })
            .unwrap_or_default();
        let mut finder = Finder::new(client);
        for ids in ids.chunks(PAGE) {
            let there = client.items(&ItemsQuery::new().ids(ids).fields(["MediaSources"])).await?.items;
            for id in ids {
                if let Some(item) = there.iter().find(|i| i.id == *id) {
                    *changed |= self.compare(item, account);
                    // Gone for a while, it came back under its name.
                    *changed |= self.with_exactly(id, |e| e.unplaced && e.place_again(item)) == Some(true);
                    continue;
                }
                let Some(gone) = self.with_exactly(id, |e| e.item_known_by_id()) else { continue };
                match finder.find(&gone).await? {
                    Some(item) => *changed |= self.moved(id, item, &plays),
                    // There is nothing to download again.
                    None => *changed |= self.with_exactly(id, |e| e.newer.take().is_some()) == Some(true),
                }
            }
        }
        Ok(())
    }

    /// [`Entry::compare`] for `account`'s download of `item`, if there is one.
    pub fn compare(&self, item: &Item, account: &Account) -> bool {
        self.with_exactly(&item.id, |e| e.belongs_to(account) && e.compare(item)) == Some(true)
    }

    fn with_exactly<T>(&self, id: &str, f: impl FnOnce(&mut Entry) -> T) -> Option<T> {
        self.with_entries(|es| es.iter_mut().find(|e| e.id == id).map(f)).flatten()
    }

    /// The download `id` is `item` on the server now.
    fn moved(&self, id: &str, item: Item, plays: impl Fn(&Entry) -> bool) -> bool {
        let move_it = |es: &mut Vec<Entry>, rules: &mut HashMap<String, ShowRule>| {
            // Downloaded under its new id too.
            let twice = es.iter().any(|e| e.id == item.id) || self.trashed_ids().contains(&item.id);
            let Some(e) = es.iter_mut().find(|e| e.id == id && e.is_looked_after()) else { return false };
            if plays(e) {
                return false;
            }
            let unsent = e.place_again(&item);
            // One that is deleted only waits to be sent.
            if twice || e.removed {
                return unsent | e.newer.take().is_some();
            }
            log::info!("the download {id} is {} on the server now", item.id);
            self.marks_follow(id, &item.id);
            let before = group_key(&e.item);
            e.move_to(item);
            let now = group_key(&e.item);
            if now != before
                && let Some(rule) = rules.get(&before).cloned()
            {
                // What its show is set to goes with it, and with its last one
                // from where it was.
                rules.entry(now).or_insert(rule);
                if !es.iter().any(|e| !e.removed && group_key(&e.item) == before) {
                    rules.remove(&before);
                }
            }
            true
        };
        self.with_rules(|rules| self.with_entries(|es| move_it(es, rules))).flatten().unwrap_or(false)
    }

    /// Queues the downloads in `ids` that have a newer file once more. What is
    /// there stays until then, if there is room for both. Otherwise its files are
    /// the caller's to delete. Save the list then.
    pub fn download_again(&self, ids: &[String], account: &Account, limits: &Limits, now: i64) -> Again {
        self.start_again(ids, account, limits, now, |_| true, false)
    }

    /// `may`: one it is false for is left alone. `unasked`: the user didn't
    /// pick them, so they lose nothing: without room for both, they stay.
    fn start_again(&self, ids: &[String], account: &Account, limits: &Limits, now: i64, may: impl Fn(&Entry) -> bool, unasked: bool) -> Again {
        let qualities = self.qualities(limits);
        let room = self.room(limits).map(|r| r.most);
        // Until the old files are known to go, none of these may start.
        let Ok(running) = self.running.lock() else { return Again::default() };
        let mut gone: Vec<Entry> = Vec::new();
        let queued = self.with_entries(|es| {
            let mut again = Again::default();
            let mut used = self.used(es);
            // A page can know the title by another of its ids.
            let ids: HashSet<String> = ids.iter().filter_map(|id| position_of(es, id).map(|i| es[i].id.clone())).collect();
            for e in es.iter_mut().filter(|e| ids.contains(&e.id) && !running.contains_key(&e.id)) {
                let Some(newer) = e.newer_file().filter(|_| may(e)) else { continue };
                if !e.belongs_to(account) {
                    again.others.push(e.clone());
                    continue;
                }
                // How big a conversion gets isn't known.
                let size = (qualities.of(&e.item) == 0).then_some(newer.bytes).filter(|b| *b > 0);
                // A conversion is hardly ever bigger than its original.
                let keep = room.is_none_or(|limit| fits(used, Some(newer.bytes), limit));
                let others = if keep { used } else { used.saturating_sub(e.takes()) };
                if !keep && (unasked || room.is_some_and(|limit| !fits(others, size, limit))) {
                    again.no_room.push(e.clone());
                    continue;
                }
                used = others + size.unwrap_or(0);
                again.old.push(e.clone());
                // One that was replaced a moment ago can still have the copy from
                // before.
                gone.extend(if keep { e.take_old() } else { Some(e.clone()) });
                let before = (e.auto, e.added);
                e.start_over(size, keep, now);
                e.replacing = unasked;
                if unasked {
                    // It counts as before.
                    (e.auto, e.added) = before;
                }
            }
            // First in the queue, or one that waits for space takes the room
            // the old files leave.
            es.sort_by_key(|e| !again.old.iter().any(|old| old.id == e.id));
            again
        });
        let mut again = queued.unwrap_or_default();
        again.files = self.going_now(gone);
        again
    }

    /// The copies of older files whose newer one is there: what is returned is for
    /// [`delete`](Self::delete), once the list is saved. One that `plays` stays
    /// until it is over.
    pub fn let_go(&self, plays: impl Fn(&Entry) -> bool) -> Option<Going> {
        let _running = self.running.lock().ok()?;
        let over = |e: &&mut Entry| e.state == State::Done && e.old.is_some() && !plays(e);
        let gone = self.with_entries(|es| es.iter_mut().filter(over).filter_map(Entry::take_old).collect());
        self.going_now(gone.unwrap_or_default())
    }

    /// Nothing is skipped: what downloads in their place has files of its own.
    /// Call with the `running` lock held.
    fn going_now(&self, gone: Vec<Entry>) -> Option<Going> {
        self.going(gone.into_iter().map(|entry| Trashed { entry, extra: Vec::new() }).collect(), HashSet::new())
    }

    /// Bytes of all downloads, as the space limit counts them.
    fn used(&self, es: &[Entry]) -> u64 {
        self.set_aside() + es.iter().filter(|e| !e.removed).map(Entry::takes).sum::<u64>()
    }

    /// [`download_again`](Self::download_again) for the next download that has a
    /// newer file, without being asked. One at a time, and only when it can
    /// start at once and there is room for both copies: the old one plays until
    /// the new one is there. One that fails also stops those after it. `may_start`:
    /// whether anything may download now. `told`: takes over what the server says
    /// about a title, which may have been watched elsewhere.
    pub async fn replace_next(
        &self,
        client: &Client,
        account: &Account,
        limits: &Limits,
        may_start: impl Fn() -> bool,
        plays: impl Fn(&Entry) -> bool,
        told: impl Fn(&Item),
        now: i64,
    ) -> Again {
        let has_slot = || may_start() && self.running.lock().is_ok_and(|r| r.len() < limits.at_once);
        if !has_slot() {
            return Again::default();
        }
        let mut changed = false;
        for (id, known) in self.replaceable(account, limits, &plays, now) {
            // Only once the server is known to be there, with a file that didn't
            // change since.
            let there = match client.item(&id).await {
                Ok(there) => there,
                Err(jellyfin::Error::NotFound(_)) => continue,
                Err(e) => {
                    log::debug!("whether {id} is still replaced: {e}");
                    break;
                }
            };
            changed |= self.compare(&there, account);
            told(&there);
            if !has_slot() {
                break;
            }
            let may = |e: &Entry| e.newer.as_ref() == Some(&known) && e.may_be_replaced() && !plays(e) && !self.keeps_still(e);
            let again = self.start_again(&[id], account, limits, now, may, true);
            if !again.old.is_empty() {
                return Again { changed: true, ..again };
            }
        }
        Again { changed, ..Again::default() }
    }

    /// The downloads that [`replace_next`](Self::replace_next) gets to by
    /// itself: now, once their newer file has settled, or after the one that is
    /// on its way. None after one that failed or was paused.
    pub fn coming_newer(&self, account: &Account, limits: &Limits) -> HashSet<String> {
        let stopped = |e: &Entry| e.replacing && !matches!(e.state, State::Done | State::Queued | State::Downloading);
        self.with_newer(account, limits, stopped, |_, _| true).into_iter().map(|(id, _)| id).collect()
    }

    /// Those [`replace_next`](Self::replace_next) may take, with their newer
    /// files. None while one is on its way.
    fn replaceable(&self, account: &Account, limits: &Limits, plays: impl Fn(&Entry) -> bool, now: i64) -> Vec<(String, Newer)> {
        let coming = |e: &Entry| e.replacing && e.state != State::Done;
        let now = |e: &Entry, newer: &Newer| newer.since <= now - SETTLED && !plays(e) && !self.keeps_still(e);
        self.with_newer(account, limits, coming, now)
    }

    /// The downloads of `account` whose newer file may take their place
    /// unasked, if they are also `ready`. None if one of its downloads `stops`
    /// the others.
    fn with_newer(&self, account: &Account, limits: &Limits, stops: impl Fn(&Entry) -> bool, ready: impl Fn(&Entry, &Newer) -> bool) -> Vec<(String, Newer)> {
        let qualities = self.qualities(limits);
        let most = self.room(limits).map(|r| r.most);
        self.with_entries(|es| {
            let mine = || es.iter().filter(|e| !e.removed && e.belongs_to(account));
            if mine().any(&stops) {
                return Vec::new();
            }
            let used = self.used(es);
            let may = |e: &Entry, newer: &Newer| {
                // The old copy stays until then. A conversion is hardly ever bigger
                // than its original.
                let room = most.is_none_or(|limit| fits(used, Some(newer.bytes), limit));
                // An original isn't to become a conversion.
                let alike = e.quality == qualities.of(&e.item);
                room && alike && e.may_be_replaced() && ready(e, newer)
            };
            mine().filter_map(|e| e.newer_file().filter(|n| may(e, n)).map(|n| (e.id.clone(), n.clone()))).collect()
        })
        .unwrap_or_default()
    }

    /// Sends what was watched of `id` to its title's new id, as the server no
    /// longer has the old one. False: there is none.
    pub(super) async fn send_to_moved(&self, client: &Client, finder: &mut Finder<'_>, e: &Entry) -> jellyfin::Result<Moved> {
        let Some(there) = finder.find(&e.item_known_by_id()).await? else { return Ok(Moved::Gone) };
        if e.is_behind(&there, e.position_ticks) {
            return Ok(Moved::Behind(Box::new(there)));
        }
        if e.played_later(&there) {
            return Ok(Moved::Told);
        }
        // A place in another cut is another scene.
        let mut moved = e.clone();
        moved.move_to(there.clone());
        let same_cut = moved.newer.is_none_or(|n| n.same_cut);
        if !same_cut && !e.played {
            return Ok(Moved::Told);
        }
        let ticks = if same_cut { e.position_ticks } else { 0 };
        if e.played && has_versions(&there) {
            client.mark_played(&there.id).await?;
        }
        let first = e.played && there.user_data.as_ref().is_none_or(|u| u.play_count == 0);
        let last = e.last_played.as_deref();
        client.set_user_data(&there.id, ticks, e.played.then_some(true), last, first.then_some(1)).await?;
        Ok(Moved::Told)
    }
}

impl Entry {
    /// Its item, under the id the download is known by.
    pub(super) fn item_known_by_id(&self) -> Item {
        Item { id: self.id.clone(), ..self.item.clone() }
    }
}
