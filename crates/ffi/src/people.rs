//! Who is in a title, and what else they are in.

use jellyfin::{Client, ImageType, Item};
use kuragari_core::again::{Passes, note, noting, said};
use kuragari_core::away;
use kuragari_core::people::{self as core, MISSING_MAX, Via};
use seerr::MediaType;

use crate::browse::Card;
use crate::seerr::{SeerrCard, stand};
use crate::{Again, Error, Kuragari, Result};

const FACE_W: u32 = 240;
const PORTRAIT_W: u32 = 480;

/// Someone in a title's cast.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Face {
    /// "" for someone without a page.
    pub id: String,
    pub name: String,
    /// The part they play, "Guest star" or "".
    pub role: String,
    /// Shown where there is no photo.
    pub initials: String,
    pub photo_url: Option<String>,
}

/// Someone's page, as the server knows them.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Person {
    /// "Born 14 Mar 1979 (47) · Lisbon, Portugal"
    pub life: String,
    pub overview: String,
    pub photo_url: Option<String>,
    /// For [`Kuragari::person_titles`].
    pub tmdb: Option<u64>,
    /// `false` when only their titles could be loaded.
    pub known: bool,
    /// The library's titles with them, newest first.
    pub library: Vec<Card>,
    /// The rest couldn't be loaded, and may be later.
    #[uniffi(default = None)]
    pub again: Option<Again>,
}

/// What Seerr adds to someone's page.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PersonTitles {
    /// The library's titles with the parts they play, also those the library
    /// doesn't credit them for.
    pub library: Vec<Card>,
    /// What the library lacks, best known first.
    pub missing: Vec<SeerrCard>,
    /// There are more than `missing` has.
    pub capped: bool,
    /// Why `missing` can't be known, or "".
    pub note: String,
}

pub(crate) fn faces(client: &jellyfin::Client, item: &Item) -> Vec<Face> {
    core::cast_of(item)
        .map(|p| Face {
            photo_url: p
                .primary_image_tag
                .as_deref()
                .filter(|_| !p.id.is_empty())
                .map(|tag| client.image_url(&p.id, ImageType::Primary, Some(FACE_W), Some(tag))),
            role: core::role_of(p).into(),
            initials: core::initials(&p.name),
            id: p.id.clone(),
            name: p.name.clone(),
        })
        .collect()
}

/// Seerr's id of a film or show, "tv:1396".
pub(crate) fn seerr_id(item: &Item) -> Option<String> {
    let (kind, tmdb) = core::key_of(item)?;
    Some(format!("{}:{tmdb}", if kind == MediaType::Movie { "movie" } else { "tv" }))
}

fn via(id: &str) -> Option<Via> {
    let (kind, tmdb) = id.split_once(':')?;
    let kind = match kind {
        "movie" => MediaType::Movie,
        "tv" => MediaType::Tv,
        _ => return None,
    };
    Some((kind, tmdb.parse().ok()?))
}

async fn load_person(client: Client, id: String) -> jellyfin::Result<Person> {
    let ((person, missed), titles) = tokio::join!(noting(async { client.item(&id).await.inspect_err(note) }), client.titles_with_person(&id));
    let titles = titles?;
    let library = core::library_cards(&client, &titles, &[]).into_iter().map(Card::from).collect();
    // Their titles are worth showing without the rest.
    let person = person.inspect_err(|e| log::info!("details of a person: {e}")).ok();
    Ok(Person {
        life: person.as_ref().map(|p| core::life(p, kuragari_core::dates::today())).unwrap_or_default(),
        overview: person.as_ref().and_then(|p| p.overview.as_deref()).unwrap_or_default().trim().into(),
        photo_url: person.as_ref().and_then(|p| {
            let tag = p.image_tag(ImageType::Primary)?;
            Some(client.image_url(&p.id, ImageType::Primary, Some(PORTRAIT_W), Some(tag)))
        }),
        tmdb: person.as_ref().and_then(core::tmdb_of),
        known: person.is_some(),
        again: missed.map(Into::into),
        library,
    })
}

#[uniffi::export]
impl Kuragari {
    pub async fn person(&self, id: String) -> Result<Person> {
        let (person, remembered) = self.ask_or_remembered(move |client| load_person(client, id.clone())).await?;
        // The rest comes from the server.
        let waits = || jellyfin::Error::NotRemembered.again().map(Into::into);
        Ok(Person { again: person.again.or_else(|| if remembered { waits() } else { None }), ..person })
    }

    /// What Seerr knows of someone, `None` without Seerr. `tmdb`: from their
    /// page. `from`: Seerr's id of the title they were found on.
    pub async fn person_titles(&self, id: String, name: String, tmdb: Option<u64>, from: Option<String>) -> Result<Option<PersonTitles>> {
        let inner = self.inner.clone();
        self.run(async move {
            let Ok(seerr) = inner.seerr_client() else { return Ok(None) };
            let client = inner.client()?;
            let ask = |client: Client| {
                let id = id.clone();
                async move { client.titles_with_person(&id).await }
            };
            let titles = match away::or_remembered(&client, !inner.server_may_answer(), ask).await.0 {
                Ok(titles) => titles,
                Err(e) => return Err(inner.failed(&client, &e).await),
            };
            let wanted = inner.wants_missing();
            let settled = inner.settled();
            let nothing = |note: String| PersonTitles {
                library: core::library_cards(&client, &titles, &[]).into_iter().map(Card::from).collect(),
                missing: Vec::new(),
                capped: false,
                note: if wanted { note } else { String::new() },
            };
            let (found, missed) = noting(core::find_credits(&seerr, &client, &name, tmdb, from.as_deref().and_then(via), &titles)).await;
            let failed = |message: &str| Error::Failed { message: said(message, missed), offline: true, again: missed.map(Into::into) };
            let found = match found {
                Ok(Some(found)) => found,
                Ok(None) => return Ok(Some(nothing(format!("Seerr has no match for {name}, so titles to request can't be shown.")))),
                Err(e) if !wanted => {
                    log::info!("seerr credits of a person: {e}");
                    return Ok(Some(nothing(String::new())));
                }
                Err(e) => {
                    log::warn!("seerr credits of a person: {e}");
                    return Err(failed("Couldn't get titles to request from Seerr."));
                }
            };
            // Without knowing what is here, titles that are would be offered.
            let Some(owned) = found.owned else {
                return Err(failed("Couldn't check your library for more of their titles."));
            };
            let mut all = titles.clone();
            all.extend(owned.into_iter().filter(|i| titles.iter().all(|t| t.id != i.id)));
            let missing: Vec<SeerrCard> = if wanted {
                // What is requested here is in `Seerr::requested`.
                core::missing_cards(&all, &found.credits, |r| kuragari_core::requests::standing(r, &kuragari_core::requests::Held::new()))
                    .into_iter()
                    .map(|(card, code)| SeerrCard { card: card.into(), stand: stand(code), library_ids: Vec::new() })
                    .collect()
            } else {
                Vec::new()
            };
            inner.believe(&settled, missing.iter().map(|c| (c.card.id.as_str(), c.stand)));
            Ok(Some(PersonTitles {
                library: core::library_cards(&client, &all, &found.credits).into_iter().map(Card::from).collect(),
                capped: missing.len() == MISSING_MAX,
                missing,
                note: String::new(),
            }))
        })
        .await
    }
}
