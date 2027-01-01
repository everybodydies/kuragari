//! What a title's page shows beside the title itself: the collection a film
//! is in, titles like it, its trailer and extras.

use jellyfin::ItemsQuery;
use kuragari_core::again::{keep, noting};
use kuragari_core::cards::poster_card;
use kuragari_core::{bonus, collection};
use kuragari_core::people::tmdb_of;
use kuragari_core::requests::{Held, standing};

use crate::browse::Card;
use crate::seerr::{SeerrCard, stand};
use crate::{Again, Kuragari, Result, Stand};

const SIMILAR: u32 = 16;

/// The collection a film is in.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FilmCollection {
    pub name: String,
    /// "2 of 4 in your library" or "3 movies".
    pub note: String,
    /// In the order they came out, the film itself too.
    pub films: Vec<SeerrCard>,
    /// Something of it couldn't be loaded, and may be later.
    #[uniffi(default = None)]
    pub again: Option<Again>,
}

/// The deleted scenes, interviews and the like that come with a title.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TitleExtras {
    /// Of kind "extra": they have no page, and only play.
    pub cards: Vec<Card>,
    /// Some of them couldn't be loaded, and may be later.
    #[uniffi(default = None)]
    pub again: Option<Again>,
}

#[uniffi::export]
impl Kuragari {
    /// `None` when it has none. Of those `shown`, the ones that couldn't be
    /// loaded this time stay.
    pub async fn title_extras(&self, id: String, shown: Vec<Card>) -> Result<Option<TitleExtras>> {
        self.shown_unless_later(move |client| {
            let (id, shown) = (id.clone(), shown.clone());
            async move {
                let title = client.item(&id).await?;
                let (cards, missed) = noting(bonus::extras(&client, &title)).await;
                if cards.is_empty() {
                    keep(missed);
                    return Ok(None);
                }
                let mut cards: Vec<Card> = cards.into_iter().map(Into::into).collect();
                if missed.is_some() {
                    cards = bonus::with_shown(cards, &shown, |c| &c.id);
                }
                Ok(Some(TitleExtras { cards, again: missed.map(Into::into) }))
            }
        })
        .await
    }

    /// The video to play for a title's [`Trailer::File`](crate::browse::Trailer).
    /// `None` if it is gone since.
    pub async fn trailer_file(&self, id: String) -> Result<Option<String>> {
        self.ask(move |client| async move { bonus::trailer_file(&client, &id).await }).await
    }

    /// `None` when it is in none, or has it to itself.
    pub async fn film_collection(&self, id: String) -> Result<Option<FilmCollection>> {
        let inner = self.inner.clone();
        self.shown_unless_later(move |client| {
            let (inner, id) = (inner.clone(), id.clone());
            async move {
                let film = client.item(&id).await?;
                let settled = inner.settled();
                // What is requested here is in `Seerr::requested`.
                let (found, missed) = noting(collection::fetch(&client, inner.seerr_client().ok(), &film, tmdb_of(&film), |r| standing(r, &Held::new()))).await;
                let Some(mut found) = found else {
                    keep(missed);
                    return Ok(None);
                };
                if !inner.wants_missing() {
                    found.drop_missing();
                }
                if found.parts.len() < 2 {
                    keep(missed);
                    return Ok(None);
                }
                let note = found.note();
                let films: Vec<SeerrCard> = found
                    .parts
                    .into_iter()
                    .zip(found.cards)
                    .map(|(part, card)| SeerrCard {
                        card: card.into(),
                        stand: match part {
                            collection::Part::Library(_) => Stand::InLibrary,
                            collection::Part::Missing { status, .. } => stand(status),
                        },
                        library_ids: Vec::new(),
                    })
                    .collect();
                inner.believe(&settled, films.iter().map(|f| (f.card.id.as_str(), f.stand)));
                Ok(Some(FilmCollection { name: found.name, note, films, again: missed.map(Into::into) }))
            }
        })
        .await
    }

    /// Titles of the library like this one. The server picks others each
    /// time, so a page that has some asks for those again (`shown`).
    pub async fn similar(&self, id: String, shown: Vec<String>) -> Result<Vec<Card>> {
        let asked = self.ask_or_remembered(move |client| {
            let (id, shown) = (id.clone(), shown.clone());
            async move {
                if !shown.is_empty() {
                    let found = client.items(&ItemsQuery::new().ids(&shown).recursive(true)).await?.items;
                    let found = shown.iter().filter_map(|id| found.iter().find(|i| i.id == *id));
                    return Ok(found.map(|i| poster_card(&client, i).into()).collect());
                }
                let items = client.similar(&id, SIMILAR).await?;
                Ok(items.iter().filter(|i| i.id != id).map(|i| poster_card(&client, i).into()).collect())
            }
        });
        Ok(asked.await?.0)
    }
}
