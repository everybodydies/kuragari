//! Download-and-cache of the two community lists.
//!
//! Every list is stored as `<cache_dir>/<file>` with a small JSON sidecar
//! `<file>.meta.json` holding the ETag / Last-Modified validators and when we
//! last checked. A fresh file (checked less than `max_age` ago) is used as is;
//! a stale one is revalidated with a conditional GET; when the network fails
//! a stale copy is still used.
//!
//! A download only replaces the cache once it has been parsed successfully;
//! the copy it replaces is kept as `<file>.bak`, which [`read_parsed`] falls
//! back to if the cached file itself turns out unreadable.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};
use serde::{Deserialize, Serialize};

use crate::Error;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Meta {
    etag: Option<String>,
    last_modified: Option<String>,
    /// Unix seconds of the last successful check (200 or 304).
    checked_at: u64,
}

/// What happened to one list during `load`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchStatus {
    /// Cache was younger than `max_age`; no request made.
    Fresh,
    /// Server answered 304; cache still current.
    NotModified,
    /// A new copy was downloaded.
    Downloaded,
    /// The request failed; an older cached copy is used. The reason is in
    /// `LoadInfo::fribb_error` / `LoadInfo::anime_lists_error`.
    StaleFallback,
}

/// Checks a downloaded list: a cheap sniff, then a full parse (blocking).
#[derive(Clone, Copy)]
pub(crate) struct Validator {
    pub sniff: fn(&[u8]) -> bool,
    pub parses: fn(&[u8]) -> bool,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(suffix);
    PathBuf::from(p)
}

fn meta_path(path: &Path) -> PathBuf {
    with_suffix(path, ".meta.json")
}

pub(crate) fn backup_path(path: &Path) -> PathBuf {
    with_suffix(path, ".bak")
}

/// Reads and parses `path` (blocking). If that fails and a `.bak` copy
/// parses, uses it, and drops the sidecar and back-dates the broken file so
/// the next load downloads again instead of trusting it as fresh (without a
/// sidecar, freshness comes from the file's mtime).
pub(crate) fn read_parsed<T>(path: &Path, parse: fn(&[u8]) -> Result<T, Error>) -> Result<T, Error> {
    let primary = std::fs::read(path).map_err(Error::from).and_then(|b| parse(&b));
    let err = match primary {
        Ok(v) => return Ok(v),
        Err(e) => e,
    };
    match std::fs::read(backup_path(path)).map_err(Error::from).and_then(|b| parse(&b)) {
        Ok(v) => {
            let _ = std::fs::remove_file(meta_path(path));
            if let Ok(f) = std::fs::File::options().write(true).open(path) {
                let _ = f.set_modified(UNIX_EPOCH);
            }
            Ok(v)
        }
        Err(_) => Err(err),
    }
}

async fn read_meta(path: &Path) -> Option<Meta> {
    let bytes = tokio::fs::read(meta_path(path)).await.ok()?;
    serde_json::from_slice(&bytes).ok()
}

async fn file_age_secs(path: &Path) -> Option<u64> {
    let modified = tokio::fs::metadata(path).await.ok()?.modified().ok()?;
    Some(SystemTime::now().duration_since(modified).unwrap_or_default().as_secs())
}

/// Makes sure `path` holds a usable copy of `url`. Downloaded bytes must
/// pass `validate`, so an error page or a malformed upstream file never
/// replaces a good cache. On [`FetchStatus::StaleFallback`] the second value
/// is why the refresh failed.
pub(crate) async fn ensure(
    client: &reqwest::Client,
    url: &str,
    path: &Path,
    max_age: Duration,
    validate: Validator,
) -> Result<(FetchStatus, Option<String>), Error> {
    let exists = tokio::fs::try_exists(path).await.unwrap_or(false);
    let meta = if exists { read_meta(path).await } else { None };
    if exists {
        let age = match &meta {
            Some(m) => Some(now().saturating_sub(m.checked_at)),
            None => file_age_secs(path).await,
        };
        if age.is_some_and(|a| a < max_age.as_secs()) {
            return Ok((FetchStatus::Fresh, None));
        }
    }

    match download(client, url, path, exists.then_some(meta).flatten(), validate).await {
        Ok(status) => Ok((status, None)),
        Err(e) if exists => Ok((FetchStatus::StaleFallback, Some(e.to_string()))),
        Err(e) => Err(e),
    }
}

async fn download(
    client: &reqwest::Client,
    url: &str,
    path: &Path,
    meta: Option<Meta>,
    validate: Validator,
) -> Result<FetchStatus, Error> {
    let mut req = client.get(url);
    if let Some(m) = &meta {
        if let Some(etag) = &m.etag {
            req = req.header(IF_NONE_MATCH, etag);
        }
        if let Some(lm) = &m.last_modified {
            req = req.header(IF_MODIFIED_SINCE, lm);
        }
    }
    let resp = req.send().await?;
    if resp.status() == StatusCode::NOT_MODIFIED {
        let mut m = meta.unwrap_or_default();
        m.checked_at = now();
        write_meta(path, &m).await?;
        return Ok(FetchStatus::NotModified);
    }
    let resp = resp.error_for_status()?;
    let header = |name| {
        resp.headers()
            .get(name)
            .and_then(|v: &reqwest::header::HeaderValue| v.to_str().ok())
            .map(str::to_owned)
    };
    let new_meta = Meta {
        etag: header(ETAG),
        last_modified: header(LAST_MODIFIED),
        checked_at: now(),
    };
    let body = resp.bytes().await?;
    if !(validate.sniff)(&body) {
        return Err(Error::InvalidDownload(url.to_owned()));
    }

    // Parse and write on the blocking pool: the XML list is several MB.
    let path_owned = path.to_owned();
    let url_owned = url.to_owned();
    tokio::task::spawn_blocking(move || {
        if !(validate.parses)(&body) {
            return Err(Error::InvalidDownload(url_owned));
        }
        replace_file(&path_owned, &body)
    })
    .await
    .map_err(|e| Error::Task(e.to_string()))??;
    write_meta(path, &new_meta).await?;
    Ok(FetchStatus::Downloaded)
}

/// Writes `body` to `path` via a synced `.part` file and a rename, keeping
/// the previous copy as `.bak` (blocking).
fn replace_file(path: &Path, body: &[u8]) -> Result<(), Error> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = with_suffix(path, ".part");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(body)?;
        // Durable before it becomes the cache: after a power loss the file
        // must not be empty while its sidecar says it is fresh.
        f.sync_all()?;
    }
    if path.exists() {
        // Best effort: the backup is only a fallback.
        let _ = std::fs::copy(path, backup_path(path));
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

async fn write_meta(path: &Path, m: &Meta) -> Result<(), Error> {
    let bytes = serde_json::to_vec(m)?;
    tokio::fs::write(meta_path(path), bytes).await?;
    Ok(())
}

pub(crate) fn json_looks_valid(b: &[u8]) -> bool {
    b.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'[')
}

pub(crate) fn xml_looks_valid(b: &[u8]) -> bool {
    let head = &b[..b.len().min(4096)];
    head.windows(b"<anime-list".len()).any(|w| w == b"<anime-list")
}
