//! The page of a title on the services that the library lacks. Reading it is
//! [`kuragari_core::lists::title_page`]'s; this keeps those that were opened.

use std::sync::Arc;
use std::time::{Duration, Instant};

use kuragari_core::again::{self, noting, said};
use kuragari_core::lists::EntryId;
use kuragari_core::lists::catalogue::{KINDS, genre_key};
use kuragari_core::lists::about::About;
use kuragari_core::lists::picks::{Matcher, Pick};
use kuragari_core::lists::planning::{self, Twin};
use kuragari_core::lists::title_page::{self, Clients, Page};
use kuragari_core::my_list::AnimeOn;
use kuragari_core::people::initials;
use kuragari_core::tracking::{self, Service, Stand};

use super::Finds;
use crate::lists::at;
use crate::tracking::standings;
use crate::seerr::streams_line;
use crate::{Again, AiringEpisode, BasedOn, CatalogueLink, EntryStandings, Error, Face, Fact, Inner, Kuragari, ListCard, Result, Standing};

/// Pages that show again at once, and for how long.
const KEPT: usize = 8;
const FRESH_FOR: Duration = Duration::from_secs(30 * 60);

/// Where a title streams.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StreamPlace {
    pub name: String,
    pub url: String,
}

/// The page of a title on the services that the library lacks.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FoundTitle {
    /// The title itself. Its entry can be another than the one asked for: an
    /// anime of Simkl's shows as it is on AniList.
    pub main: ListCard,
    /// Also an anime film, whose card doesn't tell.
    #[uniffi(default = false)]
    pub film: bool,
    /// "2020 · TV · 24 episodes · ★ 8.7"
    pub meta: String,
    /// "Action, Drama"
    pub genres: String,
    /// Those of them that can be browsed.
    pub genre_links: Vec<CatalogueLink>,
    pub overview: String,
    pub backdrop_url: Option<String>,
    pub cast: Vec<Face>,
    pub trailer_url: Option<String>,
    pub streams: Vec<StreamPlace>,
    /// "On Netflix, Crunchyroll and 2 more", or "".
    #[uniffi(default = "")]
    pub streams_line: String,
    pub facts: Vec<Fact>,
    /// `facts` say it too.
    #[uniffi(default = None)]
    pub based_on: Option<BasedOn>,
    pub next: Option<AiringEpisode>,
    /// The rest of the story, and titles like it.
    pub related: Vec<ListCard>,
    pub more: Vec<ListCard>,
    /// Which part of a show it is, or "".
    pub note: String,
    /// Something of it is missing or old, so it is worth asking for again.
    pub again: Option<Again>,
}

/// A page that was opened.
pub(super) struct Opened {
    /// The entries it was asked for with, and its own.
    asked: Vec<EntryId>,
    read: Instant,
    /// Everything was there to match its titles to the library.
    whole: bool,
    /// What decides which service's page it is.
    by: By,
    page: Page,
}

/// Where anime goes, and whether AniList and Simkl are connected.
type By = (AnimeOn, bool, bool);

impl Opened {
    fn is_fresh(&self, by: By) -> bool {
        !self.page.old && self.by == by && self.read.elapsed() < FRESH_FOR
    }

    pub(super) fn is_of(&self, service: Service) -> bool {
        self.asked.iter().any(|e| e.on() == service)
    }
}

/// What the genres of a page open, in the catalogue it is from.
fn genre_links(entry: EntryId, about: &About) -> Vec<CatalogueLink> {
    let kind = match entry {
        EntryId::Simkl(catalog, _) => KINDS.iter().position(|k| *k == catalog),
        EntryId::AniList(_) => None,
    };
    let link = |name: &String| Some(CatalogueLink { title: name.clone(), service: about.service.into(), key: genre_key(kind, name)? });
    about.genres.iter().filter_map(link).collect()
}

fn picks(page: &mut Page) -> impl Iterator<Item = &mut Pick> {
    std::iter::once(&mut page.main).chain(&mut page.related).chain(&mut page.more)
}

impl Finds {
    fn page(&mut self, entry: EntryId) -> Option<&mut Opened> {
        self.pages.iter_mut().find(|p| p.asked.contains(&entry))
    }

    fn keep_page(&mut self, page: Opened) {
        self.pages.retain(|p| !p.asked.iter().any(|e| page.asked.contains(e)));
        if self.pages.len() >= KEPT {
            self.pages.remove(0);
        }
        self.pages.push(page);
    }
}

/// How a page is read here.
struct Reads<'a>(&'a Arc<Inner>);

impl title_page::Desk for Reads<'_> {
    fn store(&self) -> &store::Store {
        &self.0.store
    }

    fn device(&self) -> &str {
        &self.0.this_device
    }

    fn anime_on(&self) -> AnimeOn {
        self.0.anime_on()
    }

    async fn matcher(&self) -> Arc<Matcher> {
        // Which titles are listed is followed as the page shows.
        let (matcher, missed) = Box::pin(self.0.matcher_or_bare(Default::default())).await;
        again::keep(missed);
        Arc::new(matcher)
    }

    async fn simkl_lists(&self) {
        if let Err(e) = Box::pin(self.0.lists_beside(&[Service::Simkl])).await {
            log::info!("the lists for a title's page: {e}");
        }
    }

    fn progress(&self, entry: EntryId) -> u32 {
        let desk = self.0.lists();
        desk.rows(entry.on()).and_then(|rows| rows.iter().find(|r| r.entry == entry)).map_or(0, |r| r.progress)
    }

    fn twin(&self, entry: EntryId) -> Option<EntryId> {
        self.0.known_twin(entry)
    }
}

#[uniffi::export]
impl Kuragari {
    /// The page of a title by its [`ListCard::entry`]. To request it,
    /// [`Self::list_place`] says which one it is on Seerr.
    pub async fn found_page(&self, entry: String) -> Result<FoundTitle> {
        let inner = self.inner.clone();
        self.run(async move { inner.found_page(&entry).await }).await
    }

    /// The same with what was learned since, without asking anyone. `None`
    /// once it is forgotten.
    pub fn found_page_now(&self, entry: String) -> Option<FoundTitle> {
        self.inner.shown_page(EntryId::parse(&entry)?, None)
    }

    /// Where a title whose page is open stands on the services that have it.
    /// `shown`: what the page has by now, which stays for one that doesn't answer.
    pub async fn found_standings(&self, entry: String, shown: Vec<Standing>) -> Result<EntryStandings> {
        let inner = self.inner.clone();
        self.run(async move {
            let (stands, missed) = noting(inner.found_standings(&entry)).await;
            Ok(EntryStandings { standings: standings(stands, &shown), again: missed.map(Into::into) })
        })
        .await
    }
}

impl Inner {
    async fn found_page(self: Arc<Self>, entry: &str) -> Result<FoundTitle> {
        let entry = EntryId::parse(entry).ok_or_else(|| Error::failed("This title can't be opened."))?;
        let (anilist, simkl) = (tracking::anilist_client(), tracking::simkl_client());
        let by = (self.anime_on(), anilist.is_some(), simkl.is_some());
        let kept = self.finds_here()?.page(entry).filter(|p| p.is_fresh(by)).map(|p| p.whole);
        let ((), missed) = match kept {
            Some(true) => ((), None),
            // Only the library was missing.
            Some(false) => {
                let (matcher, missed) = Box::pin(self.matcher_or_bare(Default::default())).await;
                let mut finds = self.finds();
                finds.knows(&Arc::new(matcher));
                if let Some(page) = finds.page(entry) {
                    page.whole = missed.is_none();
                }
                ((), missed)
            }
            None => {
                let generations = self.finds().generations();
                let on = Clients { anilist: anilist.as_ref(), simkl: simkl.as_ref() };
                let (read, missed) = noting(Box::pin(title_page::read(&Reads(&self), on, entry))).await;
                let mut finds = self.finds_here()?;
                match read {
                    // Nobody's any more after a sign-out.
                    _ if finds.generations() != generations => return Err(Error::failed("This title can't be opened.")),
                    Ok((mut page, matcher)) => {
                        picks(&mut page).for_each(|p| finds.learn(std::slice::from_ref(p), &matcher));
                        finds.keep_page(Opened { asked: vec![page.main.entry, entry], read: Instant::now(), whole: missed.is_none(), by, page });
                    }
                    Err(message) => return Err(Error::Failed { message: said(&message, missed), offline: false, again: missed.map(Into::into) }),
                }
                ((), missed)
            }
        };
        self.shown_page(entry, missed).ok_or_else(|| Error::failed("This title can't be opened."))
    }

    fn shown_page(self: &Arc<Self>, entry: EntryId, missed: Option<again::Again>) -> Option<FoundTitle> {
        let views = self.views();
        let mut finds = self.finds_here().ok()?;
        let mut opened = finds.pages.iter().position(|p| p.asked.contains(&entry)).map(|i| finds.pages.remove(i))?;
        picks(&mut opened.page).for_each(|p| finds.follow(&self.store, &views, p));
        let Page { about, note, main, related, more, .. } = opened.page.clone();
        // The one opened last is the last to go.
        finds.pages.push(opened);
        drop(finds);
        self.want_pages(related.iter().chain(&more));
        let looks = self.looks();
        let cards = |picks: &[Pick]| picks.iter().map(|p| looks.card(p)).collect();
        let genre_links = genre_links(main.entry, &about);
        Some(FoundTitle {
            main: ListCard { url: about.url.clone(), service: about.service.into(), ..looks.card(&main) },
            film: main.movie,
            meta: about.meta,
            genres: about.genres.join(", "),
            genre_links,
            overview: about.overview,
            backdrop_url: about.banner,
            cast: about.faces.into_iter().map(|(name, role, photo_url)| Face { id: String::new(), initials: initials(&name), name, role, photo_url }).collect(),
            trailer_url: Some(about.trailer).filter(|t| !t.is_empty()),
            streams_line: streams_line(&about.streams.iter().map(|s| s.site.clone()).collect::<Vec<_>>()),
            streams: about.streams.into_iter().map(|s| StreamPlace { name: s.site, url: s.url }).collect(),
            facts: about.facts.into_iter().map(|(label, value)| Fact { label, safe_value: value.clone(), value, full: String::new() }).collect(),
            based_on: about.based_on.map(Into::into),
            next: about.next.map(|n| AiringEpisode { episode: n.episode, airs_at: n.airing_at }),
            related: cards(&related),
            more: cards(&more),
            note: note.into(),
            again: missed.map(Into::into),
        })
    }

    // ----- Where it stands -------------------------------------------------

    async fn found_standings(self: &Arc<Self>, entry: &str) -> Vec<Stand> {
        let Some(entry) = EntryId::parse(entry) else { return Vec::new() };
        let on = self.anime_on();
        let both = on.on_anime_list() && on.on_simkl() && tracking::anilist_client().is_some() && tracking::simkl_client().is_some();
        let (opened, movie) = match self.finds().page(entry) {
            Some(Opened { page: p, .. }) => (p.simkl.map(|simkl| (simkl, !p.note.is_empty())), p.main.movie),
            None => (None, false),
        };
        // Of a show Simkl has in one piece, that is where it stands there.
        let whole = opened.filter(|(_, whole)| *whole).map(|(e, _)| e);
        let mut silent = None;
        let twin = match entry {
            _ if !both => None,
            _ => match opened {
                Some((simkl, _)) => Some(simkl),
                None => match planning::twin(entry, self.known_twin(entry), &self.this_device).await {
                    Ok(Twin::Is(twin)) => Some(twin),
                    Ok(_) => None,
                    Err(why) => {
                        log::info!("an anime on the other service: {why}");
                        let other = if entry.on() == Service::AniList { Service::Simkl } else { tracking::anime_service() };
                        silent = Some(Stand::silent(other.name(), String::new(), None));
                        None
                    }
                },
            },
        };
        let entries: Vec<EntryId> = std::iter::once(entry).chain(twin.filter(|t| t.on() != entry.on())).collect();
        let mut stands = Box::pin(tracking::entry_lines(self, &entries, movie)).await;
        stands.extend(silent);
        for l in stands.iter_mut().filter_map(|s| s.line.as_mut()) {
            // The page is about this very entry, not a show's first season.
            if l.service == Service::AniList.name() {
                l.scope.clear();
            }
            // The editor would be about another part on AniList: its page opens.
            if whole.is_some_and(|w| w.card_id() == l.entry) {
                l.entry.clear();
            }
        }
        stands.sort_by_key(|l| if l.service == Service::AniList.name() { at(Service::AniList) } else { at(Service::Simkl) });
        stands
    }
}

#[cfg(test)]
#[path = "../tests/found_page.rs"]
mod tests;
