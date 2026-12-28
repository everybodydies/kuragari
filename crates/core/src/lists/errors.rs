//! What the lists say when a server or a service doesn't answer.
//!
//! `device`: see [`crate::errors`].

use crate::again::note;
use crate::away::{server_away, service_away};
use crate::tracking::Service;

/// Plain words for a library that couldn't be read (the raw client error
/// goes to the log). A load around it learns whether that can pass.
pub fn lists_library_error(e: &jellyfin::Error, device: &str) -> String {
    note(e);
    match e {
        jellyfin::Error::Unauthorized | jellyfin::Error::NotSignedIn => "Jellyfin didn't accept the sign-in. Sign in again to see what your library has.".into(),
        e if e.is_certificate() => "Your Jellyfin server's certificate isn't trusted, so Kuragari can't read the library.".into(),
        e if e.is_tls() => format!("Couldn't open a secure connection to your Jellyfin server ({e})."),
        e if e.is_away() => server_away("Your Jellyfin server", e.by_proxy(), device),
        other => {
            log::warn!("lists, reading the library: {other}");
            "Couldn't read your Jellyfin library. Try again in a moment.".into()
        }
    }
}

/// As [`lists_library_error`], for a service that couldn't be asked.
pub fn tracker_error(service: Service, e: &trackers::Error, device: &str) -> String {
    note(e);
    let name = service.name();
    match e {
        trackers::Error::Unauthorized(_) => format!("{name} didn't accept the sign-in. Connect {name} again in Settings > Tracking."),
        trackers::Error::RateLimited { .. } => format!("{name} is busy right now. Try again in a minute."),
        e if e.is_away() => service_away(name, e.by_proxy(), device),
        other => {
            log::warn!("{name} lists: {other}");
            format!("{name} sent back an error. Try again in a moment.")
        }
    }
}

pub const ANILIST_NOT_CONNECTED: &str = "Connect AniList or MyAnimeList in Settings > Tracking to see your lists here.";
pub const SIMKL_NOT_CONNECTED: &str = "Connect Simkl in Settings > Tracking to see your lists here.";
