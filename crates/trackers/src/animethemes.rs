//! AnimeThemes: the opening and ending songs of anime, without an account.
//!
//! Docs: <https://api-docs.animethemes.moe/graphql/>. Requests are `POST`s with
//! `{ "query", "variables" }`, answered at the address below since December 2026
//! (the older JSON API is gone). 90 a minute are allowed, as its
//! `x-ratelimit-limit` header says.
//!
//! Measured in December 2026 with AniList's 150 most popular anime: it knows
//! nearly all of them, every song has a name, two of three an artist, and next to
//! none a link to a streaming service, so links aren't asked for.

use reach::Reach;
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::json;

use crate::error::retry_after_header;
use crate::limit::Gate;
use crate::{AppInfo, Error, Result};

pub const DEFAULT_BASE_URL: &str = "https://graphql.animethemes.moe/";

/// Most anime one request may ask for.
const IDS_MAX: usize = 100;

const THEMES: &str = "query($ids:[Int!]){filterAnimeByExternalSite(site:ANILIST,id:$ids){\
    title{romaji english}resourcesV2{site externalId}\
    themes{type sequence group{name}entries{episodes}\
    song{title{romaji native}staff{role artist{name{main}}}}}}}";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeKind {
    Opening,
    Ending,
    /// Played in the middle of an episode.
    Insert,
}

/// One opening or ending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    pub kind: ThemeKind,
    /// `None` when the anime has only one of its kind.
    pub number: Option<u32>,
    /// Which showing it is from ("English Version"), if not the usual one.
    pub group: Option<String>,
    /// As written there: "1-12", "1, 3-5", "13-" while it still runs. One for each cut.
    pub episodes: Vec<String>,
    pub title: String,
    pub artists: Vec<String>,
}

/// The songs of one AniList entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimeSongs {
    pub anilist_id: u64,
    pub title: String,
    pub themes: Vec<Theme>,
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    gate: Gate,
}

impl Client {
    pub fn new(app: &AppInfo) -> Self {
        Self::at(app, DEFAULT_BASE_URL)
    }

    /// Another server, for tests.
    pub fn at(app: &AppInfo, base: &str) -> Self {
        Client { http: crate::http_client(app), base: base.into(), gate: Gate::default() }
    }

    pub fn reach(&self) -> &Reach {
        &self.gate.reach
    }

    /// The songs of these AniList entries, in their order. One it doesn't know is
    /// left out.
    pub async fn songs(&self, anilist_ids: &[u64]) -> Result<Vec<AnimeSongs>> {
        let ids: Vec<i32> = anilist_ids.iter().filter_map(|id| i32::try_from(*id).ok()).take(IDS_MAX).collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let found = self.gate.pass(self.ask(&ids)).await?;
        let mut songs: Vec<AnimeSongs> = Vec::new();
        for id in ids {
            let known = |a: &&Anime| a.resources.iter().any(|r| r.site.as_deref() == Some("ANILIST") && r.external_id == Some(i64::from(id)));
            if let Some(anime) = found.iter().find(known)
                && !songs.iter().any(|s| s.anilist_id == id as u64)
            {
                songs.push(anime.songs(id as u64));
            }
        }
        Ok(songs)
    }

    async fn ask(&self, ids: &[i32]) -> Result<Vec<Anime>> {
        let body = json!({ "query": THEMES, "variables": { "ids": ids } });
        let answer = self.http.post(&self.base).header("Accept", "application/json").json(&body).send().await?;
        let status = answer.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(Error::RateLimited { retry_after: retry_after_header(answer.headers()) });
        }
        if !status.is_success() {
            return Err(Error::Http { status: status.as_u16(), message: status.canonical_reason().unwrap_or_default().into() });
        }
        let answer: Answer = answer.json().await?;
        match (answer.data.and_then(|d| d.anime), answer.errors.into_iter().next()) {
            (Some(anime), _) => Ok(anime),
            (None, Some(e)) => Err(Error::Decode(e.message)),
            (None, None) => Err(Error::Decode("no data".into())),
        }
    }
}

#[derive(Deserialize)]
struct Answer {
    data: Option<Data>,
    #[serde(default)]
    errors: Vec<Failure>,
}

#[derive(Deserialize)]
struct Failure {
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
struct Data {
    #[serde(rename = "filterAnimeByExternalSite")]
    anime: Option<Vec<Anime>>,
}

#[derive(Deserialize)]
struct Anime {
    title: Option<Names>,
    #[serde(rename = "resourcesV2", default)]
    resources: Vec<Resource>,
    #[serde(default)]
    themes: Vec<RawTheme>,
}

#[derive(Deserialize)]
struct Names {
    romaji: Option<String>,
    #[serde(default)]
    english: Option<String>,
    #[serde(default)]
    native: Option<String>,
}

/// The first that says something.
fn first(names: [&Option<String>; 2]) -> Option<String> {
    names.into_iter().flatten().map(|n| n.trim()).find(|n| !n.is_empty()).map(Into::into)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Resource {
    site: Option<String>,
    external_id: Option<i64>,
}

#[derive(Deserialize)]
struct RawTheme {
    #[serde(rename = "type")]
    kind: Option<String>,
    sequence: Option<u32>,
    group: Option<Group>,
    #[serde(default)]
    entries: Vec<Entry>,
    song: Option<Song>,
}

#[derive(Deserialize)]
struct Group {
    name: Option<String>,
}

#[derive(Deserialize)]
struct Entry {
    episodes: Option<String>,
}

#[derive(Deserialize)]
struct Song {
    title: Option<Names>,
    #[serde(default)]
    staff: Vec<Staff>,
}

#[derive(Deserialize)]
struct Staff {
    role: Option<String>,
    artist: Option<Artist>,
}

#[derive(Deserialize)]
struct Artist {
    name: Option<ArtistName>,
}

#[derive(Deserialize)]
struct ArtistName {
    main: Option<String>,
}

impl Anime {
    fn songs(&self, anilist_id: u64) -> AnimeSongs {
        let title = self.title.as_ref().and_then(|t| first([&t.english, &t.romaji])).unwrap_or_default();
        AnimeSongs { anilist_id, title, themes: self.themes.iter().filter_map(RawTheme::read).collect() }
    }
}

impl RawTheme {
    /// `None` for a song that nobody has named yet.
    fn read(&self) -> Option<Theme> {
        let kind = match self.kind.as_deref()? {
            "OP" => ThemeKind::Opening,
            "ED" => ThemeKind::Ending,
            "IN" => ThemeKind::Insert,
            _ => return None,
        };
        let song = self.song.as_ref()?;
        let title = song.title.as_ref().and_then(|t| first([&t.romaji, &t.native]))?;
        let performs = |s: &&Staff| matches!(s.role.as_deref(), Some("Performance" | "Featuring"));
        let mut artists: Vec<String> = Vec::new();
        for s in song.staff.iter().filter(performs) {
            let name = s.artist.as_ref().and_then(|a| a.name.as_ref()?.main.as_deref()).unwrap_or_default().trim();
            if !name.is_empty() && !artists.iter().any(|a| a == name) {
                artists.push(name.into());
            }
        }
        Some(Theme {
            kind,
            number: self.sequence.filter(|n| *n > 0),
            group: self.group.as_ref().and_then(|g| g.name.clone()).filter(|n| !n.trim().is_empty()),
            episodes: self.entries.iter().filter_map(|e| e.episodes.clone()).filter(|e| !e.trim().is_empty()).collect(),
            title,
            artists,
        })
    }
}
