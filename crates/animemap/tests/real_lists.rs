//! Downloads the real community lists and checks well-known shows.
//! Run with: `cargo test --release --test real_lists -- --ignored --nocapture`

use std::time::{Duration, Instant};

use animemap::{AnimeTarget, EpisodeQuery, FetchStatus, Mapper};

fn tvdb(id: u32, season: u32, episode: u32) -> EpisodeQuery {
    EpisodeQuery {
        tvdb_id: Some(id),
        season,
        episode,
        ..Default::default()
    }
}

fn target(m: &Mapper, q: EpisodeQuery) -> Option<(u32, u32)> {
    m.resolve_episode(&q)
        .map(|AnimeTarget { anilist_id, episode, .. }| (anilist_id, episode))
}

#[tokio::test]
#[ignore = "downloads ~7 MB from raw.githubusercontent.com"]
async fn real_lists() {
    let dir = tempfile::tempdir().expect("tempdir");
    let day = Duration::from_secs(86_400);

    let t = Instant::now();
    let m = Mapper::load(dir.path(), day).await.expect("download + parse");
    let info = m.load_info().expect("info");
    println!("first load (download + parse): {:?} {info:?}", t.elapsed());
    assert_eq!(info.fribb, FetchStatus::Downloaded);
    assert_eq!(info.anime_lists, FetchStatus::Downloaded);
    assert!(info.mapped_entries > 8_000, "{info:?}");
    assert!(info.anilist_links > 12_000, "{info:?}");

    // Second load: fresh cache, no request.
    let t = Instant::now();
    let m2 = Mapper::load(dir.path(), day).await.expect("cached");
    println!("cached load (parse only): {:?}", t.elapsed());
    assert_eq!(m2.load_info().map(|i| i.fribb), Some(FetchStatus::Fresh));

    // Expired cache: conditional request (ETag) should give 304.
    let m3 = Mapper::load(dir.path(), Duration::ZERO).await.expect("revalidate");
    println!("revalidated: {:?}", m3.load_info());

    // Attack on Titan, TVDB 267440: each split cour is its own AniList entry.
    assert_eq!(target(&m, tvdb(267440, 1, 1)), Some((16498, 1)));
    assert_eq!(target(&m, tvdb(267440, 2, 12)), Some((20958, 12)));
    assert_eq!(target(&m, tvdb(267440, 3, 1)), Some((99147, 1)));
    assert_eq!(target(&m, tvdb(267440, 3, 13)), Some((104578, 1)), "S3 part 2");
    assert_eq!(target(&m, tvdb(267440, 3, 22)), Some((104578, 10)));
    assert_eq!(target(&m, tvdb(267440, 4, 16)), Some((110277, 16)));
    assert_eq!(target(&m, tvdb(267440, 4, 17)), Some((131681, 1)), "Final Season part 2");
    // TVDB S0E7 is the first OAD (explicit mapping); S0E1 is a TV special.
    assert_eq!(target(&m, tvdb(267440, 0, 7)), Some((18397, 1)));
    assert_eq!(target(&m, tvdb(267440, 0, 1)), None);

    // Same show via TMDB 1429 only.
    let q = EpisodeQuery {
        tmdb_id: Some(1429),
        season: 3,
        episode: 13,
        ..Default::default()
    };
    assert_eq!(target(&m, q), Some((104578, 1)));

    // One Piece, TVDB 81797: absolute AniDB numbering with per-season ranges.
    assert_eq!(target(&m, tvdb(81797, 1, 1)), Some((21, 1)));
    assert_eq!(target(&m, tvdb(81797, 2, 1)), Some((21, 9)));
    assert_eq!(target(&m, tvdb(81797, 21, 1)), Some((21, 892)));

    // Naruto Shippuuden, TVDB 79824.
    assert_eq!(target(&m, tvdb(79824, 10, 1)), Some((1735, 197)));

    // Unknown series.
    assert_eq!(target(&m, tvdb(1, 1, 1)), None);

    // Princess Mononoke (TMDB 128, IMDb tt0119698).
    assert_eq!(m.resolve_movie(Some(128), None), Some(164));
    assert_eq!(m.resolve_movie(None, Some("tt0119698")), Some(164));

    // Parse timing on the cached files (the number that matters at startup).
    let t = Instant::now();
    let _ = Mapper::from_files(
        &dir.path().join(animemap::FRIBB_FILE),
        &dir.path().join(animemap::ANIME_LISTS_FILE),
    )
    .expect("parse");
    println!("from_files parse: {:?}", t.elapsed());
}
