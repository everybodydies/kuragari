//! The list editor: everything AniList or Simkl keeps about one title on the
//! user's lists. What it does is in [`kuragari_core::lists::editor`].

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use kuragari_core::again::{self, noting};
use kuragari_core::list_entry::{COMPLETED, DROPPED, Form, PAUSED, PLANNING, REWATCHING, WATCHING, parse_count};
use kuragari_core::lists::editor::session::{self, Session, is_changed, shows_finished};
use kuragari_core::lists::planning::{self, Twin};
use kuragari_core::lists::{Bucket, EntryId};
use kuragari_core::tracking::{self, Service, StatusLine};

use crate::{Error, Inner, Kuragari, MessageGroup, Result, Standing};

/// Characters Simkl keeps of a note.
const SIMKL_NOTE: u32 = 140;

/// A list to pick, as its service calls it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EntryStatus {
    /// "watching", "planning", "completed", "rewatching", "paused" or "dropped".
    pub key: String,
    pub name: String,
}

/// What the fields say.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EntryForm {
    /// See [`EntryStatus::key`]; "" on no list.
    pub status: String,
    /// 0 to 100, 0 for none.
    pub score: u8,
    pub progress: u32,
    pub repeat: u32,
    /// "2026-10-03", only "2026-10" or "2026" if no more is known, or "".
    pub started: String,
    pub finished: String,
    pub notes: String,
}

/// A title's entry, as [`ListEditor`] starts from it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EntryPage {
    pub title: String,
    /// "AniList", "MyAnimeList" or "Simkl", whose entry this is.
    pub service: String,
    /// The services a change goes to: "AniList, MyAnimeList and Simkl".
    pub services: String,
    /// "TV · 12 episodes"
    pub facts: String,
    /// Its page there.
    pub url: String,
    /// Where an anime stands on each service. Empty for a title that only one
    /// of them has.
    pub stands: Vec<Standing>,
    pub form: EntryForm,
    pub statuses: Vec<EntryStatus>,
    /// Episodes there are to watch, 0 while unknown.
    pub total: u32,
    /// Without episodes to count.
    pub movie: bool,
    /// It can be taken off.
    pub listed: bool,
    /// The dates, rewatches and notes aren't known, so they can't be changed.
    pub partial: bool,
    /// The service isn't answering, or a change still waits for it. Or "".
    pub note: String,
    /// The most characters a note can have.
    pub note_limit: Option<u32>,
    /// What is changed goes to several services.
    pub both: bool,
    /// Those that say something else than the form's: "MyAnimeList and
    /// Simkl", or "". See [`ListEditor::set_same`].
    pub differing: String,
    /// One of those has it on a list.
    pub differing_listed: bool,
    /// Taking it off takes it off another service as well.
    pub goes_along: bool,
    /// What to ask before it is taken off.
    pub removal: String,
}

/// One title's entry, open to be changed.
#[derive(uniffi::Object)]
pub struct ListEditor {
    inner: Arc<Inner>,
    rt: tokio::runtime::Handle,
    /// `None` while a change is sent.
    session: Mutex<Option<Session>>,
    page: Mutex<EntryPage>,
    around: Around,
}

/// What an [`EntryPage`] says beyond its [`Session`].
#[derive(Default)]
struct Around {
    /// Where it stands on the other services, whose entries aren't changed
    /// here.
    others: Vec<StatusLine>,
    /// It is Simkl's entry only because AniList isn't answering.
    instead: bool,
}

/// How long the editor waits for [`Around::others`].
const OTHER_WAIT: Duration = Duration::from_secs(4);

const KEYS: [(i32, &str); 6] =
    [(WATCHING, "watching"), (PLANNING, "planning"), (COMPLETED, "completed"), (REWATCHING, "rewatching"), (PAUSED, "paused"), (DROPPED, "dropped")];

fn key_of(status: i32) -> String {
    KEYS.iter().find(|(s, _)| *s == status).map(|(_, key)| (*key).to_owned()).unwrap_or_default()
}

fn status_of(key: &str) -> i32 {
    KEYS.iter().find(|(_, k)| *k == key).map_or(-1, |(s, _)| *s)
}

fn status_name(status: i32, service: Service) -> String {
    let bucket = match status {
        WATCHING => Bucket::Watching,
        PLANNING => Bucket::Planning,
        COMPLETED => Bucket::Completed,
        PAUSED => Bucket::Paused,
        DROPPED => Bucket::Dropped,
        _ => return "Rewatching".into(),
    };
    bucket.name_on(service).into()
}

impl From<&Form> for EntryForm {
    fn from(f: &Form) -> Self {
        EntryForm {
            status: key_of(f.status),
            score: u8::try_from(f.score.clamp(0, 100)).unwrap_or(0),
            progress: parse_count(&f.progress).unwrap_or(0),
            repeat: parse_count(&f.repeat).unwrap_or(0),
            started: f.started.clone(),
            finished: f.finished.clone(),
            notes: f.notes.clone(),
        }
    }
}

impl From<EntryForm> for Form {
    fn from(f: EntryForm) -> Self {
        Form {
            status: status_of(&f.status),
            score: f.score.into(),
            progress: f.progress.to_string(),
            repeat: f.repeat.to_string(),
            started: f.started,
            finished: f.finished,
            notes: f.notes,
        }
    }
}

fn page(s: &Session, around: &Around) -> EntryPage {
    let service = s.own;
    let mut stands = s.stands();
    stands.extend(around.others.iter().cloned());
    let order = [Service::AniList, Service::MyAnimeList, Service::Simkl].map(Service::name);
    stands.sort_by_key(|l| order.iter().position(|name| *name == l.service));
    if stands.len() < 2 {
        stands.clear();
    }
    let mut note = s.start.source.note(service);
    if around.instead && note.is_empty() {
        note = "AniList isn't answering, so this is Simkl's entry. What you change here only goes to Simkl.".into();
    }
    EntryPage {
        title: s.title.clone(),
        service: service.name().into(),
        services: s.services().names(),
        facts: s.facts.clone(),
        url: s.id.url_on(service),
        stands: stands.into_iter().map(Standing::from).collect(),
        form: (&s.start.now).into(),
        statuses: s.choices().into_iter().map(|status| EntryStatus { key: key_of(status), name: status_name(status, service) }).collect(),
        total: s.total,
        movie: s.is_movie(),
        listed: s.start.listed,
        partial: s.start.source.unread,
        note,
        note_limit: (service == Service::Simkl).then_some(SIMKL_NOTE),
        both: s.is_for_both(),
        differing: s.differing().names(),
        differing_listed: s.differing().and(s.listed_beside()).any(),
        goes_along: s.goes_along().any(),
        removal: s.removal(),
    }
}

fn failed(message: String, missed: Option<again::Again>) -> Error {
    Error::Failed { message, offline: false, again: missed.map(Into::into) }
}

impl Inner {
    /// [`Self::pair`], also for an anime of Simkl's that is on no list there:
    /// its page says which one it is on AniList.
    async fn pair_by_page(&self, id: EntryId) -> (EntryId, Option<Option<EntryId>>) {
        let known = self.pair(id);
        // Of a movie or show, nothing is asked.
        if !self.is_for_both() || known.0.on() == Service::AniList {
            return known;
        }
        // The editor opens after this, so it can't wait for long.
        match tokio::time::timeout(OTHER_WAIT, planning::twin(id, None, &self.this_device)).await {
            Ok(Ok(Twin::Is(anilist))) => (anilist, Some(Some(id))),
            Ok(Ok(_)) => known,
            Err(_) => {
                log::info!("the AniList entry of an anime: no answer yet");
                known
            }
            Ok(Err(why)) => {
                log::info!("the AniList entry of an anime: {why}");
                known
            }
        }
    }

    /// Where the anime `id` of `own` stands on the other services, when each
    /// has an editor of its own.
    async fn stand_beside(self: &Arc<Self>, id: EntryId, own: Service) -> Vec<StatusLine> {
        let on = self.anime_on();
        if !on.apart() {
            return Vec::new();
        }
        let twin = async {
            if !on.simkl || !on.on_anime_list() {
                return None;
            }
            match planning::twin(id, self.known_twin(id), &self.this_device).await {
                Ok(Twin::Is(other)) => Some(other),
                _ => None,
            }
        };
        let entries = [Some(id), twin.await];
        let others = entries.into_iter().flatten().flat_map(|e| match e {
            EntryId::AniList(_) => tracking::anime_services().into_iter().filter(|s| *s != own).map(|s| (e, s)).collect::<Vec<_>>(),
            EntryId::Simkl(..) if own != Service::Simkl => vec![(e, Service::Simkl)],
            EntryId::Simkl(..) => Vec::new(),
        });
        let mut stands = Vec::new();
        for (entry, service) in others {
            stands.extend(session::stand_of(self, entry, service, &self.this_device).await);
        }
        stands
    }
}

#[uniffi::export]
impl Kuragari {
    /// Opens the entry `id` (a [`crate::ListCard::entry`]) as its service
    /// has it now, or if that is down as it was last known. `title`: what its
    /// card says, for when nothing else does.
    pub async fn edit_entry(&self, id: String, title: String) -> Result<Arc<ListEditor>> {
        let (inner, rt) = (self.inner.clone(), self.handle()?.clone());
        self.run(async move {
            let card = id;
            let id = EntryId::parse(&card).ok_or_else(|| Error::failed("This title isn't on your list any more."))?;
            let (id, beside) = inner.pair_by_page(id).await;
            let own = id.edited_on(&card);
            // The list shows AniList's entry, not one opened beside it.
            let last = inner.last_on_anilist(id).filter(|_| own == id.named_on());
            let others = tokio::time::timeout(OTHER_WAIT, inner.stand_beside(id, own));
            let ((session, missed), others) = tokio::join!(noting(session::open(&inner, id, own, &title, beside, last, &inner.this_device)), others);
            let mut around = Around { others: others.unwrap_or_default(), instead: false };
            let session = match (session, beside.flatten()) {
                (Ok(session), _) => session,
                // Down, not asked too often: then it answers again soon.
                (Err(why), Some(simkl)) if missed.is_some_and(|m| !m.is_limit()) => {
                    around.instead = true;
                    session::open(&inner, simkl, Service::Simkl, &title, None, None, &inner.this_device).await.map_err(|_| failed(why, missed))?
                }
                (Err(why), _) => return Err(failed(why, missed)),
            };
            let page = page(&session, &around);
            Ok(Arc::new(ListEditor { inner, rt, session: Mutex::new(Some(session)), page: Mutex::new(page), around }))
        })
        .await
    }
}

#[uniffi::export]
impl ListEditor {
    pub fn page(&self) -> EntryPage {
        self.page.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// `form` with another status, and what follows from that filled in:
    /// Completed has all episodes watched, and today as its last day.
    pub fn pick(&self, form: EntryForm, status: String) -> EntryForm {
        let mut session = self.session();
        let Some(s) = session.as_mut() else { return form };
        (&s.pick(form.into(), status_of(&status))).into()
    }

    /// What saving `form` changes on the other services, a line for each, or
    /// why nothing goes there. "" for a title that isn't changed on several.
    pub fn line(&self, form: EntryForm) -> String {
        self.session().as_ref().map(|s| s.line(&form.into())).unwrap_or_default()
    }

    /// There is something to save.
    pub fn can_save(&self, form: EntryForm) -> bool {
        let form = Form::from(form);
        self.session().as_ref().is_some_and(|s| form.status >= 0 && (is_changed(&s.start, &form) || !s.start.listed || s.start.source.waiting || s.is_same()))
    }

    /// `form` has something that would be lost.
    pub fn is_changed(&self, form: EntryForm) -> bool {
        self.session().as_ref().is_some_and(|s| s.would_lose(&form.into()))
    }

    /// Whether the day it was finished can be set. Simkl dates only what is.
    pub fn shows_finished(&self, status: String) -> bool {
        self.session().as_ref().is_some_and(|s| shows_finished(s.own, status_of(&status)))
    }

    /// With `same`, a save makes the others say all that the form does.
    pub fn set_same(&self, same: bool) {
        if let Some(s) = self.session().as_mut() {
            s.set_same(same);
        }
    }

    /// Sends what was changed. A message says how it went. While the service
    /// is down it waits. After an error, [`Self::page`] is as things are by
    /// then, with what the user changed.
    pub async fn save(self: Arc<Self>, form: EntryForm) -> Result<()> {
        self.change(form.into(), false).await
    }

    /// Takes the title off the list. `form` is what [`Self::page`] still says
    /// if that fails.
    pub async fn remove(self: Arc<Self>, form: EntryForm) -> Result<()> {
        self.change(form.into(), true).await
    }
}

impl ListEditor {
    fn session(&self) -> MutexGuard<'_, Option<Session>> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn change(self: Arc<Self>, form: Form, remove: bool) -> Result<()> {
        let rt = self.rt.clone();
        // On the runtime it goes on when the app stops waiting for it.
        let work = async move {
            let Some(mut session) = self.session().take() else { return Err(Error::failed("Your last change is still being sent.")) };
            let went = if remove { session.remove(&self.inner, form).await } else { session.save(&self.inner, form).await };
            let shown = session.take_shown();
            *self.page.lock().unwrap_or_else(|e| e.into_inner()) = page(&session, &self.around);
            *self.session() = Some(session);
            if !shown.is_empty() {
                self.inner.show_changes(&shown);
            }
            let done = went.map_err(Error::failed)?;
            if !done.message.is_empty() {
                if shown.iter().all(|s| matches!(s.entry, EntryId::Simkl(..))) {
                    self.inner.mal_part_changed();
                }
                self.inner.say(done.message, done.error, done.plain.then_some(MessageGroup::Lists));
            }
            Ok(())
        };
        rt.spawn(work).await.unwrap_or_else(|e| {
            log::error!("a change to a list ended early: {e}");
            Err(Error::failed("Something went wrong."))
        })
    }
}

#[cfg(test)]
#[path = "tests/list_editor.rs"]
mod tests;
