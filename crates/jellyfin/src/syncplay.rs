//! SyncPlay ("Watch Together"): shared playback groups.
//!
//! Written from the Jellyfin OpenAPI description (`/SyncPlay/*`,
//! `/GetUtcTime`) and the SyncPlay DTOs in `MediaBrowser.Model.SyncPlay`.
//!
//! How it fits together:
//! - The client opens the server websocket ([`Client::connect_socket`]):
//!   group updates and playback commands arrive there.
//! - Requests (`pause`, `seek`, `ready`, ...) are plain HTTP POSTs. The
//!   server answers them by sending commands to every member's websocket,
//!   each with a server time (`When`) at which to act.
//! - [`TimeSync`] estimates the offset between the local and the server
//!   clock from `/GetUtcTime`, so `When` can be turned into a local time.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use reqwest::Method;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use crate::client::{Client, path_seg};
use crate::error::Result;
use crate::models::null_default;

/// Server time, always UTC.
pub type ServerTime = Timestamp;

/// Parse a Jellyfin `DateTime`: RFC 3339, usually with seven fraction
/// digits (`2026-12-20T18:54:39.1234567Z`). A value without an offset is
/// taken as UTC.
pub fn parse_time(s: &str) -> Option<ServerTime> {
    s.parse().ok().or_else(|| TimeZone::UTC.to_timestamp(s.parse::<DateTime>().ok()?).ok())
}

/// [`format_time`] of this moment.
pub fn time_now() -> String {
    format_time(ServerTime::now())
}

/// Format a time the way the server expects it in request bodies.
pub fn format_time(t: ServerTime) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

fn de_time<'de, D: Deserializer<'de>>(de: D) -> std::result::Result<Option<ServerTime>, D::Error> {
    Ok(Option::<String>::deserialize(de)?.as_deref().and_then(parse_time))
}

macro_rules! wire_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
        #[non_exhaustive]
        pub enum $name {
            $($variant,)+
            /// A value this client does not know about.
            #[default]
            Unknown,
        }

        impl $name {
            pub fn parse(s: &str) -> Self {
                match s {
                    $(stringify!($variant) => $name::$variant,)+
                    _ => $name::Unknown,
                }
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
                // The server sends names; accept numbers too, just in case.
                Ok(match Value::deserialize(de)? {
                    Value::String(s) => $name::parse(&s),
                    Value::Number(n) => {
                        let all = [$($name::$variant),+];
                        n.as_u64()
                            .and_then(|i| all.get(i as usize).copied())
                            .unwrap_or($name::Unknown)
                    }
                    _ => $name::Unknown,
                })
            }
        }
    };
}

wire_enum! {
    /// State of a SyncPlay group.
    GroupState { Idle, Waiting, Paused, Playing }
}

wire_enum! {
    /// A command the server sends to every member of a group.
    CommandKind { Unpause, Pause, Stop, Seek }
}

wire_enum! {
    /// Why the group's play queue changed.
    QueueReason {
        NewPlaylist, SetCurrentItem, RemoveItems, MoveItem, Queue, QueueNext,
        NextItem, PreviousItem, RepeatMode, ShuffleMode,
    }
}

wire_enum! {
    /// Where [`Client::syncplay_queue`] adds items.
    QueueMode { Queue, QueueNext }
}

/// `GroupInfoDto`: a group as listed by `/SyncPlay/List`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct GroupInfo {
    #[serde(deserialize_with = "null_default")]
    pub group_id: String,
    #[serde(deserialize_with = "null_default")]
    pub group_name: String,
    pub state: GroupState,
    /// User names of the members (one per session, so names can repeat).
    #[serde(deserialize_with = "null_default")]
    pub participants: Vec<String>,
    #[serde(deserialize_with = "de_time")]
    pub last_updated_at: Option<ServerTime>,
}

/// `SendCommand`: what to do, and when (server time).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Command {
    #[serde(deserialize_with = "null_default")]
    pub group_id: String,
    #[serde(deserialize_with = "null_default")]
    pub playlist_item_id: String,
    #[serde(deserialize_with = "de_time")]
    pub when: Option<ServerTime>,
    pub position_ticks: Option<i64>,
    pub command: CommandKind,
    #[serde(deserialize_with = "de_time")]
    pub emitted_at: Option<ServerTime>,
}

/// One entry of the group's play queue.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct QueueItem {
    #[serde(deserialize_with = "null_default")]
    pub item_id: String,
    /// Unique per queue entry; the same item can be queued twice.
    #[serde(deserialize_with = "null_default")]
    pub playlist_item_id: String,
}

/// `PlayQueueUpdate`: the whole queue, sent whenever it changes.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct PlayQueue {
    pub reason: QueueReason,
    #[serde(deserialize_with = "de_time")]
    pub last_update: Option<ServerTime>,
    #[serde(deserialize_with = "null_default")]
    pub playlist: Vec<QueueItem>,
    /// Index into `playlist`, -1 when nothing is playing (also when the
    /// server leaves it out or sends `null`).
    #[serde(deserialize_with = "index_or_none")]
    pub playing_item_index: i32,
    #[serde(deserialize_with = "null_default")]
    pub start_position_ticks: i64,
    #[serde(deserialize_with = "null_default")]
    pub is_playing: bool,
}

impl Default for PlayQueue {
    fn default() -> Self {
        Self {
            reason: QueueReason::default(),
            last_update: None,
            playlist: Vec::new(),
            playing_item_index: -1,
            start_position_ticks: 0,
            is_playing: false,
        }
    }
}

/// An index where `null` means "none" (-1).
fn index_or_none<'de, D: Deserializer<'de>>(de: D) -> std::result::Result<i32, D::Error> {
    Ok(Option::<i32>::deserialize(de)?.unwrap_or(-1))
}

impl PlayQueue {
    /// The entry being played, if any.
    pub fn playing(&self) -> Option<&QueueItem> {
        usize::try_from(self.playing_item_index)
            .ok()
            .and_then(|i| self.playlist.get(i))
    }
}

/// A `SyncPlayGroupUpdate` message, by type.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum GroupUpdate {
    /// This session joined (or created) a group.
    GroupJoined(GroupInfo),
    /// This session left the group (the data is the group id).
    GroupLeft(String),
    /// Another user joined; the data is their name.
    UserJoined(String),
    UserLeft(String),
    StateUpdate { state: GroupState, reason: String },
    PlayQueue(PlayQueue),
    /// A request was made while not in a group.
    NotInGroup,
    GroupDoesNotExist,
    /// The user can't play something in the group's queue.
    LibraryAccessDenied,
    /// Any other update type, or a known one whose data did not decode
    /// (then the type name is followed by `: ` and the decode error), so a
    /// malformed queue is never mistaken for an empty one.
    Other(String),
}

impl GroupUpdate {
    /// Parse the `Data` of a `SyncPlayGroupUpdate` message:
    /// `{ "GroupId": ..., "Type": "...", "Data": ... }`.
    pub fn from_value(v: &Value) -> Self {
        let kind = v.get("Type").and_then(Value::as_str).unwrap_or_default();
        let data = v.get("Data").cloned().unwrap_or(Value::Null);
        let text = || data.as_str().unwrap_or_default().to_owned();
        match kind {
            "GroupJoined" => match serde_json::from_value(data) {
                Ok(info) => GroupUpdate::GroupJoined(info),
                Err(e) => GroupUpdate::Other(format!("{kind}: {e}")),
            },
            "GroupLeft" => GroupUpdate::GroupLeft(text()),
            "UserJoined" => GroupUpdate::UserJoined(text()),
            "UserLeft" => GroupUpdate::UserLeft(text()),
            "StateUpdate" => GroupUpdate::StateUpdate {
                state: data
                    .get("State")
                    .map(|s| GroupState::deserialize(s).unwrap_or_default())
                    .unwrap_or_default(),
                reason: data
                    .get("Reason")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            },
            "PlayQueue" => match serde_json::from_value(data) {
                Ok(q) => GroupUpdate::PlayQueue(q),
                Err(e) => GroupUpdate::Other(format!("{kind}: {e}")),
            },
            "NotInGroup" => GroupUpdate::NotInGroup,
            "GroupDoesNotExist" => GroupUpdate::GroupDoesNotExist,
            "LibraryAccessDenied" => GroupUpdate::LibraryAccessDenied,
            other => GroupUpdate::Other(other.to_owned()),
        }
    }
}

/// Body of `Buffering` and `Ready` requests: where this client is.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerState {
    /// Server time of the report (local time + clock offset).
    pub when: ServerTime,
    pub position_ticks: i64,
    pub is_playing: bool,
    pub playlist_item_id: String,
}

impl PlayerState {
    fn body(&self) -> Value {
        json!({
            "When": format_time(self.when),
            "PositionTicks": self.position_ticks.max(0),
            "IsPlaying": self.is_playing,
            "PlaylistItemId": self.playlist_item_id,
        })
    }
}

/// `/GetUtcTime`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct UtcTime {
    request_reception_time: String,
    response_transmission_time: String,
}

/// One clock measurement against the server.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeSample {
    /// Server clock minus local clock, in milliseconds.
    pub offset_ms: f64,
    /// Network round trip, excluding the server's processing time.
    pub rtt_ms: f64,
}

/// Keeps the best of the recent clock samples (lowest round trip, which
/// gives the most accurate offset), NTP style.
#[derive(Debug, Clone, Default)]
pub struct TimeSync {
    samples: Vec<TimeSample>,
}

impl TimeSync {
    const KEEP: usize = 8;

    /// How far a clock may drift between the oldest sample and the newest.
    const DRIFT_MS: f64 = 50.0;

    pub fn add(&mut self, s: TimeSample) {
        // The true offset lies within half a round trip of each sample. Where
        // two can't both be right, a clock was set: the older one is void.
        self.samples.retain(|old| (old.offset_ms - s.offset_ms).abs() <= (old.rtt_ms + s.rtt_ms) / 2.0 + Self::DRIFT_MS);
        if self.samples.len() == Self::KEEP {
            self.samples.remove(0);
        }
        self.samples.push(s);
    }

    pub fn is_synced(&self) -> bool {
        !self.samples.is_empty()
    }

    pub fn sample_count(&self) -> usize {
        self.samples.len()
    }

    fn best(&self) -> Option<TimeSample> {
        self.samples
            .iter()
            .copied()
            .min_by(|a, b| a.rtt_ms.total_cmp(&b.rtt_ms))
    }

    /// Server clock minus local clock (ms), 0 before the first sample.
    pub fn offset_ms(&self) -> f64 {
        self.best().map_or(0.0, |s| s.offset_ms)
    }

    /// Round trip of the best sample (ms), for `/SyncPlay/Ping`.
    pub fn rtt_ms(&self) -> f64 {
        self.best().map_or(0.0, |s| s.rtt_ms)
    }

    /// The server's current time.
    pub fn server_now(&self) -> ServerTime {
        self.to_server(SystemTime::now())
    }

    pub fn to_server(&self, local: SystemTime) -> ServerTime {
        let t = ServerTime::try_from(local).unwrap_or(ServerTime::MIN);
        t.saturating_add(self.offset()).unwrap_or(t)
    }

    pub fn to_local(&self, server: ServerTime) -> SystemTime {
        system_time(server.saturating_sub(self.offset()).unwrap_or(server))
    }

    /// From times the server names, so it can be anything: adding it with `+`
    /// would panic past the last date there is.
    fn offset(&self) -> SignedDuration {
        SignedDuration::from_micros((self.offset_ms() * 1000.0) as i64)
    }
}

fn system_time(t: ServerTime) -> SystemTime {
    let micros = t.as_microsecond();
    if micros >= 0 {
        UNIX_EPOCH + Duration::from_micros(micros as u64)
    } else {
        UNIX_EPOCH
    }
}

/// Offset and round trip from one `/GetUtcTime` exchange (all times in
/// ms since the epoch): `sent`/`received` local, the other two from the server.
pub fn time_sample(sent: f64, server_received: f64, server_sent: f64, received: f64) -> TimeSample {
    TimeSample {
        offset_ms: ((server_received - sent) + (server_sent - received)) / 2.0,
        rtt_ms: ((received - sent) - (server_sent - server_received)).max(0.0),
    }
}

fn epoch_ms(t: SystemTime) -> f64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

impl Client {
    async fn syncplay_post(&self, endpoint: &str, body: Option<Value>) -> Result<()> {
        self.require_session()?;
        let mut rb = self.request(Method::POST, &format!("/SyncPlay/{endpoint}"));
        rb = match body {
            Some(b) => rb.json(&b),
            // The server wants a JSON content type even with no fields.
            None => rb.json(&json!({})),
        };
        self.send_empty(rb).await
    }

    /// `GET /SyncPlay/List`: groups this user can join.
    pub async fn syncplay_groups(&self) -> Result<Vec<GroupInfo>> {
        self.require_session()?;
        self.send_json(self.request(Method::GET, "/SyncPlay/List")).await
    }

    /// `GET /SyncPlay/{id}`.
    pub async fn syncplay_group(&self, group_id: &str) -> Result<GroupInfo> {
        self.require_session()?;
        self.send_json(self.request(Method::GET, &format!("/SyncPlay/{}", path_seg(group_id))))
            .await
    }

    /// `POST /SyncPlay/New`: create a group and join it. Newer servers
    /// return the group; older ones return nothing (`None`), and the
    /// `GroupJoined` update on the websocket carries it.
    pub async fn syncplay_create(&self, name: &str) -> Result<Option<GroupInfo>> {
        self.require_session()?;
        let rb = self
            .request(Method::POST, "/SyncPlay/New")
            .json(&json!({ "GroupName": name }));
        let (endpoint, body) = self.send_text(rb).await?;
        if body.trim().is_empty() {
            return Ok(None);
        }
        serde_json::from_str(&body)
            .map(Some)
            .map_err(|source| crate::Error::Decode { endpoint, source })
    }

    /// `POST /SyncPlay/Join`.
    pub async fn syncplay_join(&self, group_id: &str) -> Result<()> {
        self.syncplay_post("Join", Some(json!({ "GroupId": group_id }))).await
    }

    /// `POST /SyncPlay/Leave`.
    pub async fn syncplay_leave(&self) -> Result<()> {
        self.syncplay_post("Leave", None).await
    }

    /// `POST /SyncPlay/SetNewQueue`: replace the queue and play
    /// `queue[index]` from `start_ticks`.
    pub async fn syncplay_set_queue(&self, item_ids: &[String], index: usize, start_ticks: i64) -> Result<()> {
        self.syncplay_post(
            "SetNewQueue",
            Some(json!({
                "PlayingQueue": item_ids,
                "PlayingItemPosition": index,
                "StartPositionTicks": start_ticks.max(0),
            })),
        )
        .await
    }

    /// `POST /SyncPlay/SetPlaylistItem`: jump to a queue entry.
    pub async fn syncplay_set_playlist_item(&self, playlist_item_id: &str) -> Result<()> {
        self.syncplay_post("SetPlaylistItem", Some(json!({ "PlaylistItemId": playlist_item_id })))
            .await
    }

    /// `POST /SyncPlay/Queue`: add items at the end or next.
    pub async fn syncplay_queue(&self, item_ids: &[String], mode: QueueMode) -> Result<()> {
        self.syncplay_post("Queue", Some(json!({ "ItemIds": item_ids, "Mode": mode })))
            .await
    }

    /// `POST /SyncPlay/RemoveFromPlaylist`.
    pub async fn syncplay_remove(&self, playlist_item_ids: &[String]) -> Result<()> {
        self.syncplay_post(
            "RemoveFromPlaylist",
            Some(json!({ "PlaylistItemIds": playlist_item_ids, "ClearPlaylist": false, "ClearPlayingItem": false })),
        )
        .await
    }

    /// `POST /SyncPlay/Unpause`.
    pub async fn syncplay_unpause(&self) -> Result<()> {
        self.syncplay_post("Unpause", None).await
    }

    /// `POST /SyncPlay/Pause`.
    pub async fn syncplay_pause(&self) -> Result<()> {
        self.syncplay_post("Pause", None).await
    }

    /// `POST /SyncPlay/Stop`: stop playback for the whole group.
    pub async fn syncplay_stop(&self) -> Result<()> {
        self.syncplay_post("Stop", None).await
    }

    /// `POST /SyncPlay/Seek`.
    pub async fn syncplay_seek(&self, position_ticks: i64) -> Result<()> {
        self.syncplay_post("Seek", Some(json!({ "PositionTicks": position_ticks.max(0) })))
            .await
    }

    /// `POST /SyncPlay/Buffering`: this client is loading / stalled.
    pub async fn syncplay_buffering(&self, state: &PlayerState) -> Result<()> {
        self.syncplay_post("Buffering", Some(state.body())).await
    }

    /// `POST /SyncPlay/Ready`: this client can play.
    pub async fn syncplay_ready(&self, state: &PlayerState) -> Result<()> {
        self.syncplay_post("Ready", Some(state.body())).await
    }

    /// `POST /SyncPlay/SetIgnoreWait`: when true the group does not wait
    /// for this client to buffer (e.g. it closed the player).
    pub async fn syncplay_set_ignore_wait(&self, ignore: bool) -> Result<()> {
        self.syncplay_post("SetIgnoreWait", Some(json!({ "IgnoreWait": ignore })))
            .await
    }

    /// `POST /SyncPlay/NextItem`. `playlist_item_id` is the entry that was
    /// playing, so the server ignores duplicates from several members.
    pub async fn syncplay_next(&self, playlist_item_id: &str) -> Result<()> {
        self.syncplay_post("NextItem", Some(json!({ "PlaylistItemId": playlist_item_id })))
            .await
    }

    /// `POST /SyncPlay/PreviousItem`.
    pub async fn syncplay_previous(&self, playlist_item_id: &str) -> Result<()> {
        self.syncplay_post("PreviousItem", Some(json!({ "PlaylistItemId": playlist_item_id })))
            .await
    }

    /// `POST /SyncPlay/Ping`: tells the group this client's latency, which
    /// the server uses to schedule commands far enough ahead.
    pub async fn syncplay_ping(&self, ping_ms: f64) -> Result<()> {
        self.syncplay_post("Ping", Some(json!({ "Ping": ping_ms.round().max(0.0) as i64 })))
            .await
    }

    /// `GET /GetUtcTime`: what the server's clock says.
    pub async fn server_time(&self) -> Result<ServerTime> {
        let t: UtcTime = self.send_json(self.request(Method::GET, "/GetUtcTime")).await?;
        parse_time(&t.response_transmission_time)
            .ok_or_else(|| crate::Error::Playback(format!("bad server time: {}", t.response_transmission_time)))
    }

    /// `GET /GetUtcTime`: one clock sample against the server.
    pub async fn time_sample(&self) -> Result<TimeSample> {
        let sent = epoch_ms(SystemTime::now());
        let t: UtcTime = self.send_json(self.request(Method::GET, "/GetUtcTime")).await?;
        let received = epoch_ms(SystemTime::now());
        let server_ms = |s: &str| {
            parse_time(s).map(|t| t.as_microsecond() as f64 / 1000.0).ok_or_else(|| {
                crate::Error::Playback(format!("bad server time: {s}"))
            })
        };
        Ok(time_sample(
            sent,
            server_ms(&t.request_reception_time)?,
            server_ms(&t.response_transmission_time)?,
            received,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_server_times() {
        let t = parse_time("2026-12-20T18:54:39.1234567Z").expect("time");
        assert_eq!(t.subsec_microsecond(), 123_456);
        assert!(parse_time("2026-12-20T18:54:39.5").is_some());
        assert!(parse_time("2026-12-20T18:54:39+01:00").is_some());
        assert!(parse_time("nope").is_none());
        assert_eq!(format_time(t), "2026-12-20T18:54:39.123Z");
    }

    #[test]
    fn enums_accept_names_numbers_and_unknowns() {
        let s: GroupState = serde_json::from_value(json!("Playing")).expect("state");
        assert_eq!(s, GroupState::Playing);
        let s: GroupState = serde_json::from_value(json!(1)).expect("state");
        assert_eq!(s, GroupState::Waiting);
        let s: CommandKind = serde_json::from_value(json!("Rewind")).expect("kind");
        assert_eq!(s, CommandKind::Unknown);
        assert_eq!(serde_json::to_value(QueueMode::QueueNext).ok(), Some(json!("QueueNext")));
    }

    #[test]
    fn group_updates() {
        let joined = GroupUpdate::from_value(&json!({
            "GroupId": "g1", "Type": "GroupJoined",
            "Data": { "GroupId": "g1", "GroupName": "Movie night", "State": "Idle",
                      "Participants": ["mia"], "LastUpdatedAt": "2026-12-20T18:00:00.0000000Z" }
        }));
        let GroupUpdate::GroupJoined(info) = joined else { panic!("not joined") };
        assert_eq!(info.group_name, "Movie night");
        assert_eq!(info.participants, vec!["mia".to_string()]);

        let queue = GroupUpdate::from_value(&json!({
            "GroupId": "g1", "Type": "PlayQueue",
            "Data": { "Reason": "NewPlaylist", "LastUpdate": "2026-12-20T18:00:00Z",
                      "Playlist": [{ "ItemId": "a", "PlaylistItemId": "pa" }, { "ItemId": "b", "PlaylistItemId": "pb" }],
                      "PlayingItemIndex": 1, "StartPositionTicks": 50000000, "IsPlaying": true,
                      "ShuffleMode": "Sorted", "RepeatMode": "RepeatNone" }
        }));
        let GroupUpdate::PlayQueue(q) = queue else { panic!("not a queue") };
        assert_eq!(q.reason, QueueReason::NewPlaylist);
        assert_eq!(q.playing().map(|i| i.item_id.as_str()), Some("b"));

        let state = GroupUpdate::from_value(&json!({
            "GroupId": "g1", "Type": "StateUpdate", "Data": { "State": "Waiting", "Reason": "Buffer" }
        }));
        assert_eq!(state, GroupUpdate::StateUpdate { state: GroupState::Waiting, reason: "Buffer".into() });
        assert_eq!(
            GroupUpdate::from_value(&json!({ "GroupId": "g1", "Type": "UserJoined", "Data": "kim" })),
            GroupUpdate::UserJoined("kim".into())
        );
        assert_eq!(
            GroupUpdate::from_value(&json!({ "Type": "Something", "Data": null })),
            GroupUpdate::Other("Something".into())
        );
    }

    #[test]
    fn commands() {
        let c: Command = serde_json::from_value(json!({
            "GroupId": "g1", "PlaylistItemId": "pa", "When": "2026-12-20T18:00:01.5Z",
            "PositionTicks": 600000000, "Command": "Unpause", "EmittedAt": "2026-12-20T18:00:01Z"
        }))
        .expect("command");
        assert_eq!(c.command, CommandKind::Unpause);
        assert_eq!(c.position_ticks, Some(600_000_000));
        assert!(c.when.is_some());
    }

    #[test]
    fn a_server_with_an_impossible_clock_is_survived() {
        for offset_ms in [1e300, -1e300, f64::NAN, 3e14, -3e14] {
            let mut sync = TimeSync::default();
            sync.add(TimeSample { offset_ms, rtt_ms: 1.0 });
            for t in [ServerTime::MIN, ServerTime::MAX, ServerTime::UNIX_EPOCH] {
                sync.to_local(t);
            }
            sync.to_server(SystemTime::now());
        }
    }

    #[test]
    fn clock_offset() {
        // Server is 1000 ms ahead, 40 ms each way, 2 ms processing.
        let s = time_sample(10_000.0, 11_040.0, 11_042.0, 10_082.0);
        assert!((s.offset_ms - 1000.0).abs() < 0.01);
        assert!((s.rtt_ms - 80.0).abs() < 0.01);

        let mut sync = TimeSync::default();
        sync.add(TimeSample { offset_ms: 900.0, rtt_ms: 300.0 });
        sync.add(s);
        assert_eq!(sync.offset_ms(), 1000.0);
        let now = SystemTime::now();
        let back = sync.to_local(sync.to_server(now));
        let diff = back.duration_since(now).unwrap_or_else(|e| e.duration());
        assert!(diff < Duration::from_millis(1));
    }

    #[test]
    fn a_clock_that_was_set_counts_at_once() {
        let mut sync = TimeSync::default();
        for _ in 0..TimeSync::KEEP {
            sync.add(TimeSample { offset_ms: 5000.0, rtt_ms: 10.0 });
        }
        // This computer's clock was corrected by 5 s. The connection is
        // slower than before, which must not make the old samples win.
        sync.add(TimeSample { offset_ms: 20.0, rtt_ms: 80.0 });
        assert_eq!((sync.offset_ms(), sync.sample_count()), (20.0, 1));

        // A slow answer that the others don't contradict changes nothing.
        sync.add(TimeSample { offset_ms: 300.0, rtt_ms: 700.0 });
        assert_eq!((sync.offset_ms(), sync.sample_count()), (20.0, 2));
    }
}
