//! Playing downloads without the server.

use super::*;
use crate::marking::is_special;
use crate::play::next_unwatched;

/// What the player needs to play a finished download without the server.
pub struct LocalPlayback {
    pub item: Item,
    pub start: PlaybackStart,
    pub segments: Vec<MediaSegment>,
}

/// The downloaded episode after `item` in the same show, for offline
/// up-next. After a special as in [`crate::play::neighbours`], by what `viewer`
/// watched.
pub fn next_downloaded(es: &[Entry], item: &Item, viewer: Option<&Account>) -> Option<Item> {
    if is_special(item) {
        let mut all: Vec<&Entry> = downloaded_beside(es, item).collect();
        all.sort_by_key(|e| place(&e.item));
        return next_unwatched(&all, |e| e.played && viewer.is_none_or(|v| e.belongs_to(v))).map(|at| all[at].item_with_progress());
    }
    let here = place(item);
    downloaded_beside(es, item).filter(|e| place(&e.item) > here).min_by_key(|e| place(&e.item)).map(Entry::item_with_progress)
}

/// The downloaded episode before `item` in the same show.
pub fn previous_downloaded(es: &[Entry], item: &Item) -> Option<Item> {
    let here = place(item);
    downloaded_beside(es, item).filter(|e| place(&e.item) < here).max_by_key(|e| place(&e.item)).map(Entry::item_with_progress)
}

/// Season and episode.
fn place(item: &Item) -> (i32, i32) {
    (item.parent_index_number.unwrap_or(0), item.index_number.unwrap_or(0))
}

/// The downloaded episodes of the show that `item` is of, without specials.
fn downloaded_beside<'a>(es: &'a [Entry], item: &'a Item) -> impl Iterator<Item = &'a Entry> {
    es.iter()
        .filter(|e| e.is_here())
        .filter(|e| item.series_id.is_some() && e.item.series_id == item.series_id)
        .filter(|e| e.item.parent_index_number != Some(0))
}

impl Entry {
    /// How to play it, if it is finished and its file exists. `session`: a new
    /// play session id.
    pub fn playback(&self, session: String) -> Option<LocalPlayback> {
        let own = self.copy();
        if !self.is_here() || !Path::new(&own.file).exists() {
            return None;
        }
        let mut item = Entry { item: own.item.clone(), ..self.clone() }.item_with_progress();
        if self.left_in_old_cut()
            && let Some(data) = &mut item.user_data
        {
            data.playback_position_ticks = 0;
        }
        let source = own.media_source.clone().unwrap_or_default();
        let external_subtitles = own
            .subtitles
            .iter()
            .filter(|s| Path::new(&s.path).exists())
            .map(|s| {
                let stream = source.media_streams.iter().find(|m| m.index == s.index && m.kind == jellyfin::StreamKind::Subtitle);
                ExternalSubtitle {
                    index: s.index,
                    url: s.path.clone(),
                    codec: None,
                    language: s.language.clone(),
                    title: s.title.clone(),
                    is_default: stream.is_some_and(|m| m.is_default),
                    is_forced: stream.is_some_and(|m| m.is_forced),
                    inside_video: stream.is_some_and(|m| !m.is_external),
                }
            })
            .collect();
        let start = PlaybackStart {
            item_id: self.id.clone(),
            stream_url: own.file.clone(),
            play_session_id: session,
            media_source_id: own.source_id().unwrap_or_default().to_owned(),
            play_method: PlayMethod::DirectPlay,
            media_source: source,
            external_subtitles,
            more_audio: own.audio_files(),
        };
        let segments = own.markers();
        Some(LocalPlayback { item, start, segments })
    }
}
