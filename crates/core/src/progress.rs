//! When something counts as watched, and which position Jellyfin is told.

use jellyfin::{Item, MediaSegment, PlayMethod, PlaybackStart, SegmentKind, ticks_to_secs};

/// The "count as watched" settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WatchedRule {
    /// The share of the video, 0.5 to 1. 1 means the very end.
    pub share: f64,
    /// Where the credits start, if the server marks them, instead.
    pub at_credits: bool,
}

impl Default for WatchedRule {
    fn default() -> Self {
        Self { share: 0.9, at_credits: true }
    }
}

/// Credits marked before this share of the video are taken for a wrong
/// marker (or for those between the parts of a double episode).
const CREDITS_EARLIEST: f64 = 0.75;

/// Whether these are the credits at the end of the video, not some in the
/// middle.
pub fn ends_with(segment: &MediaSegment, duration: f64) -> bool {
    segment.kind == SegmentKind::Outro && (duration * CREDITS_EARLIEST..duration).contains(&segment.start_secs)
}

/// The "count as watched" mark in seconds: where the credits start, if the
/// server marks them, otherwise the percentage from Settings. "The very
/// end" there means the end, credits included.
pub fn watched_mark(rule: WatchedRule, segments: &[MediaSegment], duration: f64) -> f64 {
    let by_share = duration * rule.share;
    if !rule.at_credits || rule.share >= 1.0 {
        return by_share;
    }
    segments
        .iter()
        .find(|s| ends_with(s, duration))
        .map_or(by_share, |s| s.start_secs)
}

/// Whether `position` is past the "count as watched" mark of something
/// `duration` long. The last few seconds always count. `segments`: `None`
/// while the server hasn't said where the credits are.
pub fn past_mark(rule: WatchedRule, segments: Option<&[MediaSegment]>, position: f64, duration: f64) -> bool {
    if duration <= 0.0 {
        return false;
    }
    let mark = match segments {
        Some(s) => watched_mark(rule, s, duration),
        // Credits may still turn out to be marked: only the end is certain.
        None if rule.at_credits => duration,
        None => watched_mark(rule, &[], duration),
    };
    // Less slack for a clip of a few seconds.
    position >= mark.min(duration - END_SLACK.min(duration * 0.05))
}

/// Where playback that stops by itself counts as the end of the file: past
/// both the credits start and the percentage. The credits alone aren't
/// enough, there may be a scene after them that a broken stream cut off.
/// A percentage below 75 is taken as 75: half-way through isn't the end.
/// `segments` as in [`past_mark`].
pub fn end_mark(rule: WatchedRule, segments: Option<&[MediaSegment]>, duration: f64) -> f64 {
    match segments {
        None if rule.at_credits => duration,
        s => watched_mark(rule, s.unwrap_or_default(), duration).max(duration * rule.share.max(0.75)),
    }
}

/// An EOF this close to the end (seconds) is the real end of the file.
pub const END_SLACK: f64 = 5.0;

/// Whether an EOF from mpv means the file played to its end. mpv also
/// reports EOF when the server closes a stream cleanly part-way (a
/// transcode that died, a proxy timeout), so it only counts when the last
/// position is near the end or past `end_mark` (seconds, see [`end_mark`]).
/// `duration` 0 (unknown): nothing to compare with, so it counts.
pub fn eof_is_end(position: f64, duration: f64, end_mark: f64) -> bool {
    duration <= 0.0 || position >= duration - END_SLACK || position >= end_mark
}

/// The length to judge a position against: mpv's (`duration`), except for a
/// transcode, whose length mpv only knows as far as the server got (so a
/// transcode that died part-way would look complete). There the chosen
/// source's runtime counts too. `local`: a downloaded file.
pub fn playing_length(start: &PlaybackStart, item: &Item, duration: f64, local: bool) -> f64 {
    let source_runtime = start.media_source.run_time_ticks.map(ticks_to_secs).filter(|r| *r > 0.0);
    let runtime = source_runtime.or_else(|| item.runtime_secs()).unwrap_or(0.0);
    if duration <= 0.0 {
        runtime
    } else if !local && start.play_method == PlayMethod::Transcode {
        duration.max(runtime)
    } else {
        duration
    }
}

/// Jellyfin marks an item played (and drops its resume point) once a report
/// is past 90 %, its default "Maximum resume percentage". Reports of
/// something that doesn't count as watched yet stay just below that.
pub const SERVER_RESUME_SHARE: f64 = 0.895;

/// The position to report to Jellyfin while the item isn't watched yet:
/// the real one, but held below the server's own played mark when ours
/// (late credits, "The very end") comes later. Not on a rewatch: an item
/// that was watched may stay watched. `length`: see [`playing_length`].
pub fn reported_position(item: &Item, position: f64, length: f64) -> f64 {
    // The server goes by the item's runtime, which another version (or
    // mpv's own measure) may exceed.
    let length = item.runtime_secs().filter(|r| *r > 0.0).map_or(length, |r| r.min(length));
    let limit = length * SERVER_RESUME_SHARE;
    if limit <= 0.0 || item.played() { position } else { position.min(limit) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outro(start_secs: f64, end_secs: f64) -> MediaSegment {
        MediaSegment { kind: SegmentKind::Outro, start_secs, end_secs }
    }

    #[test]
    fn watched_when_the_credits_start() {
        let mut p = WatchedRule::default();
        // A 2.5-hour movie whose credits start 5 minutes before the end.
        let d = 9000.0;
        let credits = outro(8700.0, d);
        assert_eq!(watched_mark(p, &[credits], d), 8700.0);
        // Credits before the percentage count too.
        assert_eq!(watched_mark(p, &[outro(7800.0, d)], d), 7800.0);
        // With a scene between two runs of credits, the first one.
        assert_eq!(watched_mark(p, &[outro(7800.0, 8000.0), credits], d), 7800.0);
        // No credits marked, or only somewhere they can't be: the percentage.
        let intro = MediaSegment { kind: SegmentKind::Intro, ..credits };
        assert_eq!(watched_mark(p, &[], d), 8100.0);
        assert_eq!(watched_mark(p, &[intro], d), 8100.0);
        assert_eq!(watched_mark(p, &[outro(60.0, 120.0)], d), 8100.0);
        assert_eq!(watched_mark(p, &[outro(d, d + 60.0)], d), 8100.0);
        assert_eq!(watched_mark(p, &[outro(60.0, 120.0), credits], d), 8700.0);
        // A double episode: not the credits between its halves.
        assert_eq!(watched_mark(p, &[outro(4600.0, 4700.0), credits], d), 8700.0);
        // "The very end" means the end, and the switch turns it off.
        p.share = 1.0;
        assert_eq!(watched_mark(p, &[credits], d), d);
        p.share = 0.9;
        p.at_credits = false;
        assert_eq!(watched_mark(p, &[credits], d), 8100.0);
    }

    #[test]
    fn a_stream_that_breaks_off_in_the_credits_is_not_the_end() {
        let mut p = WatchedRule::default();
        let d = 9000.0;
        // Early credits: the percentage decides. Late ones: their start.
        assert_eq!(end_mark(p, Some(&[outro(7800.0, d)]), d), 8100.0);
        assert_eq!(end_mark(p, Some(&[outro(8700.0, d)]), d), 8700.0);
        assert_eq!(end_mark(p, Some(&[]), d), 8100.0);
        // Watched mark at 50%: a stream that broke off at 55% isn't over.
        p.share = 0.5;
        assert_eq!(end_mark(p, Some(&[]), d), 6750.0);
    }

    #[test]
    fn eof_counts_as_the_end_only_near_it() {
        // A 45-minute episode, "count as watched" at 90%.
        let d = 45.0 * 60.0;
        // The stream broke off at 20:00: not the end.
        assert!(!eof_is_end(20.0 * 60.0, d, d * 0.9));
        // Within a few seconds of the end, or past the watched mark.
        assert!(eof_is_end(d - 1.0, d, d * 0.9));
        assert!(eof_is_end(d - END_SLACK, d, d * 0.9));
        assert!(eof_is_end(d * 0.92, d, d * 0.9));
        assert!(eof_is_end(d + 3.0, d, d * 0.9));
        // Watched mark at 100%: only the slack near the end counts.
        assert!(!eof_is_end(d * 0.95, d, d));
        // Length unknown: nothing to compare with.
        assert!(eof_is_end(10.0, 0.0, 0.0));
    }

    #[test]
    fn a_stream_that_is_converted_is_as_long_as_the_file() {
        let start = |play_method, secs: Option<i64>| PlaybackStart {
            item_id: String::new(),
            stream_url: String::new(),
            play_session_id: String::new(),
            media_source_id: String::new(),
            play_method,
            media_source: jellyfin::MediaSource { run_time_ticks: secs.map(|s| s * 10_000_000), ..Default::default() },
            external_subtitles: Vec::new(),
            more_audio: Vec::new(),
        };
        let item = Item { run_time_ticks: Some(3_000 * 10_000_000), ..Default::default() };
        // The server got to 1000 s.
        let length = |method, secs, local| playing_length(&start(method, secs), &item, 1_000.0, local);
        assert_eq!(length(PlayMethod::Transcode, Some(2_700), false), 2_700.0);
        assert_eq!(length(PlayMethod::Transcode, Some(900), false), 1_000.0);
        assert_eq!(length(PlayMethod::Transcode, None, false), 3_000.0);
        assert_eq!(length(PlayMethod::DirectPlay, Some(2_700), false), 1_000.0);
        assert_eq!(length(PlayMethod::Transcode, Some(2_700), true), 1_000.0, "downloaded");
        // mpv doesn't know yet.
        assert_eq!(playing_length(&start(PlayMethod::DirectPlay, Some(2_700)), &item, 0.0, false), 2_700.0);
    }

    #[test]
    fn without_word_of_the_credits_only_the_end_is_certain() {
        let d = 9000.0;
        let at_credits = WatchedRule { share: 0.9, at_credits: true };
        assert!(!past_mark(at_credits, None, 8500.0, d));
        assert!(past_mark(at_credits, Some(&[]), 8500.0, d), "there are none");
        assert!(past_mark(at_credits, None, d - END_SLACK, d));
        assert!(past_mark(WatchedRule { at_credits: false, ..at_credits }, None, 8500.0, d));
        assert!(!past_mark(at_credits, None, 1.0, 0.0), "no length yet");
    }
}
