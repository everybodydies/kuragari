//! Loads poster / backdrop images off the UI thread.
//!
//! Bytes come from a disk cache or the network (tokio), are decoded on a
//! blocking thread into a [`Picture`] (which is `Send`), and become
//! a `slint::Image` on the UI thread. Decoded images are also kept in an
//! in-memory cache on the UI thread so revisiting a page is instant: it is
//! capped by decoded size and forgets the least recently used images first.
//!
//! Requests for a URL that is already loading wait for that load instead of
//! fetching it again, and every network request has a deadline, so a host
//! that stops answering can't hold the download slots forever.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use kuragari_core::address::without_login;
use kuragari_core::cards::as_on_card;
use sha2::{Digest, Sha256};
use slint::{Image, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};
use tokio::sync::Semaphore;

/// Decoded bytes kept in memory (UI thread only). A 1920 px backdrop is
/// about 6 MB decoded, a poster about 0.5 MB.
const MEMORY_CACHE_BYTES: usize = 192 * 1024 * 1024;
/// TMDB doesn't allow keeping its pictures for more than six months. Some room
/// is left, as this is only checked at the start.
const MAX_AGE: Duration = Duration::from_secs(150 * 24 * 60 * 60);
/// Blurred copies kept in memory, about 9 kB each.
const BLURRED_KEPT: usize = 2000;
/// Parallel downloads.
const MAX_IN_FLIGHT: usize = 8;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

type Waiter = Box<dyn FnOnce(Result<Image, NotLoaded>) + Send + 'static>;
/// Whether the image is still needed, asked when its turn comes.
type Wanted = Box<dyn Fn() -> bool + Send + 'static>;

/// A decoded picture on its way to the UI thread. Hundreds are kept, and most
/// have nothing to see through: those do without that part of each pixel.
pub enum Picture {
    Opaque(SharedPixelBuffer<Rgb8Pixel>),
    Clear(SharedPixelBuffer<Rgba8Pixel>),
}

impl Picture {
    fn bytes(&self) -> usize {
        match self {
            Picture::Opaque(p) => p.as_bytes().len(),
            Picture::Clear(p) => p.as_bytes().len(),
        }
    }

    pub fn into_image(self) -> Image {
        match self {
            Picture::Opaque(p) => Image::from_rgb8(p),
            Picture::Clear(p) => Image::from_rgba8(p),
        }
    }
}

/// Why there is no image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotLoaded {
    /// It stopped being wanted before its turn came.
    CalledOff,
    /// The download or the picture was no good; the log says why.
    Failed,
}

thread_local! {
    static MEMORY: RefCell<MemoryCache> = RefCell::new(MemoryCache::new(MEMORY_CACHE_BYTES));
    /// URLs being fetched, with the callbacks waiting for them.
    static IN_FLIGHT: RefCell<HashMap<String, Vec<Waiter>>> = RefCell::new(HashMap::new());
    /// Blurred copies by where their picture is from.
    static BLURRED: RefCell<HashMap<String, Image>> = RefCell::new(HashMap::new());
    /// Who waits for the copies being made.
    static BLURRING: RefCell<HashMap<u64, Box<dyn FnOnce(Image)>>> = RefCell::new(HashMap::new());
}

/// Least-recently-used cache of decoded images, capped by bytes.
struct MemoryCache {
    max_bytes: usize,
    bytes: usize,
    tick: u64,
    /// url -> (image, decoded bytes, last use)
    items: HashMap<String, (Image, usize, u64)>,
    /// last use -> url, oldest first.
    order: BTreeMap<u64, String>,
}

impl MemoryCache {
    fn new(max_bytes: usize) -> Self {
        MemoryCache { max_bytes, bytes: 0, tick: 0, items: HashMap::new(), order: BTreeMap::new() }
    }

    fn get(&mut self, url: &str) -> Option<Image> {
        self.tick += 1;
        let (img, _, used) = self.items.get_mut(url)?;
        self.order.remove(used);
        *used = self.tick;
        self.order.insert(self.tick, url.to_string());
        Some(img.clone())
    }

    fn insert(&mut self, url: String, img: Image, size: usize) {
        self.remove(&url);
        if size > self.max_bytes {
            return;
        }
        while self.bytes + size > self.max_bytes {
            let Some((_, oldest)) = self.order.pop_first() else { break };
            if let Some((_, n, _)) = self.items.remove(&oldest) {
                self.bytes -= n;
            }
        }
        self.tick += 1;
        self.order.insert(self.tick, url.clone());
        self.items.insert(url, (img, size, self.tick));
        self.bytes += size;
    }

    fn remove(&mut self, url: &str) {
        if let Some((_, n, used)) = self.items.remove(url) {
            self.order.remove(&used);
            self.bytes -= n;
        }
    }

    fn clear(&mut self) {
        self.items.clear();
        self.order.clear();
        self.bytes = 0;
    }
}

#[derive(Clone)]
pub struct ImageLoader {
    rt: tokio::runtime::Handle,
    http: Arc<RwLock<reqwest::Client>>,
    dir: PathBuf,
    limit: Arc<Semaphore>,
}

impl ImageLoader {
    pub fn new(rt: tokio::runtime::Handle, dir: PathBuf) -> Self {
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log::warn!("image cache dir {}: {e}", dir.display());
        }
        Self {
            rt,
            http: Arc::new(RwLock::new(Self::http())),
            dir,
            limit: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
        }
    }

    fn http() -> reqwest::Client {
        trust::secure(reqwest::Client::builder(), trust::For::Any)
            .user_agent(concat!("kuragari/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .unwrap_or_default()
    }

    /// Lets go of the connections that are open.
    pub fn connect_anew(&self) {
        *self.http.write().unwrap_or_else(PoisonError::into_inner) = Self::http();
    }

    /// Loads `url` and calls `done` on the UI thread. Call from the UI
    /// thread. Failures are logged and `done` is not called (the UI keeps
    /// its placeholder).
    pub fn load(&self, url: String, done: impl FnOnce(Image) + Send + 'static) {
        self.start(url, Box::new(|| true), Box::new(|img| {
            if let Ok(img) = img {
                done(img);
            }
        }));
    }

    /// Like [`ImageLoader::load`], for a picture that may stop being needed
    /// while it waits its turn: once `wanted` says no it isn't loaded.
    /// `done` is always called.
    pub fn load_while(
        &self,
        url: String,
        wanted: impl Fn() -> bool + Send + 'static,
        done: impl FnOnce(Result<Image, NotLoaded>) + Send + 'static,
    ) {
        self.start(url, Box::new(wanted), Box::new(done));
    }

    fn start(&self, url: String, wanted: Wanted, done: Waiter) {
        if let Some(img) = MEMORY.with(|m| m.borrow_mut().get(&url)) {
            done(Ok(img));
            return;
        }
        // Already loading: wait for that one.
        let started = IN_FLIGHT.with(|f| {
            let mut f = f.borrow_mut();
            match f.get_mut(&url) {
                Some(waiters) => {
                    waiters.push(done);
                    false
                }
                None => {
                    f.insert(url.clone(), vec![done]);
                    true
                }
            }
        });
        if !started {
            return;
        }
        let this = self.clone();
        self.rt.spawn(async move {
            let result = match this.limit.acquire().await {
                Ok(_permit) if wanted() => match this.fetch_decoded(&url).await {
                    Ok(picture) => Ok(Some((picture, true))),
                    Err(e) => this.from_card(&url).await.map(|small| Some((small, false))).ok_or(e),
                },
                Ok(_permit) => Ok(None),
                Err(e) => Err(e.into()),
            };
            if let Err(e) = &result {
                log::debug!("image {}: {e}", without_login(&url));
            }
            let _ = slint::invoke_from_event_loop(move || {
                let waiters = IN_FLIGHT.with(|f| f.borrow_mut().remove(&url)).unwrap_or_default();
                let Ok(picture) = result else {
                    for done in waiters {
                        done(Err(NotLoaded::Failed));
                    }
                    return;
                };
                let Some((picture, asked_for)) = picture else {
                    // Called off by the one who asked first; anyone who joined
                    // since still wants it.
                    let mut waiters = waiters.into_iter();
                    if let Some(first) = waiters.next() {
                        first(Err(NotLoaded::CalledOff));
                    }
                    for done in waiters {
                        this.start(url.clone(), Box::new(|| true), done);
                    }
                    return;
                };
                let size = picture.bytes();
                let img = picture.into_image();
                // Another one only stands in: the next time it is asked for again.
                if asked_for {
                    MEMORY.with(|m| m.borrow_mut().insert(url, img.clone(), size));
                }
                for done in waiters {
                    done(Ok(img.clone()));
                }
            });
        });
    }

    /// Makes sure `url` is in the disk cache and calls `done` with its file
    /// on the UI thread, for the parts of the OS that want a file. Like
    /// [`ImageLoader::load`], a failure is logged and `done` isn't called.
    #[cfg(not(windows))]
    pub fn load_file(&self, url: String, done: impl FnOnce(PathBuf) + Send + 'static) {
        let this = self.clone();
        self.rt.spawn(async move {
            let path = this.dir.join(hex_digest(&url));
            if !path.exists() {
                let result = match this.limit.acquire().await {
                    Ok(_permit) => this.fetch_decoded(&url).await.map(|_| ()),
                    Err(e) => Err(e.into()),
                };
                if let Err(e) = result {
                    log::debug!("image {}: {e}", without_login(&url));
                    return;
                }
                // The cache couldn't be written (logged there).
                if !path.exists() {
                    return;
                }
            }
            let _ = slint::invoke_from_event_loop(move || done(path));
        });
    }

    /// The poster `url` in the size a card had it, if that was saved.
    async fn from_card(&self, url: &str) -> Option<Picture> {
        let path = self.dir.join(hex_digest(&as_on_card(url)?));
        decode_blocking(tokio::fs::read(path).await.ok()?).await.ok()
    }

    async fn fetch_decoded(&self, url: &str) -> anyhow::Result<Picture> {
        let path = self.dir.join(hex_digest(url));
        if let Ok(bytes) = tokio::fs::read(&path).await {
            match decode_blocking(bytes).await {
                Ok(b) => return Ok(b),
                // A damaged cache file: drop it and download again.
                Err(e) => {
                    log::debug!("cached image {} unreadable ({e}), refetching", path.display());
                    let _ = tokio::fs::remove_file(&path).await;
                }
            }
        }
        let http = self.http.read().unwrap_or_else(PoisonError::into_inner).clone();
        let resp = http.get(url).send().await?;
        if !resp.status().is_success() {
            anyhow::bail!("HTTP {}", resp.status());
        }
        let bytes = resp.bytes().await?.to_vec();
        let decoded = decode_blocking(bytes.clone()).await?;
        // Write to a temporary name, then rename, so a crash never leaves a
        // half-written file under the real name.
        // The name is unique per fetch, so two fetches never share one.
        static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("tmp{}-{seq}", std::process::id()));
        if tokio::fs::write(&tmp, &bytes).await.is_ok()
            && let Err(e) = tokio::fs::rename(&tmp, &path).await {
                log::debug!("image cache write {}: {e}", path.display());
                let _ = tokio::fs::remove_file(&tmp).await;
            }
        Ok(decoded)
    }

    /// Forgets every cached image, in memory and on disk. Call from the UI
    /// thread. Images already on screen stay until their page reloads.
    pub fn clear(&self) {
        MEMORY.with(|m| m.borrow_mut().clear());
        BLURRED.with_borrow_mut(HashMap::clear);
        self.prune_disk(0);
    }

    /// Deletes cached image files older than `MAX_AGE`, and beyond `max_bytes`
    /// the oldest ones.
    pub fn prune_disk(&self, max_bytes: u64) {
        let dir = self.dir.clone();
        self.rt.spawn_blocking(move || prune(&dir, max_bytes, SystemTime::now()));
    }
}

fn prune(dir: &Path, max_bytes: u64, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<_> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            Some((meta.modified().ok()?, meta.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort_by_key(|f| f.0);
    for (modified, len, path) in files {
        // A time in the future, from a clock that was wrong, counts as new.
        let too_old = now.duration_since(modified).is_ok_and(|age| age > MAX_AGE);
        if total <= max_bytes && !too_old {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

/// Reads and decodes a picture saved with a download, on a thread that may wait.
pub fn read_saved(path: &Path) -> Option<Picture> {
    std::fs::read(path).map_err(Into::into).and_then(|b| decode(&b)).inspect_err(|e| log::debug!("saved picture: {e:#}")).ok()
}

/// Reads and decodes a picture saved with a download off the UI thread, and
/// hands it over there. `done` isn't called when that fails.
pub fn load_saved(rt: &tokio::runtime::Handle, path: PathBuf, done: impl FnOnce(Image) + Send + 'static) {
    rt.spawn_blocking(move || {
        if let Some(picture) = read_saved(&path) {
            let _ = slint::invoke_from_event_loop(move || done(picture.into_image()));
        }
    });
}

pub(crate) async fn decode_blocking(bytes: Vec<u8>) -> anyhow::Result<Picture> {
    tokio::task::spawn_blocking(move || decode(&bytes)).await?
}

fn decode(bytes: &[u8]) -> anyhow::Result<Picture> {
    let img = image::load_from_memory(bytes)?;
    let (w, h) = (img.width(), img.height());
    Ok(if img.color().has_alpha() {
        Picture::Clear(SharedPixelBuffer::clone_from_slice(img.into_rgba8().as_raw(), w, h))
    } else {
        Picture::Opaque(SharedPixelBuffer::clone_from_slice(img.into_rgb8().as_raw(), w, h))
    })
}

fn hex_digest(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A heavily blurred copy of an episode's still, for "Hide spoilers": the
/// colours and light stay, faces and places don't. Tiny (the GPU's scaling
/// smooths it back up), so it costs next to nothing to make and keep.
/// Empty when the picture can't be read.
pub fn blurred(img: &Image) -> Image {
    pixels_of(img).and_then(blur).map(Image::from_rgba8).unwrap_or_default()
}

/// [`blurred`] off the UI thread, for many at once. The copy is kept by `from`, where
/// the picture is from: `done` gets one that was made before right away. Call from the
/// UI thread.
pub fn blurred_later(rt: &tokio::runtime::Handle, from: &str, img: &Image, done: impl FnOnce(Image) + 'static) {
    if let Some(copy) = BLURRED.with_borrow(|b| b.get(from).cloned()) {
        return done(copy);
    }
    let Some(pixels) = pixels_of(img) else { return done(Image::default()) };
    static TICKET: AtomicU64 = AtomicU64::new(0);
    let ticket = TICKET.fetch_add(1, Ordering::Relaxed);
    BLURRING.with_borrow_mut(|b| b.insert(ticket, Box::new(done)));
    let from = from.to_owned();
    rt.spawn_blocking(move || {
        let copy = blur(pixels);
        let _ = slint::invoke_from_event_loop(move || {
            let copy = copy.map(Image::from_rgba8).unwrap_or_default();
            BLURRED.with_borrow_mut(|b| {
                if b.len() >= BLURRED_KEPT {
                    b.clear();
                }
                b.insert(from, copy.clone());
            });
            if let Some(done) = BLURRING.with_borrow_mut(|b| b.remove(&ticket)) {
                done(copy);
            }
        });
    });
}

/// The pixels as they are kept, without copying them.
fn pixels_of(img: &Image) -> Option<Picture> {
    img.to_rgb8().map(Picture::Opaque).or_else(|| img.to_rgba8().map(Picture::Clear))
}

fn blur(pixels: Picture) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    tiny(pixels, 3.5).as_ref().map(to_pixels)
}

/// The colours of `img`, blurred further and dimmed, for the part of a
/// banner its picture doesn't reach on a wide screen (`BannerArt` in
/// ui/banner-art.slint): mirrored, to stand left of it, and the right way round but
/// fading out from the left, to lie on it. Empty when it can't be read.
pub fn wash(img: &Image) -> (Image, Image) {
    /// How much of the light stays: at the window's left edge, where the
    /// picture begins, and where the colours are gone. It rises evenly, so
    /// there is no step in brightness on the way into the picture.
    const LIGHT: [f32; 3] = [0.45, 0.7, 1.0];
    /// Where on the picture the colours are gone.
    const GONE: f32 = 0.65;
    let Some(small) = pixels_of(img).and_then(|p| tiny(p, 0.0)) else { return Default::default() };
    // In fractions, or whole steps of so little colour would show as stripes.
    let small = image::DynamicImage::ImageRgba8(small).into_rgba32f();
    let small = image::imageops::blur(&small, 9.0);
    let (w, h) = (small.width() * 4, small.height() * 4);
    let mut edge = image::imageops::resize(&small, w, h, image::imageops::FilterType::CatmullRom);
    let mut left = image::imageops::flip_horizontal(&edge);
    let along = |x: u32| x as f32 / (w - 1) as f32;
    let dim = |p: &mut image::Rgba<f32>, light: f32| p.0[..3].iter_mut().for_each(|c| *c *= light);
    for (x, _, p) in left.enumerate_pixels_mut() {
        dim(p, LIGHT[0] + (LIGHT[1] - LIGHT[0]) * along(x));
        p.0[3] = 1.0;
    }
    for (x, _, p) in edge.enumerate_pixels_mut() {
        let t = (along(x) / GONE).min(1.0);
        dim(p, LIGHT[1] + (LIGHT[2] - LIGHT[1]) * t);
        // Slow at both ends.
        p.0[3] = 1.0 - t * t * t * (t * (6.0 * t - 15.0) + 10.0);
    }
    let done = |img| Image::from_rgba8(to_pixels(&image::DynamicImage::ImageRgba32F(img).into_rgba8()));
    (done(left), done(edge))
}

/// A copy 64 px wide, blurred by `sigma` if that isn't 0.
fn tiny(pixels: Picture, sigma: f32) -> Option<image::RgbaImage> {
    const WIDTH: u32 = 64;
    let (w, h) = match &pixels {
        Picture::Opaque(p) => (p.width(), p.height()),
        Picture::Clear(p) => (p.width(), p.height()),
    };
    if w == 0 || h == 0 {
        return None;
    }
    // Four pixels for each that is left are plenty, and all of a large one
    // would take half a frame. This runs while a page moves in.
    let step = (w / (4 * WIDTH)).max(1);
    let at = |x: u32, y: u32| (y * step * w + x * step) as usize;
    let few = image::RgbaImage::from_fn(w.div_ceil(step), h.div_ceil(step), |x, y| match &pixels {
        Picture::Opaque(p) => {
            let p = p.as_slice()[at(x, y)];
            image::Rgba([p.r, p.g, p.b, 255])
        }
        Picture::Clear(p) => {
            let p = p.as_slice()[at(x, y)];
            image::Rgba([p.r, p.g, p.b, p.a])
        }
    });
    let height = (WIDTH as f32 * h as f32 / w as f32).round().clamp(1.0, 4.0 * WIDTH as f32) as u32;
    let small = image::imageops::thumbnail(&few, WIDTH, height);
    Some(if sigma > 0.0 { image::imageops::blur(&small, sigma) } else { small })
}

fn to_pixels(img: &image::RgbaImage) -> SharedPixelBuffer<Rgba8Pixel> {
    SharedPixelBuffer::clone_from_slice(img.as_raw(), img.width(), img.height())
}

/// Accent colour taken from artwork, like a music app tinting itself to the
/// album cover: the most common saturated hue, at a fixed light tone so it
/// reads on the dark UI. `None` when the image is mostly grey.
pub fn tint_of(img: &Image) -> Option<slint::Color> {
    let buf = img.to_rgba8()?;
    let (r, g, b) = dominant_tint(buf.as_bytes(), buf.width() as usize, buf.height() as usize)?;
    Some(slint::Color::from_rgb_u8(r, g, b))
}

/// `rgba`: tightly packed RGBA8 pixels.
pub fn dominant_tint(rgba: &[u8], width: usize, height: usize) -> Option<(u8, u8, u8)> {
    const BINS: usize = 36;
    let total = width * height;
    if total == 0 || rgba.len() < total * 4 {
        return None;
    }
    // About 6000 samples whatever the size.
    let step = (total / 6000).max(1);
    let mut weight = [0f32; BINS];
    let mut sat_sum = [0f32; BINS];
    let (mut sin, mut cos) = ([0f32; BINS], [0f32; BINS]);
    let (mut samples, mut colourful) = (0usize, 0usize);

    let mut i = 0;
    while i < total {
        let p = &rgba[i * 4..i * 4 + 4];
        i += step;
        samples += 1;
        if p[3] < 128 {
            continue;
        }
        let (h, s, l) = to_hsl(p[0], p[1], p[2]);
        if s < 0.22 || !(0.12..=0.88).contains(&l) {
            continue;
        }
        colourful += 1;
        let bin = ((h / 360.0) * BINS as f32) as usize % BINS;
        // Favour vivid, mid-tone pixels.
        let w = s * (1.0 - (l - 0.5).abs() * 1.4);
        weight[bin] += w;
        sat_sum[bin] += s * w;
        let rad = h.to_radians();
        sin[bin] += rad.sin() * w;
        cos[bin] += rad.cos() * w;
    }
    if samples == 0 || colourful * 100 < samples * 4 {
        return None;
    }
    // Pick the strongest bin, smoothing with its neighbours.
    let score = |b: usize| weight[(b + BINS - 1) % BINS] * 0.5 + weight[b] + weight[(b + 1) % BINS] * 0.5;
    let best = (0..BINS).max_by(|&a, &b| score(a).total_cmp(&score(b)))?;
    if weight[best] <= 0.0 {
        return None;
    }
    let hue = sin[best].atan2(cos[best]).to_degrees().rem_euclid(360.0);
    let sat = (sat_sum[best] / weight[best]).clamp(0.35, 0.7);
    Some(from_hsl(hue, sat, 0.72))
}

fn to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-5 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let u = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (u(r), u(g), u(b))
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    fn img() -> Image {
        Image::default()
    }

    #[test]
    fn only_a_picture_to_see_through_keeps_that_part() {
        let png = |img: image::DynamicImage| {
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
            decode(&out.into_inner()).unwrap()
        };
        let opaque = png(image::DynamicImage::new_rgb8(4, 2));
        assert!(matches!(opaque, Picture::Opaque(_)));
        assert_eq!(opaque.bytes(), 4 * 2 * 3);
        assert!(matches!(png(image::DynamicImage::new_luma8(4, 2)), Picture::Opaque(_)), "grey ones too");
        let clear = png(image::DynamicImage::new_rgba8(4, 2));
        assert!(matches!(clear, Picture::Clear(_)));
        assert_eq!(clear.bytes(), 4 * 2 * 4);
    }

    #[test]
    fn evicts_least_recently_used_by_bytes() {
        let mut c = MemoryCache::new(100);
        c.insert("a".into(), img(), 40);
        c.insert("b".into(), img(), 40);
        // Using "a" makes "b" the oldest.
        assert!(c.get("a").is_some());
        c.insert("c".into(), img(), 40);
        assert!(c.get("b").is_none());
        assert!(c.get("a").is_some());
        assert!(c.get("c").is_some());
        assert_eq!(c.bytes, 80);
        // Too big to keep at all, and nothing else is dropped for it.
        c.insert("huge".into(), img(), 500);
        assert!(c.get("huge").is_none());
        assert_eq!(c.bytes, 80);
        // Replacing an entry doesn't count it twice.
        c.insert("a".into(), img(), 10);
        assert_eq!(c.bytes, 50);
        c.clear();
        assert_eq!(c.bytes, 0);
        assert!(c.get("c").is_none());
    }

    #[test]
    fn prunes_old_files_and_then_the_oldest_beyond_the_limit() {
        let dir = std::env::temp_dir().join(format!("kuragari-images-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let day = Duration::from_secs(24 * 60 * 60);
        let now = SystemTime::now();
        let save = |name: &str, modified: SystemTime| {
            let file = std::fs::File::create(dir.join(name)).unwrap();
            file.set_len(10).unwrap();
            file.set_modified(modified).unwrap();
        };
        let left = || {
            let mut names: Vec<_> = std::fs::read_dir(&dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        save("a too old", now - day * 151);
        save("b older", now - day * 149);
        save("c new", now);
        save("d ahead", now + day * 400);
        prune(&dir, 1000, now);
        assert_eq!(left(), ["b older", "c new", "d ahead"]);
        prune(&dir, 20, now);
        assert_eq!(left(), ["c new", "d ahead"]);
        prune(&dir, 0, now);
        assert!(left().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod tint_tests {
    use super::*;

    fn solid(r: u8, g: u8, b: u8) -> Vec<u8> {
        [r, g, b, 255].repeat(64 * 64)
    }

    #[test]
    fn grey_art_has_no_tint() {
        assert_eq!(dominant_tint(&solid(90, 90, 90), 64, 64), None);
    }

    #[test]
    fn teal_art_gives_a_light_teal() {
        let (r, g, b) = dominant_tint(&solid(20, 110, 130), 64, 64).unwrap();
        assert!(g > r && b > r, "{r} {g} {b}");
        let (_, _, l) = to_hsl(r, g, b);
        assert!((l - 0.72).abs() < 0.02);
    }

    #[test]
    fn mostly_dark_art_with_a_red_area_picks_red() {
        let mut px = solid(8, 8, 8);
        for p in px.chunks_mut(4).take(64 * 20) {
            p.copy_from_slice(&[200, 40, 50, 255]);
        }
        let (r, g, b) = dominant_tint(&px, 64, 64).unwrap();
        assert!(r > g && r > b, "{r} {g} {b}");
    }
}

#[cfg(test)]
mod blur_tests {
    use super::*;

    #[test]
    fn hides_detail_and_keeps_the_light() {
        // Black on the left, white on the right, with a sharp edge between.
        let (w, h) = (400u32, 225u32);
        let px: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
        let out = blurred(&Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&px, w, h)));
        let buf = out.to_rgba8().unwrap();
        assert_eq!((buf.width(), buf.height()), (64, 36));
        let row = &buf.as_slice()[18 * 64..19 * 64];
        assert!(row[2].r < 10 && row[61].r > 245, "the sides keep their light");
        assert!(row[31].r > 80 && row[32].r < 175, "the edge is gone");
        assert!(row.iter().all(|p| p.a == 255));
    }

    #[test]
    fn the_wash_meets_the_picture_and_fades_out_on_it() {
        // Red on the left, blue on the right.
        let (w, h) = (400u32, 225u32);
        let px: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [250, 0, 0, 255] } else { [0, 0, 250, 255] }).collect();
        let (left, edge) = wash(&Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&px, w, h)));
        let (left, edge) = (left.to_rgba8().unwrap(), edge.to_rgba8().unwrap());
        assert_eq!((left.width(), left.height(), edge.width(), edge.height()), (256, 144, 256, 144));
        let (last, first) = (left.as_slice()[72 * 256 + 255], edge.as_slice()[72 * 256]);
        assert!(last.r > 100 && last.b < 20, "mirrored: its right end has the picture's left colour");
        assert!(last.r.abs_diff(first.r) < 4 && first.a == 255, "no line where the two meet");
        assert!(left.as_slice().iter().all(|p| p.a == 255 && p.r.max(p.b) <= 176), "all there, and dimmed");
        let row = &edge.as_slice()[72 * 256..73 * 256];
        assert!(row.windows(2).all(|p| p[0].a >= p[1].a) && row[167..].iter().all(|p| p.a == 0), "clear by 65 %");
    }

    #[test]
    fn a_picture_without_transparency_blurs_the_same() {
        let (w, h) = (320u32, 180u32);
        let clear: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w) as u8, (i % 7) as u8 * 30, 255]).collect();
        let opaque: Vec<u8> = clear.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let a = blurred(&Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&clear, w, h)));
        let b = blurred(&Image::from_rgb8(SharedPixelBuffer::clone_from_slice(&opaque, w, h)));
        assert_eq!(a.to_rgba8().unwrap().as_bytes(), b.to_rgba8().unwrap().as_bytes());
    }

    #[test]
    fn nothing_to_blur_is_empty() {
        assert_eq!(blurred(&Image::default()).size().width, 0);
        assert_eq!(wash(&Image::default()).0.size().width, 0);
    }
}
