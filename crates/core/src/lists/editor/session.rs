//! One title in the list editor from opening it to saving it, for an app
//! that has no window of its own rules around it (the iPhone's). The desktop
//! app does the same steps in its event loop (`src/lists/entry.rs`).
//!
//! An anime on several services has one editor: the form is AniList's, and
//! [`Beside`] says what of a change goes to MyAnimeList and to Simkl, after
//! AniList's part. Without AniList the form is MyAnimeList's.

use trackers::Error;
use trackers::anilist::ListStatus;
use trackers::simkl::ListName;

use super::on_mal::OnMal;
use super::*;
use crate::errors::log_failure;
use crate::list_entry::both::{Beside, Besides};
use crate::list_entry::{COMPLETED, Filled, diff, keep_typed, parse_count, pick_status};
use crate::lists::{Bucket, Row, last_form, score_of, standing_of};
use crate::tracking::{ListTitle, StatusLine, anilist_standing, simkl_line_for};

/// How a title stands after a change, for what shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub entry: EntryId,
    /// Its list, whether it is watched again, and the episodes watched.
    /// `None`: on no list.
    pub now: Option<(Bucket, bool, u32)>,
    /// The new score, if that changed.
    pub score: Option<Option<u8>>,
}

/// A save or removal that is over, so the editor closes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Done {
    /// "" when nothing had to change.
    pub message: String,
    /// Part of it was refused.
    pub error: bool,
    /// It all went through as asked, so the message only confirms it.
    pub plain: bool,
}

/// A title's entry on Simkl and what a change of it starts from.
#[derive(Clone)]
struct OnSimkl {
    id: EntryId,
    known: Known,
    /// Episodes that can have been watched, if that is known.
    out: Option<u32>,
    was: Form,
    source: Source,
}

/// The Simkl entry beside the one in the form.
struct Side {
    on: OnSimkl,
    beside: Beside,
}

pub struct Session {
    pub id: EntryId,
    /// Whose entry is in the form.
    pub own: Service,
    pub title: String,
    pub facts: String,
    pub start: Start,
    /// What the fields said when it opened.
    opened: Form,
    /// Its episodes, 0 while unknown. On Simkl those that are out.
    pub total: u32,
    /// Why a change of all leaves a service alone.
    alone: Vec<String>,
    /// Its entry on AniList or MyAnimeList; `None` when it is on no list, or wasn't read.
    entry_id: Option<u64>,
    /// `None` for an entry on AniList or MyAnimeList.
    simkl: Option<OnSimkl>,
    /// MyAnimeList's entry beside AniList's.
    mal: Option<OnMal>,
    side: Option<Side>,
    /// What picking a status filled in, to take back if another is picked.
    filled: Vec<Filled>,
    /// What changed so far, also by a save that failed after it.
    shown: Vec<Shown>,
    device: String,
}

/// What one service's part of a change came to: nothing, or what it did.
type Step = Option<Did>;

/// Opens the title `id`. `title`: what its card calls it, until its service
/// has said its own. `own`: whose entry of an anime it is, as
/// [`EntryId::edited_on`] has it. `beside`: one editor changes Simkl too, and
/// its entry there, if that is known. `last`: what AniList's lists said when
/// they were last read, `Some(None)` for a title on none of them. `device`:
/// see [`crate::errors`].
pub async fn open(
    app: &Arc<impl Host>,
    id: EntryId,
    own: Service,
    title: &str,
    beside: Option<Option<EntryId>>,
    last: Option<Option<Row>>,
    device: &str,
) -> Result<Session, String> {
    let media_id = match id {
        EntryId::Simkl(catalog, id) => return Ok(from_simkl(app, read_simkl(app, catalog, id, device).await?, device).named(title)),
        EntryId::AniList(id) => id,
    };
    let other = async {
        match beside {
            Some(known) => Some(read_beside(app, media_id, known, device).await),
            None => None,
        }
    };
    let mal = async { if OnMal::is_wanted(own) { Some(OnMal::read(app, media_id, device).await) } else { None } };
    let (form, mal, other) = tokio::join!(from_anilist(app, own, media_id, last, device), mal, other);
    let mut session = form?;
    match mal {
        Some(Ok(Some(mal))) => session.put_mal(mal),
        Some(Ok(None)) => session.alone.push(has_none(Service::MyAnimeList)),
        Some(Err(why)) => session.alone.push(unread(Service::MyAnimeList, &why)),
        None => {}
    }
    match other {
        Some(Ok(Some(side))) => session.put_beside(side),
        Some(Ok(None)) => session.alone.push(has_none(Service::Simkl)),
        Some(Err(why)) => session.alone.push(unread(Service::Simkl, &why)),
        None => {}
    }
    session.opened = session.start.now.clone();
    Ok(session.named(title))
}

/// Where a title stands with this entry on `own`. `total`: its episodes, if
/// known.
fn stand(id: EntryId, own: Service, form: &Form, total: Option<u32>) -> StatusLine {
    let score = Some(score_of(form));
    let line = match id {
        EntryId::AniList(_) => {
            let there = standing_of(form);
            let (state, label) = anilist_standing(there.map(|(status, _)| Some(status)), there.map(|(_, watched)| watched), total);
            StatusLine { service: own.name(), state, label, entry: id.card_id_on(own), score, ..StatusLine::default() }
        }
        EntryId::Simkl(catalog, title) => simkl_line_for(catalog, title, crate::list_entry::simkl::list_of(form.status), parse_count(&form.progress), total, score),
    };
    StatusLine { url: id.url_on(own), ..line }
}

/// Where the title `id` stands on `own`, beside an editor that leaves it as it
/// is.
pub async fn stand_of(app: &Arc<impl Host>, id: EntryId, own: Service, device: &str) -> Option<StatusLine> {
    match id {
        EntryId::AniList(media_id) => {
            let waiting = tracking::waiting_anilist_change(app.store(), own, media_id);
            match tracking::anime_client(own)?.entry(media_id).await {
                Ok(m) => Some(stand(id, own, &once_sent(form_of(m.entry.as_ref()), waiting.as_ref(), false), m.episodes)),
                Err(e) => {
                    log::info!("{} entry {media_id}: {e}", own.name());
                    waiting.map(|c| stand(id, own, &once_sent(blank(), Some(&c), true), None))
                }
            }
        }
        EntryId::Simkl(catalog, title) => {
            let e = read_simkl(app, catalog, title, device).await.ok()?;
            let form = once_sent(e.form, waiting_on_simkl(app, id).as_ref(), e.down);
            Some(stand(id, own, &form, Some(small(e.out))))
        }
    }
}

fn waiting_on_simkl(app: &Arc<impl Host>, id: EntryId) -> Option<ListChange> {
    let EntryId::Simkl(catalog, id) = id else { return None };
    tracking::waiting_simkl_change(app.store(), catalog, id)
}

fn from_simkl(app: &Arc<impl Host>, e: SimklEntry, device: &str) -> Session {
    let waiting = waiting_on_simkl(app, e.id);
    let start = start_from(&e.form, waiting.as_ref(), Source { down: e.down, unread: e.down, waiting: false });
    let total = small(e.out);
    let on = OnSimkl { id: e.id, known: e.known, out: Some(total), was: start.was.clone(), source: start.source };
    Session { simkl: Some(on), ..Session::new(e.id, Service::Simkl, e.title, e.facts, start, total, device) }
}

async fn from_anilist(app: &Arc<impl Host>, own: Service, media_id: u64, last: Option<Option<Row>>, device: &str) -> Result<Session, String> {
    let client = tracking::anime_client(own).ok_or(connect(own))?;
    let id = EntryId::AniList(media_id);
    let (own, read) = read_anime(&client, own, media_id).await;
    let waiting = tracking::waiting_anilist_change(app.store(), own, media_id);
    match read {
        Ok(m) => {
            let start = start_from(&form_of(m.entry.as_ref()), waiting.as_ref(), Source::default());
            // AniList's own title says which season this is.
            let title = m.title.display().unwrap_or_default().to_owned();
            let entry_id = m.entry.as_ref().map(|e| e.id);
            Ok(Session { entry_id, ..Session::new(id, own, title, anilist_facts(&m), start, m.episodes.unwrap_or(0), device) })
        }
        Err(e) if e.is_retryable() && (last.is_some() || waiting.is_some()) => {
            log::info!("{} entry {media_id}: {e}", own.name());
            // On no list, or the change that waits says what it was.
            let row = last.flatten();
            let there = row.as_ref().map_or_else(blank, last_form);
            let start = start_from(&there, waiting.as_ref(), Source { down: true, unread: true, waiting: false });
            let total = row.as_ref().and_then(|r| r.episodes).unwrap_or(0);
            Ok(Session::new(id, own, row.map(|r| r.title).unwrap_or_default(), String::new(), start, total, device))
        }
        Err(e) => Err(tracker_error(own, &e, device)),
    }
}

async fn read_beside(app: &Arc<impl Host>, media_id: u64, known: Option<EntryId>, device: &str) -> Result<Option<Side>, String> {
    let client = simkl_client().ok_or(CONNECT_SIMKL)?;
    let id = match known {
        Some(id) => Some(id),
        None => find_on_simkl(&client, media_id, device).await?,
    };
    match id {
        Some(EntryId::Simkl(catalog, id)) => Ok(Some(side_of(app, read_simkl(app, catalog, id, device).await?))),
        _ => Ok(None),
    }
}

fn side_of(app: &Arc<impl Host>, e: SimklEntry) -> Side {
    let waiting = waiting_on_simkl(app, e.id);
    let source = Source { down: e.down, unread: e.down && waiting.as_ref().is_none_or(|c| c.unread), waiting: waiting.is_some() };
    // A change that waits was made from what was known better than now.
    let was = waiting.as_ref().filter(|_| e.down).map_or(e.form.clone(), |c| c.was.clone());
    let there = once_sent(e.form, waiting.as_ref(), e.down);
    let total = e.known.progress.total.max(small(e.known.progress.episodes.len()));
    let out = Some(small(e.out)).filter(|n| !e.down || *n > 0);
    let finish_day = e.known.finish_day(crate::dates::today()).map(|d| d.to_string()).unwrap_or_default();
    Side { on: OnSimkl { id: e.id, known: e.known, out, was, source }, beside: Beside { there, total, out, finish_day, ..Beside::default() } }
}

fn small(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl Session {
    fn new(id: EntryId, own: Service, title: String, facts: String, start: Start, total: u32, device: &str) -> Session {
        Session {
            id,
            own,
            title,
            facts,
            opened: start.now.clone(),
            start,
            total,
            alone: Vec::new(),
            entry_id: None,
            simkl: None,
            mal: None,
            side: None,
            filled: Vec::new(),
            shown: Vec::new(),
            device: device.to_owned(),
        }
    }

    fn named(mut self, title: &str) -> Session {
        if self.title.is_empty() {
            title.clone_into(&mut self.title);
        }
        self
    }

    /// Whether closing with `form` would lose something the user did here.
    /// A change that waits is in the fields from the start.
    pub fn would_lose(&self, form: &Form) -> bool {
        *form != self.opened
    }

    fn put_mal(&mut self, mut mal: OnMal) {
        mal.beside_form(&self.start.was);
        self.start_beside(&mal.beside);
        self.mal = Some(mal);
    }

    fn put_beside(&mut self, mut side: Side) {
        side.beside.anilist = self.episodes();
        self.start_beside(&side.beside);
        self.side = Some(side);
    }

    /// A title that is only on the other service's lists starts from what it
    /// says there. Not over a change that waits.
    fn start_beside(&mut self, beside: &Beside) {
        let blank = self.start.now == Form { status: PLANNING, ..blank() };
        if !self.start.source.waiting && self.start.was.status < 0 && blank && beside.there.status >= 0 {
            self.start.now = beside.as_start();
        }
    }

    fn episodes(&self) -> Option<u32> {
        Some(self.total).filter(|n| *n > 0)
    }

    pub fn is_movie(&self) -> bool {
        self.simkl.as_ref().is_some_and(|s| s.known.movie)
    }

    /// The services that are changed with it, for one that is for several.
    pub fn services(&self) -> Services {
        let beside = self.besides().services();
        Services::of(|s| s == self.own || beside.has(s))
    }

    /// The same title is changed on another service too.
    pub fn is_for_both(&self) -> bool {
        self.besides().services().any()
    }

    /// The other services' entries.
    fn besides(&self) -> Besides<'_> {
        let mal = self.mal.as_ref().map(|m| (&m.beside, m.source.down));
        Besides(mal.into_iter().chain(self.side.as_ref().map(|s| (&s.beside, s.on.source.down))).collect())
    }

    /// The statuses to pick from.
    pub fn choices(&self) -> Vec<i32> {
        match &self.simkl {
            Some(s) => simkl::choices(s.known.movie),
            None => (0..).take(crate::list_entry::STATUSES.len()).collect(),
        }
    }

    /// `form` with another status, and what follows from that filled in.
    pub fn pick(&mut self, mut form: Form, status: i32) -> Form {
        let today = crate::dates::today();
        let (was, episodes) = (self.start.was.status, self.episodes());
        // Simkl keeps no first day.
        let (started, finished) = match &self.simkl {
            None => (Some(today.to_string()), Some(today)),
            Some(s) if s.source.down => (None, Some(today)),
            Some(s) => (None, s.known.finish_day(today)),
        };
        let finished = finished.map(|d| d.to_string()).unwrap_or_default();
        pick_status(&mut form, was, status, episodes, started.as_deref(), &finished, &mut self.filled);
        form
    }

    /// What saving `now` changes on the other services, a line for each, for
    /// an editor of several.
    pub fn line(&self, now: &Form) -> String {
        self.besides().lines(&self.start.was, now, &self.alone)
    }

    /// Those that say something else, which can be made the same.
    pub fn differing(&self) -> Services {
        self.besides().differing(&self.start.was)
    }

    /// The others get all of the form, not only what is changed in it.
    pub fn is_same(&self) -> bool {
        self.besides().is_same()
    }

    pub fn set_same(&mut self, same: bool) {
        if let Some(m) = &mut self.mal {
            m.beside.same = same;
        }
        if let Some(s) = &mut self.side {
            s.beside.same = same;
        }
    }

    /// Where the title stands on each service that is changed here.
    pub fn stands(&self) -> Vec<StatusLine> {
        // A change that waits counts, but not what the fields start from.
        let own = if self.start.source.waiting { &self.start.now } else { &self.start.was };
        let mal = self.mal.as_ref().map(|m| stand(self.id, Service::MyAnimeList, &m.beside.there, m.beside.out));
        let simkl = self.side.as_ref().map(|s| stand(s.on.id, Service::Simkl, &s.beside.there, s.beside.out.or(Some(s.beside.total))));
        std::iter::once(stand(self.id, self.own, own, self.episodes())).chain(mal).chain(simkl).collect()
    }

    /// The other services that have it on a list.
    pub fn listed_beside(&self) -> Services {
        self.besides().listed()
    }

    /// Those that taking it off takes it off too.
    pub fn goes_along(&self) -> Services {
        self.besides().goes_along()
    }

    /// What to ask before it is taken off. See [`removal`].
    pub fn removal(&self) -> String {
        removal(self.own, self.start.listed, self.listed_beside(), self.goes_along())
    }

    /// What changed since this was asked last.
    pub fn take_shown(&mut self) -> Vec<Shown> {
        std::mem::take(&mut self.shown)
    }

    /// Sends what is changed in `now`. An error keeps the editor open, with
    /// [`Session::start`] as things are by then.
    pub async fn save(&mut self, app: &Arc<impl Host>, now: Form) -> Result<Done, String> {
        self.start.now = now.clone();
        let EntryId::AniList(media_id) = self.id else { return self.put_own_simkl(app, Some(now)).await };
        let was = self.start.was.clone();
        let mal = self.mal.as_ref().and_then(|m| m.beside.change(&was, &now).0);
        let simkl = self.side.as_ref().and_then(|s| s.beside.change(&was, &now).0);
        let own = self.put_anilist(app, media_id, now).await?;
        self.then(app, own, mal.map(Some), simkl.map(Some)).await
    }

    /// Takes it off the list. `now`: what the fields say, for when that fails.
    pub async fn remove(&mut self, app: &Arc<impl Host>, now: Form) -> Result<Done, String> {
        self.start.now = now;
        let EntryId::AniList(media_id) = self.id else { return self.put_own_simkl(app, None).await };
        let along = self.goes_along();
        let own = self.take_off_anilist(app, media_id).await?;
        let off = |s| along.has(s).then_some(None);
        self.then(app, own, off(Service::MyAnimeList), off(Service::Simkl)).await
    }

    /// An entry that is edited as Simkl's.
    async fn put_own_simkl(&mut self, app: &Arc<impl Host>, now: Option<Form>) -> Result<Done, String> {
        let Some(on) = self.simkl.clone() else { return Ok(Done::default()) };
        let mut parts = Parts::of(&self.title);
        if let Some(did) = self.put_simkl(app, on, now).await? {
            parts.add(Service::Simkl, Ok(did));
        }
        done(&parts)
    }

    /// The other services' parts, after the form's own. `mal`, `simkl`: what
    /// each should have, `Some(None)` to take it off, `None` for no part.
    async fn then(&mut self, app: &Arc<impl Host>, own: Step, mal: Option<Option<Form>>, simkl: Option<Option<Form>>) -> Result<Done, String> {
        let mut parts = Parts::of(&self.title);
        if let Some(did) = own {
            parts.add(self.own, Ok(did));
        }
        if let (Some(now), Some(on)) = (mal, self.mal.clone())
            && let Some(part) = self.put_on_mal(app, on, now).await.transpose()
        {
            parts.add(Service::MyAnimeList, part);
        }
        if let (Some(now), Some(on)) = (simkl, self.side.as_ref().map(|s| s.on.clone()))
            && let Some(part) = self.put_simkl(app, on, now).await.transpose()
        {
            parts.add(Service::Simkl, part);
        }
        done(&parts)
    }

    async fn put_on_mal(&self, app: &Arc<impl Host>, on: OnMal, now: Option<Form>) -> Result<Step, String> {
        on.send(app, &self.title, now).await
    }

    // ----- AniList's part, or MyAnimeList's without it -------------------------------------

    fn show_anilist(&mut self, media_id: u64, now: Option<(ListStatus, u32)>, score: Option<Option<u8>>) {
        let entry = EntryId::AniList(media_id);
        if self.own != entry.named_on() {
            // The lists show AniList's.
            return;
        }
        let now = now.map(|(s, n)| (Bucket::of(s), s == ListStatus::Repeating, n));
        self.shown.push(Shown { entry, now, score });
    }

    /// Keeps the change for when AniList is back.
    fn later_anilist(&mut self, app: &Arc<impl Host>, media_id: u64, now: Option<Form>) -> Result<Step, String> {
        let change = ListChange { was: self.start.was.clone(), now, unread: self.start.source.unread, at: store::unix_now() };
        let score = if change.now.is_none() { Some(None) } else { change.score() };
        let standing = change.now.as_ref().and_then(standing_of);
        tracking::change_later(app, ListTitle::anime(self.own, media_id), &self.title, change)?;
        self.show_anilist(media_id, standing, score);
        Ok(Some(Did::waits(self.own, &self.title)))
    }

    /// The change that waited isn't wanted after all: the title is as it was.
    fn take_back_anilist(&mut self, app: &Arc<impl Host>, media_id: u64) {
        let waiting = tracking::waiting_anilist_change(app.store(), self.own, media_id);
        tracking::drop_anilist_change(app, self.own, media_id);
        let score = waiting.filter(rescored).map(|_| score_of(&self.start.was));
        if let Some(score) = score {
            tracking::anilist_scored(app, self.own, media_id, score);
        }
        self.show_anilist(media_id, standing_of(&self.start.was), score);
    }

    async fn put_anilist(&mut self, app: &Arc<impl Host>, media_id: u64, now: Form) -> Result<Step, String> {
        let edit = diff(&self.start.was, &now, self.episodes())?;
        if edit.is_empty() {
            if self.start.source.waiting {
                self.take_back_anilist(app, media_id);
            }
            return Ok(None);
        }
        if self.start.source.down {
            return self.later_anilist(app, media_id, Some(now));
        }
        let client = tracking::anime_client(self.own).ok_or(connect(self.own))?;
        let entry_id = self.entry_id;
        let sent = async {
            // Watching an episode may have added it since: what the editor
            // starts from isn't what is there.
            if entry_id.is_none() && client.entry(media_id).await?.entry.is_some() {
                return Err(Error::InvalidInput(ADDED_SINCE.into()));
            }
            client.save_entry(media_id, entry_id, &edit).await
        };
        let entry = match sent.await {
            Ok(entry) => entry,
            Err(e) if e.is_retryable() && tracking::anime_client(self.own).is_some() => {
                log::info!("a change on {} waits: {e}", self.own.name());
                return self.later_anilist(app, media_id, Some(now));
            }
            Err(e) => return Err(refusal(self.own, &e, &self.device)),
        };
        let status = entry.status.unwrap_or(ListStatus::Planning);
        let score = edit.score.map(|s| Some(s).filter(|s| *s > 0));
        tracking::anilist_edited(app, self.own, &entry.summary(media_id));
        if let Some(score) = score {
            tracking::anilist_scored(app, self.own, media_id, score);
        }
        self.show_anilist(media_id, Some((status, entry.progress.unwrap_or(0))), score);
        Ok(Some(Did::saved(self.own, &self.title, entry_id.is_some(), status)))
    }

    async fn take_off_anilist(&mut self, app: &Arc<impl Host>, media_id: u64) -> Result<Step, String> {
        if self.start.was.status < 0 {
            // It never got there, or is on Simkl's list only.
            if self.start.source.waiting {
                self.take_back_anilist(app, media_id);
            }
            return Ok(None);
        }
        if self.start.source.down {
            return self.later_anilist(app, media_id, None);
        }
        let Some(entry_id) = self.entry_id else { return Ok(None) };
        let client = tracking::anime_client(self.own).ok_or(connect(self.own))?;
        match client.delete_entry(entry_id).await {
            Ok(()) => {}
            Err(e) if e.is_retryable() && tracking::anime_client(self.own).is_some() => {
                log::info!("a change on {} waits: {e}", self.own.name());
                return self.later_anilist(app, media_id, None);
            }
            Err(e) => return Err(refusal(self.own, &e, &self.device)),
        }
        tracking::anilist_removed(app, self.own, media_id);
        tracking::anilist_scored(app, self.own, media_id, None);
        self.show_anilist(media_id, None, Some(None));
        Ok(Some(Did::removed(&self.title)))
    }

    // ----- Simkl's part ------------------------------------------------------------------

    fn show_simkl(&mut self, on: &OnSimkl, now: Option<(ListName, u32)>, score: Option<Option<u8>>) {
        self.shown.push(Shown { entry: on.id, now: now.map(|(list, n)| (Bucket::from(list), false, n)), score });
    }

    /// Keeps the change for when Simkl is back.
    fn later_simkl(&mut self, app: &Arc<impl Host>, on: &OnSimkl, now: Option<Form>) -> Result<Step, String> {
        let EntryId::Simkl(catalog, id) = on.id else { return Ok(None) };
        let score = match &now {
            Some(now) if now.score == on.was.score => None,
            Some(now) => Some(score_of(now)),
            None => Some(None),
        };
        let standing = now.as_ref().and_then(standing_on_simkl);
        let change = ListChange { was: on.was.clone(), now, unread: on.source.unread, at: store::unix_now() };
        tracking::change_later(app, ListTitle::Simkl { catalog, title: on.known.title(id) }, &self.title, change)?;
        self.show_simkl(on, standing, score);
        Ok(Some(Did::waits(Service::Simkl, &self.title)))
    }

    fn take_back_simkl(&mut self, app: &Arc<impl Host>, on: &OnSimkl) {
        let EntryId::Simkl(catalog, id) = on.id else { return };
        let waiting = tracking::waiting_simkl_change(app.store(), catalog, id);
        tracking::drop_simkl_change(app, catalog, id);
        self.show_simkl(on, standing_on_simkl(&on.was), waiting.filter(rescored).map(|_| score_of(&on.was)));
    }

    /// Makes the entry on Simkl say `now`, or takes it off.
    async fn put_simkl(&mut self, app: &Arc<impl Host>, on: OnSimkl, now: Option<Form>) -> Result<Step, String> {
        let EntryId::Simkl(catalog, id) = on.id else { return Ok(None) };
        let Some(now) = now else { return self.take_off_simkl(app, on, catalog, id).await };
        if on.source.down {
            check_blind(&now, on.out)?;
            if on.was != now {
                return self.later_simkl(app, &on, Some(now));
            }
            self.take_back_simkl(app, &on);
            return Ok(None);
        }
        let mut edit = simkl::diff(&on.was, &now, &on.known, crate::dates::today())?;
        if edit.is_empty() {
            if on.source.waiting {
                self.take_back_simkl(app, &on);
            }
            return Ok(None);
        }
        let client = simkl_client().ok_or(CONNECT_SIMKL)?;
        let score = edit.rating.map(|r| Some(r * 10).filter(|r| *r > 0));
        let (asked, listed, note) = (edit.list, on.was.status >= 0, edit.note.clone());
        // As on AniList: watching an episode may have added it since.
        if !listed && !on.known.begun {
            match client.progress(catalog, id).await {
                Ok(p) if p.list.is_some() => return Err(ADDED_SINCE.into()),
                Ok(_) => {}
                Err(e) if e.is_retryable() && simkl_client().is_some() => return self.later_simkl(app, &on, Some(now)),
                Err(e) => return Err(refusal(Service::Simkl, &e, &self.device)),
            }
        }
        let saved = client.save_entry(catalog, id, &mut edit).await;
        if let (Some(note), None) = (note, &edit.note) {
            lists::keep_note(app.store(), catalog, id, note).await;
        }
        let list = match saved {
            Ok(list) => list.or(simkl::list_of(on.was.status)).unwrap_or(ListName::PlanToWatch),
            Err(e) if e.is_retryable() && simkl_client().is_some() => {
                // The rest waits, and nothing is to be typed again.
                log::info!("a change on Simkl waits: {e}");
                return self.later_simkl(app, &on, Some(now));
            }
            Err(e) => {
                self.half_saved(app, &on, score.filter(|_| edit.rating.is_none())).await;
                return Err(refusal(Service::Simkl, &e, &self.device));
            }
        };
        let watched = if on.known.movie { 0 } else { parse_count(&now.progress).unwrap_or(0) };
        tracking::drop_simkl_change(app, catalog, id);
        tracking::simkl_edited(app, &on.known.title(id), score.is_some(), false);
        self.show_simkl(&on, Some((list, watched)), score);
        Ok(Some(Did::saved_on_simkl(&self.title, asked, list, listed)))
    }

    async fn take_off_simkl(&mut self, app: &Arc<impl Host>, on: OnSimkl, catalog: Catalog, id: u64) -> Result<Step, String> {
        if on.source.waiting && on.was.status < 0 {
            // It never got there.
            self.take_back_simkl(app, &on);
            return Ok(None);
        }
        if on.source.down {
            return self.later_simkl(app, &on, None);
        }
        let client = simkl_client().ok_or(CONNECT_SIMKL)?;
        match client.remove_entry(catalog, id).await {
            Ok(()) => {}
            Err(e) if e.is_retryable() && simkl_client().is_some() => {
                log::info!("a change on Simkl waits: {e}");
                return self.later_simkl(app, &on, None);
            }
            Err(e) => return Err(refusal(Service::Simkl, &e, &self.device)),
        }
        tracking::drop_simkl_change(app, catalog, id);
        tracking::simkl_edited(app, &on.known.title(id), true, true);
        self.show_simkl(&on, None, Some(None));
        Ok(Some(Did::removed(&self.title)))
    }

    /// A save stopped partway. What Simkl has now becomes what the editor
    /// goes by, so saving again sends the rest. `score`: the one that went out.
    async fn half_saved(&mut self, app: &Arc<impl Host>, on: &OnSimkl, score: Option<Option<u8>>) {
        let EntryId::Simkl(catalog, id) = on.id else { return };
        tracking::simkl_edited(app, &on.known.title(id), score.is_some(), false);
        let read = read_simkl(app, catalog, id, &self.device).await;
        log_failure("reading a title on Simkl after a save that stopped partway", read.as_ref().map(|_| ()));
        let now = read.ok().filter(|e| !e.down);
        if let Some(e) = &now {
            self.show_simkl(on, standing_on_simkl(&e.form), score);
        }
        if let Some(own) = &mut self.simkl {
            if let Some(e) = now {
                self.total = small(e.out);
                self.start.now = keep_typed(&self.start.was, self.start.now.clone(), &e.form);
                self.start.listed = e.form.status >= 0;
                self.start.was = e.form.clone();
                (own.was, own.known, own.out) = (e.form, e.known, Some(self.total));
            }
            own.known.begun = true;
        } else if let Some(side) = &mut self.side {
            if let Some(e) = now {
                let (same, anilist) = (side.beside.same, side.beside.anilist);
                *side = side_of(app, e);
                (side.beside.same, side.beside.anilist) = (same, anilist);
            }
            side.on.known.begun = true;
        }
    }
}

/// How it ended. An error when no service took its part.
fn done(parts: &Parts) -> Result<Done, String> {
    match parts.refused() {
        Some(why) => Err(why.to_owned()),
        None => Ok(Done { message: parts.message(), error: parts.has_error(), plain: parts.is_plain() }),
    }
}

fn standing_on_simkl(f: &Form) -> Option<(ListName, u32)> {
    Some((simkl::list_of(f.status)?, parse_count(&f.progress).unwrap_or(0)))
}

/// Whether the fields say something the service doesn't have yet.
pub fn is_changed(start: &Start, now: &Form) -> bool {
    // A title on no list starts on Planning: that is nobody's change.
    let status = if start.listed { start.was.status } else { PLANNING };
    *now != Form { status, ..start.was.clone() }
}

/// Simkl dates only what is finished; the others date everything they list.
pub fn shows_finished(service: Service, status: i32) -> bool {
    service != Service::Simkl || status == COMPLETED
}

#[cfg(test)]
mod tests;
