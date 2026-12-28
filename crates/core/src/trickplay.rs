//! Small pictures of a video for its timeline ("trickplay").

use std::path::{Path, PathBuf};

use jellyfin::{Client, Item, MediaSource, PlayMethod, PlaybackStart, TrickplayInfo};

use crate::downloads::{saved_image, saved_previews};
use crate::facts::video_stream;
use crate::progress::playing_length;

/// Width of the pictures to aim for: shown at about 200 points, sharp enough
/// on dense screens.
const WIDTH: u32 = 320;

/// The set of pictures for the file `source_id`, if the server made any, with
/// the media source id it is for: the smallest that is wide enough, else the
/// widest.
pub fn set_for<'a>(item: &'a Item, source_id: &str) -> Option<(&'a str, &'a TrickplayInfo)> {
    let sets = &item.trickplay;
    let (source, sizes) = sets.get_key_value(source_id).or_else(|| sets.iter().next())?;
    let sizes = || sizes.values().filter(|i| i.width > 0 && i.frame_at(0.0).is_some());
    let wide = sizes().filter(|i| i.width >= WIDTH).min_by_key(|i| i.width);
    Some((source, wide.or_else(|| sizes().max_by_key(|i| i.width))?))
}

/// Seconds from one picture made on the device to the next. Closer together,
/// most would be the same: videos often have a keyframe only every ten seconds.
const STEP: u32 = 5;

/// The pictures for one video, and where they come from.
#[derive(Debug, Clone, PartialEq)]
pub struct Previews {
    pub info: TrickplayInfo,
    pub from: Origin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// The server, by this media source id.
    Server(String),
    /// Saved in this folder with the download.
    Saved(PathBuf),
    /// Made on the device from the video, each an image of its own.
    Video,
}

impl Previews {
    /// For `item`, which plays as `start` says. `downloaded`: from its file.
    /// `can_make`: whether the device can make pictures and its connection
    /// allows it.
    ///
    /// The server's come first. A download has them saved, or the device makes
    /// them: it only asks the server when that can't be.
    pub fn choose(item: &Item, start: &PlaybackStart, downloaded: bool, can_make: bool) -> Option<Self> {
        // Each picture of a conversion would start it anew.
        let can_make = can_make && (downloaded || start.play_method == PlayMethod::DirectPlay);
        let length = playing_length(start, item, 0.0, downloaded);
        let made = || Some(Self { info: made_set(&start.media_source, length).filter(|_| can_make)?, from: Origin::Video });
        let server = || set_for(item, &start.media_source_id).map(|(id, info)| Self { info: info.clone(), from: Origin::Server(id.to_owned()) });
        if !downloaded {
            return server().or_else(made);
        }
        let saved = saved_previews(Path::new(&start.stream_url));
        let saved = saved.map(|(folder, info)| Self { info, from: Origin::Saved(folder) });
        saved.or_else(made).or_else(server)
    }

    /// Image `n` of a set the server made, from it or from the disk. `item`:
    /// the title's id.
    pub async fn image(&self, client: Option<Client>, item: &str, n: u32) -> Result<Vec<u8>, String> {
        match &self.from {
            Origin::Saved(folder) => tokio::fs::read(saved_image(folder, n)).await.map_err(|e| e.to_string()),
            Origin::Server(source) => {
                let client = client.ok_or("signed out")?;
                let path = client.trickplay_tile_path(item, self.info.width, n, Some(source));
                client.get_bytes(&path).await.map_err(|e| e.to_string())
            }
            Origin::Video => Err("the device makes them".to_owned()),
        }
    }

    /// The second of the video that image `n` of a set made on the device shows.
    pub fn second_of(&self, n: u32) -> f64 {
        f64::from(n) * f64::from(self.info.interval) / 1000.0
    }
}

/// The set for the file `source_id` alone, to keep: another version's shows
/// other scenes at the same time.
pub(crate) fn own_set<'a>(item: &'a Item, source_id: &str) -> Option<(&'a str, &'a TrickplayInfo)> {
    set_for(item, source_id).filter(|(id, _)| *id == source_id)
}

/// The set the device makes of `source`: one picture to an image. `None`: it
/// can't show its colours, or the length isn't known.
fn made_set(source: &MediaSource, length: f64) -> Option<TrickplayInfo> {
    let video = video_stream(&source.media_streams);
    // Dolby Vision without a plain picture beneath comes out green and violet.
    if length <= 0.0 || video.is_some_and(|v| v.video_range_type.as_deref() == Some("DOVI")) {
        return None;
    }
    let shape = video.and_then(shape_of).unwrap_or(16.0 / 9.0);
    // Even, as the scaler wants it.
    let height = (f64::from(WIDTH) / shape / 2.0).round() as u32 * 2;
    let thumbnail_count = (length / f64::from(STEP)).ceil() as u32;
    Some(TrickplayInfo { width: WIDTH, height, tile_width: 1, tile_height: 1, thumbnail_count, interval: STEP * 1000 })
}

/// How much wider than high a video is shown.
fn shape_of(video: &jellyfin::MediaStream) -> Option<f64> {
    let named = video.aspect_ratio.as_deref().and_then(|r| r.split_once(':'));
    let named = named.and_then(|(w, h)| Some(w.trim().parse::<f64>().ok()? / h.trim().parse::<f64>().ok()?));
    let stored = || Some(f64::from(video.width?) / f64::from(video.height?));
    let sensible = |shape: &f64| (0.3..=4.0).contains(shape);
    named.filter(sensible).or_else(|| stored().filter(sensible))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use jellyfin::StreamKind;

    use super::*;

    fn set(widths: &[u32]) -> HashMap<String, TrickplayInfo> {
        let info = |&width: &u32| TrickplayInfo { width, height: width / 2, tile_width: 10, tile_height: 10, thumbnail_count: 5, interval: 10_000 };
        widths.iter().map(|w| (w.to_string(), info(w))).collect()
    }

    #[test]
    fn the_smallest_wide_enough_set_of_the_file_is_taken() {
        let width = |sets: &[(&str, &[u32])], source: &str| {
            let trickplay = sets.iter().map(|(id, w)| (id.to_string(), set(w))).collect();
            let item = Item { trickplay, ..Item::default() };
            set_for(&item, source).map(|(id, i)| (id.to_owned(), i.width))
        };
        assert_eq!(width(&[("a", &[160, 640, 320])], "a"), Some(("a".into(), 320)));
        assert_eq!(width(&[("a", &[160, 240])], "a"), Some(("a".into(), 240)));
        assert_eq!(width(&[("a", &[320]), ("b", &[400])], "b"), Some(("b".into(), 400)));
        assert_eq!(width(&[("a", &[320])], "other"), Some(("a".into(), 320)), "better than none");
        assert_eq!(width(&[("a", &[0])], "a"), None);
        assert_eq!(width(&[], "a"), None);
    }

    fn video(stream: jellyfin::MediaStream) -> MediaSource {
        MediaSource { media_streams: vec![jellyfin::MediaStream { kind: StreamKind::Video, ..stream }], ..MediaSource::default() }
    }

    #[test]
    fn a_download_uses_its_own_pictures_and_a_stream_the_servers() {
        let item = Item { trickplay: [("a".to_owned(), set(&[320]))].into(), ..Item::default() };
        let plays = |file: Option<&Path>, play_method| PlaybackStart {
            item_id: "a".into(),
            stream_url: file.map(|f| f.display().to_string()).unwrap_or_default(),
            play_session_id: String::new(),
            media_source_id: "a".into(),
            play_method,
            media_source: MediaSource { run_time_ticks: Some(jellyfin::secs_to_ticks(100.0)), ..MediaSource::default() },
            external_subtitles: Vec::new(),
            more_audio: Vec::new(),
        };
        let from = |item: &Item, file: Option<&Path>, can_make| {
            Previews::choose(item, &plays(file, PlayMethod::DirectPlay), file.is_some(), can_make).map(|p| p.from)
        };
        let converted = Previews::choose(&Item::default(), &plays(None, PlayMethod::Transcode), false, true);
        assert_eq!(converted, None);
        assert_eq!(from(&item, None, true), Some(Origin::Server("a".into())));
        assert_eq!(from(&Item::default(), None, true), Some(Origin::Video));
        assert_eq!(from(&Item::default(), None, false), None);

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Film.mkv");
        // The server's aren't saved with it (yet).
        assert_eq!(from(&item, Some(&file), true), Some(Origin::Video));
        assert_eq!(from(&item, Some(&file), false), Some(Origin::Server("a".into())), "better than none");
        assert_eq!(from(&Item::default(), Some(&file), false), None);
    }

    #[test]
    fn made_pictures_have_the_shape_of_the_video() {
        let size = |stream| made_set(&video(stream), 61.0).map(|i| (i.width, i.height));
        let stored = |width, height| jellyfin::MediaStream { width: Some(width), height: Some(height), ..Default::default() };
        assert_eq!(size(stored(1920, 1080)), Some((320, 180)));
        assert_eq!(size(stored(1920, 800)), Some((320, 134)));
        assert_eq!(size(jellyfin::MediaStream { aspect_ratio: Some("16:9".into()), ..stored(720, 576) }), Some((320, 180)));
        assert_eq!(size(jellyfin::MediaStream { aspect_ratio: Some("0:1".into()), ..stored(640, 480) }), Some((320, 240)));
        assert_eq!(size(jellyfin::MediaStream::default()), Some((320, 180)));
        assert_eq!(size(jellyfin::MediaStream { video_range_type: Some("DOVI".into()), ..stored(1920, 1080) }), None);
        assert_eq!(made_set(&MediaSource::default(), 0.0), None);
    }

    #[test]
    fn each_made_picture_is_an_image_of_its_own() {
        let info = made_set(&MediaSource::default(), 61.0).unwrap();
        assert_eq!(info.frame_at(0.0), Some((0, 0, 0)));
        assert_eq!(info.frame_at(14.9), Some((2, 0, 0)));
        assert_eq!(Previews { info: info.clone(), from: Origin::Video }.second_of(2), 10.0);
        // Not past the end.
        assert_eq!(info.frame_at(500.0), Some((12, 0, 0)));
    }
}
