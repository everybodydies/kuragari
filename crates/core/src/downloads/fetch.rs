//! One download from start to end: what to fetch, the transfer, and what a
//! failure means for the entry.

use super::*;

/// A download with no data for this long is restarted.
pub(super) const STALL_TIMEOUT: Duration = Duration::from_secs(60);

/// How often a running download saves its byte count.
const SAVE_EVERY: Duration = Duration::from_secs(5);

/// How often the Downloads screen shows new byte counts.
const UI_EVERY: Duration = Duration::from_millis(500);

/// Why a download fails when waiting for free space doesn't help.
pub(super) const NO_SPACE_LEFT: &str = "There's no space left on the disk";

/// Network errors in a row before a download goes back to the queue.
const RETRIES: u32 = 4;

/// How long the server may take to pull a subtitle out of a video: it reads
/// the whole file for it.
const EMBEDDED_SUB_TIMEOUT: Duration = Duration::from_secs(10 * 60);

const THUMB_W: u32 = 640;

/// The app a download runs in.
pub trait Host: Send + Sync {
    fn downloads(&self) -> &Downloads;

    fn limits(&self) -> Limits;

    /// The folder downloads go to.
    fn root(&self) -> PathBuf;

    /// Free bytes on the disk of [`root`](Host::root), if that can be told.
    fn free_space(&self) -> impl Future<Output = Option<u64>> + Send;

    /// Whether subtitle files next to the video come along.
    fn subtitles(&self) -> bool;

    /// `item` as the version to download, first in its `media_sources`.
    /// `begun`: the media source id of the one it already has a part of.
    fn settle(&self, client: &Client, item: Item, begun: Option<&str>) -> impl Future<Output = Item> + Send;

    /// Keeps what else the app shows about it without the server.
    fn keep_about(&self, client: &Client, item: &Item) -> impl Future<Output = ()> + Send;

    /// The audio track (stream index) that would play: a conversion keeps one.
    fn audio(&self, item: &Item, source: &MediaSource) -> Option<i32>;

    /// The preferred audio languages for `item`, as in
    /// [`tracks::choose_audio`](crate::tracks::choose_audio): a conversion gets
    /// those it left out as files.
    fn audio_languages(&self, item: &Item) -> String;

    /// The size of a download is known and room is counted: its show's
    /// next ones waited for that and may start.
    fn measured(&self);

    /// What the list says about a download changed: save and show it.
    fn changed(&self);

    /// More of `id` has arrived. Called about twice a second.
    fn progressed(&self, id: &str);

    /// Save the list soon.
    fn save(&self);
}

/// A video to get: from [`prepare`], for [`fetch`] or the app's own transfer.
///
/// `url` has no token: the request needs [`Client::auth_header`] as its
/// `Authorization`.
pub struct Fetch {
    pub url: String,
    /// Where it arrives.
    pub part: PathBuf,
    /// Its name once it is whole; see [`complete`].
    pub file: PathBuf,
    /// The original file, which the server sends from any byte on. A
    /// conversion always starts again.
    pub resumable: bool,
    /// Bytes to expect, for the progress bar.
    pub estimate: Option<u64>,
    /// How long a conversion has to be.
    pub expected_secs: Option<f64>,
}

impl Fetch {
    /// The one [`prepare`] made for `e` before, without its address. `None`: it
    /// didn't get that far.
    pub(super) fn of(e: &Entry) -> Option<Self> {
        let source = e.media_source.as_ref()?;
        let resumable = e.quality == 0;
        Some(Self {
            url: String::new(),
            part: part_of(Path::new(&e.file)),
            file: PathBuf::from(&e.file),
            resumable,
            estimate: e.total,
            expected_secs: expected_secs(resumable, source),
        })
    }

    /// Whether the part file ends well before the video should: (seconds there
    /// are, seconds there should be). A conversion comes without a length to
    /// check, so the end of the file tells how much of the video arrived. A
    /// clean end well short of the runtime is one the server cut off.
    pub async fn cut_short(&self) -> Option<(f64, f64)> {
        let expected = self.expected_secs?;
        match mkv_played_secs(&self.part).await {
            Some(got) => transcode_cut_short(got, expected).then_some((got, expected)),
            None => {
                log::info!("{}: couldn't read the transcode's length; keeping it", self.part.display());
                None
            }
        }
    }
}

#[derive(Debug)]
pub enum RunError {
    Cancelled,
    /// It doesn't fit under the space limit or on the disk: back to the queue.
    NoSpace,
    /// The disk is full: back to the queue, until there is room.
    DiskFull,
    /// The server or the connection to it: worth trying again later.
    BrokeOff(String),
    Failed(String),
}

impl RunError {
    /// A conversion the server keeps ending early, at `got` seconds of
    /// `expected` ([`Fetch::cut_short`]).
    pub fn cut_short(got: f64, expected: f64) -> Self {
        let mins = |s: f64| (s / 60.0).round() as u64;
        RunError::Failed(format!("The server stopped transcoding at {} of {} min", mins(got), mins(expected)))
    }
}

impl From<jellyfin::Error> for RunError {
    fn from(e: jellyfin::Error) -> Self {
        let again = e.is_transient() || matches!(e, jellyfin::Error::Unauthorized | jellyfin::Error::NotSignedIn);
        if again { RunError::BrokeOff(describe(&e)) } else { RunError::Failed(describe(&e)) }
    }
}

impl From<std::io::Error> for RunError {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::StorageFull => RunError::DiskFull,
            // How much of a quota is left isn't known, so nothing can wait for it.
            std::io::ErrorKind::QuotaExceeded => RunError::Failed(NO_SPACE_LEFT.into()),
            _ => RunError::Failed(format!("Couldn't write the file: {e}")),
        }
    }
}

/// A network request that gives up as soon as the download is cancelled.
/// Only for requests that write no files: dropping them is safe.
async fn or_cancel<T, E: Into<RunError>>(flag: &RunFlag, fut: impl Future<Output = Result<T, E>>) -> Result<T, RunError> {
    tokio::select! {
        biased;
        _ = flag.wait() => Err(RunError::Cancelled),
        r = fut => r.map_err(Into::into),
    }
}

/// The pause before the next of several tries in a row, unless the download is
/// cancelled meanwhile.
async fn pause_before_retry(flag: &RunFlag, failures: u32) -> Result<(), RunError> {
    or_cancel(flag, async {
        tokio::time::sleep(Duration::from_secs(2u64.pow(failures + 1))).await;
        Ok::<_, RunError>(())
    })
    .await
}

/// The subtitle files an earlier attempt saved for this same file, for the
/// ones that can't be fetched again now.
fn saved_before(e: &Entry, file: &Path, mbit: u32) -> Vec<LocalSub> {
    if Path::new(&e.file) != file || e.quality != mbit {
        return Vec::new();
    }
    e.subtitles.iter().filter(|s| Path::new(&s.path).exists()).cloned().collect()
}

/// A transcode's length, to tell a finished file from one the server cut short
/// (it is sent without a length to check against). Only the chosen version's
/// probed runtime: the item's can be another version's, or metadata that
/// doesn't match the file.
pub(super) fn expected_secs(resumable: bool, source: &MediaSource) -> Option<f64> {
    source.run_time_ticks.filter(|_| !resumable).map(jellyfin::ticks_to_secs).filter(|r| *r > 0.0)
}

/// Whether `file` is there and whole: only a whole one gets that name.
pub(super) fn is_whole(file: &Path) -> bool {
    file.is_file() && !part_of(file).exists()
}

/// The unfinished file of the download `file`.
pub(super) fn part_of(file: &Path) -> PathBuf {
    PathBuf::from(format!("{}.part", file.display()))
}

/// Deletes the subtitle files of an earlier attempt that this one doesn't
/// have: the original file, say, keeps them inside.
pub(super) async fn remove_old_subtitles(list: &Downloads, id: &str, new: &[LocalSub]) {
    let old: Vec<PathBuf> = list.with_own(id, |e| {
        e.subtitles.iter().filter(|s| new.iter().all(|n| n.path != s.path)).map(|s| PathBuf::from(&s.path)).collect()
    })
    .unwrap_or_default();
    if old.is_empty() {
        return;
    }
    let in_use = list.in_use(&HashSet::from([id.to_owned()]));
    for path in old.iter().filter(|p| !in_use.paths.contains(*p)) {
        if let Err(e) = tokio::fs::remove_file(path).await {
            log::debug!("couldn't delete {}: {e}", path.display());
        }
    }
}

/// Deletes the audio files of an earlier attempt that this one doesn't have.
async fn remove_old_audio(list: &Downloads, id: &str, new: &[i32]) {
    let old = list.with_own(id, |e| {
        let gone = e.more_audio.iter().filter(|a| !new.contains(&a.index)).cloned().collect();
        audio_paths(&Entry { file: e.file.clone(), more_audio: gone, ..Entry::default() })
    });
    for path in old.unwrap_or_default() {
        let _ = tokio::fs::remove_file(path).await;
    }
}

/// The file a download goes to, from [`Downloads::choose_file`].
pub(super) struct Named {
    pub(super) file: PathBuf,
    /// What an earlier attempt left of another quality or version, to delete.
    pub(super) stale: Vec<PathBuf>,
    /// The video of that attempt, whose pictures go as well.
    old: Option<PathBuf>,
    /// The subtitle files an earlier attempt saved.
    before: Vec<LocalSub>,
    /// An earlier attempt got as far as having its details saved.
    pub(super) whole: bool,
}

/// What [`prepare`] found out about a download, for [`Downloads::note_ready`].
pub(super) struct Ready {
    pub(super) item: Item,
    pub(super) file: PathBuf,
    pub(super) quality: u32,
    pub(super) source: MediaSource,
    pub(super) subtitles: Vec<LocalSub>,
    /// The tracks to get once the video is there.
    pub(super) more_audio: Vec<i32>,
    pub(super) segments: Vec<SavedSegment>,
    pub(super) thumb: Option<String>,
    pub(super) total: Option<u64>,
    /// How far it was watched before the server was asked.
    pub(super) progress: Option<Progress>,
}

/// How far a download was watched: where it stopped, whether it was seen,
/// when, and [`Entry::restarts`].
pub(super) type Progress = (i64, bool, Option<String>, u32);

fn progress(e: &Entry) -> Progress {
    (e.position_ticks, e.played, e.last_played.clone(), e.restarts)
}

impl Downloads {
    pub(super) fn progress_of(&self, id: &str) -> Option<Progress> {
        self.with_own(id, |e| progress(e))
    }

    /// Picks the file of the download `id` and takes that name. It keeps the
    /// path of an earlier attempt so a part file is picked up again, unless
    /// the quality or the version changed (its part file holds the other one)
    /// or another download has the same file. `None` when it is deleted.
    pub(super) fn choose_file(&self, id: &str, root: &Path, item: &Item, ext: &str, mbit: u32, source: &str) -> Option<Named> {
        let running = self.running.lock().ok()?;
        if running.get(id).is_some_and(|f| f.is_doomed()) {
            return None;
        }
        self.with_entries(|es| {
            let (existing_file, existing_quality, other_version) = es
                .iter()
                .find(|e| e.id == id)
                .map(|e| (e.file.clone(), e.quality, e.media_source.as_ref().is_some_and(|s| s.id != source)))
                .unwrap_or_default();
            // One in the trash may come back with Undo.
            let trashed = self.trashed_files();
            // The copy a download still plays from, whose pictures and subtitles are
            // named like it, so not under another ending either.
            let is_old_copy = |f: &Path| es.iter().filter_map(|e| e.old.as_ref()).any(|old| base_of(Path::new(&old.file)) == base_of(f));
            let owned_by_other =
                |f: &Path| trashed.contains(f) || is_old_copy(f) || es.iter().any(|e| e.id != id && !e.removed && Path::new(&e.file) == f);
            let own = es.iter().find(|e| e.id == id);
            // Finished before, and its drive was away: it is there, whatever
            // quality or version new ones get.
            let finished = || is_whole(Path::new(&existing_file)) && own.is_some_and(|e| e.media_source.is_some());
            if !existing_file.is_empty()
                && (existing_quality == mbit && !other_version || finished())
                && !owned_by_other(Path::new(&existing_file))
                && fits_on_disk(Path::new(&existing_file))
            {
                let file = PathBuf::from(existing_file);
                let before = own.map(|e| saved_before(e, &file, mbit)).unwrap_or_default();
                let whole = own.is_some_and(|e| e.media_source.is_some());
                return Named { file, stale: Vec::new(), old: None, before, whole };
            }
            let mut stale = Vec::new();
            // Its pictures and subtitles are named after it, so it keeps its
            // name if it can.
            let mut own_name = None;
            let mut old_file = None;
            if !existing_file.is_empty() && !owned_by_other(Path::new(&existing_file)) {
                let old = PathBuf::from(&existing_file);
                stale.push(part_of(&old));
                stale.extend(own.iter().flat_map(|e| audio_paths(e)));
                // Unless downloads go to another folder now.
                own_name = Some(with_ext(&base_of(&old), ext)).filter(|f| f.starts_with(root) && fits_on_disk(f));
                old_file = Some(old);
            }
            // Its own old part file goes: that name is free.
            let has_part = |f: &Path| part_of(f).exists() && !stale.contains(&part_of(f));
            let taken = |f: &Path| owned_by_other(f) || f.exists() || has_part(f);
            let going = self.going_entries(&running);
            let shared = |dir: &Path| is_shared(dir, item, es.iter().filter(|e| e.id != id && !e.removed).flat_map(|e| [Some(e), e.old.as_deref()]).flatten().chain(&going));
            let mut file = own_name.filter(|f| !taken(f)).unwrap_or_else(|| new_file_path(root, item, ext, taken, shared));
            if is_old_copy(&file) {
                // Its old copy has the name with its id already.
                file = with_ext(&tagged(&base_of(&file), "2"), ext);
            }
            // Taken in this same step: another download with this name (two
            // shows called the same) may be choosing right now.
            if let Some(e) = es.iter_mut().find(|e| e.id == id) {
                e.file = file.display().to_string();
                e.quality = mbit;
                e.more_audio.clear();
            }
            Named { file, stale, old: old_file, before: Vec::new(), whole: false }
        })
    }

    /// Everything but the video of `id` is there. `account`: who asked for it.
    pub(super) fn note_ready(&self, id: &str, ready: Ready, account: Option<Account>) {
        let Ready { item, file, quality, source, subtitles, more_audio, segments, thumb, total, progress: before } = ready;
        self.with_own(id, |e| {
            // Made before downloads recorded their account: it is this one's.
            if e.server_id.is_empty()
                && let Some((server, user)) = account
            {
                e.server_id = server;
                e.user_id = user;
            }
            e.file = file.display().to_string();
            e.quality = quality;
            e.media_source = Some(source);
            e.newer = None;
            e.version = None;
            e.subtitles = subtitles;
            e.more_audio = with_files(e, &more_audio);
            e.segments = segments;
            e.asked_for_markers(now_unix());
            e.thumb = thumb;
            e.total = total;
            // Watched, or started over, while this got ready, which can take
            // minutes: what the server said before that is old.
            let newer = before.is_some_and(|b| b != progress(e));
            if let Some(ud) = &item.user_data
                && !newer
                && !(e.played && !ud.played && self.watched_now(id))
                && !e.pending_sync
                && !e.unplaced
                // A mark that may be undone: the app brings what stays once that
                // is over.
                && !self.keeps_still(e)
            {
                e.position_ticks = ud.playback_position_ticks;
                e.played = ud.played;
                e.last_played = ud.last_played_date.clone();
            }
            e.item = item;
            if newer && !e.played {
                e.not_queued_as_watched();
            }
            e.note_watched_before();
        });
    }
}

/// Gets a download ready: metadata, artwork, subtitles, markers, and the name
/// of its file. `written`: files written before the entry records them, for
/// cleaning up after a delete ([`Downloads::close`]); [`Fetch::part`] is among
/// them. `None`: the video is there already, from before its drive was away.
pub async fn prepare(
    host: &impl Host,
    client: &Client,
    id: &str,
    flag: &RunFlag,
    written: &mut Vec<PathBuf>,
) -> Result<Option<Fetch>, RunError> {
    let list = host.downloads();
    let with_subtitles = host.subtitles();
    let cancelled = || flag.is_cancelled();

    let progress = list.progress_of(id);
    let found = or_cancel(flag, measure(host, client, id)).await?;
    if !matches!(found.item.kind, ItemKind::Movie | ItemKind::Episode | ItemKind::Video | ItemKind::MusicVideo) {
        return Err(RunError::Failed("Only movies and episodes can be downloaded".into()));
    }
    // Before anything is written.
    or_cancel(flag, async { Ok::<_, RunError>(look_at_disk(host).await) }).await?;
    let limit = list.room(&host.limits()).map(|r| r.most);
    if !list.admit(id, &found, limit) {
        return Err(RunError::NoSpace);
    }
    if limit.is_some() {
        host.measured();
    }
    let Measured { item, start, mbit, estimate } = found;
    let mut source = start.media_source.clone();
    let quality = if mbit == 0 {
        DownloadQuality::Original
    } else {
        DownloadQuality::Transcode { max_bitrate: u64::from(mbit) * 1_000_000 }
    };
    let ext = match quality {
        DownloadQuality::Original => extension(source.container.as_deref()),
        DownloadQuality::Transcode { .. } => "mkv",
    };

    let root = host.root();
    let Named { file, stale, old, before, whole } =
        list.choose_file(id, &root, &item, ext, mbit, &source.id).ok_or(RunError::Cancelled)?;
    if !stale.is_empty() {
        for old in &stale {
            let _ = tokio::fs::remove_file(old).await;
        }
        if let Some(old) = old {
            let _ = tokio::task::spawn_blocking(move || remove_previews(&old)).await;
        }
        list.with_own(id, |e| {
            e.bytes = 0;
            e.validator = None;
            e.total = estimate;
        });
    }
    if cancelled() {
        return Err(RunError::Cancelled);
    }
    // Finished before, and its drive was away: the file only gets this name
    // once it is whole.
    if whole
        && !part_of(&file).exists()
        && let Some(len) = tokio::fs::metadata(&file).await.ok().filter(|m| m.is_file()).map(|m| m.len())
    {
        list.with_own(id, |e| {
            e.bytes = len;
            e.total = Some(len);
        });
        return Ok(None);
    }
    written.push(file.clone());
    let dir = file.parent().map(Path::to_path_buf).unwrap_or(root);
    tokio::fs::create_dir_all(&dir).await?;
    let base = base_of(&file);

    // Artwork: the episode still or the movie poster (and fall back to the
    // series poster for episodes without a still).
    let thumb_url = match item.kind {
        ItemKind::Episode => item
            .image_tag(ImageType::Primary)
            .map(|t| client.image_url(&item.id, ImageType::Primary, Some(THUMB_W), Some(t)))
            .or_else(|| item.thumb().map(|(kind, id, tag)| client.image_url(id, kind, Some(THUMB_W), Some(tag)))),
        _ => item
            .backdrop()
            .map(|(id, tag)| client.image_url(id, ImageType::Backdrop, Some(THUMB_W), Some(tag)))
            .or_else(|| item.poster().map(|(id, tag)| client.image_url(id, ImageType::Primary, Some(THUMB_W), Some(tag)))),
    };
    let mut thumb = None;
    if let Some(url) = thumb_url {
        match or_cancel(flag, client.get_bytes(&url)).await {
            Ok(bytes) => {
                let path = PathBuf::from(format!("{}.jpg", base.display()));
                written.push(path.clone());
                tokio::fs::write(&path, bytes).await?;
                thumb = Some(path.display().to_string());
                // Paused and then deleted, the download takes it along.
                list.with_own(id, |e| e.thumb = thumb.clone());
            }
            Err(RunError::Cancelled) => return Err(RunError::Cancelled),
            Err(e) => log::debug!("download artwork for {id}: {e:?}"),
        }
    }

    // The show's (or movie's) poster and backdrop, shared by its episodes,
    // for the Downloads cards and show page.
    if cancelled() {
        return Err(RunError::Cancelled);
    }
    save_group_art(client, &item, &file).await;
    host.keep_about(client, &item).await;

    // A conversion keeps one audio track: the one that would play.
    if mbit != 0
        && let Some(audio) = host.audio(&item, &source)
    {
        source.default_audio_stream_index = Some(audio);
    }
    let more_audio = if mbit == 0 { Vec::new() } else { left_out(&source, &host.audio_languages(&item)) };

    // Known to the entry from here on: a download that is paused and then
    // deleted takes the files below with it.
    list.with_own(id, |e| {
        e.file = file.display().to_string();
        e.quality = mbit;
        e.thumb = thumb.clone();
    });

    // External subtitle files. The ones inside the video travel in it, but a
    // conversion leaves them out: those come as files too, always.
    let mut subtitles = Vec::new();
    // Taking one out was too much for the server, so the rest would be too.
    let mut too_slow = false;
    let keep_old = |sub: &ExternalSubtitle| {
        before.iter().find(|s| s.index == sub.index && s.language == sub.language && s.title == sub.title).cloned()
    };
    for sub in start.external_subtitles.iter().filter(|s| s.inside_video || with_subtitles) {
        if sub.inside_video && too_slow {
            subtitles.extend(keep_old(sub));
            continue;
        }
        let limit = sub.inside_video.then_some(EMBEDDED_SUB_TIMEOUT);
        let got = or_cancel(flag, async {
            Ok::<_, RunError>(match limit {
                Some(limit) => client.get_video_subtitle(&sub.url, limit).await,
                None => client.get_bytes(&sub.url).await,
            })
        });
        match got.await? {
            Ok(bytes) => {
                let lang = sub.language.as_deref().filter(|l| !l.is_empty()).unwrap_or("und");
                let path = PathBuf::from(format!(
                    "{}.{}.{}.{}",
                    base.display(),
                    sanitize(lang),
                    sub.index,
                    sub_extension(sub.codec.as_deref())
                ));
                written.push(path.clone());
                tokio::fs::write(&path, bytes).await?;
                let saved = LocalSub {
                    path: path.display().to_string(),
                    title: sub.title.clone(),
                    language: sub.language.clone(),
                    index: sub.index,
                };
                list.with_own(id, |e| {
                    if e.subtitles.iter().all(|s| s.path != saved.path) {
                        e.subtitles.push(saved.clone());
                    }
                });
                subtitles.push(saved);
            }
            Err(e) => {
                log::warn!("subtitle {} of {id}: {e}", sub.index);
                if sub.inside_video && server_is_away(&e) {
                    // The video would come without them, and nothing would
                    // get them later: if the server is really gone, the
                    // whole download waits for it. Otherwise only this was
                    // too slow, for it or for a proxy in front of it.
                    let check = or_cancel(flag, async { Ok::<_, RunError>(client.item(id).await) }).await?;
                    if let Err(e) = check
                        && server_is_away(&e)
                    {
                        return Err(RunError::BrokeOff(describe(&e)));
                    }
                    too_slow = true;
                }
                subtitles.extend(keep_old(sub));
            }
        }
    }
    remove_old_subtitles(list, id, &subtitles).await;
    remove_old_audio(list, id, &more_audio).await;

    // The pictures for the timeline. Without them the download is as good: they
    // are asked for again later ([`Downloads::fill_previews`]).
    {
        let _alone = or_cancel(flag, async { Ok::<_, RunError>(list.previews.lock().await) }).await?;
        match save_previews(client, &item, &source.id, &file, Some(flag)).await {
            Ok(()) => {}
            Err(NotSaved::Stopped) => return Err(RunError::Cancelled),
            Err(e) => log::info!("pictures of {id} for the timeline: {e}"),
        }
    }

    // Without them it is asked again later ([`Downloads::fill_markers`]).
    let segments = or_cancel(flag, client.media_segments(crate::versions::file_id(&item, &source.id)))
        .await
        .or_else(|e| match e {
            RunError::Failed(_) | RunError::BrokeOff(_) | RunError::DiskFull => Ok(Vec::new()),
            stop @ (RunError::Cancelled | RunError::NoSpace) => Err(stop),
        })?;
    let segments = markers::to_save(segments);

    let acct = client.session().map(|s| (s.server_id, s.user_id));
    let ready = Ready {
        item: item.clone(),
        file: file.clone(),
        quality: mbit,
        source: source.clone(),
        subtitles,
        more_audio,
        segments,
        thumb,
        total: estimate,
        progress,
    };
    list.note_ready(id, ready, acct);
    host.changed();

    // The server sends an item's own file whatever version is asked for, so
    // the original is asked for by the version's id.
    let from = if mbit == 0 { crate::versions::file_id(&item, &source.id) } else { id };
    let url = client.download_url(from, Some(&source.id), quality, source.default_audio_stream_index)?;
    let part = part_of(&file);
    written.push(part.clone());
    let resumable = matches!(quality, DownloadQuality::Original);
    let expected_secs = expected_secs(resumable, &source);
    Ok(Some(Fetch { url, part, file, resumable, estimate, expected_secs }))
}

/// Gets the video into its part file. An original goes on where it stopped; a
/// conversion starts again.
pub async fn fetch(host: &impl Host, client: &Client, id: &str, job: &Fetch, flag: &RunFlag) -> Result<(), RunError> {
    let resumable = job.resumable;
    let mut failures = 0u32;
    // Furthest a (non-resumable) attempt got, in bytes.
    let mut furthest = 0u64;
    loop {
        if flag.is_cancelled() {
            return Err(RunError::Cancelled);
        }
        let mut progressed = 0u64;
        let result = transfer(host, id, client, job, flag, &mut progressed).await;
        // An attempt that got further resets the error budget: only errors
        // in a row count, not every blip of a long download. A transcode
        // restarts from the beginning each time, so there only getting past
        // the previous attempts counts as progress, and a transcode cut
        // short never does (each one is a whole new transcode).
        let cut_short = matches!(result, Err(TransferError::CutShort { .. }));
        if resumable && progressed > 0 {
            failures = 0;
        } else if !resumable && !cut_short && progressed > furthest {
            furthest = progressed;
            failures = 0;
        }
        match result {
            Ok(()) => break,
            Err(TransferError::Cancelled) => return Err(RunError::Cancelled),
            Err(TransferError::Io(e)) => return Err(e.into()),
            Err(TransferError::Server(e)) if !e.is_transient() || failures + 1 >= RETRIES => {
                return Err(e.into());
            }
            Err(TransferError::Server(e)) => {
                failures += 1;
                log::info!("download {id}: {e}; retrying ({failures})");
                pause_before_retry(flag, failures).await?;
            }
            Err(TransferError::Stalled) if failures + 1 < RETRIES => {
                failures += 1;
                log::info!("download {id} stalled; retrying ({failures})");
            }
            Err(TransferError::Stalled) => return Err(RunError::BrokeOff(STALLED.into())),
            Err(TransferError::CutShort { got, expected }) if failures + 1 < RETRIES => {
                failures += 1;
                log::info!("download {id}: transcode ended at {got:.0}s of {expected:.0}s; retrying ({failures})");
                pause_before_retry(flag, failures).await?;
            }
            Err(TransferError::CutShort { got, expected }) => {
                return Err(RunError::cut_short(got, expected));
            }
        }
    }
    if flag.is_cancelled() {
        return Err(RunError::Cancelled);
    }
    Ok(())
}

/// The video is whole: gives it its real name.
pub async fn complete(list: &Downloads, id: &str, job: &Fetch) -> Result<(), RunError> {
    tokio::fs::rename(&job.part, &job.file).await?;
    let size = tokio::fs::metadata(&job.file).await.map(|m| m.len()).ok();
    list.with_own(id, |e| {
        if let Some(s) = size {
            e.bytes = s;
            e.total = Some(s);
        }
    });
    Ok(())
}

enum TransferError {
    Cancelled,
    Stalled,
    /// A transcode ended cleanly at `got` seconds of an `expected`-second runtime.
    CutShort { got: f64, expected: f64 },
    Server(jellyfin::Error),
    Io(std::io::Error),
}

impl From<jellyfin::Error> for TransferError {
    fn from(e: jellyfin::Error) -> Self {
        TransferError::Server(e)
    }
}

impl From<std::io::Error> for TransferError {
    fn from(e: std::io::Error) -> Self {
        TransferError::Io(e)
    }
}

/// One attempt at the file body, appending to `part` when the server
/// supports ranges. `progressed`: bytes this attempt wrote.
async fn transfer(
    host: &impl Host,
    id: &str,
    client: &Client,
    job: &Fetch,
    flag: &RunFlag,
    progressed: &mut u64,
) -> Result<(), TransferError> {
    let list = host.downloads();
    let part = &job.part;
    let have = if job.resumable {
        tokio::fs::metadata(part).await.map(|m| m.len()).unwrap_or(0)
    } else {
        0
    };
    let mut stream = tokio::select! {
        biased;
        _ = flag.wait() => return Err(TransferError::Cancelled),
        s = async {
            let validator = if have > 0 { list.with_own(id, |e| e.validator.clone()).flatten() } else { None };
            client.open_download_if(&job.url, have, validator.as_deref()).await
        } => s?,
    };
    let mut offset = if stream.resumed { have } else { 0 };
    if !stream.resumed || stream.validator.is_some() {
        let validator = stream.validator.clone();
        list.with_own(id, |e| e.validator = validator);
    }
    let mut out = if offset > 0 {
        tokio::fs::OpenOptions::new().append(true).open(part).await?
    } else {
        tokio::fs::File::create(part).await?
    };
    let total = stream.remaining.map(|r| r + offset).or(job.estimate);
    list.with_own(id, |e| {
        e.bytes = offset;
        e.total = total;
    });

    let mut last_save = Instant::now();
    let mut last_ui = Instant::now();
    let mut window_start = Instant::now();
    let mut window_bytes = 0u64;
    loop {
        // Waiting for data stops at once on cancel. Writes are never
        // dropped half way: a cancel is only acted on between them.
        let next = tokio::select! {
            biased;
            _ = flag.wait() => None,
            r = tokio::time::timeout(STALL_TIMEOUT, stream.next_chunk()) => Some(r),
        };
        let Some(next) = next.filter(|_| !flag.is_cancelled()) else {
            out.flush().await?;
            return Err(TransferError::Cancelled);
        };
        let chunk = match next {
            Err(_) => {
                out.flush().await?;
                return Err(TransferError::Stalled);
            }
            Ok(Err(e)) => {
                out.flush().await?;
                return Err(e.into());
            }
            Ok(Ok(None)) => break,
            Ok(Ok(Some(c))) => c,
        };
        out.write_all(&chunk).await?;
        offset += chunk.len() as u64;
        *progressed += chunk.len() as u64;
        window_bytes += chunk.len() as u64;

        if last_ui.elapsed() >= UI_EVERY {
            let secs = window_start.elapsed().as_secs_f64().max(0.001);
            let speed = window_bytes as f64 / secs;
            if secs > 3.0 {
                window_start = Instant::now();
                window_bytes = 0;
            }
            list.with_own(id, |e| {
                e.bytes = offset;
                e.speed = speed;
            });
            last_ui = Instant::now();
            host.progressed(id);
        }
        if last_save.elapsed() >= SAVE_EVERY {
            last_save = Instant::now();
            host.save();
        }
    }
    out.flush().await?;
    out.sync_all().await?;
    list.with_own(id, |e| e.bytes = offset);
    // The server said how much it would send and sent less.
    if let Some(t) = stream.remaining.map(|r| r + if stream.resumed { have } else { 0 })
        && offset < t
    {
        return Err(TransferError::Stalled);
    }
    if stream.remaining.is_none()
        && let Some((got, expected)) = job.cut_short().await
    {
        log::warn!("download {id}: the server ended the transcode at {got:.0}s of {expected:.0}s");
        return Err(TransferError::CutShort { got, expected });
    }
    Ok(())
}

pub fn segment_kind_str(k: SegmentKind) -> &'static str {
    match k {
        SegmentKind::Intro => "intro",
        SegmentKind::Outro => "outro",
        SegmentKind::Recap => "recap",
        SegmentKind::Preview => "preview",
        SegmentKind::Commercial => "commercial",
        _ => "unknown",
    }
}

pub fn segment_kind(s: &str) -> SegmentKind {
    match s {
        "intro" => SegmentKind::Intro,
        "outro" => SegmentKind::Outro,
        "recap" => SegmentKind::Recap,
        "preview" => SegmentKind::Preview,
        "commercial" => SegmentKind::Commercial,
        _ => SegmentKind::Unknown,
    }
}
