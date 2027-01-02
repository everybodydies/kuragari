//! The words and places that the rules in `core` get here. The rules
//! themselves are tested there.

use std::sync::Arc;

use kuragari_core::songs::{Heard, Song};

use crate::songs::HeardSongs;
use crate::{PartKind, Segment, SkipMoment, SkipOffer, SkipRules};

fn part(kind: PartKind, name: &str, start: f64, end: f64) -> Segment {
    Segment {
        kind,
        label: format!("Skip {name}"),
        name: name.into(),
        watch: format!("Watch {name}"),
        start,
        end,
        automatic: true,
        timed: false,
    }
}

/// A second after the last time, with a delay of 2 seconds.
fn at(position: f64) -> SkipMoment {
    SkipMoment {
        position,
        length: 1_400.0,
        passed: 1.0,
        way_back_held: false,
        way_back_for: 6.0,
        button_covered: false,
        delay: 2,
        joined: false,
        in_group: false,
        group_paused: false,
        next_in: Some(10),
        speed: None,
        credits_left: None,
    }
}

/// A preview before the credits in the list, both by themselves.
fn rules() -> std::sync::Arc<SkipRules> {
    let rules = SkipRules::new(None);
    let intro = Segment { timed: true, ..part(PartKind::Intro, "intro", 60.0, 150.0) };
    let credits = part(PartKind::Credits, "credits", 1_300.0, 1_400.0);
    rules.set_parts(vec![intro, credits], None);
    rules
}

#[test]
fn a_part_counts_down_is_skipped_and_can_be_gone_back_to() {
    let rules = rules();
    let shown = |position| match rules.follow(at(position)).offer {
        SkipOffer::Skip { part, seconds } => (part.label, seconds),
        other => panic!("{other:?}"),
    };
    assert_eq!(shown(60.0), ("Skip intro".into(), Some(2)));
    assert_eq!(shown(61.0), ("Skip intro".into(), Some(1)));
    assert_eq!(rules.follow(at(62.0)).jump, Some(150.0));
    let back = rules.way_back().expect("the way back");
    assert_eq!((back.label.as_str(), back.from, back.to), ("Skipped intro", 62.0, 150.0));
    // It was marked at this time, which may be wrong here.
    let went = rules.go_back().expect("went back");
    assert_eq!((went.to, went.ask), (62.0, Some(PartKind::Intro)));
    assert_eq!(shown(63.0), ("Skip intro".into(), None));
}

#[test]
fn connected_parts_have_one_button_and_one_way_back() {
    let rules = SkipRules::new(None);
    rules.set_parts(vec![part(PartKind::Preview, "preview", 40.0, 60.0), part(PartKind::Intro, "intro", 60.0, 150.0)], None);
    let now = |position| SkipMoment { joined: true, ..at(position) };
    let SkipOffer::Skip { part, seconds } = rules.follow(now(40.0)).offer else { panic!("no button") };
    assert_eq!((part.label.as_str(), part.start, part.end, seconds), ("Skip preview and intro", 40.0, 150.0, Some(2)));
    rules.follow(now(41.0));
    assert_eq!(rules.follow(now(42.0)).jump, Some(150.0));
    let back = rules.way_back().expect("the way back");
    assert_eq!((back.label.as_str(), back.from, back.to), ("Skipped preview and intro", 42.0, 150.0));
    assert_eq!(rules.go_back().map(|went| went.to), Some(42.0));
    // Then each on its own.
    let SkipOffer::Skip { part, seconds: None } = rules.look(now(42.0)) else { panic!("no button") };
    assert_eq!(part.label, "Skip preview");
    assert_eq!(rules.skip(1_400.0), Some(60.0));
}

#[test]
fn the_next_episode_comes_over_credits_with_a_button() {
    let rules = SkipRules::new(None);
    rules.set_parts(vec![Segment { automatic: false, ..part(PartKind::Credits, "credits", 1_300.0, 1_400.0) }], None);
    assert_eq!(rules.look(at(1_310.0)), SkipOffer::Next);
    rules.watch_credits();
    assert_eq!(rules.follow(at(1_311.0)).offer, SkipOffer::Quiet);
    // Also once the video had to be opened again.
    let again = rules.again(1_311.0);
    again.set_parts(vec![Segment { automatic: false, ..part(PartKind::Credits, "credits", 1_300.0, 1_400.0) }], None);
    assert_eq!(again.follow(at(1_311.0)).offer, SkipOffer::Quiet);
}

#[test]
fn the_last_seconds_announce_the_next_episode_only_when_asked_to() {
    let rules = SkipRules::new(None);
    assert_eq!(rules.look(at(1_395.0)), SkipOffer::Nothing);
    let now = |position| SkipMoment { speed: Some(1.0), ..at(position) };
    assert_eq!(rules.look(now(1_380.0)), SkipOffer::Nothing);
    assert_eq!(rules.follow(now(1_395.0)).offer, SkipOffer::Ending { seconds: 5 });
    rules.stop_after_this();
    assert_eq!(rules.follow(now(1_396.0)).offer, SkipOffer::Quiet);
    assert!(rules.stops_after_this());
    assert_eq!(rules.follow(now(1_300.0)).offer, SkipOffer::Nothing);
    assert!(!rules.stops_after_this(), "it went back");
}

#[test]
fn credits_skipped_to_the_end_say_how_to_see_them() {
    let rules = rules();
    for position in [1_300.0, 1_301.0, 1_302.0] {
        rules.follow(at(position));
    }
    let end = rules.skipped_end(1_400.0).expect("they ended it");
    assert_eq!((end.watch.as_str(), end.from), ("Watch credits", 1_302.0));
}

#[test]
fn a_part_that_moves_has_its_words_on_the_way_back_too() {
    let rules = rules();
    rules.jumped_over(part(PartKind::Recap, "recap", 200.0, 260.0));
    assert_eq!(rules.way_back().map(|back| back.label).as_deref(), Some("Skipped recap"));
    assert_eq!(rules.go_back().map(|went| (went.to, went.ask)), Some((200.0, None)));
}

#[test]
fn playing_on_goes_back_a_little_and_skips_nothing_that_was_over() {
    let rules = rules();
    assert_eq!(rules.play_on(155.0, 10), 145.0);
    assert!(matches!(rules.follow(at(146.0)).offer, SkipOffer::Skip { seconds: None, .. }));
}

#[test]
fn the_way_back_goes_with_the_part_that_was_skipped() {
    let rules = rules();
    for position in [60.0, 61.0, 62.0] {
        rules.follow(at(position));
    }
    assert!(rules.way_back().is_some());
    rules.set_parts(Vec::new(), Some(150.0));
    assert_eq!(rules.way_back(), None);
}

#[test]
fn the_song_waits_for_the_countdown_and_stands_beside_the_way_back() {
    let rules = rules();
    let song = |title: &str| Some(Song { title: title.into(), artist: "Yorushika".into(), ..Song::default() });
    rules.set_songs(Arc::new(HeardSongs(Heard { opening: song("Haru"), ending: song("Suisei") })));
    let parts: Vec<_> = rules.song_parts().into_iter().map(|p| (p.name, p.start)).collect();
    assert_eq!(parts, [("Haru · Yorushika".into(), 60.0), ("Suisei · Yorushika".into(), 1_300.0)]);
    rules.follow(at(60.0));
    assert_eq!(rules.song(60.0, true, true, 1.0), None);
    rules.follow(at(61.0));
    assert_eq!(rules.follow(at(62.0)).jump, Some(150.0));
    let now = rules.song(150.0, true, false, 1.0).expect("the song");
    assert_eq!((now.song.name.as_str(), now.alone), ("Haru · Yorushika", true));
    // With "Skipped intro" gone, it is only there with the controls.
    for second in 1..10 {
        rules.follow(at(150.0 + f64::from(second)));
    }
    assert!(!rules.song(160.0, false, false, 1.0).expect("the song").alone);
}
