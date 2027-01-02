//! Small pictures of a video, made here from the video itself, for a timeline
//! the server has no pictures for.
//!
//! They come from an mpv of their own beside the one that plays: it is paused,
//! has no sound or window, and jumps from keyframe to keyframe. A picture is
//! therefore of the last keyframe before the time asked for, in most videos at
//! most ten seconds away.

mod hdr;
mod video;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use video::Video;

/// How long the video stays open after the last picture. An open one keeps
/// its decoder, which takes some 50 MB.
const IDLE: Duration = Duration::from_secs(20);

/// After this many failures in a row none are tried for [`PAUSE`]: the video
/// may be damaged, or its server away.
const FAILURES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(30);

/// The video to make pictures of.
pub struct Source {
    /// A path or an address. An address may carry an access token, so it is
    /// never logged.
    pub url: String,
    /// The size of the pictures.
    pub width: u32,
    pub height: u32,
    /// More options for mpv, such as which certificates to trust.
    pub options: Vec<(String, String)>,
}

/// A picture, 3 bytes (red, green, blue) for each pixel, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Still {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl Still {
    /// In exactly this size: with black beside or above it if it has another
    /// shape, as an upright one on a wide timeline.
    fn fitted(self, width: u32, height: u32) -> Self {
        if (self.width, self.height) == (width, height) {
            return self;
        }
        let scale = (f64::from(width) / f64::from(self.width)).min(f64::from(height) / f64::from(self.height));
        // Not a line of black for a height that was only rounded otherwise.
        let filled = |own: u32, all: u32| {
            let scaled = f64::from(own) * scale;
            if scaled > f64::from(all) * 0.96 { all } else { (scaled as u32).max(1) }
        };
        let (wide, high) = (filled(self.width, width), filled(self.height, height));
        let (left, top) = ((width - wide) / 2, (height - high) / 2);
        let mut rgb = vec![0; width as usize * height as usize * 3];
        for y in 0..high {
            for x in 0..wide {
                let from = (y * self.height / high * self.width + x * self.width / wide) as usize * 3;
                let to = ((top + y) * width + left + x) as usize * 3;
                rgb[to..to + 3].copy_from_slice(&self.rgb[from..from + 3]);
            }
        }
        Self { width, height, rgb }
    }

    /// As a BMP file, which every system opens and which takes no time to write.
    pub fn bmp(&self) -> Vec<u8> {
        const HEAD: u32 = 54;
        let row = self.width as usize * 3;
        // Each row fills up to 4 bytes.
        let padding = row.next_multiple_of(4) - row;
        let pixels = ((row + padding) * self.height as usize) as u32;
        let mut out = Vec::with_capacity((HEAD + pixels) as usize);
        out.extend(b"BM");
        for n in [HEAD + pixels, 0, HEAD, 40, self.width, self.height] {
            out.extend(n.to_le_bytes());
        }
        // One plane of 24 bits, not compressed.
        out.extend([1, 0, 24, 0]);
        for n in [0, pixels, 0, 0, 0, 0] {
            out.extend(u32::to_le_bytes(n));
        }
        // From the bottom up, blue first.
        for line in self.rgb.chunks_exact(row.max(1)).rev() {
            out.extend(line.as_chunks::<3>().0.iter().flat_map(|p| [p[2], p[1], p[0]]));
            out.extend(std::iter::repeat_n(0, padding));
        }
        out
    }
}

type Done = Box<dyn FnOnce(Option<Still>) + Send>;

/// Makes the pictures of one video, one after the other, on a thread of its
/// own. Dropping it closes the video.
pub struct Maker {
    asked: Sender<(f64, Done)>,
    closed: Arc<AtomicBool>,
}

impl Maker {
    /// The video is opened with the first picture.
    pub fn new(source: Source) -> Self {
        let (asked, asks) = channel();
        let closed = Arc::new(AtomicBool::new(false));
        let ends = closed.clone();
        let thread = std::thread::Builder::new().name("stills".into());
        if let Err(e) = thread.spawn(move || work(&source, &asks, &ends)) {
            log::warn!("no pictures for the timeline: {e}");
        }
        Self { asked, closed }
    }

    /// Makes the picture at `seconds` and hands it to `done`, on another
    /// thread. `None`: there is none.
    pub fn at(&self, seconds: f64, done: impl FnOnce(Option<Still>) + Send + 'static) {
        if let Err(gone) = self.asked.send((seconds, Box::new(done))) {
            (gone.0.1)(None);
        }
    }
}

impl Drop for Maker {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

fn work(source: &Source, asks: &Receiver<(f64, Done)>, closed: &AtomicBool) {
    let mut open: Option<Video> = None;
    let mut failed = 0;
    let mut last_failed = Instant::now();
    loop {
        let ask = if open.is_some() { asks.recv_timeout(IDLE) } else { asks.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        let (seconds, done) = match ask {
            Ok(ask) => ask,
            Err(RecvTimeoutError::Timeout) => {
                open = None;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let may_try = failed < FAILURES || last_failed.elapsed() >= PAUSE;
        let still = if may_try && !closed.load(Ordering::Relaxed) {
            if open.is_none() {
                open = Video::open(source);
            }
            open.as_mut().and_then(|v| v.at(seconds, closed))
        } else {
            None
        };
        if still.is_some() {
            failed = 0;
        } else if may_try {
            failed += 1;
            last_failed = Instant::now();
            open = None;
        }
        done(still);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bmp_starts_at_the_bottom_and_fills_its_rows() {
        // Red and green over blue and white.
        let still = Still { width: 2, height: 2, rgb: vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255] };
        let file = still.bmp();
        assert_eq!(file.len(), 54 + 2 * 8);
        assert_eq!(&file[..2], b"BM");
        assert_eq!(file[2..6], 70u32.to_le_bytes());
        assert_eq!(file[54..], [255, 0, 0, 255, 255, 255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 0]);
    }

    #[test]
    fn a_picture_of_another_shape_is_put_in_the_middle() {
        let white = |width: u32, height: u32| Still { width, height, rgb: vec![255; (width * height * 3) as usize] };
        assert_eq!(white(4, 2).fitted(4, 2), white(4, 2));
        // Upright: black, the picture, black.
        let upright = white(2, 4).fitted(8, 4);
        assert_eq!((upright.width, upright.height), (8, 4));
        assert_eq!(upright.rgb[..24], [[0; 9].as_slice(), &[255; 6], &[0; 9]].concat());
        // Two rows less by rounding.
        assert_eq!(white(320, 132).fitted(320, 134), white(320, 134));
    }

    #[test]
    fn a_video_that_cannot_be_opened_has_no_pictures() {
        let maker = Maker::new(Source { url: "/nothing/here.mkv".into(), width: 320, height: 180, options: Vec::new() });
        for _ in 0..FAILURES + 1 {
            let (tell, told) = channel();
            maker.at(3.0, move |still| tell.send(still).unwrap());
            assert_eq!(told.recv_timeout(Duration::from_secs(10)), Ok(None));
        }
    }
}
