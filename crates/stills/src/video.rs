//! One open video, through libmpv's own functions: the crate the app uses for
//! its player has no way to get at a screenshot's pixels.

use std::ffi::{CStr, CString, c_char, c_int};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use libmpv2_sys as sys;

use crate::hdr::{self, Curve};
use crate::{Source, Still};

/// How long a picture may take. A local file needs a fraction of a second.
const PATIENCE: Duration = Duration::from_secs(10);

/// How often a wait looks whether anyone still wants the picture, in seconds.
const LOOK: f64 = 0.25;

const OPTIONS: &[(&str, &str)] = &[
    ("config", "no"),
    ("terminal", "no"),
    ("ytdl", "no"),
    ("load-scripts", "no"),
    ("vo", "null"),
    ("ao", "null"),
    ("aid", "no"),
    ("sid", "no"),
    ("sub-auto", "no"),
    ("audio-file-auto", "no"),
    ("cover-art-auto", "no"),
    ("pause", "yes"),
    // At the end it would close the video.
    ("keep-open", "always"),
    // To the keyframe, which decodes by itself.
    ("hr-seek", "no"),
    // One picture is there sooner without starting up the chip's decoder,
    // which also can't do the 10-bit H.264 of many anime.
    ("hwdec", "no"),
    ("vd-lavc-threads", "2"),
    // Can't be seen at this size.
    ("vd-lavc-skiploopfilter", "all"),
    ("vd-lavc-fast", "yes"),
    // No further than the picture.
    ("cache", "no"),
    ("demuxer-readahead-secs", "0"),
    ("demuxer-max-bytes", "1MiB"),
    ("demuxer-max-back-bytes", "0"),
    ("network-timeout", "10"),
    ("tls-verify", "yes"),
    // HDR is done here (hdr.rs), the same way with every build of mpv.
    ("sws-allow-zimg", "no"),
    ("sws-fast", "yes"),
];

pub(crate) struct Video {
    mpv: *mut sys::mpv_handle,
    url: CString,
    /// The size of the pictures.
    size: (u32, u32),
    loaded: bool,
}

impl Video {
    /// `None`: mpv didn't start.
    pub(crate) fn open(source: &Source) -> Option<Self> {
        let url = CString::new(source.url.as_str()).ok()?;
        // SAFETY: mpv_create has no conditions; it returns null if it can't.
        let mpv = unsafe { sys::mpv_create() };
        if mpv.is_null() {
            log::warn!("no pictures for the timeline: mpv didn't start");
            return None;
        }
        let video = Self { mpv, url, size: (source.width, source.height), loaded: false };
        // In the video's own shape: mpv turns one that was filmed upright only
        // after this.
        let size = format!("scale=w={0}:h=2*round({0}/dar/2):flags=fast_bilinear", source.width);
        let own = source.options.iter().map(|(name, value)| (name.as_str(), value.as_str()));
        for (name, value) in OPTIONS.iter().copied().chain([("vf", size.as_str())]).chain(own) {
            // Builds without scripts don't know the options about them.
            if let Err(e) = video.set(name, value) {
                log::debug!("pictures for the timeline: mpv option {name}: {e}");
            }
        }
        // SAFETY: the handle is valid until `drop`.
        let started = unsafe { sys::mpv_initialize(mpv) };
        if started < 0 {
            log::warn!("no pictures for the timeline: {}", sys::mpv_error_str(started));
            return None;
        }
        Some(video)
    }

    /// The picture at `seconds`, unless `closed` says that nobody waits for it
    /// any more. After a `None` the video is of no use.
    pub(crate) fn at(&mut self, seconds: f64, closed: &AtomicBool) -> Option<Still> {
        let place = format!("{:.3}", seconds.max(0.0));
        let asked = if self.loaded {
            let place = CString::new(place).ok()?;
            self.command(&[c"seek", &place, c"absolute+keyframes"])
        } else {
            // Opened there, it needn't decode the start first.
            self.set("start", &place).and_then(|()| self.command(&[c"loadfile", &self.url]))
        };
        if let Err(e) = asked.and_then(|()| self.wait(closed)) {
            log::info!("no picture for the timeline: {e}");
            return None;
        }
        self.loaded = true;
        self.shot()
    }

    /// Until the picture of the last command is there.
    fn wait(&self, closed: &AtomicBool) -> Result<(), &'static str> {
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end {
            if closed.load(Ordering::Relaxed) {
                return Err("the player was closed");
            }
            // SAFETY: only this thread waits for events, and what it gets is
            // read before the next call.
            let event = unsafe { &*sys::mpv_wait_event(self.mpv, LOOK) };
            match event.event_id {
                sys::mpv_event_id_MPV_EVENT_PLAYBACK_RESTART => return Ok(()),
                sys::mpv_event_id_MPV_EVENT_END_FILE => return Err("the video couldn't be opened"),
                sys::mpv_event_id_MPV_EVENT_SHUTDOWN => return Err("mpv ended"),
                _ => {}
            }
        }
        Err("it took too long")
    }

    fn set(&self, name: &str, value: &str) -> Result<(), &'static str> {
        let (Ok(name), Ok(value)) = (CString::new(name), CString::new(value)) else { return Err("a name with a zero in it") };
        // SAFETY: both strings live through the call.
        told(unsafe { sys::mpv_set_option_string(self.mpv, name.as_ptr(), value.as_ptr()) })
    }

    fn command(&self, words: &[&CStr]) -> Result<(), &'static str> {
        let mut list: Vec<*const c_char> = words.iter().map(|w| w.as_ptr()).chain([std::ptr::null()]).collect();
        // SAFETY: a list of strings that live through the call, ended by null.
        told(unsafe { sys::mpv_command(self.mpv, list.as_mut_ptr()) })
    }

    fn property(&self, name: &CStr) -> Option<String> {
        // SAFETY: mpv hands over a string to give back with mpv_free, or null.
        unsafe {
            let text = sys::mpv_get_property_string(self.mpv, name.as_ptr());
            if text.is_null() {
                return None;
            }
            let own = CStr::from_ptr(text).to_string_lossy().into_owned();
            sys::mpv_free(text.cast());
            Some(own)
        }
    }

    /// What mpv shows now.
    fn shot(&self) -> Option<Still> {
        let mut words = [c"screenshot-raw".as_ptr(), c"video".as_ptr(), std::ptr::null()];
        let mut answer = sys::mpv_node { u: sys::mpv_node__bindgen_ty_1 { int64: 0 }, format: sys::mpv_format_MPV_FORMAT_NONE };
        // SAFETY: as in `command`. mpv fills in `answer`.
        if let Err(e) = told(unsafe { sys::mpv_command_ret(self.mpv, words.as_mut_ptr(), &mut answer) }) {
            log::info!("no picture for the timeline: {e}");
            return None;
        }
        // SAFETY: the answer is as mpv made it, and freed once, after the last
        // look at it.
        let mut still = unsafe {
            let still = read(&answer);
            sys::mpv_free_node_contents(&mut answer);
            still
        }?;
        // Of the video itself: the scaled picture doesn't always say.
        if let Some(curve) = self.property(c"video-dec-params/gamma").as_deref().and_then(Curve::named) {
            hdr::to_sdr(&mut still.rgb, curve);
        }
        Some(still.fitted(self.size.0, self.size.1))
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        // SAFETY: the handle came from mpv_create, and nothing uses it after.
        unsafe { sys::mpv_terminate_destroy(self.mpv) }
    }
}

fn told(code: c_int) -> Result<(), &'static str> {
    if code < 0 { Err(sys::mpv_error_str(code)) } else { Ok(()) }
}

/// The picture in the answer to `screenshot-raw`: a map with its size, the bytes
/// from one row to the next, and the pixels as blue, green, red and nothing.
///
/// # Safety
/// `answer` has to be as mpv made it.
unsafe fn read(answer: &sys::mpv_node) -> Option<Still> {
    if answer.format != sys::mpv_format_MPV_FORMAT_NODE_MAP {
        return None;
    }
    // SAFETY: the format says which field of a node holds, and a map has as
    // many keys as values.
    unsafe {
        let map = &*answer.u.list;
        let (mut width, mut height, mut stride, mut data) = (0, 0, 0, None);
        for i in 0..usize::try_from(map.num).ok()? {
            let value = &*map.values.add(i);
            let number = || if value.format == sys::mpv_format_MPV_FORMAT_INT64 { usize::try_from(value.u.int64).ok() } else { None };
            match CStr::from_ptr(*map.keys.add(i)).to_bytes() {
                b"w" => width = number()?,
                b"h" => height = number()?,
                b"stride" => stride = number()?,
                b"data" if value.format == sys::mpv_format_MPV_FORMAT_BYTE_ARRAY => {
                    let bytes = &*value.u.ba;
                    data = Some(std::slice::from_raw_parts(bytes.data.cast::<u8>(), bytes.size));
                }
                _ => {}
            }
        }
        let row = width.checked_mul(4).filter(|row| *row > 0 && *row <= stride)?;
        let rows: Vec<&[u8]> = data?.chunks(stride).take(height).filter_map(|line| line.get(..row)).collect();
        if height == 0 || rows.len() < height {
            return None;
        }
        let rgb = rows.iter().flat_map(|line| line.as_chunks::<4>().0).flat_map(|p| [p[2], p[1], p[0]]).collect();
        Some(Still { width: u32::try_from(width).ok()?, height: u32::try_from(height).ok()?, rgb })
    }
}
