//! How downloads are named and grouped.

use super::*;

pub fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Said when a show's auto-download is turned on or changed.
pub fn auto_download_text(next: u32, title: &str, cleanup: Cleanup) -> String {
    let title = if title.is_empty() { "this series" } else { title };
    let s = plural(next as usize);
    format!("Keeping the next {next} unwatched episode{s} of {title} downloaded. {}", cleanup.sentence())
}

/// What auto-download added: (show, episodes with space to download).
/// `held`: they wait for another connection. `None`: nothing to say.
pub fn new_episodes_text(added: &[(String, usize)], held: bool) -> Option<String> {
    let started: Vec<&(String, usize)> = added.iter().filter(|(_, n)| *n > 0).collect();
    let total: usize = started.iter().map(|(_, n)| n).sum();
    let doing = if held { HELD_TOAST } else { "Downloading" };
    match started.as_slice() {
        [] => None,
        [(title, n)] if !title.is_empty() => Some(format!("{doing} {n} new episode{} of {title}", plural(*n))),
        _ => Some(format!("{doing} {total} new episodes of {} synced series", started.len())),
    }
}

/// Asked before a clean-up rule that deletes `n` downloads at once.
pub fn cleanup_text(n: usize, bytes: u64) -> String {
    format!("This deletes {n} watched download{} ({}) now.", plural(n), format_bytes(bytes))
}

/// "1.2 GB", "640 MB".
pub fn format_bytes(b: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let gb = GB as f64;
    let b = b as f64;
    if b >= gb {
        format!("{:.1} GB", b / gb)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else {
        format!("{:.0} KB", (b / 1024.0).max(if b > 0.0 { 1.0 } else { 0.0 }))
    }
}

pub fn subtitle_of(item: &Item) -> String {
    if item.kind == ItemKind::Episode {
        match (item.parent_index_number, item.index_number) {
            (Some(s), Some(e)) => format!("S{s} · E{e}"),
            (None, Some(e)) => format!("E{e}"),
            _ => String::new(),
        }
    } else {
        item.production_year.map(|y| y.to_string()).unwrap_or_default()
    }
}

pub fn group_of(item: &Item) -> String {
    match item.kind {
        ItemKind::Episode => item.series_name.clone().unwrap_or_else(|| "Series".into()),
        _ => "Movies".into(),
    }
}

/// What a download is filed under on the Downloads cards: the series for an
/// episode, the item itself for a movie.
pub fn group_key(item: &Item) -> String {
    group_key_ref(item).to_owned()
}

/// [`group_key`] without a copy, to look through many downloads.
pub fn group_key_ref(item: &Item) -> &str {
    match item.kind {
        ItemKind::Episode => item.series_id.as_deref().or(item.series_name.as_deref()).unwrap_or("show"),
        _ => &item.id,
    }
}

pub fn season_of(item: &Item) -> i32 {
    item.parent_index_number.unwrap_or(0)
}

/// A download's name for a notice: "Meridian · S1 · E3" while "Hide spoilers"
/// keeps the episode's own back.
pub fn shown_name(e: &Entry, hide_spoilers: bool) -> String {
    let started = e.played || e.position_ticks > 0;
    name_until(&e.item, started || !hide_spoilers)
}

/// The same for a title that isn't on the list yet.
pub fn shown_item_name(item: &Item, hide_spoilers: bool) -> String {
    name_until(item, !crate::cards::not_started(item) || !hide_spoilers)
}

fn name_until(item: &Item, told: bool) -> String {
    if item.kind == ItemKind::Episode && !told {
        crate::cards::join(&[group_of(item), subtitle_of(item)])
    } else {
        item.name.clone()
    }
}

/// The time now in Unix seconds.
pub fn now_unix() -> i64 {
    store::unix_now()
}
