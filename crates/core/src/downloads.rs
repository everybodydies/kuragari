//! Offline downloads, as far as both apps do them alike: the list and how it
//! is saved, what starts when, fetching the files, what auto-download adds,
//! what the clean-ups take, and sending offline progress to Jellyfin.
//!
//! [`Downloads`] is the shared state, and its methods keep the locks in order.
//! It knows nothing of settings, storage, toasts or screens: the app passes in
//! what it has set, saves the list after a change ([`Downloads::saved`]) and
//! says what happened.
//!
//! One download is three steps, called one after the other by a task that
//! [`Downloads::start_next`] asked for:
//!
//! 1. [`prepare`] asks the server, checks the space limit, picks the file name
//!    and saves everything but the video. It ends in a [`Fetch`].
//! 2. [`fetch`] gets the video into the part file, with its retries. An app
//!    that has the system do this in the background (iOS) does its own here,
//!    from what `Fetch` says, then asks [`Fetch::cut_short`].
//! 3. [`complete`] gives the file its real name.
//!
//! [`Downloads::close`] and then [`Downloads::ended`] take the task off.
//! It stays registered until then, so a Pause then Resume (or Delete then
//! Download) never runs two tasks on one part file.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jellyfin::{
    Client, DownloadQuality, ExternalAudio, ExternalSubtitle, ImageType, Item, ItemKind, MediaSegment, MediaSource, PlayMethod, PlaybackStart,
    SegmentKind,
};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

mod arrange;
mod cellular;
mod fetch;
mod files;
mod finished;
mod kept_marks;
mod list;
mod lists;
mod markers;
mod measure;
mod mkv;
mod more_audio;
mod newer;
mod places;
mod playback;
mod previews;
mod rules;
mod screen;
mod search;
mod seasons;
mod series;
mod server;
mod shared;
mod shows;
mod songs;
mod space;
mod sync;
mod text;
mod trash;
mod watched;
mod watching;

pub use arrange::*;
pub use cellular::*;
pub use fetch::*;
pub use files::*;
pub use finished::*;
pub use kept_marks::*;
pub use list::*;
pub use lists::*;
pub use measure::*;
pub use more_audio::*;
pub use newer::*;
pub use places::*;
pub use playback::*;
pub(crate) use previews::saved_image;
pub use previews::saved_previews;
pub use rules::*;
pub use screen::*;
pub use search::*;
pub use seasons::*;
pub use series::*;
pub use server::*;
pub use shared::*;
pub use shows::*;
pub use space::*;
pub use sync::{Dropped, Sent};
pub use text::*;
pub use trash::*;
pub use watched::*;
pub use watching::*;

use mkv::*;
use previews::{NotSaved, remove_previews, save_previews};

/// Settings key of the list of downloads.
pub const KEY: &str = "downloads";
/// Settings key of the shows' own rules.
pub const RULES_KEY: &str = "download_rules";
/// Settings key of deleted downloads whose files wait out the Undo toast;
/// see [`Downloads::trash`].
pub const TRASH_KEY: &str = "downloads.trash";

pub const DAY: i64 = 24 * 60 * 60;
pub const GB: u64 = 1024 * 1024 * 1024;
/// How often synced shows are checked for new episodes, and the size of a
/// download that waits for space is asked again.
pub const SHOW_SYNC_INTERVAL: Duration = Duration::from_secs(15 * 60);
/// How long after its last noted position a download still counts as
/// playing with live reports. The player notes one every 10 s, also paused.
pub const LIVE_GRACE: Duration = Duration::from_secs(60);
/// How long the server gets for the last report of a playback before the
/// screens say that the progress waits. An answer mostly comes sooner, and the
/// icon would only flash.
pub const UNSENT_AFTER: Duration = Duration::from_secs(2);
/// How long a download that broke off while the server was fine waits, each
/// time, before it starts again. After the last it is marked failed.
pub const RESTARTS: [Duration; 4] =
    [Duration::from_secs(60), Duration::from_secs(5 * 60), Duration::from_secs(15 * 60), Duration::from_secs(60 * 60)];

/// The (server id, user id) a download is for.
pub type Account = (String, String);

#[cfg(test)]
mod tests;
#[cfg(test)]
mod clash_tests;
