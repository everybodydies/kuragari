//! Opening the list editor of either app: a title's entry read fresh, or as
//! it was last known while its service is down, with a change that still
//! waits on top. Saving is in [`session`].

pub mod on_mal;
pub mod session;

use std::collections::HashSet;
use std::sync::Arc;

use trackers::anilist::{self, EntryMedia, ListStatus};
use trackers::simkl::{Catalog, Client, ListName, LookupKind, Progress, TitlePage};
use trackers::{Error, Ids};

use super::about::thousands;
use super::{Bucket, EntryId, movie_or_show, simkl as lists, tracker_error};
use crate::list_entry::simkl::Known;
use crate::list_entry::{Form, ListChange, PLANNING, form_of, simkl};
use crate::match_fixes;
use crate::my_list::{self, SimklAnime, linked};
use crate::tracking::{self, Host, Seasons, Service, Services, anilist_client, anime_mapper, format_name, simkl_client};

pub const CONNECT_ANILIST: &str = "Connect AniList in Settings > Tracking first.";
pub const CONNECT_MAL: &str = "Connect MyAnimeList in Settings > Tracking first.";
pub const CONNECT_SIMKL: &str = "Connect Simkl in Settings > Tracking first.";

/// What to do first when `own` isn't connected.
pub fn connect(own: Service) -> &'static str {
    match own {
        Service::AniList => CONNECT_ANILIST,
        Service::MyAnimeList => CONNECT_MAL,
        Service::Simkl => CONNECT_SIMKL,
    }
}

/// Where what the editor starts from came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Source {
    /// The service couldn't be asked: what is saved waits for it.
    pub down: bool,
    /// Nothing is known of the dates, rewatches and notes.
    pub unread: bool,
    /// An earlier change waits to be sent, and is in the fields.
    pub waiting: bool,
}

impl Source {
    /// What the editor says about it, or "".
    pub fn note(self, service: Service) -> String {
        let name = service.name();
        match self {
            Source { down: true, waiting: true, .. } => format!("{name} isn't answering. Your change goes there when it's back."),
            Source { down: true, .. } => format!("{name} isn't answering, so this is what Kuragari last knew. What you save goes there when it's back."),
            Source { waiting: true, .. } => format!("Your last change hasn't reached {name} yet."),
            _ => String::new(),
        }
    }
}

/// What the fields start from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    /// What the service has, or had last.
    pub was: Form,
    /// What the fields say.
    pub now: Form,
    /// It can be taken off, as it is on a list or about to be.
    pub listed: bool,
    pub source: Source,
}

/// `there` is what the service has, or had last. A change that still waits
/// is shown as made.
pub fn start_from(there: &Form, waiting: Option<&ListChange>, mut source: Source) -> Start {
    let change = waiting.filter(|c| c.now.is_some());
    source.waiting = waiting.is_some();
    let (was, now) = match (change, waiting) {
        // To be taken off: this is what it was.
        (None, Some(c)) if source.down => {
            source.unread = c.unread;
            (c.was.clone(), c.was.clone())
        }
        // Made from what was known better than now.
        (Some(c), _) if source.down => {
            source.unread = c.unread;
            (c.was.clone(), c.now.clone().unwrap_or_default())
        }
        (Some(c), _) => (there.clone(), c.onto(there).unwrap_or_default()),
        (None, _) if there.status < 0 => (there.clone(), Form { status: PLANNING, ..there.clone() }),
        (None, _) => (there.clone(), there.clone()),
    };
    // One still to be added can be taken off as well.
    let listed = was.status >= 0 || change.is_some();
    Start { was, now, listed, source }
}

/// "TV · 12 episodes"
pub fn anilist_facts(m: &EntryMedia) -> String {
    joined(m.format.as_deref().map(format_name), m.episodes)
}

fn joined(kind: Option<String>, episodes: Option<u32>) -> String {
    let episodes = episodes.filter(|n| *n > 1).map(|n| format!("{} episodes", thousands(n)));
    [kind, episodes].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

fn simkl_facts(catalog: Catalog, kind: Option<&str>, total: u32) -> String {
    let kind = match (catalog, kind) {
        (Catalog::Movie, _) => "Movie".to_owned(),
        (Catalog::Tv, _) | (_, None) => "Series".to_owned(),
        (Catalog::Anime, Some(t)) => format_name(t),
    };
    joined(Some(kind), Some(total))
}

// ----- Simkl's -------------------------------------------------------------------------

/// A title on Simkl, as the editor opens with it.
pub struct SimklEntry {
    /// With the catalog the title really is in.
    pub id: EntryId,
    pub title: String,
    pub facts: String,
    pub form: Form,
    pub known: Known,
    /// Episodes that can have been watched.
    pub out: usize,
    /// Simkl couldn't be asked: this is what was kept of the lists.
    pub down: bool,
}

/// Why a title couldn't be read.
struct Refused {
    why: String,
    /// Simkl itself is the reason, and may answer later.
    down: bool,
}

/// The title as Simkl has it, or while it is down as it was last known.
/// `device`: see [`crate::errors`].
pub async fn read_simkl(app: &Arc<impl Host>, catalog: Catalog, id: u64, device: &str) -> Result<SimklEntry, String> {
    match ask(app, catalog, id, device).await {
        Ok(e) => Ok(e),
        Err(Refused { down: true, why }) => last_known(app, catalog, id).await.ok_or(why),
        Err(e) => Err(e.why),
    }
}

/// The title's page in the catalog it is in. A status line says "show" for
/// anime too.
async fn page_of(c: &Client, catalog: Catalog, id: u64) -> trackers::Result<TitlePage> {
    match c.title_page(catalog, id).await {
        Err(Error::NotFound(_)) if catalog != Catalog::Anime => c.title_page(Catalog::Anime, id).await,
        r => r,
    }
}

/// Which season of its show an anime entry is, by the anime lists.
async fn season_of(app: &Arc<impl Host>, ids: &Ids) -> Seasons {
    let Some(id) = ids.anilist.and_then(|id| u32::try_from(id).ok()) else { return Seasons::Unknown };
    let Some(mapper) = anime_mapper(app).await else { return Seasons::Unknown };
    match mapper.series_for_anilist(id) {
        Some(s) if s.absolute => Seasons::All,
        Some(s) => s.tvdb_season.or(s.tmdb_season).map_or(Seasons::Unknown, Seasons::One),
        None => Seasons::Unknown,
    }
}

/// From the lists as they were kept. `None` without any.
async fn last_known(app: &Arc<impl Host>, catalog: Catalog, id: u64) -> Option<SimklEntry> {
    let items = lists::kept(app.store())?;
    let item = items.iter().find(|i| EntryId::Simkl(i.catalog, i.id).same(EntryId::Simkl(catalog, id)));
    let catalog = item.map_or(catalog, |i| i.catalog);
    let kind = item.and_then(|i| i.anime_type.as_deref());
    let ids = item.map(|i| i.ids.clone()).unwrap_or_default();
    let film = movie_or_show(catalog, kind) == Some(true);
    let seasons = if catalog == Catalog::Anime && !film { season_of(app, &ids).await } else { Seasons::All };
    let progress = Progress { list: item.map(|i| i.list), total: item.map_or(0, |i| i.total), ..Progress::default() };
    let known = Known { movie: catalog == Catalog::Movie, film, seasons, ids, progress, begun: false };
    let form = Form { progress: item.map_or(0, |i| i.watched).to_string(), ..simkl::form_of(&known, item) };
    Some(SimklEntry {
        id: EntryId::Simkl(catalog, id),
        title: item.map(|i| i.title.clone()).unwrap_or_default(),
        facts: item.map(|_| simkl_facts(catalog, kind, known.progress.total)).unwrap_or_default(),
        form,
        out: item.map_or(0, |i| i.total.saturating_sub(i.not_aired) as usize),
        known,
        down: true,
    })
}

async fn ask(app: &Arc<impl Host>, catalog: Catalog, id: u64, device: &str) -> Result<SimklEntry, Refused> {
    let c = simkl_client().ok_or_else(|| Refused { why: CONNECT_SIMKL.into(), down: false })?;
    let text = |e: &Error| match e {
        Error::NotFound(_) => "Simkl no longer has this title.".to_owned(),
        e => tracker_error(Service::Simkl, e, device),
    };
    let why = |e: &Error| Refused { why: text(e), down: e.is_retryable() };
    let items = lists::items(app.store(), &c, anilist_client().as_ref()).await.map_err(|e| why(&e))?;
    let on = |catalog| items.iter().find(|i| EntryId::Simkl(i.catalog, i.id).same(EntryId::Simkl(catalog, id)));
    let mut item = on(catalog);
    // Only of a title on no list: the lists know the rest.
    let page = match &item {
        Some(_) => None,
        None => Some(page_of(&c, catalog, id).await.map_err(|e| why(&e))?),
    };
    // A film of the library that is anime on Simkl: known by its catalog now.
    if let Some(p) = &page {
        item = on(p.catalog);
    }
    let catalog = item.map(|i| i.catalog).or(page.as_ref().map(|p| p.catalog)).unwrap_or(catalog);
    let progress = c.progress(catalog, id).await.map_err(|e| why(&e))?;
    let (title, kind, ids) = match (item, page) {
        (Some(i), _) => (i.title.clone(), i.anime_type.clone(), i.ids.clone()),
        (None, Some(p)) => (p.title, p.anime_type, p.ids),
        (None, None) => Default::default(),
    };
    let film = movie_or_show(catalog, kind.as_deref()) == Some(true);
    let seasons = if catalog == Catalog::Anime && !film { season_of(app, &ids).await } else { Seasons::All };
    let known = Known { movie: catalog == Catalog::Movie, film, seasons, ids, progress, begun: false };
    let total = known.progress.total.max(known.progress.episodes.len() as u32);
    Ok(SimklEntry {
        id: EntryId::Simkl(catalog, id),
        title,
        facts: simkl_facts(catalog, kind.as_deref(), total),
        form: simkl::form_of(&known, item),
        out: known.markable(),
        down: false,
        known,
    })
}

// ----- The same anime on both ----------------------------------------------------------

/// The anime on the user's Simkl lists as they were last read.
pub fn kept_anime(store: &store::Store) -> Vec<SimklAnime> {
    let kept = lists::kept(store).unwrap_or_default().into_iter().filter(|i| i.catalog == Catalog::Anime);
    kept.map(|i| SimklAnime { id: i.id, movie: i.anime_type.as_deref() == Some("movie"), anilist: i.ids.anilist }).collect()
}

/// The entry among `on_simkl` that is AniList's `anilist`. As on the list,
/// one that others claim too is the first one's.
pub fn simkl_of(on_simkl: &[SimklAnime], anilist: u64) -> Option<EntryId> {
    let pairs = match_fixes::with(|f| linked(f, &HashSet::from([anilist]), on_simkl));
    pairs.into_keys().next().map(|id| EntryId::Simkl(Catalog::Anime, id))
}

/// The AniList entry of an anime among `on_simkl`. Films are numbered apart
/// from shows and anime on Simkl, so one of those isn't it.
pub fn anilist_of(on_simkl: Vec<SimklAnime>, simkl: EntryId) -> Option<EntryId> {
    let anime = on_simkl.into_iter().find(|a| EntryId::Simkl(Catalog::Anime, a.id).same(simkl))?;
    match_fixes::with(|f| my_list::anilist_of(f, anime)).map(EntryId::AniList)
}

/// The Simkl entry of an AniList entry that isn't on a list there:
/// `Ok(None)` when Simkl has none of its own for it.
pub async fn find_on_simkl(client: &Client, media_id: u64, device: &str) -> Result<Option<EntryId>, String> {
    let anilist: Option<anilist::Client> = anilist_client();
    let found = match match_fixes::with(|f| f.simkl_for_anilist(media_id, false).or_else(|| f.simkl_for_anilist(media_id, true))) {
        // It stands for the whole show, not for this season.
        Some((_, true)) => None,
        Some((simkl, false)) => client.find(LookupKind::Show, "simkl", simkl).await.map_err(|e| tracker_error(Service::Simkl, &e, device))?,
        None => my_list::on_simkl(client, anilist.as_ref(), media_id).await.map_err(|(service, e)| tracker_error(service, &e, device))?,
    };
    Ok(found.map(|(catalog, id)| EntryId::Simkl(catalog, id)))
}

// ----- What a save says ----------------------------------------------------------------

/// What one service's part of a save or removal did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Did {
    pub went: Went,
    /// "Saved Frieren", for a change on several.
    pub done: String,
    /// What to say when it was the only one.
    pub alone: String,
    /// What went another way than asked, to say after either.
    pub but: String,
}

impl Did {
    pub fn waits(service: Service, title: &str) -> Did {
        let alone = format!("{} isn't answering. Your change to {title} goes there when it's back.", service.name());
        Did { went: Went::Waits, done: format!("Changed {title}"), alone, but: String::new() }
    }

    pub fn removed(title: &str) -> Did {
        Did { went: Went::Through, done: format!("Removed {title}"), alone: format!("Removed {title} from your list"), but: String::new() }
    }

    /// `listed`: it was on a list before.
    pub fn saved(service: Service, title: &str, listed: bool, now: ListStatus) -> Did {
        let (done, alone) = if listed {
            (format!("Saved {title}"), format!("Saved {title} on {}", service.name()))
        } else {
            let (bucket, again) = (Bucket::of(now), now == ListStatus::Repeating);
            let (name, list) = if again { ("Rewatching", "Rewatching") } else { (bucket.name(), bucket.name_on(service)) };
            (format!("Added {title} to {name}"), format!("Added {title} to {list}"))
        };
        Did { went: Went::Through, done, alone, but: String::new() }
    }

    /// `asked`: the list it was to go to, `list`: the one Simkl put it on.
    /// `listed`: it was on one before.
    pub fn saved_on_simkl(title: &str, asked: Option<ListName>, list: ListName, listed: bool) -> Did {
        let name = Bucket::from(list).name_on(Service::Simkl);
        let saved = format!("Saved {title}");
        let (done, alone, but) = match asked {
            Some(l) if l != list => {
                let put_on = format!("Simkl put {title} on {name}, because it isn't over yet");
                (saved, put_on.clone(), put_on)
            }
            _ if listed => (saved, format!("Saved {title} on Simkl"), String::new()),
            _ => {
                let added = format!("Added {title} to {name}");
                (added.clone(), added, String::new())
            }
        };
        Did { went: Went::Through, done, alone, but }
    }
}

/// A save or removal, service by service, and what to say of it in the end.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parts {
    pub title: String,
    parts: Vec<(Service, Result<Did, String>)>,
}

impl Parts {
    pub fn of(title: &str) -> Parts {
        Parts { title: title.to_owned(), parts: Vec::new() }
    }

    /// An error is why the service didn't take its part.
    pub fn add(&mut self, service: Service, part: Result<Did, String>) {
        self.parts.push((service, part));
    }

    fn did(&self) -> impl Iterator<Item = &Did> {
        self.parts.iter().filter_map(|p| p.1.as_ref().ok())
    }

    /// Nothing went anywhere, and a service said why.
    pub fn refused(&self) -> Option<&str> {
        let why = self.parts.iter().find_map(|p| p.1.as_ref().err());
        why.map(String::as_str).filter(|_| self.did().next().is_none())
    }

    /// Part of it was refused.
    pub fn has_error(&self) -> bool {
        self.parts.iter().any(|p| p.1.is_err())
    }

    /// It all went through as asked, so the message only confirms it.
    pub fn is_plain(&self) -> bool {
        !self.parts.is_empty() && !self.has_error() && self.did().all(|d| d.went == Went::Through && d.but.is_empty())
    }

    /// "Saved Frieren on AniList and Simkl"; "" when nothing changed.
    pub fn message(&self) -> String {
        let among = |went| Services::of(|s| self.parts.iter().any(|(on, p)| *on == s && p.as_ref().is_ok_and(|d| d.went == went)));
        let (through, waits) = (among(Went::Through), among(Went::Waits));
        let refused = Services::of(|s| self.parts.iter().any(|(on, p)| *on == s && p.is_err()));
        let whys = self.parts.iter().filter_map(|p| p.1.as_ref().err().map(String::as_str)).collect::<Vec<_>>().join(" ");
        let done = self.did().find(|d| d.went == Went::Through).or(self.did().next()).map_or("", |d| d.done.as_str());
        let buts = self.did().map(|d| d.but.as_str()).filter(|b| !b.is_empty()).collect::<Vec<_>>().join(". ");
        let (back, there) = (if waits.several() { "they're" } else { "it's" }, waits.names());
        let text = match (through.any(), waits.any(), refused.any()) {
            (false, false, false) => return String::new(),
            (_, _, false) if self.parts.len() == 1 => self.did().next().map_or("", |d| d.alone.as_str()).to_owned(),
            (true, false, false) => format!("{done} on {}", through.names()),
            (true, true, false) => {
                let are = if waits.several() { "aren't" } else { "isn't" };
                format!("{done} on {}. {there} {are} answering, so your change goes there when {back} back.", through.names())
            }
            (false, _, false) => format!("{done}. {there} aren't answering, so it goes there when they're back."),
            (true, _, true) => format!("{done} on {}, but not on {}. {whys}", through.names(), refused.names()),
            (false, _, true) => format!("Couldn't change {} on {}. {whys}", self.title, refused.names()),
        };
        let text = if refused.any() && waits.any() { format!("{text} Your change goes to {there} when {back} back.") } else { text };
        if buts.is_empty() || self.parts.len() == 1 { text } else { format!("{}. {buts}", text.trim_end_matches('.')) }
    }
}

/// What the editor asks before a title is taken off. `own`: whose entry is in
/// the form, which is on a list if `listed`. `beside`: the other services that
/// have it on one, and `along`: those of them it is taken off too.
pub fn removal(own: Service, listed: bool, beside: Services, along: Services) -> String {
    let off = Services::of(|s| (listed && s == own) || along.has(s));
    let history = if off.simkl { ", and Simkl deletes its watch history too" } else { "" };
    let alone = beside == Services::NONE;
    let what = if off.only() == Some(Service::Simkl) { "score, notes and watch history" } else { "score, dates and notes" };
    let mut text = match off.iter().count() {
        0 | 1 if alone => format!("Take it off your list? Your {what} go with it."),
        0 | 1 => format!("Take it off your {}? Your {what} there go with it.", off.names()),
        2 => format!("Take it off both lists? Your scores, dates and notes go with it{history}."),
        _ => format!("Take it off all three lists? Your scores, dates and notes go with it{history}."),
    };
    if beside.simkl && !along.simkl {
        text.push_str(" Simkl has other parts in the same entry, so it stays there.");
    }
    text
}

/// Why an editor for several services leaves `service` alone: it doesn't
/// have the anime.
pub fn has_none(service: Service) -> String {
    match service {
        Service::Simkl => "Simkl has no entry of its own for this part, so changes here don't go there.".into(),
        s => format!("{} doesn't have this anime, so changes here don't go there.", s.name()),
    }
}

/// The same when it couldn't be read.
pub fn unread(service: Service, why: &str) -> String {
    format!("{why} Changes here don't go to {}.", service.name())
}

/// What an entry says once the change that waits for it went. `down`: `there`
/// is only what was known last.
pub fn once_sent(there: Form, waiting: Option<&ListChange>, down: bool) -> Form {
    match waiting {
        Some(c) if down => c.now.clone().unwrap_or_else(blank),
        Some(c) => c.onto(&there).unwrap_or_else(blank),
        None => there,
    }
}

/// An anime's entry as `own`, which `client` reads, has it. With each service apart, one that is
/// only on MyAnimeList's list is edited there: the service that comes with
/// the answer.
pub async fn read_anime(client: &anilist::Client, own: Service, media_id: u64) -> (Service, trackers::Result<EntryMedia>) {
    let media = client.entry(media_id).await;
    let missing = media.as_ref().is_ok_and(|m| m.entry.is_none());
    let apart = own == Service::AniList && tracking::anime_now().apart();
    if missing && apart && let Some(mal) = tracking::anime_client(Service::MyAnimeList)
        && let Ok(there) = mal.entry(media_id).await
        && there.entry.is_some()
    {
        return (Service::MyAnimeList, Ok(there));
    }
    (own, media)
}

pub use crate::tracking::Went;

pub const ADDED_SINCE: &str = "It was added to your list just now. Close this and open it again.";

/// Why `service` didn't take a change.
pub fn refusal(service: Service, e: &Error, device: &str) -> String {
    match e {
        Error::NotFound(_) => "It is no longer on your list. Close this and open it again.".to_owned(),
        Error::InvalidInput(why) if why == ADDED_SINCE => why.clone(),
        // Simkl's only refusal of what the editor lets through.
        Error::InvalidInput(_) if service == Service::Simkl => "Simkl takes at most 5 line breaks in a note, and no more than 2 in a row.".to_owned(),
        e => tracker_error(service, e, device),
    }
}

/// While Simkl is down: what was typed is no number it could have.
pub fn check_blind(now: &Form, episodes: Option<u32>) -> Result<(), String> {
    let n = crate::list_entry::parse_count(&now.progress).ok_or("Write the episodes watched as a number.")?;
    match episodes.filter(|out| *out > 0 && n > *out) {
        Some(out) => Err(format!("Only {} episodes are out.", thousands(out))),
        None => Ok(()),
    }
}

/// Whether taking `change` back changes the score. Another one may wait by
/// itself.
pub fn rescored(change: &ListChange) -> bool {
    change.now.is_none() || change.score().is_some()
}

/// An entry on no list, for the fields of a title that isn't there.
pub fn blank() -> Form {
    form_of(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list_entry::{COMPLETED, WATCHING};

    fn form(status: i32, progress: &str) -> Form {
        Form { status, progress: progress.into(), ..blank() }
    }

    fn change(was: Form, now: Option<Form>) -> ListChange {
        ListChange { was, now, unread: false, at: 0 }
    }

    #[test]
    fn a_title_on_no_list_starts_on_planning() {
        let s = start_from(&blank(), None, Source::default());
        assert_eq!((s.was.status, s.now.status, s.listed), (-1, PLANNING, false));
    }

    #[test]
    fn a_change_that_waits_is_in_the_fields() {
        let waiting = change(form(WATCHING, "3"), Some(form(COMPLETED, "12")));
        // Someone watched one more meanwhile.
        let s = start_from(&form(WATCHING, "4"), Some(&waiting), Source::default());
        assert_eq!((s.was.progress.as_str(), s.now.status, s.now.progress.as_str()), ("4", COMPLETED, "12"));
        assert!(s.source.waiting);
        // Down: it was made from what was known better than now.
        let s = start_from(&blank(), Some(&waiting), Source { down: true, unread: true, waiting: false });
        assert_eq!((s.was, s.now.status, s.source.unread), (form(WATCHING, "3"), COMPLETED, false));
    }

    #[test]
    fn one_still_to_be_added_or_taken_off() {
        let added = change(blank(), Some(form(PLANNING, "0")));
        assert!(start_from(&blank(), Some(&added), Source::default()).listed);
        let gone = change(form(WATCHING, "3"), None);
        let s = start_from(&blank(), Some(&gone), Source { down: true, ..Source::default() });
        assert_eq!((s.now, s.listed), (form(WATCHING, "3"), true));
    }

    #[test]
    fn a_film_is_not_the_anime_with_its_number() {
        let on_simkl = || vec![SimklAnime { id: 70, movie: false, anilist: Some(7) }];
        // A status line calls an anime a show.
        for catalog in [Catalog::Anime, Catalog::Tv] {
            assert_eq!(anilist_of(on_simkl(), EntryId::Simkl(catalog, 70)), Some(EntryId::AniList(7)));
        }
        assert_eq!(anilist_of(on_simkl(), EntryId::Simkl(Catalog::Movie, 70)), None);
    }

    #[test]
    fn the_toast_says_where_it_went() {
        use Service::{AniList, MyAnimeList, Simkl};
        let saved = |s| (s, Ok(Did::saved(s, "Frieren", true, ListStatus::Current)));
        let waits = |s| (s, Ok(Did::waits(s, "Frieren")));
        let refused = |s| (s, Err("Try again.".to_owned()));
        let said = |parts: &[(Service, Result<Did, String>)]| Parts { title: "Frieren".into(), parts: parts.to_vec() }.message();
        assert_eq!(said(&[]), "");
        assert_eq!(said(&[saved(MyAnimeList)]), "Saved Frieren on MyAnimeList");
        assert_eq!(said(&[saved(AniList), saved(Simkl)]), "Saved Frieren on AniList and Simkl");
        assert_eq!(said(&[saved(AniList), saved(MyAnimeList), saved(Simkl)]), "Saved Frieren on AniList, MyAnimeList and Simkl");
        assert_eq!(said(&[saved(AniList), waits(Simkl)]), "Saved Frieren on AniList. Simkl isn't answering, so your change goes there when it's back.");
        assert_eq!(
            said(&[waits(AniList), saved(MyAnimeList), waits(Simkl)]),
            "Saved Frieren on MyAnimeList. AniList and Simkl aren't answering, so your change goes there when they're back."
        );
        assert_eq!(said(&[waits(AniList), waits(Simkl)]), "Changed Frieren. AniList and Simkl aren't answering, so it goes there when they're back.");
        assert_eq!(said(&[waits(AniList)]), "AniList isn't answering. Your change to Frieren goes there when it's back.");
        assert_eq!(said(&[waits(AniList), refused(Simkl)]), "Couldn't change Frieren on Simkl. Try again. Your change goes to AniList when it's back.");
        assert_eq!(said(&[saved(AniList), refused(MyAnimeList), saved(Simkl)]), "Saved Frieren on AniList and Simkl, but not on MyAnimeList. Try again.");
    }
}
