//! Browsing and searching AniList's whole anime catalogue: by title, any
//! season or year, narrowed by genre and format, in a chosen order, a page
//! at a time.
//!
//! Docs: "Media" (<https://docs.anilist.co/guide/graphql/queries/media>),
//! whose advanced search takes the same arguments. Only the ones in use are
//! sent: AniList reads an explicit `null` as a filter of its own.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::discover::{FIELDS, parse_all};
use super::saved::{Kind, now};
use super::{Client, Found, Season, typed};
use crate::Result;

/// `MediaSort`, without its direction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BrowseSort {
    #[default]
    Popularity,
    Trending,
    Score,
    StartDate,
    Title,
    /// The best title match first, for a [`Browse::search`]. It has no other
    /// direction.
    Match,
}

impl BrowseSort {
    fn name(self, descending: bool) -> String {
        let key = match self {
            BrowseSort::Popularity => "POPULARITY",
            BrowseSort::Trending => "TRENDING",
            BrowseSort::Score => "SCORE",
            BrowseSort::StartDate => "START_DATE",
            BrowseSort::Title => "TITLE_ROMAJI",
            BrowseSort::Match => return "SEARCH_MATCH".to_owned(),
        };
        if descending { format!("{key}_DESC") } else { key.to_owned() }
    }
}

/// What to list. The default is everything, least popular first; adult
/// titles never show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Browse {
    /// Titles that match this, in any of AniList's languages; empty for all.
    pub search: String,
    pub season: Option<Season>,
    pub year: Option<i32>,
    /// Any of these.
    pub genres: Vec<String>,
    /// `MediaFormat`: any of these.
    pub formats: Vec<String>,
    /// Leave out what is on the viewer's lists.
    pub unlisted: bool,
    pub sort: BrowseSort,
    pub descending: bool,
}

/// One page of [`Client::browse`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowsePage {
    pub found: Vec<Found>,
    pub has_more: bool,
}

/// The query and its variables, with only the filters in use.
/// `signed_in`: AniList knows what is on the viewer's lists.
fn query(b: &Browse, page: u32, per_page: u32, signed_in: bool) -> (String, Value) {
    let mut vars = Map::new();
    let mut declared = String::from("$page: Int, $perPage: Int, $sort: [MediaSort]");
    let mut args = String::from("type: ANIME, isAdult: false, sort: $sort");
    let mut add = |name: &str, ty: &str, arg: &str, value: Value| {
        declared.push_str(&format!(", ${name}: {ty}"));
        args.push_str(&format!(", {arg}: ${name}"));
        vars.insert(name.to_owned(), value);
    };
    if !b.search.is_empty() {
        add("search", "String", "search", json!(b.search));
    }
    if let Some(s) = b.season {
        add("season", "MediaSeason", "season", json!(s));
    }
    if let Some(y) = b.year {
        add("seasonYear", "Int", "seasonYear", json!(y));
    }
    if !b.genres.is_empty() {
        add("genres", "[String]", "genre_in", json!(b.genres));
    }
    if !b.formats.is_empty() {
        add("formats", "[MediaFormat]", "format_in", json!(b.formats));
    }
    if b.unlisted && signed_in {
        add("onList", "Boolean", "onList", json!(false));
    }
    vars.insert("page".into(), json!(page));
    vars.insert("perPage".into(), json!(per_page));
    // Ties (and titles without a score) fall back to a fixed order, so
    // pages don't overlap.
    vars.insert("sort".into(), json!([b.sort.name(b.descending), "ID"]));
    let query = format!("query ({declared}) {{ Page(page: $page, perPage: $perPage) {{ pageInfo {{ hasNextPage }} media({args}) {{ {FIELDS} }} }} }}");
    (query, Value::Object(vars))
}

impl Client {
    /// Page `page` (from 1) of the anime matching `b`, at most 50 a page.
    pub async fn browse(&self, b: &Browse, page: u32, per_page: u32) -> Result<BrowsePage> {
        #[derive(Deserialize)]
        struct Data {
            #[serde(rename = "Page")]
            page: Option<Page>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Page {
            #[serde(default)]
            page_info: Option<Info>,
            #[serde(default)]
            media: Option<Vec<Value>>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Info {
            #[serde(default)]
            has_next_page: Option<bool>,
        }
        let (query, vars) = query(b, page, per_page, self.token.is_some());
        let d: Data = if b.unlisted && self.token.is_some() {
            // Goes by the viewer's list as it is now.
            self.graphql(&query, vars).await?
        } else {
            let kind = if b.sort == BrowseSort::Trending { Kind::Trending } else { Kind::Search };
            typed(self.ask(kind, &format!("browse:{vars}"), &query, vars).await?)?
        };
        let Some(p) = d.page else {
            return Ok(BrowsePage { found: Vec::new(), has_more: false });
        };
        let mut found = parse_all(p.media.unwrap_or_default());
        self.mark(found.iter_mut()).await;
        if b.unlisted {
            // AniList doesn't know what is on MyAnimeList's list.
            found.retain(|f| f.media_list_entry.is_none());
        }
        Ok(BrowsePage {
            found,
            has_more: p.page_info.and_then(|i| i.has_next_page).unwrap_or(false),
        })
    }

    /// The first `per_page` anime of each of `rows`, in one request. Every
    /// row is a lookup, so only those that aren't kept are asked for, or left
    /// empty by [`Client::last_known`]. Their
    /// search, genres and `unlisted` are ignored.
    pub async fn browse_rows(&self, rows: &[Browse], per_page: u32) -> Result<Vec<Vec<Found>>> {
        #[derive(Deserialize)]
        struct Row {
            #[serde(default)]
            media: Option<Vec<Value>>,
        }
        let key = |b: &Browse| format!("row:{per_page}:{}", row_args(b));
        let mut got: Vec<Option<Value>> = Vec::with_capacity(rows.len());
        for b in rows {
            got.push(self.kept(row_kind(b), &key(b)).await?);
        }
        let missing: Vec<&Browse> = rows.iter().zip(&got).filter(|(_, kept)| kept.is_none()).map(|(b, _)| b).collect();
        if !missing.is_empty() && !(self.offline && got.iter().any(Option::is_some)) {
            let at = now();
            let mut d: Map<String, Value> = self.graphql(&rows_query(&missing, per_page), json!({})).await?;
            for (i, (b, row)) in rows.iter().zip(&mut got).filter(|(_, kept)| kept.is_none()).enumerate() {
                let mut v = d.remove(&format!("r{i}")).unwrap_or_default();
                if v["media"].is_array() {
                    self.keep(row_kind(b), &key(b), at, &mut v);
                }
                *row = Some(v);
            }
        }
        let read = |v: Option<Value>| serde_json::from_value::<Row>(v?).ok()?.media;
        let mut rows: Vec<Vec<Found>> = got.into_iter().map(|v| read(v).map(parse_all).unwrap_or_default()).collect();
        self.mark(rows.iter_mut().flatten()).await;
        Ok(rows)
    }
}

fn row_kind(b: &Browse) -> Kind {
    match b.season {
        _ if b.sort == BrowseSort::Trending => Kind::Trending,
        Some(_) => Kind::Season,
        None => Kind::AllTime,
    }
}

/// A row's filters, written out.
fn row_args(b: &Browse) -> String {
    let mut args = format!("type: ANIME, isAdult: false, sort: [{}, ID]", b.sort.name(b.descending));
    if let Some(s) = b.season {
        args.push_str(&format!(", season: {}", s.name().to_ascii_uppercase()));
    }
    if let Some(y) = b.year {
        args.push_str(&format!(", seasonYear: {y}"));
    }
    if !b.formats.is_empty() {
        args.push_str(&format!(", format_in: [{}]", b.formats.join(", ")));
    }
    args
}

/// Several first pages in one request: `r0`, `r1`, ... with their filters
/// written in. The values are AniList's own enums and numbers; genres and
/// the viewer's list aren't used here.
fn rows_query(rows: &[&Browse], per_page: u32) -> String {
    let mut q = String::from("query {");
    for (i, b) in rows.iter().enumerate() {
        let args = row_args(b);
        q.push_str(&format!(" r{i}: Page(page: 1, perPage: {per_page}) {{ media({args}) {{ {FIELDS} }} }}"));
    }
    q.push_str(" }");
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_filters_in_use_are_sent() {
        let (q, v) = query(&Browse { descending: true, ..Browse::default() }, 1, 40, true);
        assert!(!q.contains("season") || !q.contains("$season"), "{q}");
        assert!(!q.contains("search") && !q.contains("genre_in") && !q.contains("onList"), "{q}");
        assert_eq!(v, json!({ "page": 1, "perPage": 40, "sort": ["POPULARITY_DESC", "ID"] }));

        let b = Browse {
            search: String::new(),
            season: Some(Season::Winter),
            year: Some(2027),
            genres: vec!["Drama".into()],
            formats: vec!["TV".into()],
            unlisted: true,
            sort: BrowseSort::Title,
            descending: false,
        };
        let (q, v) = query(&b, 3, 40, true);
        for part in ["season: $season", "seasonYear: $seasonYear", "genre_in: $genres", "format_in: $formats", "onList: $onList"] {
            assert!(q.contains(part), "{part} in {q}");
        }
        assert_eq!(
            v,
            json!({ "page": 3, "perPage": 40, "sort": ["TITLE_ROMAJI", "ID"], "season": "WINTER", "seasonYear": 2027,
                "genres": ["Drama"], "formats": ["TV"], "onList": false })
        );
    }

    #[test]
    fn a_search_goes_with_the_filters() {
        let b = Browse { search: "sword".into(), year: Some(2012), sort: BrowseSort::Match, descending: true, ..Browse::default() };
        let (q, v) = query(&b, 1, 40, true);
        assert!(q.contains("search: $search") && q.contains("$search: String"), "{q}");
        assert_eq!(v, json!({ "page": 1, "perPage": 40, "sort": ["SEARCH_MATCH", "ID"], "search": "sword", "seasonYear": 2012 }));
    }

    #[test]
    fn seasons_step_over_the_year() {
        assert_eq!(Season::Fall.step(2026, 1), (Season::Winter, 2027));
        assert_eq!(Season::Winter.step(2027, -1), (Season::Fall, 2026));
        assert_eq!(Season::Spring.step(2026, 0), (Season::Spring, 2026));
        assert_eq!(Season::Summer.step(2026, -7), (Season::Fall, 2024));
    }
}
