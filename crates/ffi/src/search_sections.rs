//! The sections of Search, and the user's order of them. The rules are in
//! [`kuragari_core::search_sections`].

use kuragari_core::arrange::Arrangement;
use kuragari_core::search_sections::{self, ANILIST, REQUEST, SIMKL, Sources};
use kuragari_core::tracking::Service;

use crate::{Error, Inner, Kuragari, Result};

const KEY: &str = "search.sections";
const SPLIT: &str = "search.split";

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SearchSection {
    /// "library", "lists", "request", and "services" or "anilist" and "simkl".
    pub key: String,
    pub title: String,
    /// Where its titles come from, if the name doesn't say, or "".
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SearchSettings {
    /// Those there are with what is connected, in the user's order.
    pub sections: Vec<SearchSection>,
    /// In another order than usual.
    pub custom: bool,
    /// AniList and Simkl have a section each, and not one together. `None`
    /// while there is nothing to split.
    pub split: Option<bool>,
}

#[uniffi::export]
impl Kuragari {
    pub fn search_settings(&self) -> SearchSettings {
        let (arrangement, sources) = (self.inner.search_sections(), self.inner.search_sources());
        let section = |s: search_sections::Section| SearchSection { key: s.key.into(), title: s.title.into(), source: s.source.into() };
        SearchSettings {
            sections: search_sections::listed(&arrangement, sources).into_iter().map(section).collect(),
            custom: search_sections::is_arranged(&arrangement, sources.is_split()),
            split: (sources.anilist && sources.simkl).then_some(sources.split),
        }
    }

    /// Puts a section where the section `target` is.
    pub fn move_search_section(&self, key: String, target: String) -> Result<()> {
        let sources = self.inner.search_sources();
        self.inner.arrange_search(|a| *a = search_sections::with_moved(a, sources, &key, &target))
    }

    pub fn set_search_split(&self, split: bool) -> Result<()> {
        self.inner.split_search(split)
    }

    pub fn reset_search_sections(&self) -> Result<()> {
        self.inner.arrange_search(|a| *a = Arrangement::default())
    }
}

impl Inner {
    fn search_sources(&self) -> Sources {
        let listing = self.listing();
        let on = |service| listing.contains(&service);
        Sources { seerr: self.seerr_client().is_ok() && self.seerr_settings().in_search, anilist: on(Service::AniList), simkl: on(Service::Simkl), split: self.search_split() }
    }

    pub(crate) fn search_sections(&self) -> Arrangement {
        let saved = self.store.get(KEY).unwrap_or_else(|e| {
            log::warn!("reading the order of Search: {e}");
            None
        });
        saved.unwrap_or_default()
    }

    /// Whether AniList and Simkl are to have a section each.
    pub(crate) fn search_split(&self) -> bool {
        let saved = self.store.get(SPLIT).unwrap_or_else(|e| {
            log::warn!("reading how Search is split: {e}");
            None
        });
        saved.unwrap_or(true)
    }

    pub(crate) fn split_search(&self, split: bool) -> Result<()> {
        self.store.set(SPLIT, &split).map_err(|e| Error::failed(format!("Couldn't save this setting: {e}")))
    }

    /// The services whose titles the section `key` has.
    pub(crate) fn services_in(&self, key: &str) -> Vec<Service> {
        let mut services = self.listing();
        match key {
            ANILIST => services.retain(|s| *s == Service::AniList),
            SIMKL => services.retain(|s| *s == Service::Simkl),
            _ => {}
        }
        services
    }

    pub(crate) fn arrange_search(&self, change: impl FnOnce(&mut Arrangement)) -> Result<()> {
        // One change at a time.
        let _one = self.home_change.lock().unwrap_or_else(|e| e.into_inner());
        let mut sections = self.search_sections();
        change(&mut sections);
        self.store.set(KEY, &sections).map_err(|e| Error::failed(format!("Couldn't save this setting: {e}")))
    }

    /// Whether the upper of the two sections, which has the titles that are in
    /// both, is `key`, one of the services'.
    pub(crate) fn is_above_request(&self, key: &str) -> bool {
        search_sections::is_above(&self.search_sections(), key, REQUEST)
    }
}
