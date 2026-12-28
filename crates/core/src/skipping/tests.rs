use proptest::prelude::*;

use super::*;

const SECOND: Duration = Duration::from_secs(1);

fn seg(kind: SegmentKind, start_secs: f64, end_secs: f64) -> MediaSegment {
    MediaSegment { kind, start_secs, end_secs }
}

/// What each kind of part does: 0 nothing, 1 a button, 2 skipped by itself.
type Modes = fn(SegmentKind) -> u8;
const AUTOMATIC: Modes = |_| 2;
const BUTTONS: Modes = |_| 1;
/// As the apps have it at first: only the intro and recap go by themselves.
const MIXED: Modes = |kind| if matches!(kind, SegmentKind::Intro | SegmentKind::Recap) { 2 } else { 1 };

/// A 45-minute episode with a recap, the intro right after it, and credits to
/// the end.
fn episode() -> Skipping {
    with(&[
        seg(SegmentKind::Recap, 0.0, 30.0),
        seg(SegmentKind::Intro, 30.0, 120.0),
        seg(SegmentKind::Outro, 2600.0, 2700.0),
    ])
}

fn with(parts: &[MediaSegment]) -> Skipping {
    let mut s = Skipping::new(None);
    s.set_parts(parts.to_vec(), None);
    s
}

/// Playing alone for a second, at `position`, with a delay of 3 seconds.
fn at(position: f64) -> Moment {
    Moment { position, length: 2700.0, passed: SECOND, way_back_for: 6 * SECOND, delay: 3, ..Moment::default() }
}

/// The same without a delay.
fn at_once(position: f64) -> Moment {
    Moment { delay: 0, ..at(position) }
}

fn with_next(position: f64) -> Moment {
    Moment { next_in: Some(5), ..at(position) }
}

fn last_seconds(position: f64) -> Moment {
    Moment { speed: Some(1.0), ..with_next(position) }
}

fn never(_: SegmentKind) -> bool {
    false
}

fn froms(s: &mut Skipping) -> Vec<f64> {
    std::iter::from_fn(|| s.go_back(never)).map(|(to, _)| to).collect()
}

// MARK: Which part

#[test]
fn parts_follow_what_is_set_for_them() {
    let s = episode();
    assert_eq!(s.part_at(300.0, 2700.0, MIXED), None);
    assert_eq!(s.part_at(30.0, 2700.0, MIXED), Some(1));
    assert_eq!(s.part_at(2650.0, 2700.0, MIXED), Some(2));
    assert_eq!(s.part_at(2650.0, 2700.0, |_| 0), None);
}

#[test]
fn where_two_overlap_the_automatic_one_counts_and_a_preview_never_does() {
    let s = with(&[seg(SegmentKind::Preview, 1300.0, 1420.0), seg(SegmentKind::Outro, 1330.0, 1400.0)]);
    let previews: Modes = |kind| if kind == SegmentKind::Preview { 2 } else { 1 };
    assert_eq!(s.part_at(1310.0, 1420.0, previews), Some(0));
    assert_eq!(s.part_at(1330.0, 1420.0, previews), Some(1));
    assert_eq!(s.part_at(1410.0, 1420.0, previews), Some(0));
    let s = with(&[seg(SegmentKind::Recap, 0.0, 100.0), seg(SegmentKind::Intro, 50.0, 90.0)]);
    let intros: Modes = |kind| if kind == SegmentKind::Intro { 2 } else { 1 };
    assert_eq!(s.part_at(60.0, 1420.0, intros), Some(1));
}

#[test]
fn a_part_in_its_last_second_is_as_good_as_over() {
    let s = episode();
    assert_eq!(s.part_at(119.5, 2700.0, MIXED), None);
    // The end credits have a card, which stays to the end.
    assert_eq!(s.part_at(2699.5, 2700.0, MIXED), Some(2));
    assert_eq!(s.part_at(2700.0, 2700.0, MIXED), Some(2));
    // More follows after these.
    assert_eq!(s.part_at(2700.0, 2900.0, MIXED), None);
}

// MARK: Skipping by itself

#[test]
fn an_automatic_skip_waits_and_a_pause_holds_it() {
    let mut s = episode();
    let shown = |s: &mut Skipping, now| s.follow(&now, MIXED).offer;
    assert_eq!(shown(&mut s, at(30.0)), Offer::Skip { part: 1, seconds: 3 });
    assert_eq!(shown(&mut s, at(31.0)), Offer::Skip { part: 1, seconds: 2 });
    assert_eq!(shown(&mut s, Moment { held: true, ..at(31.0) }), Offer::Skip { part: 1, seconds: 2 });
    assert_eq!(shown(&mut s, at(32.0)), Offer::Skip { part: 1, seconds: 1 });
    let turn = s.follow(&at(33.0), MIXED);
    assert_eq!(turn.jump, Some(120.0));
    assert_eq!(s.way_back().map(|b| (b.from, b.to)), Some((33.0, 120.0)));
}

#[test]
fn another_part_starts_the_wait_over() {
    let mut s = episode();
    s.follow(&at(27.0), MIXED);
    s.follow(&at(28.0), MIXED);
    assert_eq!(s.follow(&at(30.5), MIXED).offer, Offer::Skip { part: 1, seconds: 3 });
}

#[test]
fn without_a_delay_it_is_skipped_at_once() {
    let mut s = episode();
    assert_eq!(s.follow(&at_once(30.0), MIXED).jump, Some(120.0));
    // Not again after someone goes back into it.
    assert_eq!(s.follow(&at_once(40.0), MIXED), Turn { offer: Offer::Skip { part: 1, seconds: 0 }, jump: None, ask: None });
}

#[test]
fn looking_skips_nothing_and_lets_no_time_pass() {
    let mut s = episode();
    for _ in 0..10 {
        assert_eq!(s.offer(&at(30.0), MIXED), Offer::Skip { part: 1, seconds: 3 });
    }
    assert!(s.way_back().is_none());
    // What it shows can be called off.
    assert!(s.cancel());
    assert_eq!(s.offer(&at(30.0), MIXED), Offer::Skip { part: 1, seconds: 0 });
}

#[test]
fn a_jump_calls_the_skip_off_where_it_lands() {
    let counting = || {
        let mut s = episode();
        s.follow(&at(31.0), MIXED);
        s.follow(&at(31.5), MIXED);
        s
    };
    let mut s = counting();
    s.jumps_to(70.0, true);
    assert_eq!(s.follow(&at(70.0), MIXED).offer, Offer::Skip { part: 1, seconds: 0 });
    // Left alone, it counts down the next time.
    let mut s = counting();
    s.jumps_to(500.0, true);
    s.follow(&at(500.0), MIXED);
    assert_eq!(may_skip(&s), [true; 3]);
    // Also into another part, but not without a countdown before.
    let mut s = counting();
    s.jumps_to(2610.0, true);
    assert_eq!(s.follow(&at(2610.0), AUTOMATIC).offer, Offer::Skip { part: 2, seconds: 0 });
    let mut s = episode();
    s.follow(&at(500.0), MIXED);
    s.jumps_to(70.0, true);
    assert_eq!(s.follow(&at(70.0), MIXED).offer, Offer::Skip { part: 1, seconds: 3 });
}

#[test]
fn a_jump_while_the_video_loads_calls_the_skip_off_too() {
    let mut s = episode();
    s.follow(&Moment { held: true, ..at(31.0) }, MIXED);
    s.jumps_to(70.0, true);
    assert!(!may_skip(&s)[1]);
}

#[test]
fn a_jump_that_ends_the_way_back_hands_on_its_question() {
    let mut s = episode();
    for position in [0.2, 30.0, 120.0] {
        s.follow(&at_once(position), MIXED);
    }
    assert_eq!(s.go_back(|_| true), Some((30.0, None)));
    s.follow(&at(2610.0), |kind| if kind == SegmentKind::Outro { 2 } else { 0 });
    assert_eq!(s.jumps_to(2620.0, true), Some(SegmentKind::Intro));
}

#[test]
fn quick_jumps_in_a_row_arent_a_countdown_called_off() {
    let mut s = episode();
    s.follow(&at_once(20.0), |_| 1);
    s.jumps_to(35.0, true);
    s.offer(&at_once(35.0), MIXED);
    s.jumps_to(45.0, true);
    assert_eq!(s.follow(&at_once(45.0), MIXED).jump, Some(120.0));
}

#[test]
fn only_the_last_of_quick_jumps_counts() {
    // A held key's first press arrives, the repeats after it are on the way.
    for repeats in [true, false] {
        let mut s = episode();
        s.follow(&at(6.0), AUTOMATIC);
        s.follow(&at(6.5), AUTOMATIC);
        s.jumps_to(16.0, true);
        s.follow(&at_once(16.0), AUTOMATIC);
        s.jumps_to(36.0, !repeats);
        s.jumps_to(36.0, true);
        assert_eq!(may_skip(&s), [true, false, true]);
        assert_eq!(s.follow(&at(36.0), AUTOMATIC).offer, Offer::Skip { part: 1, seconds: 0 });
    }
    // Later on, it is a jump of its own.
    let mut s = episode();
    s.follow(&at(6.0), AUTOMATIC);
    s.jumps_to(16.0, true);
    for position in [16.0, 17.0, 18.0] {
        s.follow(&at(position), AUTOMATIC);
    }
    s.jumps_to(36.0, true);
    assert_eq!(may_skip(&s), [false, true, true]);
}

#[test]
fn the_button_left_after_a_jump_has_its_whole_time() {
    let mut s = episode();
    s.follow(&at(31.0), MIXED);
    s.follow(&at(32.0), MIXED);
    s.jumps_to(70.0, true);
    let old: Vec<_> = (0..4).map(|i| {
        s.follow(&at(70.0 + f64::from(i)), MIXED);
        s.hides_button(3)
    }).collect();
    assert_eq!(old, [false, false, false, true]);
}

#[test]
fn a_part_that_was_done_before_stays_done() {
    let mut s = episode();
    s.follow(&at_once(31.0), |_| 1);
    s.skip(2700.0);
    s.follow(&at(6.0), AUTOMATIC);
    s.jumps_to(40.0, true);
    s.jumps_to(500.0, true);
    assert_eq!(may_skip(&s), [true, false, true]);
}

#[test]
fn a_jump_to_a_chapter_lands_in_the_part_it_starts() {
    let mut s = with(&[seg(SegmentKind::Recap, 30.0, 90.09), seg(SegmentKind::Intro, 90.09, 180.0)]);
    s.follow(&at(31.0), AUTOMATIC);
    s.jumps_to(f64::from(90.09_f32) - 0.0005, true);
    assert_eq!(may_skip(&s), [true, false]);
}

#[test]
fn going_back_or_setting_parts_isnt_a_jump_from_a_countdown() {
    let mut s = episode();
    s.follow(&at_once(0.2), AUTOMATIC);
    s.follow(&at(30.0), AUTOMATIC);
    assert_eq!(s.go_back(|_| true).map(|(to, _)| to), Some(0.2));
    s.jumps_to(0.2, true);
    assert_eq!(may_skip(&s), [false, true, true]);
    let mut s = episode();
    s.follow(&at(31.0), AUTOMATIC);
    s.hold();
    s.jumps_to(2610.0, true);
    assert_eq!(may_skip(&s), [true; 3]);
}

#[test]
fn a_jump_leaves_no_old_button_or_way_back() {
    let mut s = episode();
    for position in [0.0, 1.0, 2.0, 3.0, 30.0, 31.0] {
        s.follow(&at(position), MIXED);
    }
    assert!(s.way_back().is_some());
    s.jumps_to(70.0, true);
    assert!(s.way_back().is_none(), "the skip button has its place");
    assert_eq!(s.skip(2700.0), Some(120.0), "still in the intro");
    let mut s = episode();
    s.follow(&at(31.0), MIXED);
    s.jumps_to(500.0, true);
    assert_eq!(s.skip(2700.0), None);
}

#[test]
fn a_drag_past_a_part_leaves_its_skip() {
    let mut s = episode();
    s.follow(&at(500.0), AUTOMATIC);
    for position in [1000.0, 2610.0, 2650.0] {
        s.jumps_to(position, false);
        for _ in 0..4 {
            assert_eq!(s.follow(&at(position), AUTOMATIC).offer, if position < 2600.0 { Offer::Nothing } else { Offer::Skip { part: 2, seconds: 0 } });
        }
    }
    s.jumps_to(700.0, true);
    assert_eq!(may_skip(&s), [true; 3]);
    // Let go in the part, it counts down; from a countdown, it doesn't.
    s.jumps_to(2610.0, false);
    s.jumps_to(2610.0, true);
    assert_eq!(s.follow(&at(2610.0), AUTOMATIC).offer, Offer::Skip { part: 2, seconds: 3 });
    s.follow(&at(2611.0), AUTOMATIC);
    s.jumps_to(1000.0, false);
    s.jumps_to(2620.0, true);
    assert_eq!(s.follow(&at(2620.0), AUTOMATIC).offer, Offer::Skip { part: 2, seconds: 0 });
}

#[test]
fn a_drag_whose_end_got_lost_doesnt_hold_skips_for_ever() {
    let mut s = episode();
    s.jumps_to(31.0, false);
    let offers: Vec<_> = (0..30).map(|_| s.follow(&at(31.0), MIXED).offer).collect();
    assert_eq!(offers[28..], [Offer::Skip { part: 1, seconds: 0 }, Offer::Skip { part: 1, seconds: 3 }]);
    s.jumps_to(31.0, false);
    s.arrived();
    assert_eq!(s.follow(&at(31.0), MIXED).offer, Offer::Skip { part: 1, seconds: 3 });
}

#[test]
fn a_skip_never_goes_past_the_end_of_the_video() {
    let skipped = |length| {
        let mut s = with(&[seg(SegmentKind::Outro, 2600.0, 2710.0)]);
        s.offer(&Moment { length, ..at(2600.0) }, BUTTONS);
        s.skip(length)
    };
    assert_eq!(skipped(2700.0), Some(2700.0));
    assert_eq!(skipped(0.0), Some(2710.0), "its length isn't known yet");
}

#[test]
fn a_cancelled_skip_stays_cancelled_for_that_part_only() {
    let mut s = episode();
    assert!(!s.cancel(), "nothing counts down");
    s.follow(&at(60.0), AUTOMATIC);
    assert!(s.cancel());
    assert!(!s.cancel(), "pressing it twice is one cancel");
    // The button still offers the skip.
    for _ in 0..5 {
        assert_eq!(s.follow(&at(61.0), AUTOMATIC).offer, Offer::Skip { part: 1, seconds: 0 });
    }
    assert_eq!(s.follow(&at(5.0), AUTOMATIC).offer, Offer::Skip { part: 0, seconds: 3 });
    assert_eq!(s.follow(&at(2610.0), AUTOMATIC).offer, Offer::Skip { part: 2, seconds: 3 });
}

#[test]
fn the_next_countdown_shows_as_a_skip_lands() {
    let mut s = episode();
    for position in [0.0, 1.0, 2.0] {
        s.follow(&at(position), MIXED);
    }
    let turn = s.follow(&at(3.0), MIXED);
    assert_eq!((turn.jump, turn.offer), (Some(30.0), Offer::Skip { part: 1, seconds: 3 }));
    // A group may refuse the skip.
    let mut s = episode();
    let group = |position| Moment { in_group: true, ..at(position) };
    for position in [0.0, 1.0, 2.0] {
        s.follow(&group(position), MIXED);
    }
    let turn = s.follow(&group(3.0), MIXED);
    assert_eq!((turn.jump, turn.offer), (Some(30.0), Offer::Quiet));
}

// MARK: Joined parts

fn joined(position: f64) -> Moment {
    Moment { joined: true, ..at(position) }
}

/// A preview, then the intro, and credits with a preview after them.
fn with_previews() -> Skipping {
    with(&[
        seg(SegmentKind::Preview, 0.0, 20.0),
        seg(SegmentKind::Intro, 21.5, 110.0),
        seg(SegmentKind::Outro, 2600.0, 2680.0),
        seg(SegmentKind::Preview, 2680.0, 2700.0),
    ])
}

fn offered(s: &Skipping) -> Vec<SegmentKind> {
    s.offered().map(|part| part.kind).collect()
}

#[test]
fn connected_parts_are_skipped_in_one_go() {
    use SegmentKind::*;
    let mut s = with_previews();
    assert_eq!(s.follow(&joined(0.0), AUTOMATIC).offer, Offer::Skip { part: 0, seconds: 3 });
    assert_eq!(offered(&s), [Preview, Intro]);
    s.follow(&joined(1.0), AUTOMATIC);
    s.follow(&joined(2.0), AUTOMATIC);
    let turn = s.follow(&joined(3.0), AUTOMATIC);
    assert_eq!((turn.jump, turn.offer), (Some(110.0), Offer::Quiet));
    // One way back, to before both, and both play.
    assert_eq!(s.way_back().map(|b| b.kinds.clone()), Some(vec![Preview, Intro]));
    assert_eq!(froms(&mut s), [3.0]);
    for position in [3.0, 10.0, 30.0] {
        let turn = s.follow(&joined(position), AUTOMATIC);
        assert!(matches!(turn, Turn { offer: Offer::Skip { seconds: 0, .. }, jump: None, .. }), "{turn:?}");
        assert_eq!(offered(&s).len(), 1, "each has its own button");
    }
}

#[test]
fn parts_are_joined_only_when_they_are_set_to_and_touch() {
    let mut s = with_previews();
    let mut run = |now: &Moment, modes: Modes| {
        s.offer(now, modes);
        offered(&s).len()
    };
    assert_eq!(run(&joined(0.0), AUTOMATIC), 2);
    assert_eq!(run(&at(0.0), AUTOMATIC), 1, "turned off");
    assert_eq!(run(&joined(0.0), BUTTONS), 1);
    assert_eq!(run(&joined(0.0), |kind| if kind == SegmentKind::Preview { 2 } else { 1 }), 1);
    // A scene in between.
    let mut s = with(&[seg(SegmentKind::Preview, 0.0, 20.0), seg(SegmentKind::Intro, 22.5, 110.0)]);
    s.offer(&joined(0.0), AUTOMATIC);
    assert_eq!(offered(&s).len(), 1);
    // Nor over one with a button, whichever comes first in the list.
    let mut s = with(&[
        seg(SegmentKind::Outro, 50.0, 90.0),
        seg(SegmentKind::Preview, 20.0, 50.0),
        seg(SegmentKind::Recap, 20.0, 40.0),
        seg(SegmentKind::Intro, 0.0, 20.0),
    ]);
    s.offer(&joined(0.0), |kind| if kind == SegmentKind::Recap { 1 } else { 2 });
    assert_eq!(offered(&s), [SegmentKind::Intro]);
    s.offer(&joined(0.0), AUTOMATIC);
    assert_eq!(offered(&s), [SegmentKind::Intro, SegmentKind::Recap, SegmentKind::Preview, SegmentKind::Outro]);
}

#[test]
fn calling_a_joined_skip_off_keeps_all_of_it() {
    let mut s = with_previews();
    s.follow(&joined(0.0), AUTOMATIC);
    assert!(s.cancel());
    assert_eq!(may_skip(&s), [false, false, true, true]);
    // Pressed before anything new is shown, the button does what it says.
    assert_eq!(s.skip(2700.0), Some(110.0));
    // Pressed instead, it goes over both, and going back starts no countdown.
    let mut s = with_previews();
    s.follow(&joined(0.0), AUTOMATIC);
    assert_eq!(s.skip(2700.0), Some(110.0));
    assert_eq!(may_skip(&s), [false, false, true, true]);
    assert_eq!(s.skip(2700.0), None, "only once");
}

#[test]
fn a_part_called_off_isnt_joined_later() {
    let mut s = with_previews();
    s.follow(&joined(30.0), AUTOMATIC);
    s.cancel();
    s.follow(&joined(0.0), AUTOMATIC);
    assert_eq!(offered(&s), [SegmentKind::Preview]);
}

#[test]
fn one_wait_goes_on_into_the_joined_part() {
    let slow = |position| Moment { delay: 10, ..joined(position) };
    let mut s = with_previews();
    s.follow(&slow(17.5), AUTOMATIC);
    // Over the end of the one and the gap to the next.
    for (position, left) in [(18.5, 9), (19.5, 8), (20.5, 7), (21.5, 6), (22.5, 5)] {
        let turn = s.follow(&slow(position), AUTOMATIC);
        assert!(matches!(turn.offer, Offer::Skip { seconds, .. } if seconds == left), "{position}: {turn:?}");
    }
    // Called off between the two, the button stays.
    let mut s = with_previews();
    s.follow(&slow(18.5), AUTOMATIC);
    s.follow(&slow(19.5), AUTOMATIC);
    assert!(s.cancel());
    for position in [19.5, 20.5, 21.5] {
        assert_eq!(s.follow(&slow(position), AUTOMATIC).offer, Offer::Skip { part: 1, seconds: 0 }, "{position}");
    }
    // A jump into it starts it over, as without joining.
    let mut s = with_previews();
    s.follow(&slow(10.0), AUTOMATIC);
    s.follow(&slow(11.0), AUTOMATIC);
    assert_eq!(s.follow(&slow(30.0), AUTOMATIC).offer, Offer::Skip { part: 1, seconds: 10 });
}

#[test]
fn a_joined_skip_to_the_end_leads_back_from_the_next_one() {
    let mut s = with_previews();
    assert_eq!(s.follow(&Moment { delay: 0, ..joined(2600.0) }, AUTOMATIC).jump, Some(2700.0));
    assert_eq!(s.skipped_end(2700.0).map(|step| step.from), Some(2600.0));
    // Not from the start, where a preview is one of them too.
    let mut s = with_previews();
    s.follow(&Moment { delay: 0, ..joined(0.0) }, AUTOMATIC);
    assert!(s.skipped_end(2700.0).is_none());
}

#[test]
fn the_question_after_a_joined_skip_is_about_one_that_was_marked() {
    let mut s = with_previews();
    s.follow(&Moment { delay: 0, ..joined(0.0) }, AUTOMATIC);
    assert_eq!(s.go_back(|kind| kind == SegmentKind::Preview), Some((0.0, Some(SegmentKind::Preview))));
}

#[test]
fn a_joined_skip_by_another_member_counts_here_too() {
    let group = |position| Moment { in_group: true, held: true, delay: 9, ..at(position) };
    let mut s = with_previews();
    s.follow(&group(5.0), AUTOMATIC);
    s.follow(&group(110.2), AUTOMATIC);
    assert_eq!(may_skip(&s), [false, false, true, true]);
    // Only over the first.
    let mut s = with_previews();
    s.follow(&group(5.0), AUTOMATIC);
    s.follow(&group(20.2), AUTOMATIC);
    assert_eq!(may_skip(&s), [false, true, true, true]);
}

// MARK: Going back

#[test]
fn going_back_is_offered_for_a_while_after_a_skip() {
    let mut s = episode();
    s.follow(&at_once(30.2), MIXED);
    // The jump is still on its way: the old position doesn't end it.
    s.follow(&Moment { held: true, ..at_once(30.4) }, MIXED);
    assert!(s.way_back().is_some());
    // Landed: the whole time counts from here, and holds while paused.
    for position in [120.0, 121.0, 122.0, 123.0, 124.0] {
        s.follow(&at_once(position), MIXED);
    }
    s.follow(&Moment { held: true, ..at_once(124.0) }, MIXED);
    s.follow(&Moment { way_back_held: true, ..at_once(124.0) }, MIXED);
    assert!(s.way_back().is_some());
    s.follow(&at_once(125.0), MIXED);
    assert!(s.way_back().is_none());
}

#[test]
fn the_way_back_goes_after_a_jump_back_and_if_the_skip_never_lands() {
    let mut s = episode();
    s.follow(&at_once(30.2), MIXED);
    s.follow(&at_once(120.1), MIXED);
    s.follow(&at_once(80.0), MIXED);
    assert!(s.way_back().is_none());
    let mut s = episode();
    s.follow(&at_once(30.2), MIXED);
    for _ in 0..6 {
        s.follow(&at_once(31.0), MIXED);
    }
    assert!(s.way_back().is_none());
    // Someone went back meanwhile.
    let mut s = episode();
    s.follow(&at_once(30.2), MIXED);
    s.follow(&at_once(5.0), BUTTONS);
    assert!(s.way_back().is_none());
}

#[test]
fn a_group_may_take_a_moment_to_skip() {
    let skipped = || {
        let mut s = episode();
        for position in [30.2, 31.2, 32.7] {
            s.follow(&at_once(position), MIXED);
            assert!(s.way_back().is_some(), "{position}");
        }
        s
    };
    // It lands late: the whole time counts from there.
    let mut s = skipped();
    for position in [120.0, 121.0, 122.0, 123.0, 124.0] {
        assert!(s.way_back().is_some(), "{position}");
        s.follow(&at_once(position), MIXED);
    }
    // It never does.
    let mut s = skipped();
    for position in [33.7, 34.7] {
        s.follow(&at_once(position), MIXED);
    }
    assert!(s.way_back().is_none());
}

#[test]
fn skips_in_a_row_are_taken_back_one_by_one() {
    let mut s = episode();
    for position in [0.2, 30.0, 120.0] {
        s.follow(&at_once(position), MIXED);
    }
    assert_eq!(s.way_back().map(|b| b.kinds.clone()), Some(vec![SegmentKind::Intro]));
    assert_eq!(s.go_back(never), Some((30.0, None)));
    // The whole time again to go back further.
    for _ in 0..5 {
        s.follow(&at_once(34.0), MIXED);
    }
    assert_eq!(s.way_back().map(|b| b.kinds.clone()), Some(vec![SegmentKind::Recap]));
    assert_eq!(s.go_back(never), Some((0.2, None)));
    assert_eq!(s.go_back(never), None);
    // Neither is skipped again.
    assert_eq!(s.follow(&at_once(0.3), MIXED).jump, None);
    assert_eq!(s.follow(&at_once(40.0), MIXED).jump, None);
}

#[test]
fn a_skip_much_later_leads_back_to_itself_only() {
    let mut s = episode();
    s.follow(&at_once(0.2), MIXED);
    s.follow(&at_once(30.0), MIXED);
    s.follow(&Moment { held: true, ..at_once(120.0) }, AUTOMATIC);
    s.follow(&at_once(2600.0), AUTOMATIC);
    assert_eq!(froms(&mut s), [2600.0]);
}

#[test]
fn the_way_back_stays_while_the_next_part_counts_down() {
    let mut s = episode();
    let slow = |position| Moment { delay: 10, ..at(position) };
    for _ in 0..=10 {
        s.follow(&slow(0.2), MIXED);
    }
    for i in 0..9 {
        s.follow(&slow(30.0 + f64::from(i)), MIXED);
    }
    assert_eq!(s.way_back().map(|b| b.kinds.clone()), Some(vec![SegmentKind::Recap]));
    // Going back meanwhile leaves the intro to count down again later.
    s.go_back(never);
    s.follow(&slow(0.2), MIXED);
    assert_eq!(s.follow(&slow(30.0), MIXED).offer, Offer::Skip { part: 1, seconds: 10 });
}

#[test]
fn the_question_waits_until_nobody_goes_back_further() {
    let timed = |kind| kind == SegmentKind::Intro;
    let skipped = || {
        let mut s = episode();
        for position in [0.2, 30.0, 120.0] {
            s.follow(&at_once(position), MIXED);
        }
        s
    };
    let mut s = skipped();
    assert_eq!(s.go_back(timed), Some((30.0, None)));
    assert_eq!(s.go_back(timed), Some((0.2, Some(SegmentKind::Intro))));
    // The offer runs out: asked then.
    let mut s = skipped();
    s.go_back(timed);
    let asked: Vec<_> = (0..8).filter_map(|_| s.follow(&at_once(34.0), MIXED).ask).collect();
    assert_eq!(asked, [SegmentKind::Intro]);
    // Someone goes elsewhere, or has answered it already.
    let mut s = skipped();
    s.go_back(timed);
    assert_eq!(s.leave_way_back(), Some(SegmentKind::Intro));
    let mut s = skipped();
    s.go_back(timed);
    s.forget_question();
    assert_eq!(s.leave_way_back(), None);
}

#[test]
fn a_jump_over_a_part_that_moves_can_be_taken_back_without_a_question() {
    let mut s = episode();
    s.jumped_over(SegmentKind::Recap, 200.0, 290.0);
    assert_eq!(s.way_back().map(|b| (b.kinds.clone(), b.to)), Some((vec![SegmentKind::Recap], 290.0)));
    assert_eq!(s.go_back(|_| true), Some((200.0, None)));
}

#[test]
fn only_a_skip_that_ended_the_video_leads_back_from_the_next_one() {
    let end = |parts: &[MediaSegment], from: f64| {
        let mut s = with(parts);
        s.follow(&at_once(from), AUTOMATIC);
        s.skipped_end(2700.0).map(|step| step.from)
    };
    assert_eq!(end(&[seg(SegmentKind::Intro, 30.0, 120.0)], 30.0), None);
    assert_eq!(end(&[seg(SegmentKind::Outro, 2600.0, 2700.0)], 2600.1), Some(2600.1));
    let own = SegmentKind::Own(0);
    assert_eq!(end(&[seg(own, 600.0, 660.0)], 600.0), None, "the episode goes on");
    assert_eq!(end(&[seg(own, 2650.0, 2700.0)], 2650.0), Some(2650.0));
    // Credits and the preview after them play again together.
    let mut s = with(&[seg(SegmentKind::Outro, 2500.0, 2600.0), seg(SegmentKind::Preview, 2600.0, 2700.0)]);
    s.follow(&at_once(2500.0), AUTOMATIC);
    s.follow(&at_once(2600.0), AUTOMATIC);
    assert_eq!(s.skipped_end(2700.0).map(|step| step.from), Some(2500.0));
}

// MARK: Seeing it after all

fn may_skip(s: &Skipping) -> Vec<bool> {
    (0..s.parts().len()).map(|i| s.may_skip(i)).collect()
}

#[test]
fn a_skipped_end_plays_with_the_preview_after_it_and_nothing_else_does() {
    let mut parts = episode().parts;
    parts.push(seg(SegmentKind::Preview, 2700.0, 2720.0));
    let from = |at| {
        let mut s = Skipping::new(Some(at));
        s.set_parts(parts.clone(), None);
        may_skip(&s)
    };
    assert_eq!(from(2600.1), [true, true, false, false]);
    // From outside any part, nothing is held back.
    assert_eq!(from(500.0), [true; 4]);
    // The ones before it count: later parts further on are skipped again.
    assert_eq!(from(0.1), [false, false, true, true]);
}

#[test]
fn opened_again_what_was_called_off_stays_that_way() {
    let mut s = episode();
    assert!(!s.plays_on_purpose(60.0));
    s.follow(&at(60.0), AUTOMATIC);
    s.cancel();
    assert!(s.plays_on_purpose(60.0) && !s.plays_on_purpose(500.0));
    let mut again = s.again(60.0);
    // Before the parts are known.
    again.follow(&at(0.0), AUTOMATIC);
    again.set_parts(s.parts().to_vec(), None);
    assert_eq!(may_skip(&again), [true, false, true]);
}

#[test]
fn opened_again_the_credits_still_play_after_their_card_was_dismissed() {
    let mut s = episode();
    assert_eq!(s.follow(&with_next(2610.0), BUTTONS).offer, Offer::Next);
    s.watch_credits();
    let mut again = s.again(2620.0);
    again.follow(&with_next(0.0), BUTTONS);
    again.set_parts(s.parts().to_vec(), None);
    assert_eq!(again.follow(&with_next(2620.0), BUTTONS).offer, Offer::Quiet);
}

#[test]
fn what_is_over_isnt_skipped_when_playing_on_goes_back_a_little() {
    let mut s = episode();
    assert_eq!(s.play_on_from(125.0, 10), 115.0);
    s.plays_again(125.0, 115.0);
    assert_eq!(may_skip(&s), [true, false, true]);
    // Not out of the credits, where it counts as watched.
    assert_eq!(s.play_on_from(2605.0, 10), 2600.0);
    assert_eq!(s.play_on_from(4.0, 10), 0.0);
}

#[test]
fn the_way_back_stays_when_playing_on_goes_back_a_little() {
    let mut s = episode();
    s.follow(&at_once(30.0), MIXED);
    s.follow(&at_once(121.0), MIXED);
    s.plays_again(121.0, 111.0);
    s.follow(&at_once(111.0), MIXED);
    assert!(s.way_back().is_some());
}

// MARK: Changing the parts

#[test]
fn a_part_that_was_skipped_counts_as_the_same_where_it_was() {
    let intro = seg(SegmentKind::Intro, 88.0, 178.0);
    let mut s = with(&[intro]);
    s.follow(&at_once(88.0), AUTOMATIC);
    let recap = seg(SegmentKind::Recap, 0.0, 88.0);
    s.set_parts(vec![recap, intro], Some(300.0));
    assert_eq!(may_skip(&s), [true, false]);
    // Moved: not the one that was skipped.
    s.set_parts(vec![recap, seg(SegmentKind::Intro, 90.0, 180.0)], Some(300.0));
    assert_eq!(may_skip(&s), [true, true]);
}

#[test]
fn what_plays_goes_on_when_it_is_changed() {
    let mut s = episode();
    s.follow(&at(60.0), BUTTONS);
    let parts = s.parts().to_vec();
    s.set_parts(parts, Some(60.0));
    assert_eq!(s.follow(&at_once(61.0), AUTOMATIC).jump, None);
    assert_eq!(s.follow(&at_once(2600.0), AUTOMATIC).jump, Some(2700.0));
}

#[test]
fn setting_parts_puts_everything_away_and_the_cards_come_back() {
    let mut s = episode();
    assert_eq!(s.follow(&with_next(2610.0), BUTTONS).offer, Offer::Next);
    s.hold();
    assert_eq!(s.follow(&with_next(2610.0), BUTTONS).offer, Offer::Next);
    s.watch_credits();
    s.hold();
    assert_eq!(s.follow(&with_next(2610.0), BUTTONS).offer, Offer::Quiet);
}

// MARK: In a group

#[test]
fn a_skip_by_another_member_counts_here_too() {
    let group = |position| Moment { in_group: true, held: true, delay: 9, ..at(position) };
    let mut s = episode();
    // Playing on, and jumps elsewhere, don't count.
    for position in [119.9, 120.1, 1000.0] {
        s.follow(&group(position), AUTOMATIC);
    }
    assert_eq!(may_skip(&s), [true; 3]);
    // From inside the intro, or just before a part, to its end.
    for position in [35.0, 120.2, 2598.5, 2700.0] {
        s.follow(&group(position), AUTOMATIC);
    }
    assert_eq!(may_skip(&s), [true, false, false]);
    // Straight there and back, with no time in between.
    let mut s = episode();
    for position in [35.0, 120.0, 40.0] {
        s.offer(&group(position), AUTOMATIC);
    }
    assert_eq!(may_skip(&s), [true, false, true]);
}

#[test]
fn going_back_holds_a_group_until_it_gets_there() {
    let group = |position| Moment { in_group: true, ..at(position) };
    let back = || {
        let mut s = episode();
        s.jumped_over(SegmentKind::Recap, 0.2, 30.0);
        s.go_back(never);
        s
    };
    let mut s = back();
    assert_eq!(s.follow(&group(33.0), MIXED).offer, Offer::Quiet);
    assert_eq!(s.follow(&group(0.4), MIXED).offer, Offer::Skip { part: 0, seconds: 3 });
    // There once is there: playing on doesn't hold it again.
    assert_eq!(s.follow(&group(33.0), MIXED).offer, Offer::Skip { part: 1, seconds: 3 });
    // Refused: not for ever.
    let mut s = back();
    let offers: Vec<_> = (0..3).map(|_| s.follow(&group(33.0), MIXED).offer).collect();
    assert_eq!(offers, [Offer::Quiet, Offer::Quiet, Offer::Skip { part: 1, seconds: 3 }]);
}

#[test]
fn a_group_paused_by_someone_counts_down_once_it_plays() {
    let mut s = episode();
    let paused = Moment { in_group: true, group_paused: true, ..at(60.0) };
    assert_eq!(s.follow(&paused, MIXED).offer, Offer::Skip { part: 1, seconds: 0 });
    let plays = Moment { in_group: true, ..at(60.0) };
    assert_eq!(s.follow(&plays, MIXED).offer, Offer::Skip { part: 1, seconds: 3 });
}

#[test]
fn a_jump_by_another_member_calls_the_skip_off() {
    let group = |position| Moment { in_group: true, joined: true, ..at(position) };
    let after = |to: f64| {
        let mut s = episode();
        s.follow(&group(4.0), MIXED);
        s.follow(&group(5.0), MIXED);
        s.group_jumps_to(to);
        s.follow(&group(to), MIXED);
        may_skip(&s)
    };
    assert_eq!(after(6.5), [false, true, true], "a short one too");
    assert_eq!(after(70.0), [true, false, true]);
    assert_eq!(after(500.0), [true; 3]);
    // Their player skipped the recap, but not the intro with it.
    assert_eq!(after(30.0), [false, true, true]);
    // Also in its last bit.
    let mut s = episode();
    s.follow(&Moment { joined: false, ..group(27.5) }, MIXED);
    s.follow(&Moment { joined: false, ..group(28.5) }, MIXED);
    s.group_jumps_to(30.0);
    assert!(may_skip(&s)[1]);
    // Nothing counts down where a jump of one's own left, until it is there.
    let mut s = episode();
    s.follow(&group(31.0), MIXED);
    s.jumps_to(500.0, true);
    assert_eq!(s.follow(&group(31.2), MIXED).offer, Offer::Quiet);
    assert_eq!(s.follow(&group(500.0), MIXED).offer, Offer::Nothing);
    // Also when this member's own drag ends without a jump.
    let mut s = episode();
    s.follow(&group(31.0), MIXED);
    s.jumps_to(1000.0, false);
    s.group_jumps_to(70.0);
    s.arrived();
    assert_eq!(s.follow(&group(70.0), MIXED).offer, Offer::Skip { part: 1, seconds: 0 });
    // The answer to this member's own jump, and getting back in step.
    assert_eq!(after(5.2), [true; 3]);
    let mut s = episode();
    s.follow(&group(31.0), MIXED);
    assert_eq!(s.follow(&group(35.0), MIXED).offer, Offer::Skip { part: 1, seconds: 2 });
}

// MARK: The next episode

#[test]
fn the_next_episode_is_offered_over_credits_with_a_button() {
    let offer = |now: Moment, modes: Modes| episode().follow(&now, modes).offer;
    assert_eq!(offer(with_next(2610.0), BUTTONS), Offer::Next);
    // To the very end.
    assert_eq!(offer(with_next(2699.9), BUTTONS), Offer::Next);
    // Skipped by themselves, or left alone.
    assert_eq!(offer(with_next(2610.0), AUTOMATIC), Offer::Skip { part: 2, seconds: 3 });
    assert_eq!(offer(with_next(2610.0), |_| 0), Offer::Nothing);
    // Nothing starts by itself, it isn't announced, or the group says what does.
    let button = Offer::Skip { part: 2, seconds: 0 };
    assert_eq!(offer(at(2610.0), BUTTONS), button);
    assert_eq!(offer(Moment { next_in: Some(0), ..at(2610.0) }, BUTTONS), button);
    assert_eq!(offer(Moment { in_group: true, ..with_next(2610.0) }, BUTTONS), button);
}

#[test]
fn credits_in_the_middle_dont_bring_up_the_next_episode() {
    let mut s = with(&[seg(SegmentKind::Outro, 1350.0, 1440.0)]);
    assert_eq!(s.follow(&with_next(1400.0), BUTTONS).offer, Offer::Skip { part: 0, seconds: 0 });
    // Not known yet how long it is.
    let now = Moment { length: 0.0, ..with_next(1400.0) };
    assert_eq!(s.follow(&now, BUTTONS).offer, Offer::Skip { part: 0, seconds: 0 });
}

#[test]
fn a_dismissed_card_stays_away_until_the_credits_start_again() {
    let mut s = episode();
    s.follow(&with_next(2610.0), BUTTONS);
    s.watch_credits();
    assert_eq!(s.follow(&with_next(2611.0), BUTTONS).offer, Offer::Quiet);
    s.follow(&with_next(2000.0), BUTTONS);
    assert_eq!(s.follow(&with_next(2600.0), BUTTONS).offer, Offer::Next);
}

#[test]
fn the_last_seconds_count_down_to_the_end() {
    let offer = |position, speed| {
        let now = Moment { speed: Some(speed), ..with_next(position) };
        with(&[]).follow(&now, BUTTONS).offer
    };
    assert_eq!(offer(2695.0, 1.0), Offer::Nothing);
    assert_eq!(offer(2695.2, 1.0), Offer::Ending(5));
    assert_eq!(offer(2699.9, 1.0), Offer::Ending(1));
    assert_eq!(offer(2700.3, 1.0), Offer::Ending(1));
    // In seconds on the clock, not of the episode.
    assert_eq!(offer(2691.0, 2.0), Offer::Ending(5));
    assert_eq!(offer(2697.6, 0.5), Offer::Ending(5));
}

#[test]
fn the_last_seconds_have_no_card_when_nothing_follows_by_itself() {
    let offer = |now: Moment| with(&[]).follow(&now, BUTTONS).offer;
    let now = last_seconds(2698.0);
    assert_eq!(offer(now), Offer::Ending(2));
    assert_eq!(offer(Moment { next_in: None, ..now }), Offer::Nothing);
    assert_eq!(offer(Moment { next_in: Some(0), ..now }), Offer::Nothing);
    assert_eq!(offer(Moment { in_group: true, ..now }), Offer::Nothing);
    assert_eq!(offer(Moment { length: 0.0, ..now }), Offer::Nothing);
    // The app has no such card.
    assert_eq!(offer(Moment { speed: None, ..now }), Offer::Nothing);
    // Credits skipped by themselves go first.
    assert_eq!(episode().follow(&now, AUTOMATIC).offer, Offer::Skip { part: 2, seconds: 3 });
}

#[test]
fn stop_after_this_holds_until_playback_goes_back() {
    let mut s = with(&[]);
    let offer = |s: &mut Skipping, position, speed| {
        s.follow(&Moment { speed: Some(speed), ..with_next(position) }, BUTTONS).offer
    };
    assert_eq!(offer(&mut s, 2696.0, 1.0), Offer::Ending(4));
    s.stop_after_this();
    assert!(s.stops_after_this());
    assert_eq!(offer(&mut s, 2696.0, 1.0), Offer::Quiet);
    // Playing slower makes it longer to the end, but doesn't go back.
    assert_eq!(offer(&mut s, 2697.0, 0.5), Offer::Quiet);
    assert_eq!(s.play_on_from(2697.0, 10), 2696.0);
    assert_eq!(offer(&mut s, 2600.0, 1.0), Offer::Nothing);
    assert_eq!(offer(&mut s, 2696.0, 1.0), Offer::Ending(4));
}

#[test]
fn the_credits_card_keeps_its_countdown_unless_the_episode_ends_first() {
    let mut s = with(&[seg(SegmentKind::Outro, 2690.0, 2700.0)]);
    let now = |position, credits_left| Moment { credits_left, ..last_seconds(position) };
    assert_eq!(s.follow(&now(2691.0, None), BUTTONS).offer, Offer::Next);
    assert_eq!(s.follow(&now(2696.0, Some(3)), BUTTONS).offer, Offer::Next);
    assert_eq!(s.follow(&now(2698.0, Some(3)), BUTTONS).offer, Offer::Ending(2));
    // Going back into the credits brings their card up again.
    assert_eq!(s.follow(&now(2691.0, None), BUTTONS).offer, Offer::Next);
    // Stopped by pausing: the last seconds have a fresh card.
    assert_eq!(s.follow(&now(2696.0, None), BUTTONS).offer, Offer::Ending(4));
}

#[test]
fn credits_skipped_to_the_end_keep_the_card_with_the_way_back() {
    let mut s = episode();
    s.follow(&Moment { delay: 0, ..last_seconds(2650.0) }, AUTOMATIC);
    assert!(!matches!(s.follow(&last_seconds(2699.9), AUTOMATIC).offer, Offer::Ending(_)));
}

// MARK: Whatever happens

#[derive(Debug, Clone)]
enum Act {
    Plays(u8),
    Jumps(f64),
    Skips,
    Cancels,
    GoesBack,
    Holds,
}

fn acts() -> impl Strategy<Value = Vec<Act>> {
    let act = prop_oneof![
        5 => (0..4u8).prop_map(Act::Plays),
        2 => (0.0..200.0).prop_map(Act::Jumps),
        1 => Just(Act::Skips),
        1 => Just(Act::Cancels),
        2 => Just(Act::GoesBack),
        1 => Just(Act::Holds),
    ];
    prop::collection::vec(act, 1..60)
}

fn some_parts() -> impl Strategy<Value = Vec<MediaSegment>> {
    let kind = prop::sample::select(vec![SegmentKind::Intro, SegmentKind::Recap, SegmentKind::Outro, SegmentKind::Preview]);
    prop::collection::vec((kind, 0.0..190.0, 3.0..60.0), 0..5)
        .prop_map(|all| all.into_iter().map(|(kind, from, long): (_, f64, f64)| seg(kind, from, from + long)).collect())
}

proptest! {
    /// Nobody is ever thrown out of the same part twice, a skip only goes
    /// forward, and "Go back" leads to before it.
    #[test]
    fn a_part_is_skipped_by_itself_once(parts in some_parts(), acts in acts(), delay in 0..4u32, joined: bool) {
        let mut s = with(&parts);
        let (mut position, mut skipped) = (0.0, Vec::new());
        for act in acts {
            match act {
                Act::Plays(seconds) => position = f64::min(position + f64::from(seconds), 200.0),
                Act::Jumps(to) => {
                    s.jumps_to(to, true);
                    position = to;
                }
                Act::Skips => if let Some(to) = s.skip(200.0) {
                    position = to;
                },
                Act::Cancels => { s.cancel(); }
                Act::GoesBack => if let Some((to, _)) = s.go_back(never) {
                    prop_assert!((0.0..=200.0).contains(&to));
                    position = to;
                },
                Act::Holds => s.hold(),
            }
            let now = Moment { position, length: 200.0, delay, joined, ..with_next(0.0) };
            let before = s.done.len();
            if let Some(to) = s.follow(&now, AUTOMATIC).jump {
                prop_assert!(to >= position, "{to} is before {position}");
                let new = s.done[before..].to_vec();
                prop_assert!(joined && !new.is_empty() || new.len() == 1);
                for part in new {
                    prop_assert!(!skipped.contains(&part), "{part:?} is skipped again");
                    skipped.push(part);
                }
                prop_assert_eq!(s.way_back().map(|b| (b.from, b.to)), Some((position, to)));
                position = to;
            }
        }
    }
}

// MARK: How long the button stays

/// Whether the button left after 3 seconds, a second after each of `positions`.
fn hides(s: &mut Skipping, positions: impl IntoIterator<Item = f64>) -> Vec<bool> {
    let step = |position| {
        s.follow(&at(position), BUTTONS);
        s.hides_button(3)
    };
    positions.into_iter().map(step).collect()
}

#[test]
fn a_button_nobody_presses_leaves_and_the_next_part_brings_it_back() {
    let mut s = episode();
    assert_eq!(hides(&mut s, [1.0, 2.0, 3.0, 4.0, 5.0]), [false, false, false, true, true]);
    assert!(!s.hides_button(0), "never");
    assert!(!s.hides_button(10));
    assert_eq!(hides(&mut s, [30.0, 31.0, 32.0, 33.0]), [false, false, false, true]);
    // Back to a part after being elsewhere.
    assert_eq!(hides(&mut s, [300.0, 40.0, 41.0]), [false, false, false]);
}

#[test]
fn a_buttons_time_waits_while_it_cant_be_seen_or_pressed() {
    let mut s = episode();
    s.follow(&at(1.0), BUTTONS);
    for position in 2..9 {
        s.follow(&Moment { held: true, ..at(1.0) }, BUTTONS);
        s.follow(&Moment { button_covered: true, ..at(position.into()) }, BUTTONS);
        s.offer(&at(position.into()), BUTTONS);
    }
    assert!(!s.hides_button(1));
    s.follow(&at(9.0), BUTTONS);
    assert!(s.hides_button(1));
}

#[test]
fn a_countdown_never_leaves_and_its_button_has_all_its_time_after_cancel() {
    let mut s = episode();
    let slow = |position| Moment { delay: 10, ..at(position) };
    for position in 0..6 {
        s.follow(&slow(position.into()), AUTOMATIC);
        assert!(!s.hides_button(3));
    }
    assert!(s.cancel());
    for (position, hides) in [(6.0, false), (7.0, false), (8.0, false), (9.0, true)] {
        s.follow(&slow(position), AUTOMATIC);
        assert_eq!(s.hides_button(3), hides, "{position}");
    }
}

#[test]
fn the_way_back_has_the_buttons_place_and_its_time_begins_after_it() {
    let mut s = episode();
    let modes: Modes = |kind| if kind == SegmentKind::Recap { 2 } else { 1 };
    s.follow(&at_once(1.0), modes);
    for position in 30..35 {
        s.follow(&at_once(position.into()), modes);
        assert!(s.way_back().is_some());
        assert!(!s.hides_button(1), "{position}");
    }
    while s.way_back().is_some() {
        s.follow(&at_once(35.0), modes);
    }
    s.follow(&at_once(36.0), modes);
    s.follow(&at_once(37.0), modes);
    assert!(s.hides_button(1));
}
