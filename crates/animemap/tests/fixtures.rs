//! Resolution tests on small hand-written lists.

use animemap::{AnimeTarget, EpisodeQuery, Mapper, Numbering};

const XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<anime-list>
  <!-- Show A on TVDB 1000: S1 is two cours (AniDB 10 = eps 1-12, AniDB 11 = eps 13-24 via episodeoffset),
       S2 is AniDB 12, one OVA lives in S0 at episode 5 (AniDB 13, default season 0 + offset). -->
  <anime anidbid="10" tvdbid="1000" defaulttvdbseason="1" episodeoffset="" tmdbtv="5000" tmdbseason="1" tmdboffset="" tmdbid="" imdbid="">
    <name>Show A</name>
    <mapping-list>
      <mapping anidbseason="0" tvdbseason="0">;1-1;2-2;3-0;</mapping>
    </mapping-list>
  </anime>
  <anime anidbid="11" tvdbid="1000" defaulttvdbseason="1" episodeoffset="12" tmdbtv="5000" tmdbseason="2" tmdboffset="" tmdbid="" imdbid="">
    <name>Show A Part 2</name>
  </anime>
  <anime anidbid="12" tvdbid="1000" defaulttvdbseason="2" episodeoffset="" tmdbtv="5000" tmdbseason="3" tmdboffset="" tmdbid="" imdbid="">
    <name>Show A Season 2</name>
    <mapping-list>
      <mapping anidbseason="1" tvdbseason="2">;5-5+6;6-7;</mapping>
      <mapping anidbseason="1" tvdbseason="0">;13-9;</mapping>
    </mapping-list>
  </anime>
  <anime anidbid="13" tvdbid="1000" defaulttvdbseason="0" episodeoffset="4" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid="">
    <name>Show A OVA</name>
  </anime>
  <!-- Long runner with absolute numbering and per-season ranges on TVDB 2000 (AniDB 20),
       plus a separate ranged TMDB layout. -->
  <anime anidbid="20" tvdbid="2000" defaulttvdbseason="a" episodeoffset="" tmdbtv="6000" tmdbseason="a" tmdboffset="" tmdbid="" imdbid="">
    <name>Long Runner</name>
    <mapping-list>
      <mapping anidbseason="1" tvdbseason="1" start="1" end="10" offset="0"/>
      <mapping anidbseason="1" tvdbseason="2" start="11" end="30" offset="-10"/>
      <mapping anidbseason="1" tvdbseason="3" start="31" offset="-30"/>
      <mapping anidbseason="1" tmdbseason="1" start="1" end="20" offset="0"/>
      <mapping anidbseason="1" tmdbseason="2" start="21" offset="-20"/>
    </mapping-list>
  </anime>
  <!-- Absolute only (no per-season rules) on TVDB 3000, second entry continues at 50. -->
  <anime anidbid="30" tvdbid="3000" defaulttvdbseason="a" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid="">
    <name>Absolute Show</name>
  </anime>
  <anime anidbid="31" tvdbid="3000" defaulttvdbseason="a" episodeoffset="50" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid="">
    <name>Absolute Show II</name>
  </anime>
  <!-- Absolute numbering, but AniDB episodes 1-3 are moved to TVDB S0E11-13 by a range. -->
  <anime anidbid="32" tvdbid="3200" defaulttvdbseason="a" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid="">
    <name>Absolute With Moved Episodes</name>
    <mapping-list>
      <mapping anidbseason="1" tvdbseason="0" start="1" end="3" offset="10"/>
    </mapping-list>
  </anime>
  <!-- Specials range: AniDB specials 1-6 are TVDB S0E2-7, special 7 is S0E1. -->
  <anime anidbid="40" tvdbid="4000" defaulttvdbseason="1" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid="">
    <name>Ranged Specials</name>
    <mapping-list>
      <mapping anidbseason="0" tvdbseason="0" start="1" end="7" offset="1">;7-1;</mapping>
    </mapping-list>
  </anime>
  <!-- TMDB-only show. -->
  <anime anidbid="50" tvdbid="unknown" defaulttvdbseason="" episodeoffset="" tmdbtv="7000" tmdbseason="2" tmdboffset="3" tmdbid="" imdbid="">
    <name>TMDB Only</name>
  </anime>
  <!-- Movies. -->
  <anime anidbid="60" tvdbid="movie" defaulttvdbseason="1" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="900,901" imdbid="tt0000900">
    <name>Movie X</name>
  </anime>
  <anime anidbid="61" tvdbid="1000" defaulttvdbseason="0" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid="tt0000610,tt0000611">
    <name>Show A Movie</name>
    <mapping-list>
      <mapping anidbseason="1" tvdbseason="0">;1-20;</mapping>
    </mapping-list>
  </anime>
  <!-- Two entries claiming the same default slot: ambiguous. -->
  <anime anidbid="70" tvdbid="8000" defaulttvdbseason="1" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid=""/>
  <anime anidbid="71" tvdbid="8000" defaulttvdbseason="1" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid=""/>
  <!-- Entry with no AniList link. -->
  <anime anidbid="99" tvdbid="9900" defaulttvdbseason="1" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid=""/>
  <anime anidbid="100" tvdbid="" defaulttvdbseason="" episodeoffset="" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="" imdbid=""><name>Empty &amp; ignored</name></anime>
</anime-list>
"#;

const JSON: &str = r#"[
  {"type":"TV","anidb_id":10,"anilist_id":110,"tvdb_id":1000,"imdb_id":["tt1000000"]},
  {"type":"TV","anidb_id":11,"anilist_id":111},
  {"type":"TV","anidb_id":12,"anilist_id":112},
  {"type":"OVA","anidb_id":13,"anilist_id":113},
  {"type":"TV","anidb_id":20,"anilist_id":120},
  {"type":"TV","anidb_id":30,"anilist_id":130},
  {"type":"TV","anidb_id":31,"anilist_id":131},
  {"type":"TV","anidb_id":32,"anilist_id":132},
  {"type":"TV","anidb_id":40,"anilist_id":140},
  {"type":"TV","anidb_id":50,"anilist_id":150},
  {"type":"MOVIE","anidb_id":60,"anilist_id":160},
  {"type":"MOVIE","anidb_id":61,"anilist_id":161},
  {"type":"TV","anidb_id":70,"anilist_id":170},
  {"type":"TV","anidb_id":71,"anilist_id":171},
  {"type":"MOVIE","anilist_id":180,"themoviedb_id":{"movie":[950]},"imdb_id":["tt0000950"]},
  {"type":"SPECIAL","anidb_id":81,"anilist_id":181,"themoviedb_id":{"movie":[960]}},
  {"type":"MOVIE","anidb_id":82,"anilist_id":182,"themoviedb_id":{"movie":[960]}},
  {"type":"TV","anidb_id":"not-a-number","anilist_id":190,"themoviedb_id":{"tv":1}},
  {"type":"TV","anidb_id":5,"anilist_id":null},
  "garbage"
]"#;

fn mapper() -> Mapper {
    Mapper::from_readers(JSON.as_bytes(), XML.as_bytes()).expect("fixtures parse")
}

fn tvdb(id: u32, season: u32, episode: u32) -> EpisodeQuery {
    EpisodeQuery {
        tvdb_id: Some(id),
        season,
        episode,
        ..Default::default()
    }
}

fn hit(anilist_id: u32, episode: u32, anidb_id: u32) -> Option<AnimeTarget> {
    Some(AnimeTarget {
        anilist_id,
        episode,
        anidb_id,
    })
}

#[test]
fn plain_season() {
    let m = mapper();
    assert_eq!(m.resolve_episode(&tvdb(1000, 1, 1)), hit(110, 1, 10));
    assert_eq!(m.resolve_episode(&tvdb(1000, 1, 12)), hit(110, 12, 10));
}

#[test]
fn split_season_with_episodeoffset() {
    let m = mapper();
    assert_eq!(m.resolve_episode(&tvdb(1000, 1, 13)), hit(111, 1, 11));
    assert_eq!(m.resolve_episode(&tvdb(1000, 1, 24)), hit(111, 12, 11));
    assert_eq!(m.resolve_episode(&tvdb(1000, 2, 3)), hit(112, 3, 12));
}

#[test]
fn explicit_mapping_list() {
    let m = mapper();
    // AniDB 12 ep 5 spans TVDB S2E5+E6, ep 6 is S2E7.
    assert_eq!(m.resolve_episode(&tvdb(1000, 2, 5)), hit(112, 5, 12));
    assert_eq!(m.resolve_episode(&tvdb(1000, 2, 6)), hit(112, 5, 12));
    assert_eq!(m.resolve_episode(&tvdb(1000, 2, 7)), hit(112, 6, 12));
    // TVDB S2E8 is AniDB 12 ep 8 by default (ep 6 is moved, 8 is not).
    assert_eq!(m.resolve_episode(&tvdb(1000, 2, 8)), hit(112, 8, 12));
    // A regular AniDB episode placed in TVDB specials.
    assert_eq!(m.resolve_episode(&tvdb(1000, 0, 9)), hit(112, 13, 12));
}

#[test]
fn specials_season_zero() {
    let m = mapper();
    // S0E1/E2 are AniDB specials of entry 10: no AniList episode.
    assert_eq!(m.resolve_episode(&tvdb(1000, 0, 1)), None);
    assert_eq!(m.resolve_episode(&tvdb(1000, 0, 2)), None);
    // OVA entry 13: default season 0 with offset 4 -> S0E5 is its ep 1.
    assert_eq!(m.resolve_episode(&tvdb(1000, 0, 5)), hit(113, 1, 13));
    // Movie entry 61 is explicitly S0E20.
    assert_eq!(m.resolve_episode(&tvdb(1000, 0, 20)), hit(161, 1, 61));
    // Ranged specials: S0E3 is AniDB special 2, S0E1 is special 7.
    assert_eq!(m.resolve_episode(&tvdb(4000, 0, 3)), None);
    assert_eq!(m.resolve_episode(&tvdb(4000, 0, 1)), None);
    assert_eq!(m.resolve_episode(&tvdb(4000, 1, 3)), hit(140, 3, 40));
}

#[test]
fn absolute_with_season_ranges() {
    let m = mapper();
    assert_eq!(m.resolve_episode(&tvdb(2000, 1, 10)), hit(120, 10, 20));
    assert_eq!(m.resolve_episode(&tvdb(2000, 2, 1)), hit(120, 11, 20));
    assert_eq!(m.resolve_episode(&tvdb(2000, 3, 70)), hit(120, 100, 20));
    // Same show with TMDB numbering.
    let q = EpisodeQuery {
        tvdb_id: Some(2000),
        tmdb_id: Some(6000),
        season: 2,
        episode: 5,
        numbering: Numbering::Tmdb,
        ..Default::default()
    };
    assert_eq!(m.resolve_episode(&q), hit(120, 25, 20));
}

#[test]
fn absolute_only() {
    let m = mapper();
    let q = |abs| EpisodeQuery {
        tvdb_id: Some(3000),
        season: 2,
        episode: 3,
        absolute_episode: abs,
        ..Default::default()
    };
    assert_eq!(m.resolve_episode(&q(None)), None);
    assert_eq!(m.resolve_episode(&q(Some(42))), hit(130, 42, 30));
    assert_eq!(m.resolve_episode(&q(Some(51))), hit(131, 1, 31));
}

#[test]
fn absolute_respects_range_overrides() {
    let m = mapper();
    let q = |season, episode, abs| EpisodeQuery {
        tvdb_id: Some(3200),
        season,
        episode,
        absolute_episode: Some(abs),
        ..Default::default()
    };
    // AniDB episodes 1-3 live at S0E11-13, so absolute 2 is not AniDB episode 2.
    assert_eq!(m.resolve_episode(&q(1, 2, 2)), None);
    // ...and the range itself still resolves them.
    assert_eq!(m.resolve_episode(&q(0, 12, 2)), hit(132, 2, 32));
    // Episodes outside the range keep absolute numbering.
    assert_eq!(m.resolve_episode(&q(1, 5, 5)), hit(132, 5, 32));
}

#[test]
fn tmdb_fallback() {
    let m = mapper();
    let q = EpisodeQuery {
        tmdb_id: Some(7000),
        season: 2,
        episode: 5,
        ..Default::default()
    };
    assert_eq!(m.resolve_episode(&q), hit(150, 2, 50));
    // TMDB numbering of show A: season 2 on TMDB is the second cour.
    let q = EpisodeQuery {
        tmdb_id: Some(5000),
        season: 2,
        episode: 4,
        ..Default::default()
    };
    assert_eq!(m.resolve_episode(&q), hit(111, 4, 11));
}

#[test]
fn imdb_fallback() {
    let m = mapper();
    let q = EpisodeQuery {
        imdb_id: Some("tt1000000".into()),
        season: 1,
        episode: 14,
        ..Default::default()
    };
    assert_eq!(m.resolve_episode(&q), hit(111, 2, 11));
}

#[test]
fn unknown_and_ambiguous() {
    let m = mapper();
    assert_eq!(m.resolve_episode(&tvdb(424242, 1, 1)), None);
    assert_eq!(m.resolve_episode(&EpisodeQuery::default()), None);
    assert_eq!(m.resolve_episode(&tvdb(1000, 1, 0)), None);
    assert_eq!(m.resolve_episode(&tvdb(1000, 9, 1)), None);
    assert_eq!(m.resolve_episode(&tvdb(8000, 1, 1)), None, "two entries, same slot");
    assert_eq!(m.resolve_episode(&tvdb(9900, 1, 1)), None, "no AniList id");
    assert_eq!(m.resolve_movie(Some(123456), Some("tt999")), None);
    assert_eq!(m.resolve_movie(None, None), None);
}

#[test]
fn movies() {
    let m = mapper();
    // From the XML tmdbid / imdbid lists, joined through AniDB.
    assert_eq!(m.resolve_movie(Some(900), None), Some(160));
    assert_eq!(m.resolve_movie(Some(901), None), Some(160));
    assert_eq!(m.resolve_movie(None, Some("tt0000900")), Some(160));
    assert_eq!(m.resolve_movie(None, Some("tt0000611")), Some(161));
    // From the Fribb list directly (no AniDB id).
    assert_eq!(m.resolve_movie(Some(950), None), Some(180));
    assert_eq!(m.resolve_movie(None, Some("tt0000950")), Some(180));
    // MOVIE type wins over a SPECIAL sharing the TMDB id.
    assert_eq!(m.resolve_movie(Some(960), None), Some(182));
    // Unknown TMDB id, known IMDb id.
    assert_eq!(m.resolve_movie(Some(1), Some("tt0000900")), Some(160));
    assert_eq!(m.anilist_for_anidb(10), Some(110));
}

#[test]
fn rejects_non_lists() {
    assert!(Mapper::from_slices(b"{}", XML.as_bytes()).is_err());
    assert!(Mapper::from_slices(JSON.as_bytes(), b"<html></html>").is_err());
}

#[test]
fn series_for_anilist_reverse_lookup() {
    use animemap::SeriesRef;
    let m = mapper();
    // A cour that starts a TVDB season, with its TMDB season too.
    assert_eq!(
        m.series_for_anilist(112),
        Some(SeriesRef { tvdb: Some(1000), tvdb_season: Some(2), tmdb: Some(5000), tmdb_season: Some(3), absolute: false })
    );
    // Second cour of TVDB season 1 (episode offset): still season 1.
    assert_eq!(m.series_for_anilist(111).and_then(|r| r.tvdb_season), Some(1));
    // Absolute numbering: the series, no season.
    assert_eq!(
        m.series_for_anilist(120),
        Some(SeriesRef { tvdb: Some(2000), tvdb_season: None, tmdb: Some(6000), tmdb_season: None, absolute: true })
    );
    // TMDB only.
    assert_eq!(
        m.series_for_anilist(150),
        Some(SeriesRef { tvdb: None, tvdb_season: None, tmdb: Some(7000), tmdb_season: Some(2), absolute: false })
    );
    // Specials season 0 gives no season; movies and unknown ids give nothing.
    assert_eq!(m.series_for_anilist(113).and_then(|r| r.tvdb_season), None);
    assert_eq!(m.series_for_anilist(161), None);
    assert_eq!(m.series_for_anilist(160), None);
    assert_eq!(m.series_for_anilist(999), None);
}

#[test]
fn movie_for_anilist() {
    let m = mapper();
    let x = m.movie_for_anilist(160).expect("Movie X");
    assert_eq!(x.tmdb, [900, 901]);
    assert_eq!(x.imdb, ["tt0000900"]);
    // Fribb-only movie.
    let y = m.movie_for_anilist(180).expect("Fribb movie");
    assert_eq!((y.tmdb.as_slice(), y.imdb.as_slice()), (&[950][..], &["tt0000950".to_string()][..]));
    // Round trip with resolve_movie.
    assert_eq!(m.resolve_movie(x.tmdb.first().copied(), None), Some(160));
    // A series with no movie ids, and an unknown id.
    assert_eq!(m.movie_for_anilist(130), None);
    assert_eq!(m.movie_for_anilist(4242), None);
}

#[test]
fn runs_on_into_another_season() {
    let xml = r#"<anime-list>
  <anime anidbid="1" tvdbid="1000" defaulttvdbseason="1" episodeoffset="" tmdbtv="5000" tmdbseason="1" tmdboffset="" tmdbid="" imdbid="">
    <mapping-list><mapping anidbseason="1" tvdbseason="2" start="14" end="26" offset="-13"/></mapping-list>
  </anime>
</anime-list>"#;
    let m = Mapper::from_slices(br#"[{"type":"TV","anidb_id":1,"anilist_id":101}]"#, xml.as_bytes()).unwrap();
    assert!(m.spans_seasons(101));
    // Rules within its season, or for a special of it, don't count.
    assert!(!mapper().spans_seasons(112));
    assert!(!mapper().spans_seasons(110));
}

#[test]
fn where_an_entry_starts_on_tmdb() {
    use animemap::TmdbPlace;
    let xml = r#"<anime-list>
  <anime anidbid="1" tvdbid="1000" defaulttvdbseason="1" tmdbtv="5000" tmdbseason="1"/>
  <anime anidbid="2" tvdbid="1000" defaulttvdbseason="1" episodeoffset="12" tmdbtv="5000" tmdbseason="1" tmdboffset="12"/>
  <anime anidbid="3" tvdbid="1000" defaulttvdbseason="2" tmdbtv="5000" tmdbseason="2">
    <mapping-list><mapping anidbseason="0" tmdbseason="0">;1-4;</mapping></mapping-list>
  </anime>
  <anime anidbid="4" tvdbid="1000" defaulttvdbseason="a" tmdbtv="5000" tmdbseason="a"/>
  <anime anidbid="5" tvdbid="1000" defaulttvdbseason="3" tmdbtv="5000" tmdbseason="3">
    <mapping-list><mapping anidbseason="1" tmdbseason="4" start="14" end="26" offset="-13"/></mapping-list>
  </anime>
  <anime anidbid="6" tvdbid="1000" defaulttvdbseason="0" tmdbtv="5000" tmdbseason="0"/>
  <anime anidbid="7" tvdbid="1000" defaulttvdbseason="4"/>
</anime-list>"#;
    let ids: Vec<String> = (1..=7).map(|n| format!(r#"{{"type":"TV","anidb_id":{n},"anilist_id":{}}}"#, 100 + n)).collect();
    let m = Mapper::from_slices(format!("[{}]", ids.join(",")).as_bytes(), xml.as_bytes()).unwrap();
    let at = |id| m.tmdb_place(id).map(|p| (p.show, p.season, p.first_episode));
    assert_eq!(m.tmdb_place(101), Some(TmdbPlace { show: 5000, season: 1, first_episode: 1 }));
    assert_eq!(at(102), Some((5000, 1, 13)), "a second cour");
    assert_eq!(at(103), Some((5000, 2, 1)));
    assert_eq!(at(104), None, "in all of them");
    assert_eq!(at(105), None, "in two");
    assert_eq!(at(106), None, "a special");
    assert_eq!(at(107), None, "only on TVDB");
}
