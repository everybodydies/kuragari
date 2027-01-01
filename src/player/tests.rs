use kuragari_core::skipping::{Moment, Offer};
use kuragari_core::skips::save_show_skips;
use store::Store;

use super::jump::Went;
use super::*;

#[test]
fn chapter_keys_step_between_starts() {
    let starts = [0.0, 90.0, 1300.0, 1400.0];
    // Forward: the next start, skipping one just under the playhead.
    assert_eq!(chapter_target(&starts, 100.0, true), Some(2));
    assert_eq!(chapter_target(&starts, 89.8, true), Some(2));
    assert_eq!(chapter_target(&starts, 1450.0, true), None);
    // Back: this chapter's start, or the one before within 3 s of it.
    assert_eq!(chapter_target(&starts, 500.0, false), Some(1));
    assert_eq!(chapter_target(&starts, 91.0, false), Some(0));
    assert_eq!(chapter_target(&starts, 1.0, false), None);
    assert_eq!(chapter_target(&[], 10.0, true), None);
}

fn outro(start_secs: f64, end_secs: f64) -> MediaSegment {
    MediaSegment { kind: SegmentKind::Outro, start_secs, end_secs }
}

#[test]
fn the_systems_controls_keep_a_new_episodes_name_back() {
    let mut item = Item {
        name: "Slack Tide".into(),
        kind: ItemKind::Episode,
        series_name: Some("Meridian".into()),
        parent_index_number: Some(2),
        index_number: Some(6),
        ..Item::default()
    };
    let shown = |item: &Item, hide| poll::now_playing_titles(item, hide).0;
    assert_eq!(shown(&item, false), "S2 · E6 · Slack Tide");
    assert_eq!(shown(&item, true), "S2 · E6");
    item.user_data = Some(jellyfin::UserData { played: true, ..Default::default() });
    assert_eq!(shown(&item, true), "S2 · E6 · Slack Tide");
}

#[test]
fn unknown_credits_and_the_last_seconds() {
    let mut p = Prefs::default();
    let mut s = session(jellyfin::PlayMethod::DirectPlay, 9000.0, None, false);
    s.position = 8280.0;
    assert!(past_mark(&p, &s));
    // Markers still on their way: 92 % may be before the credits.
    s.segments_loading = true;
    assert!(!past_mark(&p, &s));
    assert_eq!(stop_mark(&p, &s, 9000.0), 9000.0);
    s.segments_loading = false;
    assert_eq!(stop_mark(&p, &s, 9000.0), 8100.0);
    s.skipping.set_parts(vec![outro(8700.0, 9000.0)], None);
    assert!(!past_mark(&p, &s));
    s.position = 8700.0;
    assert!(past_mark(&p, &s));
    // "The very end": the last seconds are the end.
    p.watched_percent = 100;
    assert!(!past_mark(&p, &s));
    s.position = 8998.0;
    assert!(past_mark(&p, &s));
    // Not all of a 5-second clip.
    let mut clip = session(jellyfin::PlayMethod::DirectPlay, 5.0, None, false);
    assert!(!past_mark(&p, &clip));
    clip.position = 4.9;
    assert!(past_mark(&p, &clip));
}

#[test]
fn reports_stay_below_the_servers_played_mark() {
    let mut s = session(jellyfin::PlayMethod::DirectPlay, 9000.0, None, false);
    s.item.run_time_ticks = Some(secs_to_ticks(9000.0));
    s.position = 8000.0;
    assert_eq!(reported_position(&s), 8000.0);
    s.position = 8400.0;
    assert_eq!(reported_position(&s), 8055.0);
    // A longer version than the item's own runtime: the server's counts.
    s.item.run_time_ticks = Some(secs_to_ticks(8000.0));
    assert_eq!(reported_position(&s), 7160.0);
    // A rewatch: it stays watched.
    s.item.user_data = Some(jellyfin::UserData { played: true, ..Default::default() });
    assert_eq!(reported_position(&s), 8400.0);
}

#[test]
fn up_next_waits_for_a_menu_and_over_paused_credits() {
    assert!(!countdown_held(false, false, false));
    assert!(!countdown_held(true, false, false));
    assert!(countdown_held(true, true, false));
    // Ended: nothing plays that could be paused.
    assert!(!countdown_held(false, true, false));
    assert!(countdown_held(false, false, true) && countdown_held(true, false, true));
}

#[test]
fn a_countdown_after_the_end_can_be_turned_off() {
    let on = Prefs::default();
    assert!(counts_after_end(&on, true, false) && counts_after_end(&on, false, true));
    assert!(!counts_after_end(&on, false, false), "it ran over the last seconds");
    let off = Prefs { up_next_only_while_playing: true, ..Prefs::default() };
    assert!(!counts_after_end(&off, true, false) && !counts_after_end(&off, false, true));
    assert!(!counts_after_end(&Prefs { up_next_countdown: 0, ..on }, true, true));
}

fn session(method: jellyfin::PlayMethod, mpv_duration: f64, source_runtime: Option<f64>, local: bool) -> Session {
    Session {
        item: Item { run_time_ticks: Some(secs_to_ticks(3000.0)), ..Item::default() },
        start: PlaybackStart {
            item_id: String::new(),
            stream_url: String::new(),
            play_session_id: String::new(),
            media_source_id: String::new(),
            play_method: method,
            media_source: jellyfin::MediaSource {
                run_time_ticks: source_runtime.map(secs_to_ticks),
                ..Default::default()
            },
            external_subtitles: Vec::new(),
            more_audio: Vec::new(),
        },
        started: true,
        last_report: Instant::now(),
        cut_short: None,
        paused: false,
        position: 0.0,
        duration: mpv_duration,
        skipping: Skipping::default(),
        segments_loading: false,
        marked: None,
        file_chapters: None,
        show_skips: ShowSkips::default(),
        season_marks: SeasonMarks::default(),
        jumped: Vec::new(),
        paused_by_hand: false,
        starts_here: false,
        following: Vec::new(),
        previous: None,
        local,
        file_started: true,
        forced_files: Vec::new(),
        audio: None,
        subtitles_picked: false,
        audio_picked: false,
        switching: None,
        rebuffer: Rebuffer::Off,
        landing: None,
        held_skip: None,
    }
}

#[test]
fn a_converted_video_goes_on_with_another_audio_track() {
    use jellyfin::{MediaStream, StreamKind};
    let stream = |index| MediaStream { index, kind: StreamKind::Audio, ..MediaStream::default() };
    let mut s = session(jellyfin::PlayMethod::Transcode, 3000.0, None, false);
    s.start.media_source.media_streams = vec![stream(1), stream(2)];
    s.start.media_source.default_audio_stream_index = Some(1);
    assert_eq!(s.next_audio(), Some(2));
    // A second press while the first is on its way: back to the one that plays.
    assert!(s.picks_audio(2));
    assert_eq!(s.next_audio(), Some(1));
    assert!(!s.picks_audio(1) && s.switching.is_none());
    // From where a jump was heading, and nothing of the old stream counts.
    (s.position, s.landing) = (600.0, Some(Landing::new(900.0, Instant::now())));
    let mut start = s.start.clone();
    start.media_source.default_audio_stream_index = Some(2);
    assert_eq!(s.switch_to(start, Some(Some(5))), 900.0);
    assert!(!s.started && !s.file_started && s.landing.is_none());
    assert_eq!(s.report(s.position, false).audio_stream_index, Some(2));
    assert_eq!(s.next_audio(), Some(1));
    // Picked while that loads, it is asked for afterwards.
    assert!(s.goes_on() && !s.picks_audio(1));
    assert_eq!(s.switching, Some(Switching::Loads { subtitles: Some(Some(5)), then: Some(1) }));
    assert!(!s.picks_audio(2));
    assert_eq!(s.switching, Some(Switching::Loads { subtitles: Some(Some(5)), then: None }));
    // A download, or a video that plays as it is, has its own.
    s.local = true;
    assert_eq!(s.next_audio(), None);
}

#[test]
fn the_screen_stays_on_while_playing_and_a_while_when_waiting() {
    let (start, mut since) = (Instant::now(), None);
    let at = |secs| start + Duration::from_secs(secs);
    let limit = SCREEN_WAIT.as_secs();
    assert!(stays_on(true, false, &mut since, at(0)));
    // Paused.
    assert!(!stays_on(false, false, &mut since, at(1)));
    assert!(stays_on(false, true, &mut since, at(2)));
    assert!(stays_on(false, true, &mut since, at(1 + limit)));
    assert!(!stays_on(false, true, &mut since, at(2 + limit)));
    // Playing starts the wait afresh.
    assert!(stays_on(true, false, &mut since, at(3 + limit)));
    assert!(stays_on(false, true, &mut since, at(4 + limit)));
}

#[test]
fn eof_length_trusts_mpv_except_for_a_transcode() {
    use jellyfin::PlayMethod::*;
    // Direct play: the file's own length, even if the server's runtime
    // (3000 s) is longer.
    assert_eq!(eof_duration(&session(DirectPlay, 2640.0, None, false)), 2640.0);
    // A transcode that died at 1200 s: mpv only knows that far.
    assert_eq!(eof_duration(&session(Transcode, 1200.0, None, false)), 3000.0);
    // The chosen version's runtime beats the item's.
    assert_eq!(eof_duration(&session(Transcode, 1200.0, Some(2700.0), false)), 2700.0);
    // mpv doesn't know: the runtime.
    assert_eq!(eof_duration(&session(DirectStream, 0.0, None, false)), 3000.0);
    // A download is never a transcode in progress.
    assert_eq!(eof_duration(&session(Transcode, 2640.0, None, true)), 2640.0);
}

#[test]
fn trickplay_cache_drops_least_recently_used() {
    let mut c = TileCache::new(2);
    c.insert(1, "a");
    c.insert(2, "b");
    // Using 1 makes 2 the oldest.
    assert_eq!(c.get(1), Some(&"a"));
    c.insert(3, "c");
    assert!(c.contains(1) && c.contains(3) && !c.contains(2));
    // Replacing a tile doesn't grow the cache.
    c.insert(3, "c2");
    assert_eq!(c.entries.len(), 2);
    assert_eq!(c.get(3), Some(&"c2"));
    assert_eq!(c.get(2), None);
}

#[test]
fn rewind_on_resume() {
    assert_eq!(resume_position(0.0, 10), 0.0);
    assert_eq!(resume_position(125.0, 10), 115.0);
    assert_eq!(resume_position(4.0, 10), 0.0);
    assert_eq!(resume_position(60.0, 0), 60.0);
}

#[test]
fn playing_on_after_a_pause_goes_back_a_little() {
    let mut s = session(jellyfin::PlayMethod::DirectPlay, 1400.0, None, false);
    s.position = 125.0;
    assert_eq!(s.play_on_from(10), Some(115.0));
    assert_eq!(s.play_on_from(0), None);
    s.position = 4.0;
    assert_eq!(s.play_on_from(10), Some(0.0));
    s.position = 125.0;
    // Not to before a card that was answered with "Stop after this".
    s.skipping.follow(&Moment { position: 123.0, length: 125.0, next_in: Some(5), speed: Some(1.0), ..Moment::default() }, |_| 0);
    s.skipping.stop_after_this();
    assert_eq!(s.play_on_from(10), Some(123.0));
}

#[test]
fn playing_on_goes_all_the_way_back_once_it_has_played() {
    let mut s = session(jellyfin::PlayMethod::DirectPlay, 1400.0, None, false);
    s.jumped(300.0, Went::Sent(How::Exact), Instant::now());
    assert_eq!(s.play_on_from(10), None);
    // It has played for a second since, as the poll sees it.
    (s.position, s.starts_here, s.landing) = (301.0, false, None);
    assert_eq!(s.play_on_from(10), Some(291.0));
    // Not out of the credits, where it counts as watched.
    s.skipping.set_parts(vec![seg(SegmentKind::Outro, 295.0, 390.0)], None);
    assert_eq!(s.play_on_from(10), Some(295.0));
    s.position = 393.0;
    assert_eq!(s.play_on_from(10), Some(390.0));
}

#[test]
fn mpv_opens_a_video_with_the_language_of_the_picked_audio() {
    let mpv = create_mpv(&Prefs::default()).unwrap();
    let languages = || mpv.get_property::<String>("alang").unwrap();
    set_option(mpv, "alang", "fr");
    let own = prefs::LibraryLangs { audio: Some("ja,jpn".into()), ..Default::default() };
    let mut p = Prefs { library_langs: [("anime".to_string(), own)].into(), ..Prefs::default() };
    LIBRARY.set(Some("anime".into()));
    let audio = Some(kuragari_core::tracks::TrackKey { lang: Some("eng".into()), ..Default::default() });
    PICKED.set(Some(TrackChoice { audio, ..TrackChoice::default() }));
    set_library_options(mpv, &p);
    assert_eq!(languages(), "en,eng,ja,jpn");
    drop_library_options(mpv);
    assert_eq!(languages(), "fr", "replaced twice, and back to what it was");
    p.remember_tracks = false;
    set_library_options(mpv, &p);
    assert_eq!(languages(), "ja,jpn");
    LIBRARY.set(None);
    PICKED.set(None);
}

/// A minute of silence as a WAV file.
fn silence(name: &str) -> std::path::PathBuf {
    let (rate, bytes) = (8_000u32, 480_000u32);
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + bytes).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend([rate, rate].map(u32::to_le_bytes).concat());
    wav.extend(b"\x01\0\x08\0data");
    wav.extend(bytes.to_le_bytes());
    wav.resize(wav.len() + bytes as usize, 128);
    let file = std::env::temp_dir().join(format!("kuragari-silence-{name}-{}.wav", std::process::id()));
    std::fs::write(&file, wav).unwrap();
    file
}

#[test]
fn mpv_rewinds_and_plays_on_after_a_pause() {
    let mpv = create_mpv(&Prefs::default()).unwrap();
    try_set(mpv, "ao", "null");
    watch::start(mpv);
    let until = |what: &str, done: &dyn Fn(watch::Watched) -> bool| {
        let end = Instant::now() + Duration::from_secs(10);
        while !done(watch::get()) {
            assert!(Instant::now() < end, "{what}: {:?}", watch::get());
            if let Some(Ok(Event::PropertyChange { name, change, .. })) = mpv.wait_event(0.05) {
                watch::note(name, &change);
            }
        }
    };
    let file = silence("rewind");
    try_set(mpv, "pause", true);
    try_set(mpv, "start", "40");
    mpv.command("loadfile", &[file.to_str().unwrap()]).unwrap();
    until("paused at 40", &|w| w.paused && !w.seeking && w.position.is_some_and(|p| p >= 40.0));
    let mut s = session(jellyfin::PlayMethod::DirectPlay, 60.0, None, false);
    s.position = 40.0;
    SESSION.with(|cell| *cell.borrow_mut() = Some(s));
    // Off: left to the usual play and pause.
    assert!(!rewind_and_play(mpv, 0));
    assert!(rewind_and_play(mpv, 10));
    until("plays from 30", &|w| !w.paused && w.position.is_some_and(|p| (30.0..35.0).contains(&p)));
    // It plays now, so there is nothing to go back for.
    assert!(!rewind_and_play(mpv, 10));
    // A quick play and pause ends paused.
    watch::send(mpv, &["set", "pause", "yes"]);
    until("paused again", &|w| w.paused);
    SESSION.with(|cell| {
        let mut s = cell.borrow_mut();
        let s = s.as_mut().unwrap();
        (s.position, s.starts_here, s.landing) = (30.0, false, None);
    });
    assert!(rewind_and_play(mpv, 10));
    watch::send(mpv, &["cycle", "pause"]);
    until("paused at 20", &|w| w.paused && !w.seeking && w.position.is_some_and(|p| (20.0..22.0).contains(&p)));
    SESSION.with(|cell| *cell.borrow_mut() = None);
    std::fs::remove_file(file).unwrap();
}

/// A web server whose one file, `body`, takes `wait` to come.
fn slow_file(body: &'static str, wait: Duration) -> String {
    use std::io::{Read, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/subtitles.srt", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in server.incoming() {
            std::thread::spawn(move || {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0; 4096]);
                std::thread::sleep(wait);
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    url
}

#[test]
fn nothing_waits_for_a_slow_subtitle_file() {
    let mpv = create_mpv(&Prefs::default()).unwrap();
    try_set(mpv, "ao", "null");
    let video = silence("slow-subtitles");
    let play = || {
        mpv.command("loadfile", &[video.to_str().unwrap()]).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while !matches!(mpv.wait_event(0.05), Some(Ok(Event::FileLoaded))) {
            assert!(Instant::now() < end, "the file never opened");
        }
    };
    let file = |wait| jellyfin::ExternalSubtitle {
        index: 3,
        url: slow_file("1\n00:00:01,000 --> 00:00:02,000\nHello\n", wait),
        codec: None,
        language: Some("eng".into()),
        title: "Signs".into(),
        is_default: false,
        is_forced: true,
        inside_video: false,
    };
    let client = mpv.create_client(Some("test")).unwrap();
    play();
    let asked = Instant::now();
    assert!(subtitle_files::ask_for(&client, &file(Duration::from_secs(1))));
    assert_eq!(tracks::track_count(mpv), 1);
    assert!(asked.elapsed() < Duration::from_millis(500), "{:?}", asked.elapsed());
    subtitle_files::wait(&client).unwrap();
    let all = tracks::track_list(mpv);
    let added = all.last().unwrap();
    assert_eq!((added.kind.as_str(), added.lang.as_deref(), added.selected), ("sub", Some("eng"), false));

    // One that never comes is given up with the video, and isn't the next one's.
    assert!(subtitle_files::ask_for(&client, &file(Duration::from_secs(60))));
    let left = Instant::now();
    play();
    assert!(subtitle_files::wait(&client).is_err());
    assert!(left.elapsed() < Duration::from_secs(5), "{:?}", left.elapsed());
    assert_eq!(tracks::track_count(mpv), 1);
    std::fs::remove_file(video).unwrap();
}

#[test]
fn audio_files_of_a_smaller_download_are_tracks_like_its_own() {
    let mpv = create_mpv(&Prefs::default()).unwrap();
    try_set(mpv, "ao", "null");
    let (video, beside) = (silence("kept"), silence("beside"));
    let audio = |index, lang: &str, title: &str| jellyfin::MediaStream {
        index,
        kind: jellyfin::StreamKind::Audio,
        language: Some(lang.into()),
        title: Some(title.into()),
        ..Default::default()
    };
    let mut start = session(jellyfin::PlayMethod::DirectPlay, 60.0, None, true).start;
    start.media_source.default_audio_stream_index = Some(2);
    start.media_source.media_streams = vec![audio(1, "eng", "Stereo"), audio(2, "jpn", ""), audio(3, "ger", "")];
    let url = beside.to_str().unwrap().to_string();
    start.more_audio = vec![jellyfin::ExternalAudio { index: 1, url, language: Some("eng".into()), title: "Stereo".into() }];
    tracks::set_from_inside(&start);
    mpv.command("loadfile", &[video.to_str().unwrap()]).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while tracks::track_count(mpv) == 0 {
        assert!(Instant::now() < end, "the file never opened");
        let _ = mpv.wait_event(0.05);
    }
    tracks::add_audio(mpv, &start, Some(1));
    let all = tracks::track_list(mpv);
    let said: Vec<_> = all.iter().map(|t| (t.index, t.lang.as_deref(), t.title.as_deref(), t.external)).collect();
    assert_eq!(said, [(Some(2), Some("jpn"), None, false), (Some(1), Some("eng"), Some("Stereo"), false)]);
    assert_eq!(playing_audio(&all, &start.media_source.media_streams), Some(1));
    // Another video has none.
    start.more_audio.clear();
    tracks::set_from_inside(&start);
    assert_eq!(tracks::track_list(mpv)[0].index, None);
    for file in [video, beside] {
        std::fs::remove_file(file).unwrap();
    }
}

/// Blu-ray subtitles with one line, at 0.5 s.
fn picture_subtitles() -> std::path::PathBuf {
    // The screen (320x180) with one picture (8x1), its window, its colour,
    // the picture itself, and the end.
    let parts: [(u8, &[u8]); 5] = [
        (0x16, &[1, 64, 0, 180, 16, 0, 0, 0x80, 0, 0, 1, 0, 0, 0, 0, 0, 100, 0, 150]),
        (0x17, &[1, 0, 0, 100, 0, 150, 0, 8, 0, 1]),
        (0x14, &[0, 0, 1, 235, 128, 128, 255]),
        (0x15, &[0, 0, 0, 0xC0, 0, 0, 10, 0, 8, 0, 1, 0, 0x88, 1, 0, 0]),
        (0x80, &[]),
    ];
    let mut sup = Vec::new();
    for (kind, data) in parts {
        sup.extend(b"PG");
        sup.extend(45_000u32.to_be_bytes());
        sup.extend([0, 0, 0, 0, kind]);
        sup.extend((data.len() as u16).to_be_bytes());
        sup.extend(data);
    }
    let file = std::env::temp_dir().join(format!("kuragari-pictures-{}.sup", std::process::id()));
    std::fs::write(&file, sup).unwrap();
    file
}

/// Drawn during a seek they would lose lines (see `are_pictures`), which takes
/// a video to see. This checks what mpv is told.
#[test]
fn picture_subtitles_are_hidden_during_a_seek() {
    let mpv = create_mpv(&Prefs::default()).unwrap();
    try_set(mpv, "ao", "null");
    watch::start(mpv);
    let until = |what: &str, done: &dyn Fn(watch::Watched) -> bool| {
        let end = Instant::now() + Duration::from_secs(10);
        while !done(watch::get()) {
            assert!(Instant::now() < end, "{what}: {:?}", watch::get());
            match mpv.wait_event(0.05) {
                Some(Ok(Event::PropertyChange { name, change, .. })) => watch::note(name, &change),
                Some(Ok(Event::Seek)) => watch::begun(),
                _ => {}
            }
        }
    };
    let visible = || mpv.get_property::<bool>("sub-visibility").unwrap();
    let at = |target: f64| move |w: watch::Watched| !w.seeking && w.position.is_some_and(|p| (target..target + 0.5).contains(&p));
    let (sound, subtitles) = (silence("pictures"), picture_subtitles());
    try_set(mpv, "pause", true);
    try_set(mpv, "start", "40");
    mpv.command("loadfile", &[sound.to_str().unwrap()]).unwrap();
    until("at 40", &at(40.0));
    // Without subtitles there is nothing to hide.
    assert!(watch::seek(mpv, 37.0, true));
    until("at 37", &at(37.0));
    assert!(visible());

    mpv.command("sub-add", &[subtitles.to_str().unwrap()]).unwrap();
    until("subtitles that are pictures", &|w| w.picture_subs);
    assert!(watch::seek(mpv, 34.0, true));
    // Still at 37, as far as the poll knows.
    watch::show_subtitles(mpv);
    until("at 34", &at(34.0));
    assert!(!visible());
    // Another one is on its way already.
    assert!(watch::seek(mpv, 31.0, true));
    watch::show_subtitles(mpv);
    until("at 31", &at(31.0));
    assert!(!visible());
    watch::show_subtitles(mpv);
    until("visible again", &|_| visible());
    std::fs::remove_file(sound).unwrap();
    std::fs::remove_file(subtitles).unwrap();
}

fn seg(kind: SegmentKind, start: f64, end: f64) -> MediaSegment {
    MediaSegment { kind, start_secs: start, end_secs: end }
}

#[test]
fn each_segment_kind_has_its_own_setting() {
    let p = Prefs { skip_intro: 2, skip_recap: 0, skip_credits: 1, skip_preview: 2, ..Prefs::default() };
    let modes = |p: &Prefs| {
        [SegmentKind::Intro, SegmentKind::Recap, SegmentKind::Outro, SegmentKind::Preview, SegmentKind::Commercial]
            .map(|k| SeasonMarks::default().mode(p.skips(), k))
    };
    assert_eq!(modes(&p), [2, 0, 1, 2, 0]);
    // A show's own choices leave the others alone.
    let mut own = ShowSkips::default();
    assert_eq!(modes(&p.clone().with_skips(own)), [2, 0, 1, 2, 0]);
    own.choose(0, 0);
    own.choose(1, 2);
    assert_eq!(modes(&p.clone().with_skips(own)), [0, 2, 1, 2, 0]);
    // One back to Settings, then all of them.
    own.choose(1, -1);
    assert_eq!(modes(&p.clone().with_skips(own)), [0, 0, 1, 2, 0]);
    own.choose(-1, -1);
    assert_eq!(own, ShowSkips::default());
}

#[test]
fn a_download_does_not_skip_episodes_the_server_has() {
    let eps = |ids: &[&str]| -> Vec<Item> { ids.iter().map(|id| Item { id: (*id).into(), ..Item::default() }).collect() };
    // Episodes 6 to 8 aren't downloaded: 6 is next, not 9.
    assert!(!keeps_to_downloads(&eps(&["9"]), &eps(&["6", "7", "8", "9"])));
    assert!(keeps_to_downloads(&eps(&["6", "9"]), &eps(&["6", "7", "8", "9"])));
    // The server can't be reached.
    assert!(keeps_to_downloads(&eps(&["9"]), &[]));
    // Nothing downloaded comes after it.
    assert!(!keeps_to_downloads(&[], &eps(&["6"])));
}

#[test]
fn the_a_key_only_goes_through_the_audio_tracks() {
    let t = |id, kind: &str, selected| MpvTrack { id, kind: kind.into(), selected, ..MpvTrack::default() };
    let next = |playing: i64| {
        let tracks = [t(1, "video", true), t(1, "audio", playing == 1), t(2, "audio", playing == 2), t(1, "sub", true)];
        next_audio(&tracks).map(|t| (t.kind.clone(), t.id))
    };
    assert_eq!(next(1), Some(("audio".into(), 2)));
    assert_eq!(next(2), Some(("audio".into(), 1)));
    // Turned off by a mpv option.
    assert_eq!(next(0), Some(("audio".into(), 1)));
    assert_eq!(next_audio(&[t(1, "audio", true), t(1, "sub", true)]).map(|t| t.id), Some(1));
    assert!(next_audio(&[t(1, "video", true)]).is_none());
}

#[test]
fn the_speed_changes_little_by_little() {
    let at = |from, to, ms| (glide_at(from, to, Duration::from_millis(ms)) * 1000.0).round() / 1000.0;
    assert_eq!([0, 100, 200, 399, 400, 900].map(|ms| at(1.0, 2.0, ms)), [1.0, 1.25, 1.5, 1.998, 2.0, 2.0]);
    assert_eq!([0, 100, 299, 300].map(|ms| at(2.0, 1.25, ms)), [2.0, 1.75, 1.253, 1.25]);
    assert_eq!(at(1.0, 1.0, 0), 1.0);
}

#[test]
fn a_new_speed_ends_the_change_to_another() {
    let mpv: &'static Mpv = Box::leak(Box::new(Mpv::with_initializer(|init| init.set_option("vo", "null")).unwrap()));
    let speed = || mpv.get_property::<f64>("speed").unwrap();
    let framedrop = || mpv.get_property::<String>("framedrop").unwrap();
    mpv.set_property("framedrop", "decoder").unwrap();
    glide_to(mpv, 2.0);
    std::thread::sleep(Duration::from_millis(100));
    assert!((1.05..2.0).contains(&speed()), "{}", speed());
    assert_eq!(framedrop(), "decoder", "only slowing down leaves the picture behind");
    glide_to(mpv, 0.5);
    std::thread::sleep(Duration::from_millis(100));
    assert!((0.5..1.2).contains(&speed()), "{}", speed());
    assert_eq!(framedrop(), "no");
    set_speed(mpv, 1.0);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!((speed(), framedrop().as_str()), (1.0, "decoder"));
    glide_to(mpv, 2.0);
    std::thread::sleep(Duration::from_millis(100));
    glide_to(mpv, 1.5);
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!((speed(), framedrop().as_str()), (1.5, "decoder"));
}

#[test]
fn track_summary_and_clock() {
    let t = |id: i32, label: &str, selected: bool| Track { id, label: label.into(), forced: false, selected };
    let audio = [t(1, "Japanese · AAC 2.0", true)];
    let subs = [t(-1, "Off", false), t(2, "English · SRT", true)];
    assert_eq!(track_summary(&audio, &subs), "Japanese · English subtitles");
    let off = [t(-1, "Off", true), t(2, "English · SRT", false)];
    assert_eq!(track_summary(&audio, &off), "Japanese · Subtitles off");
    assert_eq!(track_summary(&audio, &[]), "Japanese");
    assert_eq!(clock(1645.4), "27:25");
    assert_eq!(clock(3723.0), "1:02:03");
}

#[test]
fn labels() {
    assert_eq!(
        track_label(Some("eng"), None, Some("ac3"), Some(6), false, 1),
        "English · AC3 5.1"
    );
    assert_eq!(
        track_label(Some("jpn"), Some("Commentary"), Some("aac"), Some(2), false, 2),
        "Japanese · Commentary · AAC 2.0"
    );
    assert_eq!(
        track_label(Some("en"), Some("English - SUBRIP - External"), Some("subrip"), None, true, 3),
        "English · SRT · External"
    );
    assert_eq!(track_label(None, None, None, None, false, 4), "Track 4");
}

#[test]
fn forced_tracks_say_so_once() {
    let t = |lang: &str, title: &str, forced| MpvTrack {
        kind: "sub".into(),
        lang: Some(lang.into()),
        title: Some(title.into()).filter(|t: &String| !t.is_empty()),
        codec: Some("subrip".into()),
        forced,
        ..MpvTrack::default()
    };
    for (track, label, badge) in [
        (t("eng", "", true), "English · SRT", true),
        (t("eng", "", false), "English · SRT", false),
        (t("eng", "Signs & Songs", true), "English · Signs & Songs · SRT", true),
        // The badge says it, so the title needn't.
        (t("eng", "Forced", true), "English · SRT", true),
        (t("eng", "English (FORCED)", true), "English · SRT", true),
        (t("xyz", "forced", true), "XYZ · SRT", true),
        // The title says it along with something else.
        (t("eng", "Signs [Forced]", true), "English · Signs [Forced] · SRT", false),
        // Not flagged: the title stays as the file has it.
        (t("eng", "Forced", false), "English · Forced · SRT", false),
        (t("eng", "Reinforced", true), "English · Reinforced · SRT", true),
    ] {
        assert_eq!(menu_label(&track), (label.to_string(), badge), "{:?}", track.title);
    }
    assert_eq!(describe_track(&t("eng", "", true)), "English · SRT · Forced");
    // A subtitle file: Jellyfin's made-up title is dropped, its flag isn't.
    let file = MpvTrack { external: true, ..t("eng", "English - Forced - SUBRIP - External", true) };
    assert_eq!(menu_label(&file), ("English · SRT · External".to_string(), true));
}

#[test]
fn track_languages_are_named_with_their_region() {
    for (code, name) in [
        ("tha", "Thai"),
        ("VIE", "Vietnamese"),
        ("pt-BR", "Portuguese (Brazil)"),
        ("zh_Hant", "Chinese (Traditional)"),
        ("es-419", "Spanish (Latin America)"),
        ("en-", "English"),
        ("zh-Hant-TW", "Chinese (Traditional)"),
        ("zh-Hans-CN", "Chinese (Simplified)"),
        ("de-LI", "German (LI)"),
        ("und", "Unknown"),
        ("xx-YY", "XX-YY"),
    ] {
        assert_eq!(language_name(code), name, "{code}");
    }
}

#[test]
fn a_broken_download_isnt_blamed_on_the_server() {
    for offline in [true, false] {
        let text = couldnt_open_text("your server", true, offline);
        assert!(text.contains("downloaded file") && !text.contains("sent something"), "{text}");
    }
    assert!(couldnt_open_text("your server", false, false).starts_with("Your server sent"));
}

/// A 45-minute episode with a recap, the intro right after it, and credits
/// to the end.
fn skipping_session() -> Session {
    let mut s = session(jellyfin::PlayMethod::DirectPlay, 2700.0, None, false);
    let parts = [seg(SegmentKind::Recap, 0.0, 30.0), seg(SegmentKind::Intro, 30.0, 120.0), seg(SegmentKind::Outro, 2600.0, 2700.0)];
    s.skipping.set_parts(parts.to_vec(), None);
    s
}

/// Plays `s` at `position`, where everything is skipped by itself and at once:
/// what was skipped.
fn skips_at(s: &mut Session, position: f64) -> Option<SegmentKind> {
    let now = Moment { position, length: s.duration, way_back_for: Duration::from_secs(6), ..Moment::default() };
    s.skipping.follow(&now, |_| 2).jump?;
    s.skipping.way_back()?.kinds.first().copied()
}

#[test]
fn a_retry_keeps_the_skip_cancelled() {
    let mut s = skipping_session();
    s.position = 60.0;
    assert_eq!(retry_from(&s), Start::At(60.0));
    s.skipping.offer(&Moment { position: 60.0, length: s.duration, ..Moment::default() }, |_| 1);
    s.skipping.skip(s.duration);
    assert_eq!(retry_from(&s), Start::Unskipped(60.0));
    // Elsewhere in the file nothing was cancelled.
    s.position = 500.0;
    assert_eq!(retry_from(&s), Start::At(500.0));
}

#[test]
fn going_back_stays_on_offer_while_the_next_part_counts_down() {
    let mut s = skipping_session();
    // Nothing was skipped before the part counting down.
    let cards = s.skip_cards(Some("Skip intro".into()), 3);
    assert_eq!((cards.label.as_str(), cards.done, cards.back.as_str()), ("Skip intro", false, ""));
    assert_eq!(skips_at(&mut s, 0.2), Some(SegmentKind::Recap));
    let cards = s.skip_cards(Some("Skip intro".into()), 3);
    assert_eq!((cards.label.as_str(), cards.seconds_left, cards.done), ("Skip intro", 3, false));
    assert_eq!(cards.back, "the recap");
    // Nothing counts down: the way back has the button's place.
    let cards = s.skip_cards(Some("Skip intro".into()), 0);
    assert_eq!((cards.label.as_str(), cards.done, cards.back.as_str()), ("Skipped recap", true, ""));
}

#[test]
fn only_a_skip_that_ended_the_file_leads_back_from_up_next() {
    let mut s = skipping_session();
    assert!(skipped_end(&s).is_none());
    skips_at(&mut s, 30.0);
    assert!(skipped_end(&s).is_none());
    skips_at(&mut s, 2600.1);
    let end = skipped_end(&s).expect("the credits");
    assert_eq!((end.from, end.label.as_str()), (2600.1, "Watch credits"));
}

#[test]
fn a_shows_skip_choices_are_kept_also_from_before() {
    let store = Store::open_in_memory().expect("store");
    assert_eq!(show_skips(&store, "a"), ShowSkips::default());
    // "Never skip the intro" from an earlier version.
    store.set("keep-intro.a", &true).expect("set");
    let mut own = show_skips(&store, "a");
    assert_eq!(own, ShowSkips { intro: Some(0), ..ShowSkips::default() });
    own.choose(2, 2);
    save_show_skips(&store, "a", own).expect("save");
    assert_eq!(show_skips(&store, "a"), ShowSkips { intro: Some(0), credits: Some(2), ..ShowSkips::default() });
    // Back to Settings: the old choice doesn't return.
    save_show_skips(&store, "a", ShowSkips::default()).expect("save");
    assert_eq!(show_skips(&store, "a"), ShowSkips::default());
    // Off in Settings, on for the show: the markers are needed.
    let off = Prefs { skip_intro: 0, skip_recap: 0, skip_credits: 0, skip_preview: 0, watched_at_credits: false, ..Prefs::default() };
    assert!(!off.uses_segments() && off.clone().with_skips(own).uses_segments());
}

/// Without these, mpv takes any https certificate and shows the stream's
/// address (which has the access token) as its name in volume mixers.
#[test]
fn mpv_checks_certificates_and_has_a_fixed_name() {
    let get = |p: &Prefs, name: &str| create_mpv(p).unwrap().get_property::<String>(name).unwrap();
    let mut p = Prefs::default();
    assert_eq!(get(&p, "options/title"), "Kuragari");
    assert_eq!(get(&p, "options/audio-client-name"), "Kuragari");
    assert_eq!(get(&p, "options/tls-verify"), "yes");
    // Someone who has to can still turn the check off.
    p.mpv_options = "tls-verify=no".into();
    assert_eq!(get(&p, "options/tls-verify"), "no");
}

/// With mpv's own default the picture falls behind on PipeWire until frames
/// are dropped.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn the_sound_position_is_read_without_the_pulseaudio_workaround() {
    let hacks = |lines: &str| {
        let p = Prefs { mpv_options: lines.into(), ..Default::default() };
        create_mpv(&p).unwrap().get_property::<String>("options/pulse-latency-hacks").unwrap()
    };
    assert_eq!(hacks(""), "no");
    // Whoever needs it can still turn it on.
    assert_eq!(hacks("pulse-latency-hacks=yes"), "yes");
}

#[test]
fn the_server_is_told_the_track_that_plays() {
    let stream = |index, kind, is_external| jellyfin::MediaStream { index, kind, is_external, ..Default::default() };
    use jellyfin::StreamKind::{Audio, Video};
    let streams = [stream(0, Audio, true), stream(1, Video, false), stream(2, Audio, false), stream(3, Audio, false)];
    let track = |kind: &str, selected| MpvTrack { kind: kind.into(), selected, ..Default::default() };
    let two = [track("video", true), track("audio", false), track("audio", true)];
    assert_eq!(playing_audio(&two, &streams), Some(3));
    // Converted: only one of them came along.
    assert_eq!(playing_audio(&two[1..2], &streams), None);
    assert_eq!(playing_audio(&[track("audio", true)], &streams), None);

    let mut s = session(jellyfin::PlayMethod::DirectPlay, 2700.0, None, false);
    s.start.media_source.default_audio_stream_index = Some(2);
    assert_eq!(s.report(1.0, false).audio_stream_index, Some(2));
    s.audio = Some(3);
    assert_eq!(s.report(1.0, false).audio_stream_index, Some(3));
}

#[test]
fn chapter_names_wait_for_the_servers_markers() {
    let chapters = vec![
        jellyfin::Chapter::new(0.0, "Opening"),
        jellyfin::Chapter::new(90.0, "Part A"),
        jellyfin::Chapter::new(1300.0, "Ending"),
    ];
    let kinds = |s: &Session| s.skipping.parts().iter().map(|m| (m.kind, m.start_secs)).collect::<Vec<_>>();
    let loading = || {
        let mut s = session(jellyfin::PlayMethod::DirectPlay, 1400.0, None, false);
        s.item.id = "ep".into();
        s.segments_loading = true;
        s
    };
    let intro = MediaSegment { kind: SegmentKind::Intro, start_secs: 5.0, end_secs: 80.0 };
    let both = [(SegmentKind::Intro, 5.0), (SegmentKind::Outro, 1300.0)];

    // The file first, then the server; and the other way round.
    let mut s = loading();
    s.file_chapters = Some(chapters.clone());
    s.settle_segments(&Prefs::default());
    assert!(s.segments_loading && s.skipping.parts().is_empty());
    s.marked = Some(vec![intro]);
    s.settle_segments(&Prefs::default());
    assert!(!s.segments_loading);
    assert_eq!(kinds(&s), both);
    let mut s = loading();
    s.marked = Some(vec![intro]);
    s.settle_segments(&Prefs::default());
    assert!(s.segments_loading);
    s.file_chapters = Some(chapters.clone());
    s.settle_segments(&Prefs::default());
    assert_eq!(kinds(&s), both);

    // Turned off: only the server's.
    let mut s = loading();
    (s.marked, s.file_chapters) = (Some(vec![intro]), Some(chapters.clone()));
    s.settle_segments(&Prefs { skip_by_chapters: false, ..Prefs::default() });
    assert_eq!(kinds(&s), [(SegmentKind::Intro, 5.0)]);

    // A converted video has none, so the server's list counts, but not for
    // another version of the item.
    let mut s = loading();
    s.item.chapters = chapters;
    s.start.media_source_id = s.item.id.clone();
    (s.marked, s.file_chapters) = (Some(Vec::new()), Some(Vec::new()));
    let mut other = loading();
    other.item.chapters = s.item.chapters.clone();
    other.start.media_source_id = "another".into();
    (other.marked, other.file_chapters) = (Some(Vec::new()), Some(Vec::new()));
    s.settle_segments(&Prefs::default());
    other.settle_segments(&Prefs::default());
    assert_eq!(kinds(&s), [(SegmentKind::Intro, 0.0), (SegmentKind::Outro, 1300.0)]);
    assert!(other.skipping.parts().is_empty() && !other.segments_loading);
}

#[test]
fn a_removed_mpv_line_goes_back_to_what_it_was() {
    let mpv = Mpv::with_initializer(|init| init.set_option("vo", "null")).unwrap();
    let settings = prefs::mpv_options(&Prefs::default());
    // Without the zeros after a number.
    let read = |name: &str| {
        let value = mpv.get_property::<String>(name).unwrap();
        value.parse::<f64>().map_or(value, |n| n.to_string())
    };
    for (name, line, before) in [
        ("sub-font-size", "120", "55"), // from Settings
        ("cache", "no", "yes"),         // ours
        ("sharpen", "2", "0"),          // mpv's own
        ("vf", "hflip", ""),
        ("log-file", "/dev/null", ""),
    ] {
        mpv.set_property(name, line).unwrap();
        assert_ne!(read(name), before, "{name}");
        put_back(&mpv, name, &settings);
        assert_eq!(read(name), before, "{name}");
    }
    put_back(&mpv, "no-such-option", &settings);
    // The sound stays as loud as the player has it.
    mpv.set_property("volume", 40).unwrap();
    put_back(&mpv, "volume", &settings);
    assert_eq!(read("volume"), "40");
}

#[test]
fn the_seek_bar_waits_for_mpv_to_get_there() {
    let sent = Instant::now();
    let after = |ms| sent + Duration::from_millis(ms);
    let seek = Landing::new(405.0, sent);
    // The position from before, or the last keyframe of a drag.
    assert!(seek.pending(12.0, false, after(100)));
    assert!(seek.pending(400.0, false, after(100)));
    // Close, but only because the seek is short: mpv hasn't set off.
    assert!(seek.pending(404.3, false, after(100)));
    let mut seek = seek;
    seek.begun = true;
    assert!(seek.pending(400.0, false, after(100)));
    // There, a frame early or a little further on.
    assert!(!seek.pending(404.96, false, after(100)));
    assert!(!seek.pending(405.8, false, after(300)));
    // Seen late, at 2x: well past it.
    assert!(!seek.pending(407.0, false, after(1000)));
    // Seeking back: the old position isn't playback going on.
    assert!(seek.pending(415.0, false, after(100)));
    // A slow stream: mpv is still on its way.
    assert!(seek.pending(12.0, true, after(9000)));
    // It never got there: mpv's own position again.
    assert!(!seek.pending(12.0, false, after(3000)));
}

#[test]
fn a_landed_or_replaced_seek_lets_go_of_the_bar() {
    let start = |landing| {
        let mut s = session(jellyfin::PlayMethod::DirectPlay, 600.0, None, false);
        s.landing = landing;
        SESSION.with(|cell| *cell.borrow_mut() = Some(s));
    };
    start(Some(Landing::new(405.0, Instant::now())));
    assert_eq!(landing::settled(12.0, false), 405.0);
    landing::begun();
    assert_eq!(landing::settled(405.1, false), 405.1);
    // Landed: a jump back later is no reason to hold on.
    assert_eq!(landing::settled(12.0, false), 12.0);
    // An arrow key right after the click goes somewhere else.
    start(Some(Landing::new(405.0, Instant::now())));
    jump::note(415.0, Went::Sent(How::Preview));
    assert_eq!(landing::settled(414.2, false), 414.2);
    // A group's own answer to the click keeps it; another member's seek wins.
    start(Some(Landing::new(405.0, Instant::now())));
    jump::note(405.0, Went::Ordered);
    assert_eq!(landing::settled(12.0, false), 405.0);
    jump::note(60.0, Went::Ordered);
    assert_eq!(landing::settled(12.0, false), 12.0);
    SESSION.with(|cell| *cell.borrow_mut() = None);
}

#[test]
fn quick_skips_add_up_until_playback_gets_there() {
    let mut s = session(jellyfin::PlayMethod::DirectPlay, 600.0, None, false);
    s.position = 100.0;
    SESSION.with(|cell| *cell.borrow_mut() = Some(s));
    assert_eq!(jump::base(), 100.0);
    SESSION.with(|cell| cell.borrow_mut().as_mut().unwrap().landing = Some(Landing::new(101.0, Instant::now())));
    // The next skip starts at the spot, not at the old position a second away.
    assert_eq!(landing::settled(100.0, false), 101.0);
    assert_eq!(jump::base(), 101.0);
    // A held key: the keyframe is close to the spot, but not the spot.
    SESSION.with(|cell| cell.borrow_mut().as_mut().unwrap().held_skip = Some(101.0));
    landing::begun();
    assert_eq!(landing::settled(100.3, false), 100.3);
    assert_eq!(jump::base(), 101.0);
    SESSION.with(|cell| cell.borrow_mut().as_mut().unwrap().held_skip = None);
    jump::note(101.0, Went::Sent(How::Exact));
    // There, and mpv seeks by itself later: not back to that spot.
    landing::begun();
    landing::settled(101.2, false);
    SESSION.with(|cell| cell.borrow_mut().as_mut().unwrap().position = 500.0);
    landing::settled(500.0, true);
    assert_eq!(jump::base(), 500.0);
    SESSION.with(|cell| *cell.borrow_mut() = None);
}

#[test]
fn what_each_jump_leaves_behind() {
    let now = Instant::now();
    let jumped = |went| {
        let mut s = session(jellyfin::PlayMethod::DirectPlay, 600.0, None, false);
        s.position = 100.0;
        s.jumped(300.0, went, now);
        (s.position, s.starts_here, s.landing.map(|l| l.target()), s.held_skip)
    };
    assert_eq!(jumped(Went::Sent(How::Preview)), (300.0, true, None, None));
    assert_eq!(jumped(Went::Sent(How::Held)), (300.0, true, Some(300.0), Some(300.0)));
    assert_eq!(jumped(Went::Sent(How::Exact)), (300.0, true, Some(300.0), None));
    // The group hasn't moved yet: only the seek bar goes ahead.
    assert_eq!(jumped(Went::Asked), (100.0, false, Some(300.0), None));
    assert_eq!(jumped(Went::Ordered), (100.0, true, None, None));
}

#[test]
fn a_jump_before_the_file_plays_leaves_where_it_starts() {
    let mut s = session(jellyfin::PlayMethod::DirectPlay, 600.0, None, false);
    (s.position, s.started) = (100.0, false);
    for went in [Went::Sent(How::Held), Went::Sent(How::Exact), Went::Asked] {
        s.jumped(300.0, went, Instant::now());
        assert_eq!((s.position, s.landing.is_none(), s.held_skip), (100.0, true, None), "{went:?}");
    }
}

#[test]
fn another_seek_calls_off_the_end_of_a_held_skip() {
    let held = || {
        let mut s = session(jellyfin::PlayMethod::DirectPlay, 600.0, None, false);
        s.held_skip = Some(130.0);
        SESSION.with(|cell| *cell.borrow_mut() = Some(s));
    };
    let left = || SESSION.with(|cell| cell.borrow().as_ref().unwrap().held_skip);
    held();
    jump::note(300.0, Went::Sent(How::Preview));
    assert_eq!(left(), None);
    held();
    jump::note(300.0, Went::Ordered);
    assert_eq!(left(), None);
    SESSION.with(|cell| *cell.borrow_mut() = None);
}

#[test]
fn mpv_reports_what_it_does_and_takes_seeks_without_a_wait() {
    let mpv = create_mpv(&Prefs::default()).unwrap();
    watch::start(mpv);
    // Refused, as nothing plays: that must not look like the end of a file.
    watch::seek(mpv, 10.0, true);
    try_set(mpv, "pause", true);
    let end = Instant::now() + Duration::from_secs(5);
    while !watch::get().paused && Instant::now() < end {
        match mpv.wait_event(0.05) {
            Some(Ok(Event::PropertyChange { name, change, .. })) => watch::note(name, &change),
            Some(Err(e)) => panic!("{e}"),
            _ => {}
        }
    }
    assert!(watch::get().paused);
    assert_eq!(watch::get().position, None);
}

/// An episode of "Meridian", season 2, whose chapters name the opening only.
fn episode_with_chapters() -> Session {
    let mut s = session(jellyfin::PlayMethod::DirectPlay, 1400.0, None, false);
    s.item.series_id = Some("show".into());
    s.item.parent_index_number = Some(2);
    s.segments_loading = true;
    s.marked = Some(Vec::new());
    s.file_chapters = Some(vec![
        jellyfin::Chapter::new(0.0, "Prologue"),
        jellyfin::Chapter::new(88.0, "Opening"),
        jellyfin::Chapter::new(178.0, "Part A"),
    ]);
    s
}

fn kinds(s: &Session) -> Vec<(SegmentKind, f64)> {
    s.skipping.parts().iter().map(|m| (m.kind, m.start_secs)).collect()
}

#[test]
fn a_part_set_by_hand_is_skipped_like_a_found_one() {
    let mut s = episode_with_chapters();
    s.settle_segments(&Prefs::default());
    assert_eq!(kinds(&s), [(SegmentKind::Intro, 88.0)]);
    // The intro was skipped already; setting the recap doesn't skip it again.
    assert_eq!(skips_at(&mut s, 88.0), Some(SegmentKind::Intro));
    s.position = 300.0;
    s.season_marks.set(SegmentKind::Recap, Some(Mark::Chapter { name: "Prologue".into(), nth: 0 }));
    s.settle_segments(&Prefs::default());
    assert_eq!(kinds(&s), [(SegmentKind::Recap, 0.0), (SegmentKind::Intro, 88.0)]);
    assert_eq!(skips_at(&mut s, 100.0), None);
    assert_eq!(skips_at(&mut s, 5.0), Some(SegmentKind::Recap));
    // Also with chapter names off, which is about finding them.
    s.settle_segments(&Prefs { skip_by_chapters: false, ..Prefs::default() });
    assert_eq!(kinds(&s), [(SegmentKind::Recap, 0.0)]);
}

#[test]
fn a_part_set_around_what_plays_lets_it_play_on() {
    let mut s = episode_with_chapters();
    s.settle_segments(&Prefs::default());
    s.position = 5.0;
    s.season_marks.set(SegmentKind::Recap, Some(Mark::Chapter { name: "Prologue".into(), nth: 0 }));
    s.settle_segments(&Prefs::default());
    assert_eq!(skips_at(&mut s, 6.0), None);
    assert_eq!(skips_at(&mut s, 88.0), Some(SegmentKind::Intro));
}

/// Where `kind` is in the list.
fn i_of(s: &Session, kind: SegmentKind) -> usize {
    s.skipping.parts().iter().position(|m| m.kind == kind).expect("the part")
}

#[test]
fn a_part_of_ones_own_is_skipped_as_it_says() {
    let own = SegmentKind::Own(0);
    // Settings leave everything alone.
    let p = Prefs { skip_intro: 0, skip_recap: 0, skip_credits: 0, skip_preview: 0, skip_delay: 3, ..Prefs::default() };
    let mut s = episode_with_chapters();
    s.season_marks.set(own, Mark::time(own, 600.0, 660.0, 1400.0, false));
    s.settle_segments(&p);
    let offer = |s: &mut Session, position| {
        let now = Moment { position, length: 1400.0, delay: p.skip_delay, way_back_for: Duration::from_secs(6), ..Moment::default() };
        s.skipping.follow(&now, modes(&s.season_marks, &p)).offer
    };
    assert_eq!(offer(&mut s, 630.0), Offer::Skip { part: i_of(&s, own), seconds: 0 });
    s.season_marks.set_mode(own, 2);
    assert_eq!(offer(&mut s, 630.0), Offer::Skip { part: i_of(&s, own), seconds: 3 });
    // It goes by its name afterwards, and asks where it is after going back.
    s.season_marks.rename(own, "Sponsor");
    assert_eq!(skips_at(&mut s, 600.0), Some(own));
    assert!(skipped_end(&s).is_none(), "the episode goes on");
    assert_eq!(s.skip_cards(None, 0).label, "Skipped Sponsor");
    assert_eq!(s.skip_cards(Some("Skip credits".into()), 3).back, "“Sponsor”");
    assert_eq!(s.go_back(), Some((600.0, Some(own))));
    // One that ended the episode is offered on the up-next card.
    s.season_marks.set(own, Mark::time(own, 1370.0, 1400.0, 1400.0, false));
    s.settle_segments(&p);
    assert_eq!(skips_at(&mut s, 1370.0), Some(own));
    assert_eq!(skipped_end(&s).map(|end| end.label).as_deref(), Some("Watch the end"));
}

#[test]
fn the_menus_number_for_each_part() {
    let kinds = [SegmentKind::Intro, SegmentKind::Recap, SegmentKind::Outro, SegmentKind::Preview, SegmentKind::Own(0), SegmentKind::Own(9)];
    assert_eq!(kinds.map(part_id), [0, 1, 2, 3, 10, 19]);
    assert_eq!(kinds.map(|k| part_of(part_id(k))), kinds.map(Some));
    assert_eq!([-1, 4, 9].map(part_of), [None; 3]);
}

#[test]
fn a_part_that_moves_gets_a_button_in_its_half() {
    let p = Prefs { skip_intro: 2, ..Prefs::default() };
    let mut s = episode_with_chapters();
    s.season_marks.set(SegmentKind::Intro, Mark::time(SegmentKind::Intro, 60.0, 150.0, 1400.0, true));
    s.season_marks.set(SegmentKind::Outro, Mark::time(SegmentKind::Outro, 1200.0, 1290.0, 1400.0, true));
    s.settle_segments(&p);
    assert!(s.skipping.parts().is_empty(), "not even the chapter that was found");
    let offered = |s: &Session, at| s.moving_part(&p.clone().with_skips(s.show_skips), at).map(|m| m.kind);
    assert_eq!(offered(&s, 5.0), Some(SegmentKind::Intro));
    assert_eq!(offered(&s, 600.0), Some(SegmentKind::Intro));
    assert_eq!(offered(&s, 800.0), Some(SegmentKind::Outro));
    // Jumps as far as the part is long, once; seeking back before it, or
    // "Go back", offers it again.
    let part = s.moving_part(&p, 200.0).unwrap();
    assert_eq!(s.jump(&part, 200.0), 290.0);
    assert_eq!(s.skipping.way_back().map(|step| (step.from, step.to)), Some((200.0, 290.0)));
    assert_eq!(offered(&s, 290.0), None);
    assert_eq!(offered(&s, 100.0), Some(SegmentKind::Intro));
    // Not past the end.
    let part = s.moving_part(&p, 1390.0).unwrap();
    assert_eq!(s.jump(&part, 1390.0), 1400.0);
    // Off for this show: no button either.
    s.jumped.clear();
    s.show_skips.intro = Some(0);
    assert_eq!(offered(&s, 5.0), None);
}

#[test]
fn a_part_that_moves_keeps_its_length_in_a_shorter_episode() {
    let p = Prefs { skip_intro: 1, ..Prefs::default() };
    let mut s = episode_with_chapters();
    s.season_marks.set(SegmentKind::Intro, Mark::time(SegmentKind::Intro, 600.0, 690.0, 1400.0, true));
    for duration in [660.0, 590.0] {
        s.duration = duration;
        s.settle_segments(&p);
        let part = s.moving_part(&p, 20.0).expect("its button");
        assert_eq!(s.jump(&part, 20.0), 110.0);
        s.jumped.clear();
    }
}

#[test]
fn going_back_asks_about_the_part_marked_by_time() {
    let mut s = episode_with_chapters();
    s.season_marks.set(SegmentKind::Recap, Some(Mark::Chapter { name: "Prologue".into(), nth: 0 }));
    s.season_marks.set(SegmentKind::Intro, Mark::time(SegmentKind::Intro, 88.0, 150.0, 1400.0, false));
    s.settle_segments(&Prefs::default());
    // The recap found by its chapter, then the intro. The question waits
    // while the recap can still be gone back to.
    skips_at(&mut s, 0.0);
    skips_at(&mut s, 88.0);
    assert_eq!(s.go_back(), Some((88.0, None)));
    assert_eq!(s.go_back(), Some((0.0, Some(SegmentKind::Intro))));
    assert_eq!(s.go_back(), None);
}

#[test]
fn going_back_past_a_jump_brings_its_button_back() {
    let p = Prefs { skip_recap: 1, skip_intro: 2, ..Prefs::default() };
    let mut s = episode_with_chapters();
    s.season_marks.set(SegmentKind::Recap, Mark::time(SegmentKind::Recap, 5.0, 65.0, 1400.0, true));
    s.settle_segments(&p);
    let recap = s.moving_part(&p, 20.0).unwrap();
    let to = s.jump(&recap, 20.0);
    assert!(s.moving_part(&p, 20.0).is_none());
    // The jump lands on the intro, which is skipped by itself.
    s.skipping.set_parts(vec![seg(SegmentKind::Intro, to, to + 90.0)], None);
    assert_eq!(skips_at(&mut s, to), Some(SegmentKind::Intro));
    assert_eq!(s.go_back(), Some((to, None)));
    assert!(s.moving_part(&p, 20.0).is_none());
    assert_eq!(s.go_back(), Some((20.0, None)));
    assert_eq!(s.moving_part(&p, 20.0).map(|m| m.kind), Some(SegmentKind::Recap));
}

#[test]
fn a_part_that_moves_is_never_skipped_by_itself() {
    let p = Prefs { skip_intro: 2, ..Prefs::default() };
    let mut s = episode_with_chapters();
    s.season_marks.set(SegmentKind::Intro, Mark::time(SegmentKind::Intro, 60.0, 150.0, 1400.0, true));
    s.show_skips = ShowSkips { intro: Some(2), ..ShowSkips::default() };
    s.settle_segments(&p);
    assert!(kinds(&s).iter().all(|(kind, _)| *kind != SegmentKind::Intro));
    assert_eq!(s.mode_of(&p, SegmentKind::Intro), 1);
    assert_eq!(s.moving_part(&p, 5.0).map(|m| m.kind), Some(SegmentKind::Intro));
}

/// Four seconds of tiny grey pictures, 24 a second, as an uncompressed video.
fn grey_video(name: &str) -> std::path::PathBuf {
    let mut video = b"YUV4MPEG2 W16 H16 F24:1 Ip A1:1 C420jpeg\n".to_vec();
    for n in 0..96u8 {
        video.extend(b"FRAME\n");
        video.extend([n; 16 * 16]);
        video.extend([128; 2 * 8 * 8]);
    }
    let file = std::env::temp_dir().join(format!("kuragari-grey-{name}-{}.y4m", std::process::id()));
    std::fs::write(&file, video).unwrap();
    file
}

#[test]
fn mpv_steps_by_one_frame_and_only_while_paused() {
    let mpv = create_mpv(&Prefs::default()).unwrap();
    try_set(mpv, "vo", "null");
    watch::start(mpv);
    // Every change mpv reports goes through `watch`, as in the poll.
    let follow = |time: Duration, done: &dyn Fn(watch::Watched) -> bool| {
        let end = Instant::now() + time;
        while !done(watch::get()) && Instant::now() < end {
            if let Some(Ok(Event::PropertyChange { name, change, .. })) = mpv.wait_event(0.02) {
                watch::note(name, &change);
            }
        }
        done(watch::get())
    };
    let long = Duration::from_secs(10);
    let paused = || mpv.get_property::<bool>("pause").unwrap();
    let frame = |n: i32| move |w: watch::Watched| w.position.is_some_and(|p| (p * 24.0).round() as i32 == n);
    let video = grey_video("steps");
    try_set(mpv, "pause", true);
    try_set(mpv, "start", "1");
    mpv.command("loadfile", &[video.to_str().unwrap()]).unwrap();
    // Once the first picture shows: until then a step only brings that one.
    let end = Instant::now() + long;
    loop {
        assert!(Instant::now() < end, "never started: {:?}", watch::get());
        match mpv.wait_event(0.02) {
            Some(Ok(Event::PropertyChange { name, change, .. })) => watch::note(name, &change),
            Some(Ok(Event::PlaybackRestart)) => break,
            _ => {}
        }
    }
    assert!(follow(long, &|w| w.paused && !w.seeking && frame(24)(w)), "{:?}", watch::get());
    SESSION.with(|cell| *cell.borrow_mut() = Some(session(jellyfin::PlayMethod::DirectPlay, 4.0, None, false)));

    for n in [25, 26] {
        assert!(frame::step(mpv, true, false, false));
        // The frame plays for mpv, but never for the rest of the player.
        assert!(follow(long, &|w| !w.paused || !w.idle || frame(n)(w)));
        assert!(watch::get().paused && frame(n)(watch::get()), "{n}: {:?}", watch::get());
        assert!(!follow(Duration::from_millis(100), &|w| !w.paused || !w.idle || !frame(n)(w)));
    }
    for n in [25, 24, 23] {
        assert!(frame::step(mpv, false, false, false));
        assert!(follow(long, &|w| !w.seeking && frame(n)(w)), "{n}: {:?}", watch::get());
    }
    assert!(SESSION.with(|cell| cell.borrow().as_ref().unwrap().starts_here));
    assert!(paused());

    // Not past the end, or an episode would be over; further off while a part
    // to skip is marked.
    let at = |t: f64| SESSION.with(|cell| cell.borrow_mut().as_mut().unwrap().position = t);
    let last = watch::get().position;
    for (position, marking) in [(3.6, false), (2.6, true)] {
        at(position);
        assert!(frame::step(mpv, true, false, marking));
        follow(Duration::from_millis(150), &|_| false);
        assert_eq!(watch::get().position, last);
    }
    at(1.0);

    // Held for a second: it stops with the key.
    for _ in 0..33 {
        frame::step(mpv, true, true, false);
        follow(Duration::from_millis(30), &|_| false);
    }
    follow(Duration::from_millis(100), &|_| false);
    let stopped = watch::get().position;
    follow(Duration::from_millis(300), &|_| false);
    assert_eq!(watch::get().position, stopped);
    assert!(paused());

    // A jump or a step back in the middle of a step: still paused.
    for back in [false, true] {
        assert!(frame::step(mpv, true, false, false));
        std::thread::sleep(Duration::from_millis(10));
        assert!(if back { frame::step(mpv, false, false, false) } else { watch::seek(mpv, 1.0, true) });
        assert!(!follow(Duration::from_millis(700), &|w| !w.paused));
        assert!(paused());
    }

    // Play in the middle of a step plays on.
    assert!(frame::step(mpv, true, false, false));
    std::thread::sleep(Duration::from_millis(10));
    watch::send(mpv, &["cycle", "pause"]);
    // mpv hasn't reported it yet.
    assert!(!frame::step(mpv, false, false, false));
    assert!(!follow(Duration::from_millis(300), &|_| false) && !watch::get().paused && !paused());
    assert!(!frame::step(mpv, true, false, false) && !frame::step(mpv, false, false, false));
    assert!(!follow(Duration::from_millis(300), &|w| w.paused));
    // Right after a pause it steps.
    watch::send(mpv, &["cycle", "pause"]);
    assert!(frame::step(mpv, false, false, false));
    assert!(!follow(Duration::from_millis(500), &|_| false) && paused());
    SESSION.with(|cell| *cell.borrow_mut() = None);
    std::fs::remove_file(video).unwrap();
}

#[test]
fn a_held_step_keeps_to_the_speed_and_stops_before_the_end() {
    assert_eq!(frame::pace(1.0, None), Duration::from_millis(50));
    assert_eq!(frame::pace(2.0, Some(60.0)), Duration::from_millis(50));
    assert_eq!(frame::pace(0.5, None), Duration::from_millis(100));
    // Each frame of a slow video lasts longer.
    assert_eq!(frame::pace(1.0, Some(10.0)), Duration::from_millis(120));
    // Converted: the server's length counts until mpv has it all.
    assert_eq!(frame::last_frame_by(1420.0, Some(60.3), Some(30.0)), 1420.0);
    assert_eq!(frame::last_frame_by(1420.0, Some(1419.2), Some(1419.2)), 1419.2);
    assert_eq!(frame::last_frame_by(1420.0, None, None), 1420.0);
}
