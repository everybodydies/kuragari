//! What a title's page says about its files, its dates, its next episode and
//! who else watches it, and Home's "Airing this week".

use jellyfin::{Item, ItemKind};
use kuragari_core::again::{note, noting};
use kuragari_core::airing::{self, Coming, NextAiring, Now, SeasonEnd};
use kuragari_core::based_on;
use kuragari_core::cards::poster_card;
use kuragari_core::facts::{self, NEXT_EPISODE};
use kuragari_core::followed;
use kuragari_core::home::AIRING;
use kuragari_core::lists::anilist_id;
use kuragari_core::people::{initials, tmdb_of};
use kuragari_core::lists::bubble;
use kuragari_core::season_end::{self, SEASON_ENDS};
use kuragari_core::tracking::{self, anilist_client, anilist_friends, simkl_client};
use kuragari_core::versions::{self, Which};

use crate::browse::{Card, HomeRow};
use crate::{Error, Kuragari, Result};

/// One line of a title's details: "Studio", "Legendary Pictures".
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Fact {
    pub label: String,
    pub value: String,
    /// What "Hide spoilers" shows in its place.
    pub safe_value: String,
    /// Every subtitle language, when `value` can't name them all, or "".
    pub full: String,
}

/// What a title was made from.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BasedOn {
    /// "comic", "light-novel", "book", "game" or "work" for any other; "" for
    /// what only the details say.
    pub icon: String,
    /// "Manga", "Book"
    pub kind: String,
    /// Out of 100 on AniList: "87", or "".
    pub score: String,
    /// "Based on the manga Frieren", with an icon.
    pub said: String,
    /// Its line in the details.
    pub line: String,
    /// The work's page on `site`, or "".
    #[uniffi(default = "")]
    pub url: String,
    /// "AniList" or "MyAnimeList", or "" without a page.
    #[uniffi(default = "")]
    pub site: String,
}

impl From<based_on::BasedOn> for BasedOn {
    fn from(b: based_on::BasedOn) -> Self {
        BasedOn { said: b.said(), line: b.fact(), icon: b.icon.into(), kind: b.kind, score: b.score, url: b.url, site: b.site.into() }
    }
}

/// `facts` with the line about it, and the one about [`Kuragari::season_end`].
#[uniffi::export(default(season_ends = None))]
pub fn facts_with(facts: Vec<Fact>, based_on: Option<BasedOn>, season_ends: Option<String>) -> Vec<Fact> {
    let line = |label: &str, value: String| Fact { label: label.into(), safe_value: value.clone(), value, full: String::new() };
    let mut facts = facts;
    based_on::place(&mut facts, |f| &f.label, based_on.map(|b| line(based_on::BASED_ON, b.line)));
    season_end::place(&mut facts, |f| &f.label, season_ends.map(|ends| line(SEASON_ENDS, ends)));
    facts
}

/// An anime's next episode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct AiringEpisode {
    pub episode: u32,
    /// Unix seconds.
    pub airs_at: i64,
    /// How many the season will have, when that is known.
    #[uniffi(default = None)]
    pub total: Option<u32>,
    /// When the last one airs, in Unix seconds, and whether that is certain.
    #[uniffi(default = None)]
    pub ends_at: Option<i64>,
    #[uniffi(default = false)]
    pub ends_for_sure: bool,
}

impl From<Coming> for AiringEpisode {
    fn from(c: Coming) -> Self {
        AiringEpisode {
            episode: c.next.episode,
            airs_at: c.next.airing_at,
            total: c.total,
            ends_at: c.end.map(|e| e.at),
            ends_for_sure: c.end.is_some_and(|e| e.sure),
        }
    }
}

/// "Episode 8 of 12 airs in 3 days · Sat 18:30 · Ends around 30 Jan", in parts.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Countdown {
    /// "Episode 8 of 12 airs"
    pub lead: String,
    /// "in 3 days"
    pub when: String,
    /// "Sat 18:30"
    pub at: String,
    /// "Ends around 30 Jan", "Ends 30 Jan", "Finale" or "".
    pub end: String,
    /// Within a day.
    pub soon: bool,
}

/// Someone followed on AniList who has the title on a list.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Friend {
    pub name: String,
    pub initials: String,
    pub photo_url: Option<String>,
    /// Their profile, or "".
    pub url: String,
    /// "Watching", and on a second line "5 of 12".
    pub standing: String,
    /// Out of 100, "" when not rated.
    pub score: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Friends {
    /// "Season 2 on AniList · the latest 50"
    pub note: String,
    pub people: Vec<Friend>,
}

/// "22:41": when a film with this much left ends if it starts now.
#[uniffi::export]
pub fn ends_at(seconds_left: f64) -> String {
    facts::ends_at(seconds_left, kuragari_core::dates::now())
}

/// `None` once it aired.
#[uniffi::export]
pub fn countdown(next: AiringEpisode) -> Option<Countdown> {
    let coming = Coming {
        next: NextAiring { episode: next.episode, airing_at: next.airs_at },
        total: next.total,
        end: next.ends_at.map(|at| SeasonEnd { at, sure: next.ends_for_sure }),
    };
    airing::countdown(coming, Now::current()).map(|c| Countdown { lead: c.lead, when: c.when, at: c.at, end: c.end, soon: c.soon })
}

/// "4K", "Dolby Vision", "Atmos", "7.1".
pub(crate) fn badges(item: &Item) -> Vec<String> {
    facts::quality_badges(item.media_sources.first().map_or(&item.media_streams, |s| &s.media_streams))
}

/// What the title itself knows; Seerr adds to a show's.
pub(crate) fn own_facts(item: &Item) -> Vec<Fact> {
    match item.kind {
        ItemKind::Series => show_facts(item, None),
        ItemKind::Movie | ItemKind::Video => facts::movie_facts(item)
            .into_iter()
            .map(|(label, value)| {
                // The one about audio names them itself, after the codec.
                let full = if label == "Subtitles" { facts::all_languages(item, &label) } else { String::new() };
                Fact { full, safe_value: value.clone(), label, value }
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn show_facts(show: &Item, tv: Option<&seerr::TvDetails>) -> Vec<Fact> {
    let facts = facts::series_facts(show, tv).into_iter().map(|(label, value)| {
        let safe_value = match tv {
            Some(tv) if label == NEXT_EPISODE => {
                facts::next_episode_text(tv, kuragari_core::dates::today(), false).unwrap_or_default()
            }
            _ => value.clone(),
        };
        Fact { label, value, safe_value, full: String::new() }
    });
    facts.collect()
}

#[uniffi::export]
impl Kuragari {
    /// The quality of an episode's file, for the page of its show.
    pub async fn quality(&self, episode: String) -> Result<Vec<String>> {
        let inner = self.inner.clone();
        let asked = self.ask_or_remembered(move |client| {
            let (inner, episode) = (inner.clone(), episode.clone());
            async move {
                let item = client.item(&episode).await?;
                Ok(badges(&versions::settle(&inner.store, &client, item, Which::Picked).await))
            }
        });
        Ok(asked.await?.0)
    }

    /// A show's facts with what Seerr knows, `None` when it can't tell.
    pub async fn show_facts(&self, id: String) -> Result<Option<Vec<Fact>>> {
        let inner = self.inner.clone();
        self.shown_unless_later(move |client| {
            let (inner, id) = (inner.clone(), id.clone());
            async move {
                let Ok(seerr) = inner.seerr_client() else { return Ok(None) };
                let show = client.item(&id).await?;
                let Some(tmdb) = tmdb_of(&show) else { return Ok(None) };
                Ok(match seerr.tv_details(tmdb).await {
                    Ok(tv) => Some(show_facts(&show, Some(&tv))),
                    Err(e) => {
                        log::info!("seerr details of a show: {e}");
                        note(&e);
                        None
                    }
                })
            }
        })
        .await
    }

    /// When the season of a running show ends, `None` when that isn't known:
    /// "S4 · E12 · Tue 12 Jan".
    pub async fn season_end(&self, show: String) -> Result<Option<String>> {
        let inner = self.inner.clone();
        if simkl_client().is_none() {
            return Ok(None);
        }
        self.shown_unless_later(move |client| {
            let (inner, show) = (inner.clone(), show.clone());
            async move {
                let show = client.item(&show).await?;
                Ok(season_end::of_show(&show, inner.seerr_client().ok().as_ref()).await)
            }
        })
        .await
    }

    /// The next episode of an anime, from AniList. `episode`: the one Play
    /// starts. An error when AniList can't tell now.
    pub async fn next_airing(&self, show: String, episode: Option<String>) -> Result<Option<AiringEpisode>> {
        let inner = self.inner.clone();
        if anilist_client().is_none() {
            return Ok(None);
        }
        let next = self.ask_or_remembered(move |client| {
            let (inner, show, episode) = (inner.clone(), show.clone(), episode.clone());
            async move {
                let show = client.item(&show).await?;
                let episode = match episode {
                    Some(id) => Some(client.item(&id).await?),
                    None => None,
                };
                Ok(noting(airing::next_of(&inner, &show, episode.as_ref())).await)
            }
        });
        let ((next, missed), _) = next.await?;
        match next {
            Ok(next) => Ok(Error::unless_later((next, missed))?.map(Into::into)),
            Err(e) => {
                log::info!("an anime's next episode: {e}");
                Err(Error::Failed { message: "AniList didn't answer.".into(), offline: false, again: missed.map(Into::into) })
            }
        }
    }

    /// Who followed on AniList has a title on a list. `entry` and `scope`:
    /// its [`crate::Standing`]'s. `shown`: the names that are on screen, which
    /// keep their order. `None` when AniList can't tell now.
    pub async fn friends(&self, entry: String, scope: String, shown: Vec<String>) -> Result<Option<Friends>> {
        self.run(async move {
            let Some(media) = anilist_id(&entry) else { return Ok(None) };
            let Some(mut found) = Error::unless_later(noting(anilist_friends(media)).await)? else { return Ok(None) };
            found.keep_order(&shown.iter().map(String::as_str).collect::<Vec<_>>());
            let note = found.note(&scope);
            let people = found.people.into_iter().map(|p| Friend {
                initials: initials(&p.name),
                photo_url: p.avatar,
                url: p.url,
                standing: p.standing,
                score: p.score,
                name: p.name,
            });
            Ok(Some(Friends { note, people: people.collect() }))
        })
        .await
    }

    /// Everyone's average on Simkl, "8.4", of a title with this
    /// [`crate::Standing`]'s entry. `None` when nobody rated it.
    pub async fn simkl_average(&self, entry: String) -> Result<Option<String>> {
        let inner = self.inner.clone();
        self.run(async move {
            let average = Error::unless_later(noting(tracking::simkl_average(&inner, &entry)).await)?;
            Ok(average.map(|a| bubble("Simkl", Some(a))))
        })
        .await
    }

    /// Home's "Airing this week", without cards when nothing airs, it's off
    /// or neither AniList nor Simkl is connected. `None` when that can't be
    /// known now. The cards say when, so ask as time passes: what it needs is
    /// kept, unless it is to be read `again`.
    pub async fn airing_row(&self, again: bool) -> Result<Option<HomeRow>> {
        let inner = self.inner.clone();
        let row = |cards: Vec<Card>| HomeRow { key: AIRING.into(), title: crate::home::AIRING_TITLE.into(), wide: false, cards };
        if !self.inner.home_choices().rows.shows(AIRING) || (anilist_client().is_none() && simkl_client().is_none()) {
            return Ok(Some(row(Vec::new())));
        }
        if again {
            followed::ask_again();
        }
        self.ask_unless_later(move |client| async move {
            let Some(found) = airing::this_week(&inner, &client).await else { return Ok(None) };
            let now = Now::current();
            let cards = found.into_iter().map(|(series, next)| {
                let line = airing::card_label(next, now);
                Card { safe_subtitle: line.clone(), subtitle: line, finale: next.last, ..poster_card(&client, &series).into() }
            });
            Ok(Some(row(cards.collect())))
        })
        .await
    }
}
