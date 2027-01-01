//! How big a download is going to be, asked before anything is written.

use super::*;

/// What the server says about an item to download.
pub struct Measured {
    pub item: Item,
    pub start: PlaybackStart,
    /// Mbit/s of the quality it gets, 0 for the original.
    pub mbit: u32,
    /// Bytes to expect, for the progress bar.
    pub estimate: Option<u64>,
}

impl Measured {
    /// The space to keep for it. A conversion rarely uses the bitrate it
    /// is allowed: it isn't taken to be bigger than the original, or than
    /// twice that when the original's codec packs tighter than H.264.
    pub fn space(&self) -> Option<u64> {
        let source = &self.start.media_source;
        let tighter = source
            .media_streams
            .iter()
            .find(|s| s.kind == jellyfin::StreamKind::Video)
            .and_then(|s| s.codec.as_deref())
            .is_some_and(|c| ["hevc", "h265", "av1", "vp9", "vvc"].iter().any(|t| c.eq_ignore_ascii_case(t)));
        let most = if self.mbit > 0 && tighter { 2 } else { 1 };
        match (self.estimate.filter(|b| *b > 0), source.size.filter(|b| *b > 0)) {
            (Some(e), Some(s)) => Some(e.min(s.saturating_mul(most))),
            (e, s) => e.or(s),
        }
    }

    /// Notes what the server said. A waiting download is listed under its
    /// show and name.
    fn note(&self, e: &mut Entry) {
        e.item = self.item.clone();
        e.expected = self.space().map(|bytes| Expected { quality: self.mbit, bytes });
        e.measured = Some(Instant::now());
    }
}

/// Asks the server about an item to download.
pub async fn measure(host: &impl Host, client: &Client, id: &str) -> Result<Measured, jellyfin::Error> {
    let item = client.item(id).await?;
    // Begun with one version, it goes on with that one. A whole file that was
    // away with its drive counts no bytes.
    let begun = |e: &mut Entry| {
        let kept = e.bytes > 0 || is_whole(Path::new(&e.file));
        e.media_source.as_ref().filter(|_| kept).map(|s| s.id.clone()).or_else(|| e.version.clone())
    };
    let begun = host.downloads().with_own(id, begun).flatten();
    let mut item = host.settle(client, item, begun.as_deref()).await;
    // The download is known by the id it was asked for with.
    id.clone_into(&mut item.id);
    let mbit = host.downloads().qualities(&host.limits()).of(&item);
    let media_source_id = item.media_sources.first().filter(|_| item.media_sources.len() > 1).map(|s| s.id.clone());
    let opts = jellyfin::PlaybackOptions { media_source_id, embedded_subtitles_as_files: mbit != 0, ..Default::default() };
    let start = client.playback_info_with(id, &opts).await?;
    let estimate = if mbit == 0 {
        start.media_source.size
    } else {
        item.runtime_secs().map(|secs| (secs * f64::from(mbit) * 1_000_000.0 / 8.0) as u64)
    };
    Ok(Measured { item, start, mbit, estimate })
}

impl Downloads {
    /// A download's size is known: notes it, and says whether it fits. If so
    /// its space is reserved while it downloads; if not it goes back to the
    /// queue in the same step, so it never takes room from another one.
    /// `limit`: the bytes of [`Downloads::room`].
    pub fn admit(&self, id: &str, found: &Measured, limit: Option<u64>) -> bool {
        self.with_entries(|es| {
            let others = self.set_aside() + es.iter().filter(|e| !e.removed).map(|e| if e.id == id { e.old_bytes() } else { e.takes() }).sum::<u64>();
            let least = es.iter().find(|e| e.id == id).and_then(|e| e.needs_at(found.mbit));
            let size = found.space().max(least);
            let fits = limit.is_none_or(|limit| fits(others, size, limit));
            if let Some(e) = es.iter_mut().find(|e| e.id == id) {
                found.note(e);
                if !fits && e.state == State::Downloading {
                    e.state = State::Queued;
                }
            }
            fits
        })
        .unwrap_or(true)
    }
}

/// Asks the server about downloads held back (`no_room`, from
/// [`Downloads::no_room`]) without having started: their names and sizes, and
/// again now and then in case a file was replaced. Whether any were due: then
/// save the list and see what may start.
pub async fn measure_waiting(host: &impl Host, client: &Client, no_room: &HashSet<String>) -> bool {
    /// Per pass; the rest follow on the next ones.
    const MOST: usize = 20;
    if no_room.is_empty() {
        return false;
    }
    let list = host.downloads();
    let due: Vec<String> = list
        .with_entries(|es| {
            es.iter()
                .filter(|e| no_room.contains(&e.id) && e.measured.is_none_or(|t| t.elapsed() >= SHOW_SYNC_INTERVAL))
                .take(MOST)
                .map(|e| e.id.clone())
                .collect()
        })
        .unwrap_or_default();
    for id in &due {
        match measure(host, client, id).await {
            // One that got room meanwhile runs, and takes its own size.
            Ok(found) => {
                list.with_own(id, |e| if e.state == State::Queued { found.note(e) });
            }
            Err(e) if server_is_away(&e) => break,
            // Only this one: it says why once it starts.
            Err(e) => {
                log::debug!("size of {id}: {e}");
                list.with_own(id, |e| e.measured = Some(Instant::now()));
            }
        }
    }
    !due.is_empty()
}
