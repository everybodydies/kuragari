//! Parser for Anime-Lists/anime-lists `anime-list-full.xml` (same format as
//! `anime-list-master.xml`).
//!
//! Each `<anime>` describes how the *regular* episodes (AniDB season 1) and
//! specials (AniDB season 0) of one AniDB entry are laid out on TheTVDB and
//! on TheMovieDB. We keep, per provider, the default season + offset, the
//! ranged `<mapping start end offset>` rules and the explicit `;a-b;` pairs.

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::index::Provider;
use crate::Error;

/// Default season of an entry on one provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DefaultSeason {
    /// Not given: only explicit / ranged mappings apply.
    None,
    Season(u16),
    /// `"a"`: AniDB episode `n` is absolute episode `n + offset`.
    Absolute,
}

/// `<mapping anidbseason=".." xxxseason=".." start=".." end=".." offset="..">`
#[derive(Debug, Clone, Copy)]
pub(crate) struct RangeMap {
    pub anidb_season: u8,
    pub season: u16,
    pub start: u32,
    /// Inclusive; `u32::MAX` when open-ended.
    pub end: u32,
    pub offset: i32,
}

impl RangeMap {
    pub fn covers(&self, anidb_ep: u32) -> bool {
        (self.start..=self.end).contains(&anidb_ep)
    }
}

/// One `a-b` pair of a mapping text. `ep == 0` means "not on this provider".
#[derive(Debug, Clone, Copy)]
pub(crate) struct Explicit {
    pub anidb_season: u8,
    pub anidb_ep: u32,
    pub season: u16,
    pub ep: u32,
}

/// The layout of one AniDB entry on one provider (TVDB or TMDB).
#[derive(Debug, Clone)]
pub(crate) struct Scheme {
    pub id: u32,
    pub default: DefaultSeason,
    pub offset: i32,
    pub ranges: Box<[RangeMap]>,
    pub explicit: Box<[Explicit]>,
}

impl Scheme {
    /// Whether regular AniDB episode `n` has its own rule (explicit pair or
    /// range), so the default season/offset must not be applied to it.
    pub fn regular_overridden(&self, n: u32) -> bool {
        self.explicit
            .iter()
            .any(|x| x.anidb_season == 1 && x.anidb_ep == n)
            || self.ranges.iter().any(|r| r.anidb_season == 1 && r.covers(n))
    }

    /// Whether some regular episodes are in another season than the default.
    pub fn spans_seasons(&self) -> bool {
        let DefaultSeason::Season(own) = self.default else { return false };
        let ruled = self.explicit.iter().filter(|x| x.anidb_season == 1 && x.ep > 0).map(|x| x.season);
        ruled.chain(self.ranges.iter().filter(|r| r.anidb_season == 1).map(|r| r.season)).any(|s| s > 0 && s != own)
    }

    /// Season and number of the first episode of each part of the entry.
    pub fn starts(&self) -> Vec<(u32, u32)> {
        let explicit = self.explicit.iter().filter(|x| x.anidb_season == 1 && x.ep > 0).map(|x| (x.season, x.ep));
        let ranges = self.ranges.iter().filter(|r| r.anidb_season == 1);
        let ranges = ranges.filter_map(|r| Some((r.season, r.start.max(1).checked_add_signed(r.offset)?)));
        let default = match self.default {
            _ if self.regular_overridden(1) => None,
            DefaultSeason::Season(n) => Some(n),
            DefaultSeason::Absolute => Some(1),
            DefaultSeason::None => None,
        };
        let default = default.and_then(|n| Some((n, 1u32.checked_add_signed(self.offset)?)));
        explicit.chain(ranges).chain(default).map(|(season, n)| (u32::from(season), n)).collect()
    }

    pub fn has_regular_rules(&self) -> bool {
        self.explicit.iter().any(|x| x.anidb_season == 1)
            || self.ranges.iter().any(|r| r.anidb_season == 1)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct XmlEntry {
    pub anidb: u32,
    pub tvdb: Option<Scheme>,
    pub tmdb: Option<Scheme>,
    /// `tmdbid` (movies), possibly several.
    pub tmdb_movies: Vec<u32>,
    /// `imdbid` as numbers (`tt0119698` -> 119698).
    pub imdb: Vec<u32>,
}

impl XmlEntry {
    pub fn scheme(&self, p: Provider) -> Option<&Scheme> {
        match p {
            Provider::Tvdb => self.tvdb.as_ref(),
            Provider::Tmdb => self.tmdb.as_ref(),
        }
    }

    pub fn schemes(&self) -> impl Iterator<Item = &Scheme> {
        [&self.tvdb, &self.tmdb].into_iter().flatten()
    }

    /// Whether all of it is among a show's specials.
    pub fn is_special(&self) -> bool {
        self.schemes().next().is_some() && self.schemes().all(|s| s.default == DefaultSeason::Season(0) && !s.spans_seasons())
    }
}

#[derive(Default)]
struct SchemeBuilder {
    id: Option<u32>,
    default: Option<DefaultSeason>,
    offset: i32,
    ranges: Vec<RangeMap>,
    explicit: Vec<Explicit>,
}

impl SchemeBuilder {
    fn build(self) -> Option<Scheme> {
        let id = self.id?;
        Some(Scheme {
            id,
            default: self.default.unwrap_or(DefaultSeason::None),
            offset: self.offset,
            ranges: self.ranges.into_boxed_slice(),
            explicit: self.explicit.into_boxed_slice(),
        })
    }
}

#[derive(Default)]
struct EntryBuilder {
    anidb: Option<u32>,
    tvdb: SchemeBuilder,
    tmdb: SchemeBuilder,
    tmdb_movies: Vec<u32>,
    imdb: Vec<u32>,
}

impl EntryBuilder {
    fn finish(self, out: &mut Vec<XmlEntry>) {
        let Some(anidb) = self.anidb else { return };
        let tvdb = self.tvdb.build();
        let tmdb = self.tmdb.build();
        if tvdb.is_none() && tmdb.is_none() && self.tmdb_movies.is_empty() && self.imdb.is_empty() {
            return;
        }
        out.push(XmlEntry {
            anidb,
            tvdb,
            tmdb,
            tmdb_movies: self.tmdb_movies,
            imdb: self.imdb,
        });
    }
}

#[derive(Default)]
struct MappingAttrs {
    anidb_season: Option<u8>,
    tvdb_season: Option<u16>,
    tmdb_season: Option<u16>,
    start: Option<u32>,
    end: Option<u32>,
    offset: Option<i32>,
}

pub(crate) fn parse(xml: &[u8]) -> Result<Vec<XmlEntry>, Error> {
    let mut reader = Reader::from_reader(xml);
    let mut out = Vec::with_capacity(12_000);
    let mut entry: Option<EntryBuilder> = None;
    let mut mapping: Option<(MappingAttrs, String)> = None;
    let mut saw_root = false;

    loop {
        let event = reader
            .read_event()
            .map_err(|e| Error::Xml(format!("at byte {}: {e}", reader.buffer_position())))?;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(event, Event::Empty(_));
                match e.local_name().as_ref() {
                    "anime-list" => saw_root = true,
                    "anime" => {
                        if let Some(prev) = entry.take() {
                            prev.finish(&mut out);
                        }
                        let b = anime_attrs(e);
                        if empty {
                            b.finish(&mut out);
                        } else {
                            entry = Some(b);
                        }
                    }
                    "mapping" if entry.is_some() => {
                        let attrs = mapping_attrs(e);
                        if empty {
                            if let Some(b) = entry.as_mut() {
                                apply_mapping(b, &attrs, "");
                            }
                        } else {
                            mapping = Some((attrs, String::new()));
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(t) => {
                if let Some((_, text)) = mapping.as_mut() {
                    text.push_str(&t);
                }
            }
            Event::End(ref e) => match e.local_name().as_ref() {
                "mapping" => {
                    if let (Some((attrs, text)), Some(b)) = (mapping.take(), entry.as_mut()) {
                        apply_mapping(b, &attrs, &text);
                    }
                }
                "anime" => {
                    if let Some(b) = entry.take() {
                        b.finish(&mut out);
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    if let Some(b) = entry.take() {
        b.finish(&mut out);
    }
    if !saw_root {
        return Err(Error::Xml("no <anime-list> root element".into()));
    }
    Ok(out)
}

fn attr_str(v: &str) -> &str {
    v.trim()
}

fn num<T: std::str::FromStr>(v: &str) -> Option<T> {
    attr_str(v).parse().ok()
}

fn season_attr(v: &str) -> Option<DefaultSeason> {
    match attr_str(v) {
        "" => None,
        "a" | "A" => Some(DefaultSeason::Absolute),
        s => s.parse().ok().map(DefaultSeason::Season),
    }
}

pub(crate) fn parse_imdb(s: &str) -> Option<u32> {
    let s = s.trim();
    let digits = s.strip_prefix("tt").unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn anime_attrs(e: &BytesStart<'_>) -> EntryBuilder {
    let mut b = EntryBuilder::default();
    for a in e.attributes().with_checks(false).flatten() {
        let v = &*a.value;
        match a.key.local_name().as_ref() {
            "anidbid" => b.anidb = num(v),
            // Non-numeric values ("movie", "OVA", "hentai", "unknown") mean
            // "not on TheTVDB".
            "tvdbid" => b.tvdb.id = num::<u32>(v).filter(|&x| x > 0),
            "defaulttvdbseason" => b.tvdb.default = season_attr(v),
            "episodeoffset" => b.tvdb.offset = num(v).unwrap_or(0),
            "tmdbtv" => b.tmdb.id = num::<u32>(v).filter(|&x| x > 0),
            "tmdbseason" => b.tmdb.default = season_attr(v),
            "tmdboffset" => b.tmdb.offset = num(v).unwrap_or(0),
            "tmdbid" => {
                b.tmdb_movies = attr_str(v)
                    .split(',')
                    .filter_map(|s| s.trim().parse().ok())
                    .filter(|&x: &u32| x > 0)
                    .collect();
            }
            "imdbid" => {
                b.imdb = attr_str(v).split(',').filter_map(parse_imdb).collect();
            }
            _ => {}
        }
    }
    b
}

fn mapping_attrs(e: &BytesStart<'_>) -> MappingAttrs {
    let mut m = MappingAttrs::default();
    for a in e.attributes().with_checks(false).flatten() {
        let v = &*a.value;
        match a.key.local_name().as_ref() {
            "anidbseason" => m.anidb_season = num(v),
            "tvdbseason" => m.tvdb_season = num(v),
            "tmdbseason" => m.tmdb_season = num(v),
            "start" => m.start = num(v),
            "end" => m.end = num(v),
            "offset" => m.offset = num(v),
            _ => {}
        }
    }
    m
}

fn apply_mapping(b: &mut EntryBuilder, m: &MappingAttrs, text: &str) {
    let Some(anidb_season) = m.anidb_season else { return };
    let has_range = m.start.is_some() || m.end.is_some() || m.offset.is_some();
    let pairs = parse_pairs(text);
    for (season, scheme) in [(m.tvdb_season, &mut b.tvdb), (m.tmdb_season, &mut b.tmdb)] {
        let Some(season) = season else { continue };
        if has_range {
            scheme.ranges.push(RangeMap {
                anidb_season,
                season,
                start: m.start.unwrap_or(1),
                end: m.end.unwrap_or(u32::MAX),
                offset: m.offset.unwrap_or(0),
            });
        }
        for &(anidb_ep, ep) in &pairs {
            scheme.explicit.push(Explicit {
                anidb_season,
                anidb_ep,
                season,
                ep,
            });
        }
    }
}

/// Parses `;1-5;2-6;3-7+8;4-0;` into `(anidb_ep, provider_ep)` pairs.
/// `a-b+c` yields two pairs. Malformed tokens are skipped.
fn parse_pairs(text: &str) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for token in text.split(';') {
        let Some((lhs, rhs)) = token.trim().split_once('-') else { continue };
        let Ok(a) = lhs.trim().parse::<u32>() else { continue };
        for r in rhs.split('+') {
            if let Ok(e) = r.trim().parse::<u32>() {
                out.push((a, e));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs() {
        assert_eq!(
            parse_pairs(";1-5;2-6+7;x-3;4-0;;"),
            vec![(1, 5), (2, 6), (2, 7), (4, 0)]
        );
    }

    #[test]
    fn imdb() {
        assert_eq!(parse_imdb("tt0119698"), Some(119698));
        assert_eq!(parse_imdb("tt"), None);
        assert_eq!(parse_imdb("nm123"), None);
    }
}
