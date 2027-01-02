//! What Kuragari's desktop and iOS apps do alike.
//!
//! Mostly plain functions from Jellyfin's items and errors to the words,
//! numbers and image addresses on screen, and the rules for what plays and
//! what counts as watched. No window and no settings: each app passes in what
//! it has. [`tracking`] also stores what it still has to send, and runs in the
//! app as its [`tracking::Host`].

pub mod address;
pub mod again;
pub mod airing;
pub mod anime_match;
pub mod arrange;
pub mod away;
pub mod based_on;
pub mod bonus;
pub mod browse;
pub mod calendar;
pub mod cards;
pub mod certificates;
pub mod collection;
pub mod cut_short;
pub mod dates;
pub mod details;
pub mod discover;
pub mod discover_rows;
pub mod downloads;
pub mod elsewhere;
pub mod errors;
pub mod facts;
pub mod filler;
pub mod followed;
pub mod home;
pub mod item_library;
pub mod language;
mod library_mark;
pub mod list_entry;
pub mod lists;
pub mod log_file;
pub mod marking;
pub mod marks;
pub mod match_fixes;
pub mod matches;
pub mod messages;
pub mod my_list;
pub mod news;
pub mod next_season;
pub mod people;
pub mod play;
pub mod progress;
pub mod rating_offer;
pub mod recent;
pub mod request_list;
pub mod request_window;
pub mod requests;
pub mod reuse;
pub mod rewatch;
pub mod romanized;
pub mod saved;
pub mod search_sections;
pub mod season_end;
pub mod seerr_address;
pub mod seerr_link;
pub mod server_delete;
mod set_back;
pub mod settings_file;
pub mod settings_search;
pub mod sign;
pub mod skipping;
pub mod skips;
pub mod songs;
pub mod subtitles;
pub mod title_search;
pub mod together;
pub mod tracking;
pub mod tracks;
pub mod trickplay;
pub mod versions;
