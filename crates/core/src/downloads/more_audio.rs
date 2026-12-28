//! The other languages of a smaller download. A conversion has one audio
//! track, so each further preferred language is a conversion of its own: a
//! file next to the video, which the player adds to it. They come after the
//! video, a few at a time, and it plays without them.

use super::*;
use crate::tracks;

/// How long after a failed attempt the next one starts.
const AGAIN: Duration = Duration::from_secs(5 * 60);
/// The same when the disk was full or away.
const AGAIN_ON_DISK: Duration = Duration::from_secs(60 * 60);
/// Attempts the server turns down or cuts short before it goes without.
const TRIES: u32 = 4;
/// Between the parts of a key: no id of Jellyfin has it.
const SEP: char = '#';

/// A further language of a download.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MoreAudio {
    /// The server's number for the track.
    pub index: i32,
    /// The size of its file, 0 until that is there.
    pub bytes: u64,
    /// How often it failed for a reason other than the connection.
    pub tries: u32,
}

impl MoreAudio {
    fn is_missing(&self) -> bool {
        self.bytes == 0 && self.tries < TRIES
    }
}

/// An audio file to get, from [`Downloads::next_audio`]. Needs
/// [`Client::auth_header`], like a [`Fetch`].
#[derive(Debug, Clone, PartialEq)]
pub struct AudioJob {
    /// Names it among all transfers; see [`is_audio`].
    pub key: String,
    pub url: String,
    pub part: PathBuf,
    /// Bytes to expect.
    pub estimate: Option<u64>,
    file: PathBuf,
    expected_secs: Option<f64>,
}

/// How getting an audio file ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioEnd {
    /// It is at its `part`.
    Arrived,
    /// The connection, or somebody stopped it: that is no fault of the file.
    Lost,
    /// The disk is full or away: no fault of the file either.
    NotSaved,
    Failed,
}

impl From<&jellyfin::Error> for AudioEnd {
    fn from(e: &jellyfin::Error) -> Self {
        // 500 is also what Jellyfin says when it can't convert a track.
        let broke = matches!(e, jellyfin::Error::Status { status: 500, .. });
        let passes = e.is_transient() && !broke || matches!(e, jellyfin::Error::Unauthorized | jellyfin::Error::NotSignedIn);
        if passes { AudioEnd::Lost } else { AudioEnd::Failed }
    }
}

/// Whether `key` is an [`AudioJob`]'s, not a download's id.
pub fn is_audio(key: &str) -> bool {
    key.contains(SEP)
}

fn audio_file(video: &Path, index: i32) -> PathBuf {
    with_ext(&base_of(video), &format!("a{index}.mka"))
}

/// What the files of `e`'s other languages are or will be called.
pub(super) fn audio_paths(e: &Entry) -> Vec<PathBuf> {
    if e.file.is_empty() {
        return Vec::new();
    }
    let files = e.more_audio.iter().map(|a| audio_file(Path::new(&e.file), a.index));
    files.flat_map(|f| [part_of(&f), f]).collect()
}

/// The list for a download that is to have `indexes`: files of the same video
/// that are there stay.
pub(super) fn with_files(e: &Entry, indexes: &[i32]) -> Vec<MoreAudio> {
    let there = |i: i32| e.more_audio.iter().find(|a| a.index == i && a.bytes > 0 && audio_file(Path::new(&e.file), i).is_file());
    indexes.iter().map(|&index| there(index).cloned().unwrap_or(MoreAudio { index, ..Default::default() })).collect()
}

impl Entry {
    /// What a finished download takes on the disk.
    pub fn size(&self) -> u64 {
        self.total.unwrap_or(self.bytes) + self.audio_bytes()
    }

    fn audio_bytes(&self) -> u64 {
        self.more_audio.iter().map(|a| a.bytes).sum()
    }

    /// The other languages that are there, for the player.
    pub(super) fn audio_files(&self) -> Vec<ExternalAudio> {
        let streams = self.media_source.iter().flat_map(|s| &s.media_streams);
        let of = |index| streams.clone().find(|s| s.index == index);
        self.more_audio
            .iter()
            .filter(|a| a.bytes > 0)
            .map(|a| (a.index, audio_file(Path::new(&self.file), a.index)))
            .filter(|(_, file)| file.is_file())
            .map(|(index, file)| ExternalAudio {
                index,
                url: file.display().to_string(),
                language: of(index).and_then(|s| s.language.clone()),
                title: of(index).and_then(|s| s.title.clone()).unwrap_or_default(),
            })
            .collect()
    }

    /// The audio file `index`, without its address. `None`: it isn't missing,
    /// or the server has another file now, whose sound wouldn't fit.
    fn audio_job(&self, index: i32) -> Option<AudioJob> {
        if self.state != State::Done || self.removed || self.newer.is_some() || !self.more_audio.iter().any(|a| a.index == index && a.is_missing()) {
            return None;
        }
        let source = self.media_source.as_ref()?;
        let expected_secs = expected_secs(false, source);
        let file = audio_file(Path::new(&self.file), index);
        Some(AudioJob {
            // With the source, as the title can have another file by the time
            // this arrives.
            key: format!("{}{SEP}{index}{SEP}{}", self.id, source.id),
            url: String::new(),
            part: part_of(&file),
            estimate: expected_secs.map(|s| (s * jellyfin::MORE_AUDIO_BITRATE as f64 / 8.0) as u64),
            file,
            expected_secs,
        })
    }
}

/// Where a file is that [`Downloads::next_audio`] gave out.
#[derive(Debug, Clone, Copy)]
pub(super) enum Getting {
    /// On its way, with the bytes it will take.
    Now(u64),
    /// It failed: not before this.
    Again(Instant),
}

impl Getting {
    fn coming(&self) -> Option<u64> {
        match self {
            Getting::Now(bytes) => Some(*bytes),
            Getting::Again(_) => None,
        }
    }
}

impl Downloads {
    /// Space that is taken beside the list's own: what waits out its Undo, and
    /// the audio files on their way.
    pub(super) fn set_aside(&self) -> u64 {
        let audio: u64 = self.audio.lock().map_or(0, |g| g.values().filter_map(Getting::coming).sum());
        self.trash_bytes() + audio
    }

    /// The audio files to get now. Videos come first: these only take the
    /// slots that are left. `may`: whether the app may start them for this
    /// download.
    pub fn next_audio(&self, client: &Client, limits: &Limits, may: impl Fn(&Entry) -> bool) -> Vec<AudioJob> {
        let running = self.running.lock().map_or(usize::MAX, |r| r.len());
        let room = self.room(limits).map(|r| r.most);
        self.with_entries(|es| {
            let mut used = self.set_aside() + es.iter().filter(|e| !e.removed).map(Entry::committed).sum::<u64>();
            let Ok(mut going) = self.audio.lock() else { return Vec::new() };
            let now = Instant::now();
            going.retain(|_, g| !matches!(g, Getting::Again(at) if *at <= now));
            let mut free = limits.at_once.saturating_sub(running.saturating_add(going.values().filter_map(Getting::coming).count()));
            let mut jobs = Vec::new();
            for e in es.iter().filter(|e| !e.more_audio.is_empty() && may(e)) {
                for index in e.more_audio.iter().map(|a| a.index) {
                    let Some(mut job) = e.audio_job(index) else { continue };
                    let size = job.estimate.unwrap_or(0);
                    if free == 0 || going.contains_key(&job.key) || room.is_some_and(|most| used + size > most) {
                        continue;
                    }
                    let source = e.source_id().unwrap_or_default();
                    let Ok(url) = client.more_audio_url(&e.id, source, index) else { continue };
                    job.url = url;
                    going.insert(job.key.clone(), Getting::Now(size));
                    (free, used) = (free - 1, used + size);
                    jobs.push(job);
                }
            }
            jobs
        })
        .unwrap_or_default()
    }

    /// The missing audio file `key`, without its address. `None`: nobody wants
    /// it any more.
    fn wanted_audio(&self, key: &str) -> Option<AudioJob> {
        let mut parts = key.splitn(3, SEP);
        let (id, index) = (parts.next()?, parts.next()?.parse().ok()?);
        self.with_entry(id, |e| e.audio_job(index)).flatten().filter(|job| job.key == key)
    }

    pub fn wants_audio(&self, key: &str) -> bool {
        self.wanted_audio(key).is_some()
    }

    /// A transfer that went on without the app, or ended without it: nobody
    /// starts it a second time. False if nobody wants it.
    pub fn adopt_audio(&self, key: &str) -> bool {
        let Some(job) = self.wanted_audio(key) else { return false };
        if let Ok(mut going) = self.audio.lock() {
            going.insert(job.key, Getting::Now(job.estimate.unwrap_or(0)));
        }
        true
    }

    /// Those on their way that `keep` says no to, or nobody wants any more.
    /// The app stops them, and still says how they ended.
    pub fn audio_to_stop(&self, keep: bool) -> Vec<String> {
        let going: Vec<String> = self
            .audio
            .lock()
            .map(|g| g.iter().filter(|(_, g)| g.coming().is_some()).map(|(key, _)| key.clone()).collect())
            .unwrap_or_default();
        going.into_iter().filter(|key| !keep || !self.wants_audio(key)).collect()
    }

    /// Gets the audio file into its part file. `go_on`: asked all the time,
    /// as it stops when the app may not download any more.
    pub async fn fetch_audio(&self, client: &Client, job: &AudioJob, go_on: impl Fn() -> bool) -> AudioEnd {
        let get = async {
            let disk = |e: std::io::Error| {
                log::warn!("couldn't write the audio of {}: {e}", job.key);
                AudioEnd::NotSaved
            };
            let mut out = tokio::fs::File::create(&job.part).await.map_err(disk)?;
            let mut stream = self.answer(job, &go_on, client.open_download(&job.url, 0)).await?;
            while let Some(chunk) = self.answer(job, &go_on, stream.next_chunk()).await? {
                out.write_all(&chunk).await.map_err(disk)?;
            }
            out.flush().await.map_err(disk)?;
            out.sync_all().await.map_err(disk)
        };
        match get.await {
            Ok(()) => AudioEnd::Arrived,
            Err(end) => end,
        }
    }

    /// Waits for the server, but not for ever, and not once the file isn't
    /// wanted any more.
    async fn answer<T>(
        &self,
        job: &AudioJob,
        go_on: impl Fn() -> bool,
        asked: impl Future<Output = jellyfin::Result<T>>,
    ) -> Result<T, AudioEnd> {
        let unwanted = async {
            while go_on() && self.wants_audio(&job.key) {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        };
        tokio::select! {
            biased;
            _ = unwanted => Err(AudioEnd::Lost),
            got = tokio::time::timeout(STALL_TIMEOUT, asked) => got.map_err(|_| AudioEnd::Lost)?.map_err(|e| {
                log::info!("the audio {}: {e}", job.key);
                AudioEnd::from(&e)
            }),
        }
    }

    /// The transfer `key` is over: gives its file the real name, or has it
    /// tried again later. `part`: where it was to arrive. Whether the list
    /// changed.
    pub async fn audio_ended(&self, key: &str, part: Option<&Path>, mut end: AudioEnd) -> bool {
        let job = self.wanted_audio(key);
        if end == AudioEnd::Arrived
            && let Some(job) = &job
        {
            let len = tokio::fs::metadata(&job.part).await.map_or(0, |m| m.len());
            // Nothing plays without this file, so unlike a video it has to be
            // readable.
            let whole = match job.expected_secs {
                Some(expected) => mkv_played_secs(&job.part).await.is_some_and(|got| !transcode_cut_short(got, expected)),
                None => true,
            };
            if len > 0 && whole && tokio::fs::rename(&job.part, &job.file).await.is_ok() && self.change_audio(key, |a| a.bytes = len) {
                self.audio_done(key, None);
                return true;
            }
            log::info!("the audio {key} came incomplete");
            end = AudioEnd::Failed;
        }
        let part = job.as_ref().map(|j| j.part.as_path()).or(part);
        if let Some(part) = part {
            let _ = tokio::fs::remove_file(part).await;
        }
        let still = self.wants_audio(key);
        if !still {
            // Deleted meanwhile, when its folder still held this.
            for file in job.iter().map(|j| &j.file) {
                let _ = tokio::fs::remove_file(file).await;
            }
            if let Some(part) = part {
                self.with_entries(|es| remove_empty_dirs(part, &InUse::of(es, &HashSet::new())));
            }
        }
        let again = Instant::now() + if end == AudioEnd::NotSaved { AGAIN_ON_DISK } else { AGAIN };
        self.audio_done(key, still.then_some(again));
        still && end == AudioEnd::Failed && self.change_audio(key, |a| a.tries += 1)
    }

    /// Changes the missing file `key` in the list. False if nobody wants it.
    fn change_audio(&self, key: &str, change: impl Fn(&mut MoreAudio)) -> bool {
        self.with_entries(|es| {
            es.iter_mut().any(|e| {
                let index = e.more_audio.iter().map(|a| a.index).find(|&i| e.audio_job(i).is_some_and(|job| job.key == key));
                let found = e.more_audio.iter_mut().find(|a| Some(a.index) == index);
                found.map(&change).is_some()
            })
        })
        .unwrap_or(false)
    }

    fn audio_done(&self, key: &str, again: Option<Instant>) {
        if let Ok(mut going) = self.audio.lock() {
            match again {
                Some(at) => going.insert(key.to_owned(), Getting::Again(at)),
                None => going.remove(key),
            };
        }
    }
}

/// The tracks a conversion of `source` leaves out and `langs` asks for.
pub(super) fn left_out(source: &MediaSource, langs: &str) -> Vec<i32> {
    let audio: Vec<_> = source.media_streams.iter().filter(|s| s.kind == jellyfin::StreamKind::Audio).collect();
    tracks::more_audio(&audio, source.default_audio_stream_index, langs)
}
