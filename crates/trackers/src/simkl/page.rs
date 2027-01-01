//! A title's own page: what Simkl's catalog says about it, its trailer, its
//! franchise and what goes well with it.

use reqwest::{Method, header};
use serde_json::Value;

use super::{Catalog, Client, LookupKind, check, id_u64};
use crate::{Error, Ids, Result};

/// A title in Simkl's catalog, in full.
#[derive(Debug, Clone, PartialEq)]
pub struct TitlePage {
    pub id: u64,
    pub catalog: Catalog,
    pub title: String,
    pub year: Option<u32>,
    /// Anime only: `tv`, `movie`, `ova`, `ona`, `special`, ...
    pub anime_type: Option<String>,
    pub ids: Ids,
    pub poster: Option<String>,
    /// Image path fragment of its backdrop, see [`TitlePage::fanart_url`].
    pub fanart: Option<String>,
    pub overview: String,
    /// The day it came out or first aired, as Simkl writes it.
    pub released: Option<String>,
    pub last_aired: Option<String>,
    /// `airing`, `ended`, `tba`, ...
    pub status: Option<String>,
    pub episodes: Option<u32>,
    /// Minutes, per episode for a show.
    pub runtime: Option<u32>,
    pub genres: Vec<String>,
    pub network: Option<String>,
    pub studios: Vec<String>,
    pub director: Option<String>,
    pub certification: Option<String>,
    /// `Winter 2027`, for anime.
    pub season: Option<String>,
    /// Its titles in other languages, without those that read the same.
    pub other_titles: Vec<String>,
    /// Simkl's own score, 0 to 10, and how many rated it.
    pub rating: Option<(f64, u32)>,
    /// YouTube's id of the trailer.
    pub trailer: Option<String>,
    /// Its franchise (anime only).
    pub relations: Vec<Linked>,
    /// What people who watched it also liked, then titles like it.
    pub more: Vec<Linked>,
}

/// Another title a [`TitlePage`] names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linked {
    pub id: u64,
    pub catalog: Catalog,
    pub title: String,
    pub year: Option<u32>,
    pub anime_type: Option<String>,
    pub ids: Ids,
    pub poster: Option<String>,
    /// `sequel`, `prequel`, `summary`, ... in [`TitlePage::relations`].
    pub relation: Option<String>,
}

impl Catalog {
    /// Its part of an address, on the API and on simkl.com.
    pub(super) fn path(self) -> &'static str {
        match self {
            Catalog::Movie => "movies",
            Catalog::Tv => "tv",
            Catalog::Anime => "anime",
        }
    }
}

/// Docs: "Image conventions" (<https://api.simkl.org/conventions/images>).
pub(super) fn poster_url(fragment: Option<&str>) -> Option<String> {
    let p = fragment.filter(|p| !p.is_empty())?;
    Some(format!("https://wsrv.nl/?url=https://simkl.in/posters/{p}_m.webp&q=90"))
}

/// A title's page on simkl.com.
pub fn web_url(catalog: Catalog, id: u64) -> String {
    format!("https://simkl.com/{}/{id}", catalog.path())
}

impl TitlePage {
    /// Simkl's docs leave these out of apps for everyone.
    pub fn is_adult(&self) -> bool {
        self.genres.iter().any(|g| super::browse::is_adult(g))
    }

    pub fn poster_url(&self) -> Option<String> {
        poster_url(self.poster.as_deref())
    }

    pub fn fanart_url(&self) -> Option<String> {
        let f = self.fanart.as_deref()?;
        Some(format!("https://wsrv.nl/?url=https://simkl.in/fanart/{f}_medium.webp&q=90"))
    }

    pub fn web_url(&self) -> String {
        web_url(self.catalog, self.id)
    }

    /// Every field but the id and title may be missing or `null`.
    fn parse(catalog: Catalog, v: &Value) -> Option<TitlePage> {
        let ids = v.get("ids")?;
        let title = name(v)?;
        let mut other_titles: Vec<String> = Vec::new();
        let named = list(v, "alt_titles").filter_map(|t| text(t, "name"));
        for t in text(v, "title").into_iter().chain(named) {
            if t != title && !other_titles.contains(&t) {
                other_titles.push(t);
            }
        }
        let trailers = || list(v, "trailers").filter(|t| text(t, "youtube").is_some());
        let mut more: Vec<Linked> = Vec::new();
        for l in list(v, "users_recommendations").chain(list(v, "similar")).filter_map(|t| Linked::parse(catalog, t)) {
            if !more.iter().any(|m| m.id == l.id) {
                more.push(l);
            }
        }
        let simkl = v.get("ratings").and_then(|r| r.get("simkl"));
        Some(TitlePage {
            id: simkl_id(ids)?,
            catalog,
            title,
            year: number(v, "year"),
            anime_type: text(v, "anime_type"),
            ids: ids_of(ids),
            poster: text(v, "poster"),
            fanart: text(v, "fanart"),
            overview: text(v, "overview").map(|t| prose::plain(&t)).unwrap_or_default(),
            released: text(v, "released").or(text(v, "first_aired")),
            last_aired: text(v, "last_aired"),
            status: text(v, "status"),
            episodes: number(v, "total_episodes"),
            runtime: number(v, "runtime"),
            genres: list(v, "genres").filter_map(Value::as_str).map(str::to_owned).collect(),
            network: text(v, "network"),
            studios: list(v, "studios").filter_map(|s| text(s, "name")).collect(),
            director: text(v, "director"),
            certification: text(v, "certification"),
            season: text(v, "season_name_year"),
            other_titles,
            rating: simkl
                .and_then(|r| r.get("rating"))
                .and_then(Value::as_f64)
                .filter(|r| *r > 0.0)
                .map(|r| (r, simkl.and_then(|r| number(r, "votes")).unwrap_or(0))),
            trailer: trailers()
                .find(|t| text(t, "type").is_some_and(|k| k.eq_ignore_ascii_case("trailer")))
                .or_else(|| trailers().next())
                .and_then(|t| text(t, "youtube")),
            relations: list(v, "relations").filter_map(|t| Linked::parse(catalog, t)).collect(),
            more,
        })
    }
}

impl Linked {
    pub fn poster_url(&self) -> Option<String> {
        poster_url(self.poster.as_deref())
    }

    /// `on`: the catalog of the page naming it, for a title without a type
    /// of its own (an anime's franchise is all anime).
    fn parse(on: Catalog, v: &Value) -> Option<Linked> {
        let ids = v.get("ids")?;
        Some(Linked {
            id: simkl_id(ids)?,
            catalog: text(v, "type").and_then(|t| Catalog::parse(&t)).unwrap_or(on),
            title: name(v)?,
            year: number(v, "year"),
            anime_type: text(v, "anime_type"),
            ids: ids_of(ids),
            poster: text(v, "poster"),
            relation: text(v, "relation_type"),
        })
    }
}

pub(super) fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)?.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

pub(super) fn number(v: &Value, key: &str) -> Option<u32> {
    id_u64(v.get(key)).and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0)
}

pub(super) fn list<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get(key).and_then(Value::as_array).into_iter().flatten()
}

/// The English title where there is one, as the searches show it.
pub(super) fn name(v: &Value) -> Option<String> {
    text(v, "en_title").or(text(v, "title"))
}

pub(super) fn simkl_id(ids: &Value) -> Option<u64> {
    id_u64(ids.get("simkl").or(ids.get("simkl_id")))
}

pub(super) fn ids_of(ids: &Value) -> Ids {
    Ids {
        simkl: simkl_id(ids),
        tmdb: id_u64(ids.get("tmdb")),
        tvdb: id_u64(ids.get("tvdb")),
        imdb: text(ids, "imdb"),
        anilist: id_u64(ids.get("anilist")),
        mal: id_u64(ids.get("mal")),
    }
}

/// `https://simkl.com/movies/53536/terminator-3` -> its catalog and id.
fn parse_location(url: &str) -> Option<(Catalog, u64)> {
    let url = url::Url::parse(url).ok()?;
    if !matches!(url.host_str(), Some("simkl.com" | "www.simkl.com")) {
        return None;
    }
    let mut parts = url.path_segments()?;
    let catalog = Catalog::parse(parts.next()?)?;
    Some((catalog, parts.next()?.parse().ok().filter(|id| *id > 0)?))
}

impl Client {
    /// A link to the page on simkl.com of the title with these ids, for the
    /// browser. Simkl finds the title when it is opened, in its anime catalog
    /// too. `None` without any id.
    ///
    /// Docs: "Redirect & deep-linking", `GET /redirect`
    /// (<https://api.simkl.org/api-reference/redirect>), which asks for every
    /// id there is.
    pub fn page_link(&self, kind: LookupKind, ids: &Ids) -> Option<String> {
        let number = |id: Option<u64>| id.map(|id| id.to_string());
        let ids: Vec<_> = [
            ("simkl", number(ids.simkl)),
            ("tmdb", number(ids.tmdb)),
            ("tvdb", number(ids.tvdb)),
            ("imdb", ids.imdb.clone().filter(|id| !id.is_empty())),
            ("mal", number(ids.mal)),
            ("anilist", number(ids.anilist)),
        ]
        .into_iter()
        .filter_map(|(name, id)| Some((name, id?)))
        .collect();
        if ids.is_empty() {
            return None;
        }
        let mut url = url::Url::parse(&format!("{}/redirect", self.api.base_url)).ok()?;
        url.query_pairs_mut()
            .append_pair("to", "simkl")
            .extend_pairs(ids)
            // TMDB numbers films and shows separately.
            .append_pair("type", if kind == LookupKind::Movie { "movie" } else { "tv" })
            .append_pair("client_id", &self.client_id)
            .append_pair("app-name", &self.api.app.name)
            .append_pair("app-version", &self.api.app.version);
        Some(url.into())
    }

    /// Where the title with this TMDB id is in Simkl's catalogs, if there. A
    /// show that is anime is found in the anime one.
    ///
    /// Docs: "Redirect & deep-linking", `GET /redirect`
    /// (<https://api.simkl.org/api-reference/redirect>): the answer is a 301
    /// whose `Location` names the title, to be read and not followed. The
    /// docs prefer it over `/search/id`, and it costs none of the user's
    /// daily allowance.
    pub async fn find_tmdb(&self, kind: LookupKind, tmdb: u64) -> Result<Option<(Catalog, u64)>> {
        self.find(kind, "tmdb", tmdb).await
    }

    /// The same by an id of another service, as [`Client::page_link`] names
    /// them: `anilist`, `mal`, `tvdb`, ... `kind` tells TMDB's apart.
    pub async fn find(&self, kind: LookupKind, service: &str, id: u64) -> Result<Option<(Catalog, u64)>> {
        let id = id.to_string();
        let kind = if kind == LookupKind::Movie { "movie" } else { "tv" };
        let sent = async {
            let resp = self
                .api
                .request_unfollowed(Method::GET, "/redirect", &self.client_id)?
                .query(&[("to", "simkl"), ("type", kind), (service, &id)])
                .send()
                .await?;
            if resp.status().is_redirection() {
                let to = resp.headers().get(header::LOCATION).and_then(|l| l.to_str().ok());
                return Ok(to.and_then(parse_location));
            }
            match check(resp).await {
                Ok(_) | Err(Error::NotFound(_)) => Ok(None),
                Err(e) => Err(e),
            }
        };
        self.gate.pass(sent).await
    }

    /// Everything Simkl's catalog has on a title; [`Error::NotFound`] when it
    /// has no such title (Simkl answers that with an empty list).
    ///
    /// Docs: `GET /movies/{id}`, `/tv/{id}` and `/anime/{id}`
    /// (<https://api.simkl.org/api-reference/simkl/get-movie>).
    pub async fn title_page(&self, catalog: Catalog, id: u64) -> Result<TitlePage> {
        let path = format!("/{}/{id}", catalog.path());
        let resp = self.send(Method::GET, &path, |r| r.query(&[("extended", "full")])).await?;
        let body: Value = resp.json().await?;
        TitlePage::parse(catalog, &body).ok_or_else(|| Error::NotFound(format!("no title {id} on Simkl")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locations() {
        assert_eq!(parse_location("https://simkl.com/movies/53536/terminator-3"), Some((Catalog::Movie, 53536)));
        assert_eq!(parse_location("https://simkl.com/anime/831411"), Some((Catalog::Anime, 831411)));
        assert_eq!(parse_location("https://simkl.com/tv/2090/the-walking-dead/season-1/"), Some((Catalog::Tv, 2090)));
        for other in ["https://simkl.com/search/?q=x", "https://simkl.com/", "https://example.com/movies/1", "/movies/1", "https://simkl.com/movies/0"] {
            assert_eq!(parse_location(other), None, "{other}");
        }
    }
}
