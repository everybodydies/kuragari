//! Which AniList series a show's files hold, on small hand-written lists.

use std::collections::HashSet;

use animemap::{Held, Mapper};

/// Show 1000 / 5000 has three seasons on TVDB, the third in two parts, and is
/// one long season on TMDB. Show 2000 / 6000 has the same two on both.
const XML: &str = r#"<anime-list>
  <anime anidbid="1" tvdbid="1000" defaulttvdbseason="1" episodeoffset="" tmdbtv="5000" tmdbseason="1" tmdboffset=""/>
  <anime anidbid="2" tvdbid="1000" defaulttvdbseason="2" episodeoffset="" tmdbtv="5000" tmdbseason="1" tmdboffset="25"/>
  <anime anidbid="3" tvdbid="1000" defaulttvdbseason="3" episodeoffset="" tmdbtv="5000" tmdbseason="1" tmdboffset="50"/>
  <anime anidbid="4" tvdbid="1000" defaulttvdbseason="3" episodeoffset="12" tmdbtv="5000" tmdbseason="1" tmdboffset="62"/>
  <anime anidbid="5" tvdbid="1000" defaulttvdbseason="0" episodeoffset="3" tmdbtv="5000" tmdbseason="0" tmdboffset="3"/>
  <anime anidbid="6" tvdbid="1000" defaulttvdbseason="0" episodeoffset="9" tmdbtv="" tmdbseason="" tmdboffset="" tmdbid="9"/>
  <anime anidbid="11" tvdbid="2000" defaulttvdbseason="1" episodeoffset="" tmdbtv="6000" tmdbseason="1" tmdboffset=""/>
  <anime anidbid="12" tvdbid="2000" defaulttvdbseason="2" episodeoffset="" tmdbtv="6000" tmdbseason="2" tmdboffset=""/>
  <anime anidbid="21" tvdbid="3000" defaulttvdbseason="a" episodeoffset=""/>
  <anime anidbid="22" tvdbid="3000" defaulttvdbseason="a" episodeoffset="50"/>
  <anime anidbid="31" tvdbid="4000" defaulttvdbseason="1" episodeoffset=""/>
</anime-list>"#;

fn mapper() -> Mapper {
    let kind = |n: u32| match n {
        5 => "ONA",
        6 => "MOVIE",
        _ => "TV",
    };
    let list: Vec<String> = [1, 2, 3, 4, 5, 6, 11, 12, 21, 22, 31].iter().map(|&n| format!(r#"{{"type":"{}","anidb_id":{n},"anilist_id":{}}}"#, kind(n), 100 + n)).collect();
    Mapper::from_slices(format!("[{}]", list.join(",")).as_bytes(), XML.as_bytes()).unwrap()
}

fn season(n: u32, episodes: std::ops::RangeInclusive<u32>) -> Vec<(u32, u32)> {
    episodes.map(|e| (n, e)).collect()
}

fn held(episodes: &[(u32, u32)]) -> Vec<u32> {
    let Held { there: anilist, missing, unclear } = mapper().held(Some(1000), Some(5000), episodes);
    assert_eq!(unclear, HashSet::new(), "{anilist:?}");
    assert_eq!(anilist.union(&missing).copied().collect::<HashSet<_>>(), (101..=105).collect(), "each is there or not");
    let mut all: Vec<u32> = anilist.into_iter().collect();
    all.sort_unstable();
    all
}

#[test]
fn a_long_season_on_tmdb_is_told_apart_by_its_episodes() {
    assert_eq!(held(&season(1, 51..=62)), [103], "only the third, as TMDB counts");
    assert_eq!(held(&season(1, 26..=50)), [102]);
    assert_eq!(held(&season(1, 1..=74)), [101, 102, 103, 104]);
    assert_eq!(held(&season(1, 1..=25)), [101], "the same on both");
}

#[test]
fn seasons_as_tvdb_has_them() {
    assert_eq!(held(&season(2, 1..=25)), [102]);
    assert_eq!(held(&season(3, 13..=24)), [104], "only its second part");
    assert_eq!(held(&[season(1, 1..=25), season(3, 1..=12)].concat()), [101, 103]);
}

#[test]
fn specials_are_only_there_with_their_own_file() {
    assert_eq!(held(&[(1, 1), (0, 4)]), [101, 105]);
    let m = mapper();
    assert!(m.is_special(105) && !m.is_special(101) && !m.is_special(106));
}

#[test]
fn what_the_lists_cannot_place_is_unclear() {
    let m = mapper();
    let far = m.held(Some(1000), Some(5000), &[season(1, 24..=26), season(2, 1..=3)].concat());
    assert_eq!((far.there, far.unclear), ([101, 102].into(), [1].into()), "26 is past the end of the first");
    assert_eq!(far.missing, [103, 104, 105].into(), "the first season's stray says nothing of the others");
    let far = m.held(Some(1000), None, &season(1, 24..=26));
    assert_eq!((far.there, far.missing), ([101].into(), [105].into()), "without the TMDB id it may be TMDB's numbering");
    assert_eq!(m.held(Some(1000), Some(5000), &[(7, 1)]), Held { unclear: [7].into(), ..Held::default() });
    // Without the earlier seasons nobody knows where season 2 starts.
    let absolute = m.held(Some(3000), None, &[(1, 51), (2, 1)]);
    assert_eq!((absolute.there, absolute.missing, absolute.unclear), ([122].into(), [].into(), [2].into()));
    assert_eq!(m.held(None, None, &[(1, 1)]), Held::default());
}

#[test]
fn entries_the_lists_mix_up_are_never_missing() {
    let xml = r#"<anime-list>
  <anime anidbid="1" tvdbid="7" defaulttvdbseason="1" episodeoffset=""/>
  <anime anidbid="2" tvdbid="7" defaulttvdbseason="1" episodeoffset="12"/>
  <anime anidbid="3" tvdbid="7" defaulttvdbseason="0" episodeoffset=""/>
  <anime anidbid="4" tvdbid="7" defaulttvdbseason="0" episodeoffset=""/>
</anime-list>"#;
    // AniList has 1 in two halves, 101 and 109.
    let json = r#"[{"type":"TV","anidb_id":1,"anilist_id":101},{"type":"TV","anidb_id":1,"anilist_id":109},{"type":"TV","anidb_id":2,"anilist_id":102},
  {"type":"ONA","anidb_id":3,"anilist_id":103},{"type":"ONA","anidb_id":4,"anilist_id":104}]"#;
    let held = Mapper::from_slices(json.as_bytes(), xml.as_bytes()).unwrap().held(Some(7), None, &[(1, 1), (0, 1)]);
    assert_eq!((held.there, held.missing), ([101].into(), [102].into()));
}

#[test]
fn only_shows_with_shared_seasons_need_their_episodes() {
    let m = mapper();
    assert!(m.needs_episodes(Some(1000), Some(5000)));
    assert!(m.needs_episodes(Some(1000), None), "two parts of season 3");
    assert!(!m.needs_episodes(Some(2000), Some(6000)));
    assert!(m.needs_episodes(Some(3000), None), "numbered absolutely");
    assert!(!m.needs_episodes(Some(4000), None), "just one");
    assert!(!m.needs_episodes(Some(9999), None));
    assert_eq!(m.series_of_show(Some(1000), Some(5000)), [101, 102, 103, 104]);
}
