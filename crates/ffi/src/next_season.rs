//! The offer to request a show's next season while the current one is watched:
//! a message over the end of an episode, then a card once the player has
//! closed. When is `kuragari_core::next_season`'s work.

use std::sync::Arc;

use jellyfin::ImageType;
use kuragari_core::next_season::{self as core, Host, How, Next, NextSeasons, Rule};

use crate::{Inner, Kuragari, Playback};

const POSTER_WIDTH: u32 = 200;

/// A season to request, for the card.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeasonOffer {
    /// The show on Seerr.
    pub show: i32,
    pub season: u32,
    /// "Request Season 3 of Meridian?"
    pub title: String,
    /// "2 episodes left in Season 2"
    pub what: String,
    pub poster_url: Option<String>,
}

/// The sentence of [`Next::what`], as the app writes seasons.
fn what(next: &Next) -> String {
    next.what().replace("season", "Season")
}

#[uniffi::export]
impl Kuragari {
    /// The card was answered. Asked no more, `yes` or not.
    pub fn answer_season(&self, show: i32, season: u32, yes: bool) {
        core::answer(&self.inner, show, season, yes);
    }

    /// Something else was started with the card up. That is no answer:
    /// [`SeerrListener::season_offered`](crate::SeerrListener::season_offered)
    /// says whether it stays for the next time.
    pub fn leave_season_open(&self, show: i32, season: u32) {
        core::left_open(&self.inner, show, season);
    }

    /// How long an Undo stays that comes without having been asked for.
    pub fn undo_lasts(&self, seconds: u32) {
        self.inner.undo_lasts(seconds);
    }
}

#[uniffi::export]
impl Playback {
    /// The video is ending: offers the next season in a message, if there is
    /// one to request. Of a season, only over one episode. Whether it did: it
    /// may not be known yet.
    pub fn offer_next_season(&self) -> bool {
        let Some(next) = core::over_the_end(&*self.inner, &self.item.id) else { return false };
        self.inner.say_season(what(&next), next);
        true
    }
}

impl Playback {
    /// Finds out in time whether there is a season to ask for by the end.
    pub(crate) fn look_for_next_season(&self, position: f64, length: f64) {
        if length > 0.0 && position * 2.0 > length {
            core::look(&self.inner, &self.item, || self.is_again());
        }
    }

    /// Whether it had been watched before.
    pub(crate) fn is_again(&self) -> bool {
        self.item.played() || self.item.series_id.as_deref().is_some_and(|id| kuragari_core::rewatch::is_active(&*self.inner, id))
    }
}

impl Host for Inner {
    fn next_seasons(&self) -> &NextSeasons {
        &self.next_seasons
    }

    fn server(&self) -> Option<jellyfin::Client> {
        self.client().ok()
    }

    fn next_season_rule(&self) -> Rule {
        let settings = self.seerr_settings();
        Rule { how: How::from(settings.next_season), before: settings.next_season_before }
    }

    fn next_season_changed(self: &Arc<Self>) {
        let offer = core::on_the_page(&**self).map(|next| SeasonOffer {
            show: next.tmdb_id,
            season: next.season,
            title: format!("Request Season {} of {}?", next.season, next.show),
            what: what(&next),
            poster_url: next
                .poster
                .as_deref()
                .zip(self.server())
                .map(|(tag, client)| client.image_url(&next.series_id, ImageType::Primary, Some(POSTER_WIDTH), Some(tag))),
        });
        self.offer_season(offer);
    }

    fn request_next_season(self: &Arc<Self>, next: Next) {
        self.request_season(&next);
    }
}
