//! Parse timing and memory of cached lists:
//! `cargo run --release --example parse_stats -- <anime-list-mini.json> <anime-list-full.xml>`

use std::time::Instant;

fn rss(field: &str) -> String {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with(field)).map(str::to_owned))
        .unwrap_or_else(|| format!("{field} n/a"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [json, xml] = args.as_slice() else {
        eprintln!("usage: parse_stats <anime-list-mini.json> <anime-list-full.xml>");
        std::process::exit(2);
    };
    println!("before: {}", rss("VmRSS"));
    let t = Instant::now();
    let m = animemap::Mapper::from_files(json.as_ref(), xml.as_ref()).expect("parse");
    println!("parse: {:?}", t.elapsed());
    println!("after: {} / peak {}", rss("VmRSS"), rss("VmHWM"));
    let hit = m.resolve_episode(&animemap::EpisodeQuery {
        tvdb_id: Some(267440),
        season: 3,
        episode: 13,
        ..Default::default()
    });
    println!("AoT S3E13 -> {hit:?}");
}
