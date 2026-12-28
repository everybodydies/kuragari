//! Several entries that could have the same episode: the lists are resolved
//! the same way in whatever order they come.

use animemap::{EpisodeQuery, Mapper, SeriesRef};

/// `entries` of the lists. AniDB entry n is n + 100 on AniList.
fn mapper(entries: &[&str]) -> Mapper {
    let json: Vec<String> = (1..10).map(|n| format!(r#"{{"type":"TV","anidb_id":{n},"anilist_id":{}}}"#, n + 100)).collect();
    let xml = format!("<anime-list>{}</anime-list>", entries.concat());
    Mapper::from_slices(format!("[{}]", json.join(",")).as_bytes(), xml.as_bytes()).unwrap()
}

/// AniDB entry `n` of TVDB show 1.
fn entry(n: u32, season: &str, offset: &str, mappings: &str) -> String {
    format!(
        r#"<anime anidbid="{n}" tvdbid="1" defaulttvdbseason="{season}" episodeoffset="{offset}"><mapping-list>{mappings}</mapping-list></anime>"#
    )
}

/// A mapping of regular episodes to season 1 from AniDB episode `start` on.
fn range(start: u32, offset: i32) -> String {
    format!(r#"<mapping anidbseason="1" tvdbseason="1" start="{start}" offset="{offset}"/>"#)
}

fn find(m: &Mapper, season: u32, episode: u32, absolute: Option<u32>) -> Option<(u32, u32)> {
    let q = EpisodeQuery { tvdb_id: Some(1), season, episode, absolute_episode: absolute, ..Default::default() };
    m.resolve_episode(&q).map(|t| (t.anidb_id, t.episode))
}

/// What the entries give in every order.
fn find_in_any_order(entries: &[String], season: u32, episode: u32, absolute: Option<u32>) -> Option<(u32, u32)> {
    let mut order: Vec<&str> = entries.iter().map(String::as_str).collect();
    let found = find(&mapper(&order), season, episode, absolute);
    for _ in 0..2 {
        for i in 1..order.len() {
            order.swap(i - 1, i);
            assert_eq!(find(&mapper(&order), season, episode, absolute), found, "{order:?}");
        }
    }
    found
}

#[test]
fn the_range_that_starts_last_wins() {
    let whole = entry(1, "", "", &range(1, 0));
    let later = entry(2, "", "", &range(2, 12));
    assert_eq!(find_in_any_order(&[whole.clone(), later.clone()], 1, 14, None), Some((2, 2)));
    assert_eq!(find_in_any_order(&[whole.clone(), later.clone()], 1, 13, None), Some((1, 13)));

    // Two that start alike leave it open, unless a third starts after them.
    let alike = entry(3, "", "", &range(1, 5));
    assert_eq!(find_in_any_order(&[whole.clone(), alike.clone()], 1, 14, None), None);
    assert_eq!(find_in_any_order(&[whole, alike, later], 1, 14, None), Some((2, 2)));
    // Within one entry the first rule counts.
    let twice = entry(1, "", "", &(range(1, 0) + &range(1, 3)));
    assert_eq!(find(&mapper(&[&twice]), 1, 8, None), Some((1, 8)));
}

#[test]
fn a_range_needs_only_one_of_its_numbers() {
    let rule = |attrs: &str| entry(1, "", "", &format!(r#"<mapping anidbseason="1" tvdbseason="1" {attrs}/>"#));
    let at = |attrs: &str, episode| find(&mapper(&[&rule(attrs)]), 1, episode, None);
    assert_eq!((at(r#"start="3""#, 2), at(r#"start="3""#, 3)), (None, Some((1, 3))));
    assert_eq!((at(r#"end="3""#, 3), at(r#"end="3""#, 4)), (Some((1, 3)), None));
    assert_eq!(at(r#"offset="2""#, 3), Some((1, 1)));
    assert_eq!(at("", 1), None, "no range at all");
}

#[test]
fn a_pair_takes_only_its_own_episode_out_of_a_range() {
    let pairs = r#"<mapping anidbseason="0" tvdbseason="0">;3-1;</mapping><mapping anidbseason="1" tvdbseason="2">;4-9;</mapping>"#;
    let m = mapper(&[&entry(1, "", "", &(range(1, 0) + pairs))]);
    assert_eq!(find(&m, 1, 3, None), Some((1, 3)), "special 3 is another episode");
    assert_eq!(find(&m, 1, 4, None), None, "it is in season 2");
    assert_eq!(find(&m, 2, 9, None), Some((1, 4)));
    assert_eq!(find(&m, 1, 5, None), Some((1, 5)));
}

#[test]
fn the_part_of_a_season_that_starts_last_wins() {
    let parts = [entry(1, "1", "", ""), entry(2, "1", "12", "")];
    assert_eq!(find_in_any_order(&parts, 1, 13, None), Some((2, 1)));
    assert_eq!(find_in_any_order(&parts, 1, 12, None), Some((1, 12)));
    let [first, second] = parts;
    let alike = entry(3, "1", "", "");
    assert_eq!(find_in_any_order(&[first.clone(), alike.clone()], 1, 13, None), None);
    assert_eq!(find_in_any_order(&[first, alike, second], 1, 13, None), Some((2, 1)));
}

#[test]
fn counted_through_the_entry_that_starts_last_wins_too() {
    let parts = [entry(1, "a", "", ""), entry(2, "a", "50", "")];
    assert_eq!(find_in_any_order(&parts, 3, 1, Some(51)), Some((2, 1)));
    assert_eq!(find_in_any_order(&parts, 3, 1, Some(50)), Some((1, 50)));
    let [first, second] = parts;
    let alike = entry(3, "a", "", "");
    assert_eq!(find_in_any_order(&[first.clone(), alike.clone()], 3, 1, Some(51)), None);
    assert_eq!(find_in_any_order(&[first, alike, second], 3, 1, Some(51)), Some((2, 1)));
    // Counting starts at 1.
    assert_eq!(find(&mapper(&[&entry(1, "a", "-5", "")]), 3, 1, Some(0)), None);
}

/// Many one-off entries have the specials as their season. One that says
/// where its episodes are is taken by its word.
#[test]
fn among_the_specials_an_entry_with_rules_goes_by_them() {
    let special = r#"<mapping anidbseason="0" tvdbseason="0">;1-8;</mapping>"#;
    let special_range = r#"<mapping anidbseason="0" tvdbseason="0" start="1" end="1" offset="7"/>"#;
    let pair = r#"<mapping anidbseason="1" tvdbseason="0">;1-20;</mapping>"#;
    let range = r#"<mapping anidbseason="1" tvdbseason="0" start="1" end="1" offset="19"/>"#;
    for (rules, expected) in [("", Some((1, 5))), (special, Some((1, 5))), (special_range, Some((1, 5))), (pair, None), (range, None)] {
        let m = mapper(&[&entry(1, "0", "", rules)]);
        assert_eq!(find(&m, 0, 5, None), expected, "{rules}");
    }
    // In a season they only take out their own episodes.
    assert_eq!(find(&mapper(&[&entry(1, "1", "", pair)]), 1, 5, None), Some((1, 5)));
}

#[test]
fn only_a_regular_episode_in_another_season_makes_it_run_on() {
    let spans = |default: &str, rules: &str| mapper(&[&entry(1, default, "", rules)]).spans_seasons(101);
    let to = |anidb: u32, season: u32, pair: &str| format!(r#"<mapping anidbseason="{anidb}" tvdbseason="{season}">;{pair};</mapping>"#);
    assert!(spans("1", &to(1, 2, "13-1")));
    assert!(!spans("1", &to(1, 1, "13-14")), "its own season");
    assert!(!spans("1", &to(1, 0, "13-1")), "the specials");
    assert!(!spans("1", &to(0, 2, "1-1")), "a special of it");
    assert!(!spans("1", &to(1, 2, "13-0")), "not there at all");
    assert!(!spans("a", &to(1, 2, "13-1")), "counted through");
}

#[test]
fn numbers_that_are_none_are_left_out() {
    let m = mapper(&[
        r#"<anime anidbid="1" tvdbid="0" defaulttvdbseason="1" tmdbtv="0" tmdbseason="1" tmdbid="0,7" imdbid="tt,ttx,tt0000012"/>"#,
        r#"<anime anidbid="2" tvdbid="0" tmdbtv="0" tmdbid="0" imdbid="tt"/>"#,
    ]);
    let film = m.movie_for_anilist(101).unwrap();
    assert_eq!((film.tmdb, film.imdb), (vec![7], vec!["tt0000012".to_owned()]));
    assert_eq!(m.series_for_anilist(101), None);
    assert_eq!(m.movie_for_anilist(102), None);
    let q = EpisodeQuery { tvdb_id: Some(0), tmdb_id: Some(0), season: 1, episode: 1, ..Default::default() };
    assert_eq!(m.resolve_episode(&q), None);
}

#[test]
fn a_known_tvdb_show_is_not_looked_up_by_imdb_as_well() {
    let json = br#"[{"type":"TV","anidb_id":1,"anilist_id":101,"tvdb_id":1,"imdb_id":["tt0000005"]},
        {"type":"MOVIE","anidb_id":2,"anilist_id":102,"tvdb_id":3,"imdb_id":["tt0000006"]},
        {"type":"TV","anidb_id":3,"anilist_id":103,"tvdb_id":9}]"#;
    let xml = format!("<anime-list>{}<anime anidbid=\"3\" tmdbtv=\"4\" tmdbseason=\"2\"/></anime-list>", entry(1, "1", "", ""));
    let m = Mapper::from_slices(json, xml.as_bytes()).unwrap();
    let q = |tvdb| EpisodeQuery { tvdb_id: tvdb, imdb_id: Some("tt0000005".into()), season: 1, episode: 2, ..Default::default() };
    assert_eq!(m.resolve_episode(&q(None)).map(|t| t.anilist_id), Some(101));
    assert_eq!(m.resolve_episode(&q(Some(77))), None, "another show than the IMDb id says");
    // The lists know TMDB, the TVDB id is only in the other source.
    let there = SeriesRef { tvdb: Some(9), tmdb: Some(4), tmdb_season: Some(2), ..Default::default() };
    assert_eq!(m.series_for_anilist(103), Some(there));
    assert_eq!(m.series_for_anilist(102), None, "a movie");
}

#[test]
fn a_movie_both_ids_agree_on_wins() {
    let json = br#"[{"type":"MOVIE","anidb_id":1,"anilist_id":101,"themoviedb_id":{"movie":[7]}},
        {"type":"MOVIE","anidb_id":2,"anilist_id":102,"themoviedb_id":{"movie":[7]},"imdb_id":["tt0000007"]},
        {"type":"MOVIE","anidb_id":3,"anilist_id":103,"imdb_id":["tt0000008"]}]"#;
    let m = Mapper::from_slices(json, b"<anime-list/>").unwrap();
    assert_eq!(m.resolve_movie(Some(7), None), Some(101));
    assert_eq!(m.resolve_movie(Some(7), Some("tt0000007")), Some(102));
    assert_eq!(m.resolve_movie(Some(7), Some("tt0000008")), Some(101), "no agreement: TMDB");
    assert_eq!(m.movie_for_anilist(103).unwrap().imdb, ["tt0000008"], "only on IMDb");
}
