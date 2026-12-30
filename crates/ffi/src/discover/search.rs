//! One search over the user's lists, AniList and Simkl.

use std::sync::{Arc, Mutex, MutexGuard};

use kuragari_core::again;
use kuragari_core::lists::picks::{Matcher, Pick};
use kuragari_core::lists::search::{Beside, Half, Known, Read, SKIPPED, Search, ask, at, is_simkl_anime, picks_of};
use kuragari_core::lists::{LibHit, Row, found_line, lacking_on_lists};
use kuragari_core::search_sections::SERVICES as SERVICES_KEY;
use kuragari_core::title_search::{Match, Said, fold, joined};
use kuragari_core::tracking::Service;

use super::ListsView;
use crate::lists::SERVICES;
use crate::{Again, Card, Inner, Kuragari, ListCard, Party, Result, SeerrCard};

/// What was found so far.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FoundTitles {
    /// The titles of the services, without those on the user's lists or to
    /// request, which have sections of their own.
    pub titles: Vec<ListCard>,
    /// The ids of those from Seerr that are among them, and so not to show
    /// there: this section is above that one.
    pub instead: Vec<String>,
    /// Why there are none, or "".
    pub error: String,
    /// What is missing of them, or "".
    pub note: String,
    /// The services that failed. Without one, `note` is about a further page.
    #[uniffi(default = [])]
    pub silent: Vec<Party>,
    /// All of `silent` can't be reached. Otherwise one answered, but with an
    /// error.
    #[uniffi(default = false)]
    pub away: bool,
    /// One service hasn't answered yet.
    /// [`crate::TrackingListener::lists_changed`] says when it has.
    pub waiting: bool,
    pub more: bool,
    /// It can pass, so [`TitleSearch::try_again`] is worth calling.
    #[uniffi(default = None)]
    pub again: Option<Again>,
}

/// A search on AniList and Simkl, or on one of them. Make one for each text,
/// and another to try again.
#[derive(uniffi::Object)]
pub struct TitleSearch {
    inner: Arc<Inner>,
    rt: tokio::runtime::Handle,
    /// The section it fills ([`crate::SearchSection::key`]).
    section: String,
    state: Mutex<Search>,
    /// The service whose answer is still on its way, while the other's shows.
    late: Mutex<Option<Service>>,
    /// One page after another.
    turn: tokio::sync::Mutex<()>,
}

#[uniffi::export]
impl Kuragari {
    /// The titles on the user's lists that match and the library lacks, the
    /// best ones first. As the lists are loaded, so it answers at once.
    pub fn search_lists(&self, text: String) -> Vec<ListCard> {
        self.inner.search_lists(&text)
    }

    /// `section`: "services", "anilist" or "simkl".
    pub fn title_search(&self, text: String, section: String) -> Result<Arc<TitleSearch>> {
        let search = Search { text: text.trim().to_owned(), split: section != SERVICES_KEY, ..Search::new() };
        Ok(Arc::new(TitleSearch { inner: self.inner.clone(), rt: self.handle()?.clone(), section, state: Mutex::new(search), late: Mutex::default(), turn: Default::default() }))
    }
}

#[uniffi::export]
impl TitleSearch {
    /// Asks for the first titles, or for more once there are some. A service
    /// that takes much longer than the other isn't waited for.
    pub async fn load(self: Arc<Self>) -> Result<()> {
        let rt = self.rt.clone();
        rt.spawn(async move { self.read().await }).await.unwrap_or_else(|e| {
            log::error!("a search ended early: {e}");
            Ok(())
        })
    }

    /// Asks again for what [`FoundTitles::again`] is about.
    pub async fn try_again(self: Arc<Self>) -> Result<()> {
        let rt = self.rt.clone();
        rt.spawn(async move { self.read_again().await }).await.unwrap_or_else(|e| {
            log::error!("a search ended early: {e}");
            Ok(())
        })
    }

    /// `request`: what Seerr found for the same text.
    pub fn found(&self, request: Vec<SeerrCard>) -> FoundTitles {
        let views = self.inner.views();
        let own = self.inner.on_lists();
        let above = self.inner.is_above_request(&self.section);
        let (beside, requests) = split(&request, above);
        let mut s = self.state();
        s.own = lacking_on_lists(own, &s.text, true, true);
        s.beside = beside;
        let on = self.inner.anime_on();
        let instead = requests.into_iter().filter(|(_, k)| s.has(on, k)).map(|(id, _)| id).collect();
        let mut picks: Vec<Pick> = s.visible(on).cloned().collect();
        let (error, note) = if s.shown.is_empty() { Default::default() } else { s.trouble() };
        let (silent, away) = (s.silent().into_iter().map(Party::from).collect(), s.is_away());
        let late = *self.late();
        let waiting = late.is_some() || s.halves.iter().any(|h| h.said == Said::NotYet);
        let more = SERVICES.into_iter().any(|x| s.halves[at(x)].more && late != Some(x));
        let again = [s.missed().1, s.unmatched].into_iter().flatten().reduce(again::Again::and).filter(|_| !waiting);
        drop(s);
        let mut finds = self.inner.finds();
        picks.iter_mut().for_each(|p| finds.follow(&self.inner.store, &views, p));
        drop(finds);
        self.inner.want_pages(picks.iter());
        let looks = self.inner.looks();
        FoundTitles { titles: picks.iter().map(|p| looks.card(p)).collect(), instead, error, note, silent, away, waiting, more, again: again.map(Into::into) }
    }
}

/// A card to request, as the services' titles are compared with it.
fn known(card: &Card) -> Option<Known> {
    let (kind, id) = card.id.split_once(':')?;
    // "2023 · Movie"
    let year = card.subtitle.split(" · ").find_map(|part| part.get(..4)?.parse().ok());
    Some(Known { title: fold(&card.title), year, movie: kind == "movie", tmdb: id.parse().ok() })
}

/// What the grid leaves to Seerr's section, and what of that it has itself
/// when it is `above` it.
fn split(request: &[SeerrCard], above: bool) -> (Beside, Vec<(String, Known)>) {
    let requests: Vec<(String, Known)> = request.iter().filter_map(|r| Some((r.card.id.clone(), known(&r.card)?))).collect();
    if above {
        return (Beside::default(), requests);
    }
    (Beside { titles: requests.into_iter().map(|(_, k)| k).collect(), ..Beside::default() }, Vec::new())
}

impl TitleSearch {
    fn state(&self) -> MutexGuard<'_, Search> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn late(&self) -> MutexGuard<'_, Option<Service>> {
        self.late.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn count(&self) -> usize {
        self.state().visible(self.inner.anime_on()).count()
    }

    async fn read(self: Arc<Self>) -> Result<()> {
        let _turn = self.turn.lock().await;
        let generations = self.inner.finds_here()?.generations();
        let services = self.inner.services_in(&self.section);
        if self.state().shown.is_empty() {
            // The titles say what is on them once they are there.
            let (inner, services) = (self.inner.clone(), services.clone());
            self.rt.spawn(async move {
                match inner.lists_beside(&services).await {
                    Ok(true) => inner.lists_changed(),
                    Ok(false) => {}
                    Err(e) => log::warn!("the lists beside a search: {e}"),
                }
            });
        }
        for _ in 0..SKIPPED {
            let (text, pages) = {
                let late = *self.late();
                let mut s = self.state();
                let first = s.shown.is_empty();
                if first {
                    s.halves = SERVICES.map(|x| Half::new(if services.contains(&x) { Said::NotYet } else { Said::NotAsked }));
                    s.shown = s.text.clone();
                }
                let due = services.iter().filter(|x| first || s.halves[at(**x)].more && late != Some(**x));
                let pages: Vec<(Service, u32)> = due.map(|x| (*x, s.halves[at(*x)].page + 1)).collect();
                (s.text.clone(), pages)
            };
            if pages.is_empty() {
                return Ok(());
            }
            let before = self.count();
            if self.ask(&text, &pages, generations).await {
                return Ok(());
            }
            if self.count() > before {
                return Ok(());
            }
        }
        // Nothing after that many pages: that is the end of it.
        self.state().halves.iter_mut().for_each(|h| h.more = false);
        Ok(())
    }

    /// Asks for these pages. True if one of them is still on its way.
    async fn ask(self: &Arc<Self>, text: &str, pages: &[(Service, u32)], generations: [u64; 2]) -> bool {
        let mut view = ListsView::default();
        for (listed, asked, scores) in self.inner.views().into_iter().flatten().map(|l| l.view) {
            view.0.extend(listed);
            view.1.extend(asked);
            view.2.extend(scores);
        }
        let ((matcher, unmatched), (here, late)) = tokio::join!(self.inner.matcher_or_bare(view), ask(text, pages, &self.inner.this_device));
        let matcher = Arc::new(matcher);
        if unmatched.is_some() {
            self.state().unmatched = unmatched;
        }
        let page_of = |x: Service| pages.iter().find(|p| p.0 == x).map_or(1, |p| p.1);
        let titles: Vec<_> = here.into_iter().map(|(x, read)| self.take(&matcher, x, page_of(x), read)).collect();
        self.append(joined(titles), &matcher, generations);
        if let Some((x, rest)) = late {
            *self.late() = Some(x);
            let (search, page) = (self.clone(), page_of(x));
            self.rt.spawn(async move {
                let read = rest.await;
                // Simkl's anime waited for AniList. They go after what shows.
                search.state().picks.sort_by_key(|p| is_simkl_anime(p.entry));
                let titles = search.take(&matcher, x, page, read);
                search.append(joined([titles]), &matcher, generations);
                *search.late() = None;
                search.inner.lists_changed();
            });
            return true;
        }
        false
    }

    async fn read_again(self: Arc<Self>) -> Result<()> {
        let _turn = self.turn.lock().await;
        let generations = self.inner.finds_here()?.generations();
        let (text, pages, unmatched) = {
            let s = self.state();
            (s.text.clone(), s.missed().0, s.unmatched.is_some())
        };
        if unmatched {
            let missed = self.inner.match_found().await;
            self.state().unmatched = missed;
        }
        if !pages.is_empty() && self.late().is_none() {
            self.ask(&text, &pages, generations).await;
        }
        Ok(())
    }

    /// One service's answer: the search is told, and its titles returned.
    fn take(&self, matcher: &Matcher, service: Service, page: u32, read: Read) -> Vec<(Option<Match>, Pick)> {
        let mut s = self.state();
        match read {
            Ok((titles, more)) => {
                let picks = picks_of(&self.inner.store, matcher, titles, &s.text);
                s.take(service, page, Ok((picks.len(), more)));
                picks
            }
            Err(e) => {
                s.take(service, page, Err(e));
                Vec::new()
            }
        }
    }

    /// `generations`: from before they were asked for.
    fn append(&self, mut picks: Vec<Pick>, matcher: &Arc<Matcher>, generations: [u64; 2]) {
        {
            let mut finds = self.inner.finds();
            let now = finds.generations();
            picks.retain(|p| now[at(p.entry.on())] == generations[at(p.entry.on())]);
            finds.learn(&picks, matcher);
        }
        self.state().picks.extend(picks);
    }
}

impl Inner {
    fn search_lists(self: &Arc<Self>, text: &str) -> Vec<ListCard> {
        let rows = lacking_on_lists(self.on_lists(), text, true, true);
        let seerr = self.seerr_client().is_ok();
        let desk = self.lists();
        let card = |r: &Row| {
            let line = found_line(r);
            let mut card = crate::lists::list_card(r, Default::default(), seerr, |hit: &LibHit| desk.is_favourite(hit));
            (card.card.subtitle, card.card.safe_subtitle) = (line.clone(), line);
            card
        };
        let cards: Vec<ListCard> = rows.iter().map(card).collect();
        drop(desk);
        self.want_scores(cards.iter().map(|c| c.entry.as_str()));
        cards
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Stand;

    fn card(id: &str, kind: &str, title: &str, subtitle: &str) -> Card {
        let card: Card = kuragari_core::cards::CardData { id: id.into(), title: title.into(), subtitle: subtitle.into(), ..Default::default() }.into();
        Card { kind: kind.into(), ..card }
    }

    #[test]
    fn a_title_in_two_sections_is_told_by_name_year_and_id() {
        let request = vec![SeerrCard { card: card("tv:7", "request", "Dawn", "Series · 2024"), stand: Stand::Missing, library_ids: Vec::new() }];
        let dawn = Known { title: "dawn".into(), year: Some(2024), movie: false, tmdb: Some(7) };

        let (beside, requests) = split(&request, true);
        assert_eq!(beside.titles, []);
        assert_eq!(requests, [("tv:7".to_owned(), dawn.clone())], "Seerr's section gives up what this one has");
        let (beside, requests) = split(&request, false);
        assert_eq!((beside.titles, requests), (vec![dawn], vec![]));
    }
}
