//! A way for mpv to a server whose certificate only the user trusts.
//!
//! mpv can be told to trust an issuer or to check nothing, but not to trust one
//! certificate. So it gets an address on this device instead, and what it asks for there is
//! fetched from the server here, with the certificate checked like everywhere else.
//! Every other server it still asks itself.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use hyper::body::Incoming;
use hyper::header::{self, HeaderMap, HeaderName};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::TcpListener;
use tokio::runtime::Handle;
use url::Url;

use crate::{For, Server, secure, trusted};

/// What mpv asks with, and what it needs to know of the answer.
const ASKED: [HeaderName; 5] = [header::RANGE, header::USER_AGENT, header::ACCEPT, header::IF_RANGE, header::ACCEPT_LANGUAGE];
const ANSWERED: [HeaderName; 7] = [
    header::CONTENT_TYPE,
    header::CONTENT_LENGTH,
    header::CONTENT_RANGE,
    header::ACCEPT_RANGES,
    header::CONTENT_ENCODING,
    header::LAST_MODIFIED,
    header::ETAG,
];
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

struct Relay {
    port: u16,
    /// By the secret part of the address it is asked at, so that no other program
    /// here can use it.
    servers: Mutex<HashMap<String, To>>,
}

#[derive(Clone)]
struct To {
    server: Server,
    /// With its login for a proxy, if it has one.
    origin: Url,
    http: reqwest::Client,
}

static RELAY: OnceLock<Relay> = OnceLock::new();

/// The address mpv is to open for `url`: the same one, unless only the user
/// trusts its server.
pub fn address(rt: &Handle, url: &str) -> String {
    let Some(server) = Server::of(url).filter(|s| trusted(s).is_some()) else { return url.to_owned() };
    match through(rt, server, url) {
        Ok(address) => address,
        // mpv refuses the certificate then, and says that the video can't be opened.
        Err(e) => {
            log::warn!("no way for mpv to the server: {e}");
            url.to_owned()
        }
    }
}

type Failed = Box<dyn std::error::Error + Send + Sync>;

fn through(rt: &Handle, server: Server, url: &str) -> Result<String, Failed> {
    let mut url = Url::parse(url)?;
    let relay = match RELAY.get() {
        Some(relay) => relay,
        None => {
            let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
            let port = listener.local_addr()?.port();
            let made = Relay { port, servers: Mutex::default() };
            if RELAY.set(made).is_ok() {
                rt.spawn(listen(listener, port));
            }
            RELAY.get().ok_or("it didn't start")?
        }
    };
    let mut origin = url.clone();
    origin.set_path("");
    origin.set_query(None);
    origin.set_fragment(None);
    let mut servers = relay.servers.lock().unwrap_or_else(PoisonError::into_inner);
    let secret = match servers.iter().find(|(_, to)| to.origin == origin) {
        Some((secret, _)) => secret.clone(),
        None => {
            let mut bytes = [0u8; 16];
            getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
            let secret: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            let own = server.clone();
            // mpv would go to another server by itself, past the check.
            let redirects = reqwest::redirect::Policy::custom(move |to| {
                let stays = to.previous().len() < 5 && Server::of(to.url().as_str()).as_ref() == Some(&own);
                if stays { to.follow() } else { to.stop() }
            });
            let builder = reqwest::Client::builder().connect_timeout(CONNECT_TIMEOUT).referer(false).no_gzip().redirect(redirects);
            let http = secure(builder, For::Server(server.clone())).build()?;
            servers.insert(secret.clone(), To { server, origin, http });
            secret
        }
    };
    url.set_path(&format!("/{secret}{}", url.path()));
    url.set_scheme("http").map_err(|()| "the address can't be changed")?;
    url.set_host(Some("127.0.0.1"))?;
    url.set_port(Some(relay.port)).map_err(|()| "the address can't be changed")?;
    // The relay has them.
    url.set_username("").and_then(|()| url.set_password(None)).map_err(|()| "the address can't be changed")?;
    Ok(url.into())
}

/// Lets go of the connections to `server`, and of the way there.
pub fn forget(server: &Server) {
    if let Some(relay) = RELAY.get() {
        relay.servers.lock().unwrap_or_else(PoisonError::into_inner).retain(|_, to| to.server != *server);
    }
}

/// Answers on `port` for as long as the app runs. iOS takes the port away while the app
/// is asleep: then it is opened again.
async fn listen(first: std::net::TcpListener, port: u16) {
    let mut listener = first.set_nonblocking(true).and_then(|()| TcpListener::from_std(first));
    loop {
        match &listener {
            Ok(open) => match open.accept().await {
                Ok((stream, _)) => {
                    tokio::spawn(async move {
                        let serves = hyper::server::conn::http1::Builder::new()
                            .timer(TokioTimer::new())
                            .serve_connection(TokioIo::new(stream), service_fn(answer));
                        if let Err(e) = serves.await {
                            log::debug!("mpv's way to the server: {e}");
                        }
                    });
                    continue;
                }
                Err(e) => log::debug!("mpv's way to the server is opened again: {e}"),
            },
            Err(e) => log::warn!("mpv's way to the server can't be opened: {e}"),
        }
        // The port is only free once the old one is gone.
        listener = Err(std::io::ErrorKind::NotConnected.into());
        tokio::time::sleep(Duration::from_millis(200)).await;
        if let Ok(open) = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await {
            listener = Ok(open);
        }
    }
}

async fn answer(asked: Request<Incoming>) -> Result<Response<reqwest::Body>, Infallible> {
    Ok(fetch(&asked).await.unwrap_or_else(|status| {
        let mut response = Response::new(reqwest::Body::default());
        *response.status_mut() = status;
        response
    }))
}

async fn fetch(asked: &Request<Incoming>) -> Result<Response<reqwest::Body>, StatusCode> {
    if !matches!(*asked.method(), Method::GET | Method::HEAD) {
        return Err(StatusCode::METHOD_NOT_ALLOWED);
    }
    let path = asked.uri().path_and_query().map_or("/", |p| p.as_str());
    let (secret, rest) = path.trim_start_matches('/').split_once('/').ok_or(StatusCode::NOT_FOUND)?;
    let to = RELAY
        .get()
        .and_then(|relay| relay.servers.lock().unwrap_or_else(PoisonError::into_inner).get(secret).cloned())
        .ok_or(StatusCode::NOT_FOUND)?;
    let (path, query) = rest.split_once('?').map_or((rest, None), |(p, q)| (p, Some(q)));
    // Only its path and query are mpv's, so it is always this server.
    let mut url = to.origin.clone();
    url.set_path(path);
    url.set_query(query);
    let answer = to.http.request(asked.method().clone(), url).headers(only(asked.headers(), &ASKED)).send().await.map_err(|e| {
        log::warn!("mpv's way to the server: {}", e.without_url());
        StatusCode::BAD_GATEWAY
    })?;
    if answer.status().is_redirection() {
        return Err(StatusCode::BAD_GATEWAY);
    }
    let mut response = Response::new(reqwest::Body::default());
    *response.status_mut() = answer.status();
    *response.headers_mut() = only(answer.headers(), &ANSWERED);
    *response.body_mut() = answer.into();
    Ok(response)
}

fn only(headers: &HeaderMap, names: &[HeaderName]) -> HeaderMap {
    names.iter().filter_map(|n| Some((n.clone(), headers.get(n)?.clone()))).collect()
}
