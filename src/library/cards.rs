//! Showing cards: the Slint side of `kuragari_core::cards`.

use super::*;

/// The Slint card of a [`CardData`], still without its picture.
pub(crate) trait ToCard {
    fn to_card(&self) -> Card;
}

impl ToCard for CardData {
    fn to_card(&self) -> Card {
        Card {
            id: self.id.as_str().into(),
            kind: self.kind.into(),
            title: self.title.as_str().into(),
            subtitle: self.subtitle.as_str().into(),
            safe_title: self.safe_title.as_str().into(),
            safe_subtitle: self.safe_subtitle.as_str().into(),
            image: Default::default(),
            image_blurred: Default::default(),
            has_image: false,
            progress: self.progress,
            played: self.played,
            unplayed_count: self.unplayed,
            favourite: crate::favourites::shown(&self.id, self.favourite),
            status: Default::default(),
            kept: false,
            list_add: Default::default(),
            list_id: Default::default(),
            score: self.score.as_str().into(),
            own_score: self.own_score.as_str().into(),
            of_hundred: self.of_hundred,
            finale: false,
            unsynced: false,
        }
    }
}

pub(crate) fn load_card_images(app: &AppRef, cards: &[CardData], models: fn(&AppWindow) -> Vec<ModelRc<Card>>) {
    for c in cards {
        let Some(url) = c.image_url.clone() else { continue };
        let id = c.id.clone();
        let still = c.still;
        let ui = app.ui.clone();
        app.images.load(url, move |img| {
            let Some(w) = ui.upgrade() else { return };
            let blurred = if still { crate::images::blurred(&img) } else { Default::default() };
            for m in models(&w) {
                update_rows(
                    &m,
                    |card| card.id == id.as_str(),
                    |card| {
                        card.image = img.clone();
                        card.image_blurred = blurred.clone();
                        card.has_image = true;
                    },
                );
            }
        });
    }
}
