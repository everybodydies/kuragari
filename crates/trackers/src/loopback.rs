//! A small web server on this computer for sign-ins in the browser: the
//! service sends the browser back to it with what the app needs.
//!
//! Connections are served concurrently, so an idle browser preconnect
//! neither stalls sign-in nor delays cancel/timeout.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;

use crate::{CancelHandle, Error, Result};

/// The port every sign-in uses: it is in the redirect URLs people register.
pub(crate) const DEFAULT_PORT: u16 = 47621;

const MAX_REQUEST: usize = 16 * 1024;
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(10);
/// Before listening again after that failed.
const REBIND_PAUSE: Duration = Duration::from_millis(250);
/// Connections served at once; more are closed straight away.
const MAX_CONNECTIONS: usize = 32;

const HTML: &str = "text/html; charset=utf-8";
const TEXT: &str = "text/plain; charset=utf-8";

/// A GET request addressed to this computer.
pub(crate) struct Request {
    url: url::Url,
    headers: Vec<(String, String)>,
}

impl Request {
    pub fn path(&self) -> &str {
        self.url.path()
    }

    pub fn param(&self, name: &str) -> Option<String> {
        self.url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned())
    }

    /// A header's value in small letters.
    pub fn header(&self, name: &str) -> Option<String> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.to_ascii_lowercase())
    }
}

/// What a request gets, and what the sign-in came to if that ends it.
pub(crate) struct Reply<T> {
    status: &'static str,
    content_type: &'static str,
    body: String,
    outcome: Option<Result<T>>,
}

impl<T> Reply<T> {
    pub fn text(status: &'static str, body: &str) -> Self {
        Reply { status, content_type: TEXT, body: body.to_owned(), outcome: None }
    }

    pub fn html(body: String) -> Self {
        Reply { status: "200 OK", content_type: HTML, body, outcome: None }
    }

    /// A page that says `message`.
    pub fn page(message: &str) -> Self {
        Self::html(page(message))
    }

    pub fn ends(self, outcome: Result<T>) -> Self {
        Reply { outcome: Some(outcome), ..self }
    }
}

/// Listens on this computer until the browser comes back.
#[derive(Debug)]
pub(crate) struct Loopback {
    v4: TcpListener,
    v6: Option<TcpListener>,
    port: u16,
}

impl Loopback {
    /// Binds `127.0.0.1` (and `[::1]` when available, since browsers may
    /// resolve `localhost` to either) on `port`, `0` for a free one. If the
    /// port is taken on `[::1]` by another program this fails, since a
    /// browser that prefers IPv6 would hand that program the sign-in.
    pub async fn bind(port: u16) -> Result<Self> {
        // With port 0 the IPv6 port may already be taken by chance: retry.
        let mut retries = if port == 0 { 4 } else { 0 };
        loop {
            match bind_pair(port).await {
                Ok((v4, v6, port)) => return Ok(Loopback { v4, v6, port }),
                Err(_) if retries > 0 => retries -= 1,
                Err(e) => return Err(e.into()),
            }
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Answers requests with `answer` until one ends the sign-in, `timeout`
    /// passes ([`Error::Timeout`]) or `cancel` is used
    /// ([`Error::Cancelled`]). The listener closes when this returns.
    ///
    /// Must be called inside a Tokio runtime: each connection is served on
    /// its own task (all of them are aborted when this returns).
    pub async fn serve<T: Send + 'static>(
        mut self,
        timeout: Duration,
        cancel: &CancelHandle,
        answer: impl Fn(&Request) -> Reply<T> + Send + Sync + 'static,
    ) -> Result<T> {
        let answer = Arc::new(answer);
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline);
        let mut conns = JoinSet::new();
        let mut broken = false;
        loop {
            tokio::select! {
                _ = &mut deadline => return Err(Error::Timeout),
                _ = cancel.cancelled() => return Err(Error::Cancelled),
                () = tokio::time::sleep(REBIND_PAUSE), if broken => broken = !self.rebind().await,
                accepted = self.accept(), if !broken => {
                    let stream = match accepted {
                        Ok(stream) => stream,
                        // One connection gone wrong, or the listeners
                        // themselves: iOS takes them from a suspended app.
                        Err(_) => {
                            broken = true;
                            continue;
                        }
                    };
                    // Too many open connections: the stream is dropped (closed).
                    if conns.len() < MAX_CONNECTIONS {
                        let (port, answer) = (self.port, answer.clone());
                        conns.spawn(tokio::time::timeout(CONNECTION_TIMEOUT, async move { handle(stream, port, &*answer).await }));
                    }
                }
                Some(done) = conns.join_next(), if !conns.is_empty() => {
                    // Other paths, bad requests, slow or broken clients: keep waiting.
                    if let Ok(Ok(Ok(Some(outcome)))) = done {
                        return outcome;
                    }
                }
            }
        }
    }

    /// Listens anew on the same port, and answers whether that worked.
    async fn rebind(&mut self) -> bool {
        // The port is only free once the old ones are closed.
        let Ok(spare) = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await else { return false };
        self.v4 = spare;
        self.v6 = None;
        let Ok((v4, v6, _)) = bind_pair(self.port).await else { return false };
        (self.v4, self.v6) = (v4, v6);
        true
    }

    async fn accept(&self) -> std::io::Result<TcpStream> {
        match &self.v6 {
            Some(v6) => tokio::select! {
                r = self.v4.accept() => r.map(|(s, _)| s),
                r = v6.accept() => r.map(|(s, _)| s),
            },
            None => self.v4.accept().await.map(|(s, _)| s),
        }
    }
}

/// Binds IPv4 and, where the system has IPv6, `[::1]` on the same port.
/// Only a missing/unsupported IPv6 stack is tolerated; `AddrInUse` (or any
/// other error) on `[::1]` is fatal.
async fn bind_pair(port: u16) -> std::io::Result<(TcpListener, Option<TcpListener>, u16)> {
    let v4 = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await?;
    let port = v4.local_addr()?.port();
    let v6 = match TcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, port))).await {
        Ok(l) => Some(l),
        Err(e) if ipv6_unavailable(&e) => None,
        Err(e) => return Err(e),
    };
    Ok((v4, v6, port))
}

fn ipv6_unavailable(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::{AddrNotAvailable, Unsupported};
    // EAFNOSUPPORT has no stable ErrorKind of its own on every platform.
    const EAFNOSUPPORT: [i32; 2] = [97, 10047]; // Linux, Windows (WSAEAFNOSUPPORT)
    matches!(e.kind(), AddrNotAvailable | Unsupported)
        || e.raw_os_error().is_some_and(|c| EAFNOSUPPORT.contains(&c))
}

/// 128 random bits as hex.
pub(crate) fn new_nonce() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|e| Error::Io(std::io::Error::other(format!("no OS randomness: {e}"))))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Compares without stopping at the first differing byte.
pub(crate) fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Handles one HTTP/1.x request. Returns `Some` once the flow is finished.
async fn handle<T>(mut stream: TcpStream, port: u16, answer: &impl Fn(&Request) -> Reply<T>) -> std::io::Result<Option<Result<T>>> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_REQUEST {
            respond(
                &mut stream,
                "431 Request Header Fields Too Large",
                "text/plain",
                "Too large",
            )
            .await?;
            return Ok(None);
        }
    }
    let head = String::from_utf8_lossy(&buf);
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next().unwrap_or_default().split(' ');
    let (method, target) = (
        request_line.next().unwrap_or_default(),
        request_line.next().unwrap_or_default(),
    );

    // Only answer requests addressed to our own host name: blocks DNS-rebinding
    // pages from feeding us a token.
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect();
    let host = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("host")).map(|(_, v)| v.to_ascii_lowercase());
    let allowed = [
        format!("localhost:{port}"),
        format!("127.0.0.1:{port}"),
        format!("[::1]:{port}"),
    ];
    if !host.is_some_and(|h| allowed.contains(&h)) {
        respond(
            &mut stream,
            "421 Misdirected Request",
            "text/plain",
            "Wrong host",
        )
        .await?;
        return Ok(None);
    }
    if method != "GET" {
        respond(
            &mut stream,
            "405 Method Not Allowed",
            "text/plain",
            "GET only",
        )
        .await?;
        return Ok(None);
    }
    let Ok(url) = url::Url::parse(&format!("http://localhost{target}")) else {
        respond(&mut stream, "400 Bad Request", "text/plain", "Bad request").await?;
        return Ok(None);
    };
    let reply = answer(&Request { url, headers });
    respond(&mut stream, reply.status, reply.content_type, &reply.body).await?;
    Ok(reply.outcome)
}

async fn respond(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\n\
         Content-Security-Policy: frame-ancestors 'none'\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.flush().await?;
    let _ = stream.shutdown().await;
    Ok(())
}

fn page(message: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Kuragari</title></head>\
         <body style=\"font-family:system-ui,sans-serif;text-align:center;padding-top:4em\">\
         <p>{message}</p></body></html>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn it_listens_again_on_the_same_port() {
        let mut login = Loopback::bind(0).await.unwrap();
        let port = login.port();
        assert!(login.rebind().await);
        assert_eq!(login.v4.local_addr().unwrap().port(), port);
        let (to, from) = tokio::join!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)), login.accept());
        assert!(to.is_ok() && from.is_ok());
    }
}
