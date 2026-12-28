//! AniList's and Simkl's whole catalogue, a page at a time.

use std::sync::Arc;

use kuragari_core::again::{noting, said};
use kuragari_core::lists::catalogue::{ANIME_FORMATS, ANIME_GENRES, KINDS, KIND_NAMES, Picked, SEASONS, SIMKL_FORMATS, SIMKL_GENRES, genre_label, read, years};
use kuragari_core::lists::discover::this_season;
use kuragari_core::tracking::Service;

use super::Line;
use crate::lists::at;
use crate::{Again, Error, Inner, Kuragari, ListCard, Result};

/// What of a catalogue shows.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatalogueFilters {
    /// "AniList" or "Simkl"
    pub service: String,
    /// "movies", "shows" or "anime". Simkl has each on its own, AniList only
    /// anime.
    pub kind: String,
    /// What is searched for, "" for nothing. See
    /// [`Kuragari::catalogue_search`].
    pub search: String,
    /// "winter", "spring", "summer", "fall" or "" for any. AniList's only,
    /// and never without a year.
    pub season: String,
    pub year: Option<i32>,
    /// "popular", "trending", "score", "released", or "title" on AniList.
    /// "match" while something is searched for.
    pub sort: String,
    /// AniList's orders run both ways.
    pub descending: bool,
    /// Simkl takes one at a time.
    pub genres: Vec<String>,
    /// The same.
    pub formats: Vec<String>,
    /// Without what is on the user's lists.
    pub unlisted: bool,
}

/// Something to pick, and its name.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatalogueChoice {
    pub key: String,
    pub name: String,
}

/// What a catalogue can be narrowed to, and what [`CatalogueFilters`] make of
/// it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatalogueChoices {
    /// "Fall 2026", "Trending movies on Simkl"
    pub title: String,
    pub genres: Vec<CatalogueChoice>,
    pub formats: Vec<CatalogueChoice>,
    /// The last ones first.
    pub years: Vec<i32>,
    /// The season before, or the year before while no season is picked.
    pub earlier: Option<CatalogueFilters>,
    pub later: Option<CatalogueFilters>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CataloguePage {
    pub titles: Vec<ListCard>,
    /// Ask for this one next. `None` at the end.
    pub next: Option<u32>,
    /// They couldn't all be looked up in the library, and can later. See
    /// [`Kuragari::match_found`].
    #[uniffi(default = None)]
    pub again: Option<Again>,
}

fn picked(f: &CatalogueFilters) -> Picked {
    Picked {
        service: if f.service == Service::Simkl.name() { Service::Simkl } else { Service::AniList },
        kind: KIND_NAMES.iter().position(|k| *k == f.kind).unwrap_or(0),
        search: f.search.clone(),
        season: SEASONS.into_iter().find(|s| s.name().eq_ignore_ascii_case(&f.season)).filter(|_| f.year.is_some()),
        year: f.year,
        sort: f.sort.clone(),
        descending: f.descending,
        genres: f.genres.clone(),
        formats: f.formats.clone(),
        unlisted: f.unlisted,
    }
}

fn filters(p: Picked) -> CatalogueFilters {
    CatalogueFilters {
        service: p.service.name().into(),
        kind: if p.service == Service::AniList { "anime" } else { KIND_NAMES[p.kind.min(KINDS.len() - 1)] }.into(),
        search: p.search,
        season: p.season.map(|s| s.name().to_lowercase()).unwrap_or_default(),
        year: p.year,
        sort: p.sort,
        descending: p.descending,
        genres: p.genres,
        formats: p.formats,
        unlisted: p.unlisted,
    }
}

#[uniffi::export]
impl Kuragari {
    /// What a [`crate::CatalogueLink`] opens. An empty key is the whole
    /// catalogue.
    pub fn catalogue_filters(&self, service: String, key: String) -> CatalogueFilters {
        let service = if service == Service::Simkl.name() { Service::Simkl } else { Service::AniList };
        filters(Picked::of(service, &key, 0))
    }

    /// `filters` with the season picked, "" for any. One needs a year, which
    /// is this one if there is none.
    pub fn with_season(&self, filters: CatalogueFilters, season: String) -> CatalogueFilters {
        let year = filters.year.or_else(|| (!season.is_empty()).then(|| this_season().1));
        CatalogueFilters { season, year, ..filters }
    }

    /// `filters` searching for `text`, "" ends the search. `before`: what they
    /// were when it began.
    pub fn catalogue_search(&self, filters: CatalogueFilters, before: Option<CatalogueFilters>, text: String) -> CatalogueFilters {
        searching(filters, before, text.trim())
    }

    pub fn catalogue_choices(&self, filters: CatalogueFilters) -> CatalogueChoices {
        choices(&filters)
    }

    /// Reads a page, the first is 1.
    pub async fn catalogue_page(&self, filters: CatalogueFilters, page: u32) -> Result<CataloguePage> {
        let inner = self.inner.clone();
        self.run(async move { inner.catalogue_page(&filters, page).await }).await
    }
}

/// A search starts over all of AniList: it leaves the season it was typed in,
/// and keeps the genres. Simkl searches by text alone. What the search put
/// aside comes back after, unless it was picked anew.
fn searching(f: CatalogueFilters, before: Option<CatalogueFilters>, text: &str) -> CatalogueFilters {
    let (was, now) = (!f.search.is_empty(), !text.is_empty());
    let f = CatalogueFilters { search: text.into(), ..f };
    if was == now {
        return f;
    }
    let simkl = f.service == Service::Simkl.name();
    if now {
        let f = CatalogueFilters { season: String::new(), year: None, sort: "match".into(), descending: true, ..f };
        return if simkl { CatalogueFilters { genres: Vec::new(), formats: Vec::new(), ..f } } else { f };
    }
    // Without one, the order everything opens with.
    let b = before.unwrap_or_else(|| filters(Picked::of(picked(&f).service, "", 0)));
    if simkl {
        // Each kind has its own genres.
        let (genres, formats) = if b.kind == f.kind { (b.genres, b.formats) } else { Default::default() };
        return CatalogueFilters { year: b.year, sort: b.sort, descending: b.descending, genres, formats, ..f };
    }
    let (sort, descending) = if f.sort == "match" { (b.sort, b.descending) } else { (f.sort, f.descending) };
    let (season, year) = if f.year.is_none() { (b.season, b.year) } else { (f.season, f.year) };
    CatalogueFilters { season, year, sort, descending, ..f }
}

fn choices(f: &CatalogueFilters) -> CatalogueChoices {
    let p = picked(f);
    let named = |all: &[(&str, &str)]| all.iter().map(|(key, name)| CatalogueChoice { key: (*key).into(), name: (*name).into() }).collect();
    let (genres, formats) = match p.service {
        Service::AniList | Service::MyAnimeList => (ANIME_GENRES.iter().map(|g| CatalogueChoice { key: (*g).into(), name: (*g).into() }).collect(), named(&ANIME_FORMATS)),
        Service::Simkl => {
            let genres = SIMKL_GENRES.get(p.kind).copied().unwrap_or_default();
            let genres = genres.iter().map(|g| CatalogueChoice { key: (*g).into(), name: genre_label(g) }).collect();
            (genres, if f.kind == "anime" { named(&SIMKL_FORMATS) } else { Vec::new() })
        }
    };
    // The whole catalogue has nowhere to step from.
    let step = |by| {
        let (season, year) = p.stepped(by).filter(|_| p.service == Service::AniList && p.year.is_some())?;
        Some(filters(Picked { season, year: Some(year), ..p.clone() }))
    };
    CatalogueChoices { title: p.title(), genres, formats, years: years(p.service).collect(), earlier: step(-1), later: step(1) }
}

impl Inner {
    async fn catalogue_page(self: Arc<Self>, filters: &CatalogueFilters, page: u32) -> Result<CataloguePage> {
        let p = picked(filters);
        let generation = self.finds_here()?.generation(p.service);
        let (own, query) = ([p.service], p.query());
        let lists = self.lists_beside(&own);
        let listed = || self.views()[at(p.service)].take().map(|l| l.view);
        // Simkl can't leave out what is on the lists, so they come first.
        let (((matcher, unmatched), (found, missed)), lists) = if p.unlisted && p.service == Service::Simkl {
            let lists = lists.await;
            let Some(view) = listed() else {
                lists?;
                let missed = self.lists().missed(p.service);
                let message = said("Your Simkl lists didn't load, so what is on them can't be left out.", missed);
                return Err(Error::Failed { message, offline: false, again: missed.map(Into::into) });
            };
            let on = view.0.clone();
            (tokio::join!(self.matcher_or_bare(view), noting(read(&query, page, &on, &self.this_device))), lists)
        } else {
            let view = listed().unwrap_or_default();
            let on = view.0.clone();
            tokio::join!(async { tokio::join!(self.matcher_or_bare(view), noting(read(&query, page, &on, &self.this_device))) }, lists)
        };
        // The titles say the most without them.
        if let Err(e) = lists {
            log::warn!("the lists beside a catalogue: {e}");
        }
        let (found, page, more) = found.map_err(|e| Error::Failed { message: said(&e, missed), offline: false, again: missed.map(Into::into) })?;
        let picks = found.picks(&self.store, &matcher);
        let entries: Vec<String> = picks.iter().map(|p| p.entry.card_id()).collect();
        {
            let mut finds = self.finds_here()?;
            if finds.generation(p.service) != generation {
                return Err(Error::failed(format!("{} was disconnected.", p.service.name())));
            }
            finds.learn(&picks, &Arc::new(matcher));
            finds.lines.extend(picks.into_iter().map(|p| (p.entry, Line { lead: p.lead, airing: p.airing })));
        }
        Ok(CataloguePage { titles: self.found_titles(&entries), next: more.then_some(page + 1), again: unmatched.map(Into::into) })
    }
}
