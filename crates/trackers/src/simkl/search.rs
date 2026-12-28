//! Finding a title in Simkl's catalog, for a match the user corrects by hand.
//! Nothing here runs before a watched update: those go out with the ids
//! Kuragari already has, as the docs ask.

use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Client, LookupKind, id_u64};
use crate::Result;

/// Which of Simkl's catalogs a title is in. Anime entries have no seasons:
/// each season (or cour) is an entry of its own, counting from episode 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Catalog {
    Movie,
    Tv,
    Anime,
}

impl Catalog {
    pub(super) fn parse(s: &str) -> Option<Self> {
        match s {
            "movies" | "movie" => Some(Catalog::Movie),
            "tv" | "show" => Some(Catalog::Tv),
            "anime" => Some(Catalog::Anime),
            _ => None,
        }
    }
}

/// A title in Simkl's catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title {
    pub id: u64,
    pub catalog: Catalog,
    pub title: String,
    pub year: Option<u32>,
    pub episodes: Option<u32>,
    /// Anime only: `tv`, `movie`, `ova`, `ona`, `special`, ...
    pub anime_type: Option<String>,
    /// Image path fragment, see [`Title::poster_url`].
    pub poster: Option<String>,
}

impl Title {
    pub fn poster_url(&self) -> Option<String> {
        super::page::poster_url(self.poster.as_deref())
    }

    fn parse(v: &Value) -> Option<Title> {
        let text = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
        let number = |k: &str| id_u64(v.get(k)).and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
        // `/search/{type}` names the catalog `endpoint_type`, `/search/id`
        // `type` (which on an anime search result is its format instead).
        let endpoint = text("endpoint_type");
        let catalog = Catalog::parse(endpoint.as_deref().or(text("type").as_deref())?)?;
        let ids = v.get("ids")?;
        Some(Title {
            id: id_u64(ids.get("simkl_id").or(ids.get("simkl")))?,
            catalog,
            title: text("title_en").or(text("title"))?,
            year: number("year"),
            episodes: number("ep_count").or(number("total_episodes")),
            anime_type: text("anime_type").or(if endpoint.is_some() && catalog == Catalog::Anime { text("type") } else { None }),
            poster: text("poster"),
        })
    }
}

/// `null` and rows that can't be read count as nothing found.
fn parse_all(body: Option<Value>) -> Vec<Title> {
    match body {
        Some(Value::Array(rows)) => rows.iter().filter_map(Title::parse).collect(),
        _ => Vec::new(),
    }
}

impl Client {
    /// Movies, or shows and anime, whose title matches `text`, best first.
    ///
    /// Docs: "Search by text query", `GET /search/{type}`
    /// (<https://api.simkl.org/api-reference/simkl/search-by-text>);
    /// `extended=full` adds the episode count. `all` ranks the three
    /// catalogs together, so one request covers a show and an anime.
    pub async fn search(&self, kind: LookupKind, text: &str) -> Result<Vec<Title>> {
        let query = [("q", text), ("limit", "30"), ("extended", "full")];
        let resp = self.send(Method::GET, "/search/all", |r| r.query(&query)).await?;
        let mut found = parse_all(resp.json().await?);
        found.retain(|t| match kind {
            // Anime films are in the anime catalog.
            LookupKind::Movie => {
                t.catalog == Catalog::Movie
                    || (t.catalog == Catalog::Anime && !matches!(t.anime_type.as_deref(), Some("tv" | "ona")))
            }
            LookupKind::Show => t.catalog != Catalog::Movie,
        });
        Ok(found)
    }

    /// The title Simkl finds for `ids`, i.e. its own automatic match.
    ///
    /// Docs: "Find items by external ID", `GET /search/id`
    /// (<https://api.simkl.org/api-reference/simkl/search-by-id>).
    pub async fn title_for(&self, kind: LookupKind, ids: &crate::Ids) -> Result<Option<Title>> {
        let mut query: Vec<(&str, String)> = Vec::new();
        if let Some(v) = ids.imdb.clone() {
            query.push(("imdb", v));
        }
        for (k, v) in [("tmdb", ids.tmdb), ("tvdb", ids.tvdb), ("anilist", ids.anilist)] {
            if let Some(v) = v {
                query.push((k, v.to_string()));
            }
        }
        if query.is_empty() {
            return Ok(None);
        }
        // TMDB numbers films and shows separately.
        query.push(("type", if kind == LookupKind::Movie { "movie" } else { "tv" }.into()));
        let resp = self.send(Method::GET, "/search/id", |r| r.query(&query)).await?;
        Ok(parse_all(resp.json().await?).into_iter().next())
    }
}
