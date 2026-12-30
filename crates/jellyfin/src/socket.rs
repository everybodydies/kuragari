//! The server websocket (`/socket`): server-pushed messages such as
//! SyncPlay commands and group updates.
//!
//! The server sends `ForceKeepAlive` with a timeout in seconds; the client
//! must then send `KeepAlive` at least every half of that, or the server
//! drops the connection. [`Socket::next`] does this on its own.
//!
//! The server answers every `KeepAlive` with one, so once keep-alives run
//! something arrives at least every half timeout. If nothing at all has
//! arrived for 1.5 times the timeout, the connection is taken as dead (lost
//! after sleep, a network change or a NAT timeout, where TCP can take many
//! minutes to notice) and [`Socket::next`] returns an error; reconnect then.

use std::time::Duration;

use tokio::time::Instant;

use futures_util::{SinkExt, StreamExt};
use reqwest::{StatusCode, header};
use serde_json::{Value, json};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::{client::generate_key, derive_accept_key};
use tokio_tungstenite::tungstenite::{self, Message, protocol::Role};

use crate::client::Client;
use crate::error::{Error, Result};
use crate::models::UserData;
use crate::syncplay::{Command, GroupUpdate};

/// A message from the server.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SocketMessage {
    SyncPlayCommand(Command),
    SyncPlayGroupUpdate(GroupUpdate),
    /// The user marked, started or stopped something, on any device, this one
    /// included. The server says nothing of a pause or of how far a video is.
    /// With it come the seasons and folders whose counts changed.
    UserDataChanged(Vec<UserData>),
    /// Anything else (`Play`, `LibraryChanged`, ...).
    Other { kind: String, data: Value },
}

impl SocketMessage {
    /// Parse one text frame: `{ "MessageType": "...", "Data": ..., "MessageId": "..." }`.
    /// Returns `None` for frames that are not messages, and for keep-alives.
    pub fn parse(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        let kind = v.get("MessageType")?.as_str()?.to_owned();
        let data = v.get("Data").cloned().unwrap_or(Value::Null);
        Some(match kind.as_str() {
            // A command that doesn't decode is passed on as `Other` (kind
            // "SyncPlayCommand", raw data), so it can be logged, not lost.
            "SyncPlayCommand" => match serde_json::from_value(data.clone()) {
                Ok(c) => SocketMessage::SyncPlayCommand(c),
                Err(_) => SocketMessage::Other { kind, data },
            },
            "UserDataChanged" => {
                let list = data.get("UserDataList").cloned().unwrap_or(Value::Null);
                match serde_json::from_value(list) {
                    Ok(list) => SocketMessage::UserDataChanged(list),
                    Err(_) => SocketMessage::Other { kind, data },
                }
            }
            "SyncPlayGroupUpdate" => SocketMessage::SyncPlayGroupUpdate(GroupUpdate::from_value(&data)),
            _ => SocketMessage::Other { kind, data },
        })
    }
}

/// How long the websocket handshake may take in total.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);

/// An open websocket to the server.
pub struct Socket {
    ws: WebSocketStream<reqwest::Upgraded>,
    keepalive: Option<tokio::time::Interval>,
    /// When the last frame of any kind arrived.
    last_rx: Instant,
    /// Silence after which the connection counts as dead; set from
    /// `ForceKeepAlive`.
    dead_after: Option<Duration>,
}

impl std::fmt::Debug for Socket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Socket").finish_non_exhaustive()
    }
}

impl Client {
    /// Open the server websocket for the signed-in session. Messages for
    /// this device (SyncPlay included) arrive on it.
    ///
    /// The handshake is made with reqwest and the client given to
    /// [`Client::with_socket_http`] (set up by [`Client::new`]), so custom
    /// TLS roots and proxies apply here too; tungstenite takes over after it.
    /// The token goes only in the `Authorization` header, which the server
    /// reads first, not in the URL. The handshake fails after 20 s.
    pub async fn connect_socket(&self) -> Result<Socket> {
        self.require_session()?;
        // The websocket handshake needs HTTP/1.1; the API client may use h2.
        let http = match &self.ws_http {
            Some(h) => h.clone(),
            None => reqwest::Client::builder()
                .http1_only()
                .user_agent(format!("{}/{}", self.device.client, self.device.version))
                .connect_timeout(Duration::from_secs(10))
                .build()?,
        };
        let handshake = async {
            let key = generate_key();
            let resp = http
                .get(format!("{}/socket", self.base))
                .query(&[("deviceId", self.device.device_id.as_str())])
                .header(header::AUTHORIZATION, self.auth_header())
                .header(header::CONNECTION, "Upgrade")
                .header(header::UPGRADE, "websocket")
                .header(header::SEC_WEBSOCKET_VERSION, "13")
                .header(header::SEC_WEBSOCKET_KEY, &key)
                .send()
                .await?;
            check_handshake(&resp, &key)?;
            let stream = resp.upgrade().await?;
            Ok::<_, Error>(WebSocketStream::from_raw_socket(stream, Role::Client, None).await)
        };
        let ws = tokio::time::timeout(HANDSHAKE_TIMEOUT, handshake)
            .await
            .map_err(|_| Error::Socket("the handshake timed out".into()))??;
        Ok(Socket { ws, keepalive: None, last_rx: Instant::now(), dead_after: None })
    }
}

/// Whether the server switched to a websocket, and did so for this `key`: a
/// proxy could answer with an old response or ignore the upgrade.
fn check_handshake(resp: &reqwest::Response, key: &str) -> Result<()> {
    match resp.status() {
        StatusCode::SWITCHING_PROTOCOLS => {}
        StatusCode::UNAUTHORIZED => return Err(Error::Unauthorized),
        status => return Err(Error::Socket(format!("the server answered HTTP {status}"))),
    }
    let header = |name| resp.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or_default();
    if !header(header::UPGRADE).eq_ignore_ascii_case("websocket")
        || header(header::SEC_WEBSOCKET_ACCEPT) != derive_accept_key(key.as_bytes())
    {
        return Err(Error::Socket("the server's answer to the handshake is wrong".into()));
    }
    Ok(())
}

fn socket_error(e: tungstenite::Error) -> Error {
    Error::Socket(e.to_string())
}

impl Socket {
    /// The next server message. Answers keep-alives in between. `None`
    /// once the connection is closed; an error when it failed or has been
    /// silent for too long (see the module docs). Cancel-safe: it can sit
    /// in a `select!` loop.
    pub async fn next(&mut self) -> Option<Result<SocketMessage>> {
        loop {
            let deadline = self.dead_after.map(|d| self.last_rx + d);
            let frame = match (self.keepalive.as_mut(), deadline) {
                (Some(interval), Some(deadline)) => tokio::select! {
                    frame = self.ws.next() => frame,
                    _ = interval.tick() => {
                        if let Err(e) = self.send_keepalive().await {
                            return Some(Err(e));
                        }
                        continue;
                    }
                    _ = tokio::time::sleep_until(deadline) => {
                        let secs = self.dead_after.unwrap_or_default().as_secs();
                        return Some(Err(Error::Socket(format!(
                            "nothing received from the server for {secs} s; the connection is presumed dead"
                        ))));
                    }
                },
                _ => self.ws.next().await,
            };
            self.last_rx = Instant::now();
            let text = match frame? {
                Ok(Message::Text(t)) => t,
                Ok(Message::Close(_)) => return None,
                Ok(_) => continue,
                Err(e) => return Some(Err(socket_error(e))),
            };
            let Some(msg) = SocketMessage::parse(&text) else { continue };
            if let SocketMessage::Other { kind, data } = &msg {
                match kind.as_str() {
                    "ForceKeepAlive" => {
                        let secs = data.as_f64().filter(|s| s.is_finite() && *s > 1.0).unwrap_or(60.0).min(3600.0);
                        let period = Duration::from_secs_f64(secs / 2.0);
                        self.dead_after = Some(Duration::from_secs_f64(secs * 1.5));
                        let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
                        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                        self.keepalive = Some(interval);
                        if let Err(e) = self.send_keepalive().await {
                            return Some(Err(e));
                        }
                        continue;
                    }
                    "KeepAlive" => continue,
                    _ => {}
                }
            }
            return Some(Ok(msg));
        }
    }

    async fn send_keepalive(&mut self) -> Result<()> {
        let msg = json!({ "MessageType": "KeepAlive" }).to_string();
        self.ws.send(Message::text(msg)).await.map_err(socket_error)
    }

    /// Close the connection.
    pub async fn close(mut self) {
        let _ = SinkExt::close(&mut self.ws).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_messages() {
        let m = SocketMessage::parse(r#"{"MessageType":"ForceKeepAlive","Data":60,"MessageId":"x"}"#);
        assert_eq!(m, Some(SocketMessage::Other { kind: "ForceKeepAlive".into(), data: json!(60) }));
        let m = SocketMessage::parse(
            r#"{"MessageType":"SyncPlayGroupUpdate","Data":{"GroupId":"g","Type":"UserLeft","Data":"kim"}}"#,
        );
        assert_eq!(m, Some(SocketMessage::SyncPlayGroupUpdate(GroupUpdate::UserLeft("kim".into()))));
        let m = SocketMessage::parse(
            r#"{"MessageType":"UserDataChanged","Data":{"UserId":"u","UserDataList":[{"ItemId":"e","PlaybackPositionTicks":5,"Played":false}]}}"#,
        );
        let e = UserData { item_id: Some("e".into()), playback_position_ticks: 5, ..Default::default() };
        assert_eq!(m, Some(SocketMessage::UserDataChanged(vec![e])));
        assert!(SocketMessage::parse("not json").is_none());
    }
}
