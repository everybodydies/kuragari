//! Parser for Fribb/anime-lists `anime-list-mini.json` / `anime-list-full.json`.
//!
//! We only keep what joins AniDB to AniList and what identifies movies.
//! Fields with an unexpected shape are ignored instead of failing the whole
//! list, so upstream format drift degrades gracefully.

use serde::de::{Deserializer, IgnoredAny};
use serde::Deserialize;

use crate::Error;
use crate::xml::parse_imdb;

#[derive(Debug, Clone)]
pub(crate) struct FribbEntry {
    pub anilist: u32,
    pub mal: Option<u32>,
    pub anidb: Option<u32>,
    pub tvdb: Option<u32>,
    pub is_movie: bool,
    pub tmdb_movies: Vec<u32>,
    pub imdb: Vec<u32>,
}

#[derive(Deserialize)]
struct Raw {
    #[serde(default, deserialize_with = "lenient")]
    anilist_id: Option<u32>,
    #[serde(default, deserialize_with = "lenient")]
    mal_id: Option<u32>,
    #[serde(default, deserialize_with = "lenient")]
    anidb_id: Option<u32>,
    #[serde(default, deserialize_with = "lenient")]
    tvdb_id: Option<u32>,
    #[serde(default, rename = "type", deserialize_with = "lenient")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    themoviedb_id: Option<Tmdb>,
    #[serde(default, deserialize_with = "lenient")]
    imdb_id: Option<OneOrMany<String>>,
}

#[derive(Deserialize)]
struct Tmdb {
    #[serde(default, deserialize_with = "lenient")]
    movie: Option<OneOrMany<u32>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}

impl<T> OneOrMany<T> {
    fn into_vec(self) -> Vec<T> {
        match self {
            OneOrMany::One(x) => vec![x],
            OneOrMany::Many(v) => v,
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Lenient<T> {
    Ok(T),
    Other(IgnoredAny),
}

fn lenient<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(match Option::<Lenient<T>>::deserialize(d)? {
        Some(Lenient::Ok(v)) => Some(v),
        _ => None,
    })
}

/// Visits the top-level array without materialising entries we drop.
struct EntriesSeed;

impl<'de> serde::de::Visitor<'de> for EntriesSeed {
    type Value = Vec<FribbEntry>;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("an array of anime entries")
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut out = Vec::with_capacity(21_000);
        while let Some(item) = seq.next_element::<Lenient<Raw>>()? {
            let Lenient::Ok(raw) = item else { continue };
            let Some(anilist) = raw.anilist_id.filter(|&x| x > 0) else { continue };
            out.push(FribbEntry {
                anilist,
                mal: raw.mal_id.filter(|&x| x > 0),
                anidb: raw.anidb_id.filter(|&x| x > 0),
                tvdb: raw.tvdb_id.filter(|&x| x > 0),
                is_movie: raw.kind.as_deref() == Some("MOVIE"),
                tmdb_movies: raw
                    .themoviedb_id
                    .and_then(|t| t.movie)
                    .map(OneOrMany::into_vec)
                    .unwrap_or_default(),
                imdb: raw
                    .imdb_id
                    .map(OneOrMany::into_vec)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|s| parse_imdb(s))
                    .collect(),
            });
        }
        Ok(out)
    }
}

pub(crate) fn parse(json: &[u8]) -> Result<Vec<FribbEntry>, Error> {
    let mut de = serde_json::Deserializer::from_slice(json);
    let out = de.deserialize_seq(EntriesSeed)?;
    de.end()?;
    Ok(out)
}
