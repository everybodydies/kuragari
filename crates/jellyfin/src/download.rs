//! Downloads for offline playback, and writing back progress made offline.

use std::time::Duration;

use reqwest::{Method, StatusCode, header};
use serde_json::{Value, json};

use crate::client::{Client, path_seg};
use crate::error::{Error, Result};
use crate::models::UserData;

/// How long a download may take in total. Large files over slow links take
/// hours; stalls are caught by the caller's per-chunk timeout instead.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(48 * 3600);

/// Bits per second of the file at [`Client::more_audio_url`], at most: the sound
/// as in a conversion, and its small picture.
pub const MORE_AUDIO_BITRATE: u64 = 192_000 + 64_000;

/// What to download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadQuality {
    /// The original file (`GET /Items/{id}/Download`). Resumable.
    Original,
    /// A server transcode to H.264 / AAC in Matroska at about this many bits
    /// per second. The server makes it on the fly, so it can't be resumed
    /// part way and its size is only known at the end.
    Transcode { max_bitrate: u64 },
}

/// An open download response. Read it with [`next_chunk`](Self::next_chunk).
pub struct DownloadStream {
    /// `None` when there is nothing left to read (the part file was
    /// already complete).
    response: Option<reqwest::Response>,
    /// Bytes still to come in this response, when the server says.
    pub remaining: Option<u64>,
    /// The server honoured the `Range` request: append to what you have.
    /// `false` when it sent the whole file again: start over.
    pub resumed: bool,
    /// The file's version as the server reports it (a strong `ETag`, else
    /// `Last-Modified`). Keep it with the part file and pass it to
    /// [`Client::open_download_if`] when resuming, so a file that was
    /// replaced on the server is downloaded again instead of being
    /// appended to the old part.
    pub validator: Option<String>,
}

impl DownloadStream {
    /// The next piece of the body; `None` at the end.
    pub async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>> {
        match self.response.as_mut() {
            Some(r) => Ok(r.chunk().await?.map(|b| b.to_vec())),
            None => Ok(None),
        }
    }
}

/// The validator to send back in `If-Range`: a strong ETag (weak ones are
/// not allowed there), else `Last-Modified`.
fn validator_of(headers: &header::HeaderMap) -> Option<String> {
    let get = |h| headers.get(h).and_then(|v| v.to_str().ok()).map(str::trim).filter(|v| !v.is_empty());
    get(header::ETAG)
        .filter(|e| !e.starts_with("W/"))
        .or_else(|| get(header::LAST_MODIFIED))
        .map(str::to_owned)
}

/// `Content-Range: bytes <start>-<end>/<total>` -> (start, total).
/// `bytes */<total>` (on 416) gives start `None`.
fn content_range(headers: &header::HeaderMap) -> Option<(Option<u64>, Option<u64>)> {
    let v = headers.get(header::CONTENT_RANGE)?.to_str().ok()?.trim();
    let rest = v.strip_prefix("bytes")?.trim_start();
    let (range, total) = rest.split_once('/')?;
    let total = total.trim().parse().ok();
    let start = if range.trim() == "*" {
        None
    } else {
        Some(range.split_once('-')?.0.trim().parse().ok()?)
    };
    Some((start, total))
}

/// The largest picture (width, height) a transcode at `max_bitrate` makes;
/// `None`: as large as the original. The server's own choice is too large
/// for the lower bitrates.
fn picture_size(max_bitrate: u64) -> Option<(u32, u32)> {
    match max_bitrate {
        0..=2_000_000 => Some((854, 480)),
        2_000_001..=6_000_000 => Some((1280, 720)),
        6_000_001..=20_000_000 => Some((1920, 1080)),
        _ => None,
    }
}

impl Client {
    /// URL to download `item_id` from. It has no token:
    /// [`open_download_if`](Self::open_download_if) sends that in a header.
    /// `audio`: the stream index of the track a transcode keeps (it has only
    /// one); `None` leaves the choice to the server.
    pub fn download_url(
        &self,
        item_id: &str,
        media_source_id: Option<&str>,
        quality: DownloadQuality,
        audio: Option<i32>,
    ) -> Result<String> {
        self.require_session()?;
        let mut q = url::form_urlencoded::Serializer::new(String::new());
        let path = match quality {
            DownloadQuality::Original => format!("/Items/{}/Download", path_seg(item_id)),
            DownloadQuality::Transcode { max_bitrate } => {
                let video = max_bitrate.saturating_sub(192_000).max(500_000);
                q.append_pair("static", "false");
                q.append_pair("container", "mkv");
                q.append_pair("videoCodec", "h264");
                q.append_pair("audioCodec", "aac");
                q.append_pair("videoBitRate", &video.to_string());
                q.append_pair("audioBitRate", "192000");
                q.append_pair("maxAudioChannels", "2");
                if let Some((width, height)) = picture_size(max_bitrate) {
                    q.append_pair("maxWidth", &width.to_string());
                    q.append_pair("maxHeight", &height.to_string());
                }
                q.append_pair("deviceId", &self.device.device_id);
                let kept = audio.map_or_else(String::new, |i| i.to_string());
                if !kept.is_empty() {
                    q.append_pair("audioStreamIndex", &kept);
                }
                // The server names its conversions after this, not after what
                // was asked for: without it, it would send its last one again
                // for another quality or language.
                q.append_pair("playSessionId", &format!("download-{max_bitrate}-{kept}"));
                format!("/Videos/{}/stream.mkv", path_seg(item_id))
            }
        };
        if let Some(id) = media_source_id {
            q.append_pair("mediaSourceId", id);
        }
        let query = q.finish();
        let sep = if query.is_empty() { "" } else { "?" };
        Ok(format!("{}{path}{sep}{query}", self.base))
    }

    /// URL of one audio track of `item_id` in a file of its own, for a
    /// conversion, which holds only one. Without a token, like
    /// [`download_url`](Self::download_url).
    ///
    /// Jellyfin's audio addresses always send a video's first track, so this
    /// asks for a video, with a picture as small as graphics cards still
    /// encode (some want 145 pixels in width, others 128 in height).
    pub fn more_audio_url(&self, item_id: &str, media_source_id: &str, index: i32) -> Result<String> {
        self.require_session()?;
        let mut q = url::form_urlencoded::Serializer::new(String::new());
        q.extend_pairs([
            ("static", "false"),
            ("container", "mkv"),
            ("videoCodec", "h264"),
            ("audioCodec", "aac"),
            ("videoBitRate", "64000"),
            ("audioBitRate", "192000"),
            ("maxWidth", "426"),
            ("maxHeight", "240"),
            ("maxFramerate", "1"),
            ("allowVideoStreamCopy", "false"),
            ("maxAudioChannels", "2"),
            ("deviceId", &self.device.device_id),
            ("mediaSourceId", media_source_id),
        ]);
        q.append_pair("audioStreamIndex", &index.to_string());
        q.append_pair("playSessionId", &format!("audio-{index}"));
        Ok(format!("{}/Videos/{}/stream.mkv?{}", self.base, path_seg(item_id), q.finish()))
    }

    /// Starts downloading `url`, continuing after the first `offset` bytes
    /// when the server supports it. Same as
    /// [`open_download_if`](Self::open_download_if) without a validator.
    pub async fn open_download(&self, url: &str, offset: u64) -> Result<DownloadStream> {
        self.open_download_if(url, offset, None).await
    }

    /// Starts downloading `url`, continuing after the first `offset` bytes
    /// when the server supports it and, with `if_range` (the
    /// [`DownloadStream::validator`] of the first attempt), only if the file
    /// is unchanged. Otherwise the whole file comes again and `resumed` is
    /// `false`.
    ///
    /// A partial answer that does not start at `offset` is dropped and the
    /// file requested from the start. When `offset` is already the full
    /// size (the server answers 416 with that size), the stream is empty
    /// and `resumed` is `true`: the part file is complete.
    pub async fn open_download_if(&self, url: &str, offset: u64, if_range: Option<&str>) -> Result<DownloadStream> {
        let mut rb = self.http.get(url).timeout(DOWNLOAD_TIMEOUT);
        // The token only goes to the server itself (see `get_bytes`).
        let own = self.is_same_origin(url);
        if own {
            rb = rb.header(header::AUTHORIZATION, self.auth_header());
        }
        if offset > 0 {
            rb = rb.header(header::RANGE, format!("bytes={offset}-"));
            if let Some(v) = if_range.filter(|v| !v.is_empty()) {
                rb = rb.header(header::IF_RANGE, v);
            }
        }
        let response = if own { self.send(rb).await? } else { rb.send().await? };
        let status = response.status();
        if status == StatusCode::RANGE_NOT_SATISFIABLE && offset > 0 {
            // Asked at or past the end. If the server's size is exactly
            // what we have (and the file is unchanged), it's complete.
            let total = content_range(response.headers()).and_then(|(_, t)| t);
            if total == Some(offset) && if_range.is_none_or(|v| validator_of(response.headers()).as_deref() == Some(v)) {
                return Ok(DownloadStream {
                    validator: validator_of(response.headers()).or(if_range.map(str::to_owned)),
                    response: None,
                    remaining: Some(0),
                    resumed: true,
                });
            }
            // Bigger than the file, or unknown: start over to be safe.
            return Box::pin(self.open_download_if(url, 0, None)).await;
        }
        if !status.is_success() {
            let path = response.url().path().to_owned();
            let body = crate::client::error_body(response).await;
            return Err(crate::client::status_error(status, &path, &body));
        }
        let resumed = offset > 0 && status == StatusCode::PARTIAL_CONTENT;
        if resumed {
            // Must continue exactly where the part file ends.
            // ... and of the same file: a server or proxy that ignores
            // If-Range can send a newer version's bytes.
            let start = content_range(response.headers()).and_then(|(s, _)| s);
            let changed = match (if_range, validator_of(response.headers())) {
                (Some(want), Some(got)) => want != got,
                _ => false,
            };
            if start != Some(offset) || changed {
                drop(response);
                return Box::pin(self.open_download_if(url, 0, None)).await;
            }
        }
        let validator = validator_of(response.headers());
        let remaining = response.content_length();
        Ok(DownloadStream { response: Some(response), remaining, resumed, validator })
    }

    /// Sets the resume point and, with `played: Some(..)`, the watched state
    /// of an item, e.g. from progress made offline.
    ///
    /// `POST /UserItems/{id}/UserData` (Jellyfin 10.9+), falling back to the
    /// older `/Users/{userId}/Items/{id}/UserData`.
    pub async fn update_user_data(
        &self,
        item_id: &str,
        position_ticks: i64,
        played: Option<bool>,
        last_played: Option<&str>,
    ) -> Result<()> {
        self.post_user_data(item_id, position_ticks, played, last_played, None).await.map(|_| ())
    }

    /// [`update_user_data`](Self::update_user_data), which leaves the play
    /// count alone, with `play_count` as the new one.
    pub async fn set_user_data(
        &self,
        item_id: &str,
        position_ticks: i64,
        played: Option<bool>,
        last_played: Option<&str>,
        play_count: Option<u32>,
    ) -> Result<()> {
        self.post_user_data(item_id, position_ticks, played, last_played, play_count).await.map(|_| ())
    }

    /// Makes an item unwatched and sets its resume point. Unlike
    /// [`mark_unplayed`](Self::mark_unplayed) this keeps its play count and
    /// date.
    ///
    /// Jellyfin counts a title as watched while any of its versions is, and
    /// says so in the answer: then the other versions are made unwatched too.
    pub async fn unwatch(&self, item_id: &str, position_ticks: i64, last_played: Option<&str>) -> Result<()> {
        let answer = self.post_user_data(item_id, position_ticks, Some(false), last_played, None).await?;
        // Older servers may answer with nothing.
        if !serde_json::from_str::<UserData>(&answer).is_ok_and(|now| now.played) {
            return Ok(());
        }
        for version in self.item(item_id).await?.media_sources {
            if version.id != item_id && !version.id.is_empty() {
                self.update_user_data(&version.id, 0, Some(false), last_played).await?;
            }
        }
        Ok(())
    }

    /// The answer is the item's [`UserData`] after the change.
    async fn post_user_data(
        &self,
        item_id: &str,
        position_ticks: i64,
        played: Option<bool>,
        last_played: Option<&str>,
        play_count: Option<u32>,
    ) -> Result<String> {
        let answer = self.writing(item_id, self.send_user_data(item_id, position_ticks, played, last_played, play_count)).await?;
        // Older servers may answer with nothing.
        if let Ok(now) = serde_json::from_str(&answer) {
            self.memory.set(item_id, &now);
        }
        Ok(answer)
    }

    async fn send_user_data(
        &self,
        item_id: &str,
        position_ticks: i64,
        played: Option<bool>,
        last_played: Option<&str>,
        play_count: Option<u32>,
    ) -> Result<String> {
        let s = self.require_session()?;
        let mut body = json!({ "PlaybackPositionTicks": position_ticks.max(0) });
        if let Value::Object(m) = &mut body {
            if let Some(p) = played {
                m.insert("Played".into(), p.into());
            }
            if let Some(d) = last_played {
                m.insert("LastPlayedDate".into(), d.into());
            }
            if let Some(n) = play_count {
                m.insert("PlayCount".into(), n.into());
            }
        }
        let rb = self
            .request(Method::POST, &format!("/UserItems/{}/UserData", path_seg(item_id)))
            .query(&[("userId", s.user_id.as_str())])
            .json(&body);
        match self.send_text(rb).await.map(|(_, body)| body) {
            Err(Error::NotFound(_)) | Err(Error::Status { status: 405, .. }) => {
                let rb = self
                    .request(
                        Method::POST,
                        &format!("/Users/{}/Items/{}/UserData", path_seg(&s.user_id), path_seg(item_id)),
                    )
                    .json(&body);
                self.send_text(rb).await.map(|(_, body)| body)
            }
            other => other,
        }
    }
}
