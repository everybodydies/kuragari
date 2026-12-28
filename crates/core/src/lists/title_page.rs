//! The page of a title that the library lacks, read from its service and
//! matched to the library. An anime has one page, AniList's; Simkl's is for
//! when that doesn't answer, or anime is only on Simkl.

use std::sync::Arc;

use store::Store;
use trackers::Ids;
use trackers::anilist::{self, AnimePage};
use trackers::simkl::{self, Catalog, Found, Linked, TitlePage};

use super::about::{self, About, relation_name, relation_rank};
use super::parts::{self, Part};
use super::picks::{Matcher, Pick};
use super::{EntryId, is_movie, scores, tracker_error};
use crate::again::{self, note, noting};
use crate::match_fixes;
use crate::my_list::{self, AnimeOn};
use crate::tracking::Service;

/// Titles like it on Simkl's page. AniList sends as many as show.
const MORE: usize = 20;

/// What the app knows that a page is read with.
pub trait Desk: Sync {
    fn store(&self) -> &Store;
    /// "this iPhone"
    fn device(&self) -> &str;
    fn anime_on(&self) -> AnimeOn;
    /// What titles are matched against, without the library when that can't be
    /// read.
    fn matcher(&self) -> impl Future<Output = Arc<Matcher>> + Send;
    /// Loads Simkl's lists, unless they are.
    fn simkl_lists(&self) -> impl Future<Output = ()> + Send;
    /// The episodes watched of a title, by the loaded lists.
    fn progress(&self, entry: EntryId) -> u32;
    /// The same anime on the other service, as far as that is known.
    fn twin(&self, entry: EntryId) -> Option<EntryId>;
}

/// The services that are connected.
#[derive(Clone, Copy)]
pub struct Clients<'a> {
    pub anilist: Option<&'a anilist::Client>,
    pub simkl: Option<&'a simkl::Client>,
}

/// A page as it was read.
#[derive(Debug, Clone)]
pub struct Page {
    /// Simkl's entry it opened for, and the line about that or "".
    pub simkl: Option<EntryId>,
    pub note: &'static str,
    /// Another one is worth asking for: it is only what was last known,
    /// Simkl's in place of AniList's, or maybe not the user's part.
    pub old: bool,
    pub about: About,
    pub main: Pick,
    /// The rest of the story, and titles like it.
    pub related: Vec<Pick>,
    pub more: Vec<Pick>,
}

impl Page {
    fn new(about: About, main: Pick, related: Vec<Pick>, more: Vec<Pick>) -> Page {
        Page { simkl: None, note: "", old: false, about, main, related, more }
    }

    /// What AniList says.
    pub fn of_anilist(mut page: AnimePage, matcher: &Matcher) -> Page {
        let about = about::of_anilist(&page);
        page.related.sort_by_key(|r| relation_rank(&r.relation));
        let related = page.related.into_iter().map(|r| matcher.pick(r.found, Some(relation_name(&r.relation)))).collect();
        let more = page.recommended.into_iter().map(|f| matcher.pick(f, None)).collect();
        Page::new(about, matcher.pick(page.found, None), related, more)
    }

    /// What Simkl says.
    pub fn of_simkl(mut page: TitlePage, matcher: &Matcher, store: &Store) -> Page {
        let about = about::of_simkl(&page, None, true);
        let relation = |l: &Linked| about::simkl_relation(l.relation.as_deref().unwrap_or_default());
        page.relations.sort_by_key(|l| relation_rank(&relation(l)));
        let linked = |l: Linked| {
            let lead = l.relation.is_some().then(|| relation_name(&relation(&l)));
            let known = scores::page(store, &EntryId::Simkl(l.catalog, l.id).card_id());
            let found = Found { id: l.id, title: l.title, year: l.year, anime_type: l.anime_type, ids: l.ids, poster: l.poster, ..Found::default() };
            matcher.simkl(l.catalog, found, known, lead)
        };
        let main = Found {
            id: page.id,
            title: page.title,
            year: page.year,
            anime_type: page.anime_type,
            ids: page.ids,
            poster: page.poster,
            rating: page.rating.map(|r| r.0),
            ..Found::default()
        };
        let mut main = matcher.simkl(page.catalog, main, None, None);
        // This is its page: there is no more to know of it.
        matcher.learn(&mut main, Ids::default());
        Page::new(about, main, page.relations.into_iter().map(linked).collect(), page.more.into_iter().take(MORE).map(linked).collect())
    }
}

type Read = Result<(Page, Arc<Matcher>), String>;

/// Reads the page of `entry`, or says why there is none. The matcher is the
/// one its titles were matched with.
pub async fn read(app: &impl Desk, on: Clients<'_>, entry: EntryId) -> Read {
    match entry {
        EntryId::AniList(id) => {
            let client = on.anilist.ok_or("Connect AniList or MyAnimeList in Settings > Tracking to see this page.")?;
            let (read, missed) = noting(of_anilist(app, client, id)).await;
            again::keep(missed);
            let error = match read {
                Ok(page) => return Ok(page),
                Err(e) => e,
            };
            if let Ok((page, matcher)) = of_anilist(app, &client.last_known(), id).await {
                return Ok((Page { old: true, ..page }, matcher));
            }
            // Simkl's does while AniList is away, but not for the minute it
            // asked to wait.
            let twin = app.twin(entry).filter(|_| app.anime_on().on_simkl() && !missed.is_some_and(|m| m.is_limit()));
            if let (Some(EntryId::Simkl(catalog, id)), Some(simkl)) = (twin, on.simkl)
                && let Ok((page, matcher)) = of_simkl(app, simkl, catalog, id).await
            {
                return Ok((Page { old: true, ..Page::of_simkl(page, &matcher, app.store()) }, matcher));
            }
            Err(error)
        }
        EntryId::Simkl(catalog, id) => {
            let client = on.simkl.ok_or("Connect Simkl in Settings > Tracking to see this page.")?;
            let (page, matcher) = of_simkl(app, client, catalog, id).await?;
            let anilist = on.anilist.filter(|_| catalog == Catalog::Anime && app.anime_on().on_anime_list());
            let instead = match anilist {
                Some(anilist) => Box::pin(on_anilist(app, anilist, client, &page)).await,
                None => Ok(None),
            };
            let old = match instead {
                Ok(Some(page)) => return Ok(page),
                Ok(None) => false,
                Err(e) => {
                    log::warn!("the AniList page of a title of Simkl's: {e}");
                    true
                }
            };
            Ok((Page { old, ..Page::of_simkl(page, &matcher, app.store()) }, matcher))
        }
    }
}

fn failed(app: &impl Desk, service: Service, e: &trackers::Error) -> String {
    match e {
        trackers::Error::NotFound(_) => format!("{} no longer has this title.", service.name()),
        e => tracker_error(service, e, app.device()),
    }
}

// Boxed: a page can take several, more than a thread's stack holds.
async fn of_anilist(app: &impl Desk, client: &anilist::Client, id: u64) -> Read {
    let (matcher, page) = tokio::join!(Box::pin(app.matcher()), Box::pin(client.anime_page(id)));
    let page = page.map_err(|e| failed(app, Service::AniList, &e))?;
    Ok((Page::of_anilist(page, &matcher), matcher))
}

async fn of_simkl(app: &impl Desk, client: &simkl::Client, catalog: Catalog, id: u64) -> Result<(TitlePage, Arc<Matcher>), String> {
    // Unlike AniList's page, only the lists know what is on them.
    let ((), matcher, page) = tokio::join!(Box::pin(app.simkl_lists()), Box::pin(app.matcher()), Box::pin(client.title_page(catalog, id)));
    Ok((page.map_err(|e| failed(app, Service::Simkl, &e))?, matcher))
}

/// AniList's page of an anime of Simkl's, at the part of the show the user is
/// at. `None` when AniList doesn't have it.
async fn on_anilist(app: &impl Desk, anilist: &anilist::Client, simkl: &simkl::Client, page: &TitlePage) -> Result<Option<(Page, Arc<Matcher>)>, String> {
    let from = EntryId::Simkl(page.catalog, page.id);
    let movie = is_movie(page.catalog, page.anime_type.as_deref());
    // The user's own match goes first, and is of that very entry.
    let (to, episodes) = match match_fixes::with(|f| f.anilist_for_simkl(page.id, movie)) {
        Some(to) => (to, None),
        None => match my_list::on_anilist(Some(anilist), &page.ids).await.map_err(|e| failed(app, Service::AniList, &e))? {
            Some(to) => (to, page.episodes),
            None => return Ok(None),
        },
    };
    let read = |id: u64| async move { of_anilist(app, anilist, id).await.map(|(page, m)| (Part::of(&page.main, &page.related), (page, m))) };
    let (first, loaded) = read(to).await?;
    let watched = async {
        let there = simkl.progress(page.catalog, page.id).await.inspect_err(note).map_or(0, |p| p.episodes.iter().filter(|e| e.watched).count());
        // Simkl may not list each episode, or not answer: the list has their number.
        there.max(app.progress(from) as usize)
    };
    let ((_, (page, matcher), note), missed) = noting(parts::at_users((to, first, loaded), episodes, watched, read)).await;
    again::keep(missed);
    // It may be another part once all of it is known.
    Ok(Some((Page { simkl: Some(from), note, old: missed.is_some(), ..page }, matcher)))
}

#[cfg(test)]
mod tests;
