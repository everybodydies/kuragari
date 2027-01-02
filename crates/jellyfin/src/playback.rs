//! Playback: stream URLs for mpv and progress reporting.

use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::client::{Client, path_seg};
use crate::error::{Error, Result};
use crate::models::{MediaSource, MediaStream, StreamKind, secs_to_ticks};

/// How the server delivers the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlayMethod {
    DirectPlay,
    DirectStream,
    Transcode,
}

impl PlayMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            PlayMethod::DirectPlay => "DirectPlay",
            PlayMethod::DirectStream => "DirectStream",
            PlayMethod::Transcode => "Transcode",
        }
    }
}

/// Options for [`Client::playback_info_with`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlaybackOptions {
    /// Pick a specific version; default: the server's first source.
    pub media_source_id: Option<String>,
    pub audio_stream_index: Option<i32>,
    pub subtitle_stream_index: Option<i32>,
    pub start_time_ticks: Option<i64>,
    /// Streaming quality limit in bits per second. `None`: no limit (the
    /// direct-play-everything profile). `Some`: the server is told the
    /// limit and may transcode (HLS, H.264/HEVC) sources above it.
    pub max_streaming_bitrate: Option<u64>,
    /// Ask for a transcode even when the source could play directly
    /// ("Try with transcoding" after mpv couldn't open the file): direct
    /// play and direct stream are turned off and the HLS transcoding
    /// profile is offered, within `max_streaming_bitrate` if set.
    pub force_transcode: bool,
    /// Also offer the subtitles inside the video as files, in
    /// [`PlaybackStart::external_subtitles`]. For a converted download,
    /// whose video comes without them.
    pub embedded_subtitles_as_files: bool,
}

/// An audio file that mpv should load with `audio-add`: a track that a converted
/// download left out.
#[derive(Debug, Clone, PartialEq)]
pub struct ExternalAudio {
    /// Stream index within the media source.
    pub index: i32,
    pub url: String,
    pub language: Option<String>,
    /// The track's own title, empty if it has none.
    pub title: String,
}

/// An external subtitle file that mpv should load with `sub-add`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExternalSubtitle {
    /// Jellyfin stream index (use it in progress reports).
    pub index: i32,
    /// Absolute URL: the server's delivery URL on the base URL (it may carry
    /// the server's own `api_key`). An external URL (`is_external_url` on the stream) is kept as
    /// the server gives it and can point at another host:
    /// [`Client::get_bytes`] sends no auth header there. Always http(s);
    /// tracks with any other address are left out.
    pub url: String,
    pub codec: Option<String>,
    pub language: Option<String>,
    /// Human-readable label, e.g. "English - SUBRIP - External". For one
    /// from inside the video its own title, as in the video ("Signs"), which
    /// may be empty.
    pub title: String,
    pub is_default: bool,
    pub is_forced: bool,
    /// It is a track inside the video that the server takes out, not a file
    /// of its own.
    pub inside_video: bool,
}

/// Everything needed to start playing an item.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackStart {
    pub item_id: String,
    /// URL mpv can open directly (auth via `ApiKey` in the query).
    pub stream_url: String,
    pub play_session_id: String,
    pub media_source_id: String,
    pub play_method: PlayMethod,
    /// The chosen media source, with all its streams.
    pub media_source: MediaSource,
    pub external_subtitles: Vec<ExternalSubtitle>,
    /// Audio files beside the video. Only a converted download has them; the
    /// one track inside it is then
    /// [`default_audio_stream_index`](MediaSource::default_audio_stream_index).
    pub more_audio: Vec<ExternalAudio>,
}

impl PlaybackStart {
    /// With the addresses mpv is to open: a way through this device where only the user
    /// trusts the server's certificate. [`Client::get_bytes`] can't use those, as it
    /// signs in only at the server itself.
    pub fn for_mpv(mut self) -> Self {
        let way = |url: &str| trust::relay::address(&tokio::runtime::Handle::current(), url);
        self.stream_url = way(&self.stream_url);
        for s in &mut self.external_subtitles {
            s.url = way(&s.url);
        }
        self
    }

    /// Audio tracks of the chosen source, in file order.
    pub fn audio_streams(&self) -> impl Iterator<Item = &MediaStream> {
        self.media_source
            .media_streams
            .iter()
            .filter(|s| s.kind == StreamKind::Audio)
    }

    /// Embedded subtitle tracks (external ones are in `external_subtitles`).
    pub fn embedded_subtitles(&self) -> impl Iterator<Item = &MediaStream> {
        self.media_source
            .media_streams
            .iter()
            .filter(|s| s.kind == StreamKind::Subtitle && !s.is_external)
    }

    /// Build a progress report for this session at `position_secs`, with
    /// the source's default audio track and no subtitle. Once the user can
    /// switch tracks, use [`progress_with_tracks`](Self::progress_with_tracks)
    /// so the server sees what is really playing.
    pub fn progress(&self, position_secs: f64, is_paused: bool) -> PlaybackProgress {
        self.progress_with_tracks(position_secs, is_paused, self.media_source.default_audio_stream_index, None)
    }

    /// Build a progress report with the Jellyfin stream indices of the
    /// audio and subtitle tracks in use (`None`: no subtitle / unknown).
    pub fn progress_with_tracks(
        &self,
        position_secs: f64,
        is_paused: bool,
        audio_stream_index: Option<i32>,
        subtitle_stream_index: Option<i32>,
    ) -> PlaybackProgress {
        PlaybackProgress {
            item_id: self.item_id.clone(),
            media_source_id: self.media_source_id.clone(),
            play_session_id: self.play_session_id.clone(),
            position_ticks: secs_to_ticks(position_secs),
            is_paused,
            audio_stream_index,
            subtitle_stream_index,
            play_method: self.play_method,
        }
    }
}

/// State sent with `/Sessions/Playing*`.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackProgress {
    pub item_id: String,
    pub media_source_id: String,
    pub play_session_id: String,
    pub position_ticks: i64,
    pub is_paused: bool,
    pub audio_stream_index: Option<i32>,
    pub subtitle_stream_index: Option<i32>,
    pub play_method: PlayMethod,
}

impl PlaybackProgress {
    fn body(&self) -> Value {
        let mut v = json!({
            "ItemId": self.item_id,
            "MediaSourceId": self.media_source_id,
            "PlaySessionId": self.play_session_id,
            "PositionTicks": self.position_ticks.max(0),
            "IsPaused": self.is_paused,
            "CanSeek": true,
            "PlayMethod": self.play_method.as_str(),
        });
        if let Value::Object(m) = &mut v {
            if let Some(i) = self.audio_stream_index {
                m.insert("AudioStreamIndex".into(), i.into());
            }
            if let Some(i) = self.subtitle_stream_index {
                m.insert("SubtitleStreamIndex".into(), i.into());
            }
        }
        v
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
struct PlaybackInfoResponse {
    media_sources: Vec<MediaSource>,
    play_session_id: Option<String>,
    error_code: Option<String>,
}

/// Subtitle formats mpv reads. Text formats may be delivered as external
/// files; everything can stay embedded in the container.
const TEXT_SUBS: &[&str] = &["srt", "subrip", "ass", "ssa", "vtt", "webvtt", "sub", "smi", "ttml"];
const IMAGE_SUBS: &[&str] = &["pgs", "pgssub", "dvdsub", "dvbsub", "vobsub", "sup", "idx"];

/// No limit, as far as the server is concerned (1 Gbit/s).
const UNLIMITED_BITRATE: u64 = 1_000_000_000;

/// A device profile that lets mpv direct-play anything: no container or
/// codec restrictions, no transcoding profiles.
pub fn mpv_device_profile() -> Value {
    device_profile(None, false, false)
}

/// The mpv profile, optionally with a bitrate cap and an HLS transcoding
/// profile the server can fall back to when a source exceeds the cap.
/// `force_transcode`: no direct-play profiles, only the transcoding one.
/// `subs_as_files`: subtitles can't stay inside the video, so the server
/// gives each one it can take out a URL. (With "Embed" offered for any
/// format, Jellyfin 12 keeps them all inside.)
fn device_profile(max_bitrate: Option<u64>, force_transcode: bool, subs_as_files: bool) -> Value {
    let mut subs = Vec::new();
    for f in TEXT_SUBS.iter().chain(IMAGE_SUBS) {
        subs.push(json!({ "Format": f, "Method": "External" }));
        if !subs_as_files {
            subs.push(json!({ "Format": f, "Method": "Embed" }));
        }
    }
    let transcoding = if max_bitrate.is_none() && !force_transcode {
        json!([])
    } else {
        json!([{
            "Container": "ts",
            "Type": "Video",
            "Protocol": "hls",
            "Context": "Streaming",
            "VideoCodec": "h264,hevc",
            "AudioCodec": "aac,mp3,ac3,eac3,opus",
            "MaxAudioChannels": "6",
            "BreakOnNonKeyFrames": true,
            "MinSegments": 1,
        }])
    };
    let direct = if force_transcode { json!([]) } else { json!([ { "Type": "Video" }, { "Type": "Audio" } ]) };
    let bitrate = max_bitrate.unwrap_or(UNLIMITED_BITRATE);
    json!({
        "Name": "Kuragari (mpv)",
        "MaxStreamingBitrate": bitrate,
        "MaxStaticBitrate": bitrate,
        "MusicStreamingTranscodingBitrate": UNLIMITED_BITRATE,
        "DirectPlayProfiles": direct,
        "TranscodingProfiles": transcoding,
        "ContainerProfiles": [],
        "CodecProfiles": [],
        "SubtitleProfiles": subs,
    })
}

/// Query parameter that carries the access token in URLs handed to mpv.
/// Jellyfin 10.10+ accepts `ApiKey`; the legacy `api_key` is rejected
/// from Jellyfin 12 on unless the server enables legacy authorization.
pub(crate) const TOKEN_PARAM: &str = "ApiKey";

/// Add `ApiKey=<token>` to a URL unless it already carries an
/// `api_key` / `ApiKey` parameter (any case). A key the server put there
/// itself is left alone, since the server accepts its own URLs.
fn with_api_key(url: &str, token: &str) -> String {
    let query = url.split_once('?').map_or("", |(_, q)| q);
    let query = query.split('#').next().unwrap_or("");
    let has_key = url::form_urlencoded::parse(query.as_bytes())
        .any(|(k, _)| k.eq_ignore_ascii_case("api_key") || k.eq_ignore_ascii_case("apikey"));
    if has_key {
        return url.to_owned();
    }
    let (base, fragment) = match url.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (url, None),
    };
    let sep = if !base.contains('?') {
        "?"
    } else if base.ends_with('?') || base.ends_with('&') {
        ""
    } else {
        "&"
    };
    let token: String = url::form_urlencoded::byte_serialize(token.as_bytes()).collect();
    let mut out = format!("{base}{sep}{TOKEN_PARAM}={token}");
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out
}

/// `/Videos/1/Subtitles/3/0/Stream.ass?ApiKey=…` -> "ass".
fn url_extension(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next()?;
    let (_, ext) = path.rsplit('/').next()?.rsplit_once('.')?;
    (!ext.is_empty()).then(|| ext.to_owned())
}

/// Compared on the text itself, not a parsed URL: parsing drops spaces and
/// control characters that mpv would still see.
fn is_web_url(url: &str) -> bool {
    ["http://", "https://"].iter().any(|p| url.get(..p.len()).is_some_and(|start| start.eq_ignore_ascii_case(p)))
}

impl Client {
    /// `POST /Items/{id}/PlaybackInfo` with a direct-play-everything profile.
    pub async fn playback_info(&self, item_id: &str) -> Result<PlaybackStart> {
        self.playback_info_with(item_id, &PlaybackOptions::default())
            .await
    }

    pub async fn playback_info_with(
        &self,
        item_id: &str,
        opts: &PlaybackOptions,
    ) -> Result<PlaybackStart> {
        let s = self.require_session()?;
        let direct = !opts.force_transcode;
        let mut body = json!({
            "UserId": s.user_id,
            "DeviceProfile": device_profile(opts.max_streaming_bitrate, opts.force_transcode, opts.embedded_subtitles_as_files),
            "MaxStreamingBitrate": opts.max_streaming_bitrate.unwrap_or(UNLIMITED_BITRATE),
            "EnableDirectPlay": direct,
            "EnableDirectStream": direct,
            "EnableTranscoding": true,
            "AllowVideoStreamCopy": true,
            "AllowAudioStreamCopy": true,
            "AutoOpenLiveStream": true,
        });
        if let Value::Object(m) = &mut body {
            if let Some(v) = &opts.media_source_id {
                m.insert("MediaSourceId".into(), v.clone().into());
            }
            if let Some(v) = opts.audio_stream_index {
                m.insert("AudioStreamIndex".into(), v.into());
            }
            if let Some(v) = opts.subtitle_stream_index {
                m.insert("SubtitleStreamIndex".into(), v.into());
            } else if opts.embedded_subtitles_as_files {
                // None is played, so one in a format the server can't take
                // out doesn't make it refuse the whole video.
                m.insert("SubtitleStreamIndex".into(), (-1).into());
            }
            if let Some(v) = opts.start_time_ticks {
                m.insert("StartTimeTicks".into(), v.into());
            }
        }
        let rb = self
            .request(
                Method::POST,
                &format!("/Items/{}/PlaybackInfo", path_seg(item_id)),
            )
            .query(&[("userId", s.user_id.as_str())])
            .json(&body);
        let resp: PlaybackInfoResponse = self.send_json(rb).await?;
        if let Some(code) = resp.error_code.filter(|c| !c.is_empty()) {
            return Err(Error::Playback(code));
        }
        let source = match &opts.media_source_id {
            Some(id) => resp.media_sources.iter().find(|m| &m.id == id),
            None => resp.media_sources.first(),
        }
        .cloned()
        .ok_or_else(|| Error::Playback("no media source".into()))?;
        let play_session_id = resp.play_session_id.unwrap_or_default();

        // A forced transcode never takes the static file, even if the
        // server still offers it.
        let (stream_url, play_method) = if direct
            && (source.supports_direct_play || source.supports_direct_stream)
        {
            let mut q = url::form_urlencoded::Serializer::new(String::new());
            q.append_pair("static", "true");
            q.append_pair("mediaSourceId", &source.id);
            q.append_pair("deviceId", &self.device.device_id);
            if !play_session_id.is_empty() {
                q.append_pair("playSessionId", &play_session_id);
            }
            if let Some(tag) = &source.e_tag {
                q.append_pair("tag", tag);
            }
            q.append_pair(TOKEN_PARAM, &s.access_token);
            let url = format!(
                "{}/Videos/{}/stream?{}",
                self.base,
                path_seg(item_id),
                q.finish()
            );
            // Same static URL either way; the server only reports it
            // differently (a remuxed/streamed source is "DirectStream").
            let method = if source.supports_direct_play { PlayMethod::DirectPlay } else { PlayMethod::DirectStream };
            (url, method)
        } else if let Some(t) = source.transcoding_url.as_deref().filter(|t| !t.is_empty()) {
            (
                with_api_key(&self.absolute(t), &s.access_token),
                PlayMethod::Transcode,
            )
        } else if opts.force_transcode {
            return Err(Error::Playback("the server won't transcode this item".into()));
        } else {
            return Err(Error::Playback(
                "the server allows neither direct play nor transcoding for this item".into(),
            ));
        };

        let external_subtitles = source
            .media_streams
            .iter()
            .filter(|st| st.kind == StreamKind::Subtitle)
            .filter(|st| st.is_external || opts.embedded_subtitles_as_files)
            .filter_map(|st| {
                let url = st.delivery_url.as_deref().filter(|u| !u.is_empty())?;
                let url = if st.is_external_url { url.to_owned() } else { self.absolute(url) };
                // mpv opens much more than web addresses, and this one is
                // the server's choice.
                if !is_web_url(&url) {
                    return None;
                }
                Some(ExternalSubtitle {
                    index: st.index,
                    // The server may convert a track it takes out: the
                    // URL ends in the format it comes in.
                    codec: if st.is_external { st.codec.clone() } else { url_extension(&url).or_else(|| st.codec.clone()) },
                    url,
                    language: st.language.clone(),
                    title: if st.is_external {
                        st.display_title
                            .clone()
                            .or_else(|| st.title.clone())
                            .unwrap_or_else(|| format!("Subtitle {}", st.index))
                    } else {
                        st.title.clone().unwrap_or_default()
                    },
                    is_default: st.is_default,
                    is_forced: st.is_forced,
                    inside_video: !st.is_external,
                })
            })
            .collect();
        Ok(PlaybackStart {
            item_id: item_id.to_owned(),
            stream_url,
            play_session_id,
            media_source_id: source.id.clone(),
            play_method,
            media_source: source,
            external_subtitles,
            more_audio: Vec::new(),
        })
    }

    fn absolute(&self, url: &str) -> String {
        if url.starts_with("http://") || url.starts_with("https://") {
            url.to_owned()
        } else if url.starts_with('/') {
            format!("{}{}", self.base, url)
        } else {
            format!("{}/{}", self.base, url)
        }
    }

    /// `POST /Sessions/Playing`: playback started.
    pub async fn report_start(&self, p: &PlaybackProgress) -> Result<()> {
        self.writing(&p.item_id, self.report("/Sessions/Playing", p.body())).await
    }

    /// `POST /Sessions/Playing/Progress`: send every ~10 s and on
    /// pause/resume/seek.
    pub async fn report_progress(&self, p: &PlaybackProgress) -> Result<()> {
        self.report("/Sessions/Playing/Progress", p.body()).await?;
        self.memory.played_to(&p.item_id, p.position_ticks);
        Ok(())
    }

    /// `POST /Sessions/Playing/Stopped`: playback ended or was closed. The
    /// server stores the position as the resume point (or marks the item
    /// played when near the end).
    pub async fn report_stopped(&self, p: &PlaybackProgress) -> Result<()> {
        let mut body = p.body();
        if let Value::Object(m) = &mut body {
            m.remove("IsPaused");
            m.remove("CanSeek");
            m.insert("Failed".into(), false.into());
        }
        self.writing(&p.item_id, self.report("/Sessions/Playing/Stopped", body)).await?;
        self.memory.played_to(&p.item_id, p.position_ticks);
        Ok(())
    }

    /// `DELETE /Videos/ActiveEncodings`: the server needn't convert this
    /// stream any longer, although the video goes on in another.
    pub async fn stop_converting(&self, play_session_id: &str) -> Result<()> {
        self.require_session()?;
        let query = [("deviceId", self.device.device_id.as_str()), ("playSessionId", play_session_id)];
        self.send_empty(self.request(Method::DELETE, "/Videos/ActiveEncodings").query(&query)).await
    }

    async fn report(&self, path: &str, body: Value) -> Result<()> {
        self.require_session()?;
        self.send_empty(self.request(Method::POST, path).json(&body))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_key_appended_once() {
        assert_eq!(with_api_key("http://h/a.m3u8", "t"), "http://h/a.m3u8?ApiKey=t");
        assert_eq!(with_api_key("http://h/a?x=1", "t"), "http://h/a?x=1&ApiKey=t");
        assert_eq!(with_api_key("http://h/a?x=1&ApiKey=k", "t"), "http://h/a?x=1&ApiKey=k");
        assert_eq!(with_api_key("http://h/a?api_key=k", "t"), "http://h/a?api_key=k");
        assert_eq!(with_api_key("http://h/a?", "t"), "http://h/a?ApiKey=t");
        assert_eq!(with_api_key("http://h/a?x=1#f", "t"), "http://h/a?x=1&ApiKey=t#f");
        assert_eq!(with_api_key("http://h/a?apikey=k", "t"), "http://h/a?apikey=k");
    }

    #[test]
    fn profile_without_limit_is_unchanged() {
        let p = device_profile(None, false, false);
        assert_eq!(p["TranscodingProfiles"], json!([]));
        assert_eq!(p["MaxStreamingBitrate"], json!(UNLIMITED_BITRATE));
        assert_eq!(p, mpv_device_profile());
    }

    #[test]
    fn forced_transcode_profile_has_no_direct_play() {
        let p = device_profile(None, true, false);
        assert_eq!(p["DirectPlayProfiles"], json!([]));
        assert_eq!(p["TranscodingProfiles"].as_array().map(Vec::len), Some(1));
        assert_eq!(p["MaxStreamingBitrate"], json!(UNLIMITED_BITRATE));
    }
}
