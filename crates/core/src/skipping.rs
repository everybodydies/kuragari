//! Skipping while a video plays: which part is acted on, the wait before one
//! is skipped by itself, the way back, and when the card for the next episode
//! comes up.
//!
//! [`Skipping`] has no player, no window and no clock. The app tells it how
//! things stand ([`Moment`]) again and again, shows what it answers with, and
//! seeks where it says.

use std::cmp::Reverse;
use std::time::Duration;

use jellyfin::{MediaSegment, SegmentKind};

use crate::play::resume_position;
use crate::progress::ends_with;

/// A part in its last second isn't offered any more: it is as good as over.
/// Neither is it skipped, or a jump that lands a little early would be
/// followed by another.
const LAST_BIT: f64 = 1.0;
/// Two parts this close together count as joined, and a jump that lands this
/// close to a spot went there.
const NEAR: f64 = 2.0;
/// How long a group may take to skip or to go back. Its server may also
/// refuse.
const PATIENCE: Duration = Duration::from_secs(3);
/// A drag along the timeline that stands still this long has ended unnoticed.
const LOST: Duration = Duration::from_secs(30);
/// How soon after a jump the next one belongs to it.
const SOON: Duration = Duration::from_secs(2);

/// How things stand, for [`Skipping::follow`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Moment {
    pub position: f64,
    /// Of the video. 0: not known yet.
    pub length: f64,
    /// Since the last time.
    pub passed: Duration,
    /// Paused, loading, or what is offered isn't in sight: nothing runs out.
    pub held: bool,
    /// Only the way back waits, as when the pointer is on it.
    pub way_back_held: bool,
    /// How long the way back stays.
    pub way_back_for: Duration,
    /// Something else has the place of a part's button, so its time waits.
    pub button_covered: bool,
    /// Seconds before a part is skipped by itself.
    pub delay: u32,
    /// Parts skipped by themselves that follow straight on each other go in
    /// one skip, after one wait.
    pub joined: bool,
    pub in_group: bool,
    /// Someone in the group pressed pause. Calling a skip off pauses the group
    /// for the others, so nothing counts down before it plays again.
    pub group_paused: bool,
    /// The next episode starts by itself, and is announced for so many
    /// seconds. `None`: it doesn't, or not with a card.
    pub next_in: Option<u32>,
    /// For an app with a card over the last seconds: how fast it plays.
    pub speed: Option<f64>,
    /// What the card over the credits still counts, if it does.
    pub credits_left: Option<u32>,
}

/// What to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// There is room for the button of a part that moves.
    Nothing,
    /// Nothing, and no such button either.
    Quiet,
    /// The button for part `part`, and the seconds until it is skipped by
    /// itself. 0: it isn't. More may go with it: see
    /// [`Skipping::offered`].
    Skip { part: usize, seconds: u32 },
    /// The card for the next episode, over the credits.
    Next,
    /// The same over the last seconds, with how many are left.
    Ending(u32),
}

/// What [`Skipping::follow`] answers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turn {
    pub offer: Offer,
    /// Jump here now: something is skipped by itself.
    pub jump: Option<f64>,
    /// Nobody went back any further: ask where this part is.
    pub ask: Option<SegmentKind>,
}

/// One skip that can be taken back.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// What was skipped, in the order it plays: more than one if they were
    /// joined.
    pub kinds: Vec<SegmentKind>,
    /// Where playback was, and where the skip went.
    pub from: f64,
    pub to: f64,
    /// Not for a part that moves that someone jumped over.
    automatic: bool,
}

/// The way back from skips straight after each other (a recap, then the
/// intro). The last is taken back first, then the one before.
#[derive(Debug, Clone, PartialEq)]
struct WayBack {
    before: Vec<Step>,
    last: Step,
    playback: Playback,
    /// How long it is still offered. `None`: its time hasn't begun.
    left: Option<Duration>,
    /// The part to ask about once nobody goes back any further.
    ask: Option<SegmentKind>,
}

/// Where playback is while a skip can be taken back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Playback {
    /// Still at the old position, on its way to where the skip went.
    OnItsWay,
    /// It got there.
    Landed,
    /// It got there, and a pause then went back a little.
    Again,
}

impl WayBack {
    fn new(before: Vec<Step>, last: Step, ask: Option<SegmentKind>) -> Self {
        WayBack { before, last, playback: Playback::OnItsWay, left: None, ask }
    }

    /// Follows playback; false once the offer is over: its time is up, a jump
    /// went back before where the skip landed, or it never gets there, as a
    /// group's server refused it.
    fn tick(&mut self, position: f64, passed: Duration, whole: Duration) -> bool {
        let there = position >= self.last.to - 0.5;
        // It plays on until a group's server answers.
        let late = self.left.is_some_and(|left| whole.saturating_sub(left) >= PATIENCE);
        let elsewhere = position < self.last.from - NEAR || late && position > self.last.from + NEAR;
        match self.playback {
            Playback::Landed if position < self.last.to - NEAR => return false,
            Playback::OnItsWay if !there && elsewhere => return false,
            Playback::OnItsWay | Playback::Again if there => {
                self.playback = Playback::Landed;
                self.left = None;
            }
            _ => {}
        }
        let left = self.left.unwrap_or(whole).saturating_sub(passed);
        self.left = Some(left);
        !left.is_zero()
    }
}

/// A card for the next episode that comes up while the video still plays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Card {
    /// Not shown here.
    #[default]
    Idle,
    Shown,
    /// It stays away until playback leaves that part.
    Dismissed,
}

/// A jump called off a skip that counted down. More jumps soon after belong to
/// it, as from pressing a key twice: only where the last one lands counts.
#[derive(Debug, Clone, Default)]
struct CalledOff {
    /// What the last jump landed in, and is done only because of that.
    landed_in: Vec<MediaSegment>,
    since: Duration,
}

/// The parts of the video that plays, and what became of them.
#[derive(Debug, Clone, Default)]
pub struct Skipping {
    parts: Vec<MediaSegment>,
    /// Those that aren't skipped by themselves any more: they were, or it was
    /// called off.
    done: Vec<MediaSegment>,
    /// It was started here to see what had been skipped, so the part here
    /// isn't skipped, nor what follows straight on.
    kept_from: Option<f64>,
    /// The part waiting to be skipped, and how long it has waited.
    wait: Option<(usize, Duration)>,
    /// The last that [`follow`](Self::follow) answered was a countdown. Not one
    /// that only just came up, as between two quick jumps.
    counting: bool,
    /// What the skip button is for: the part acted on, then those joined to it.
    offered: Vec<usize>,
    /// The part whose button is offered without a countdown, and for how long
    /// it has been.
    button: Option<(usize, Duration)>,
    way_back: Option<WayBack>,
    /// Someone drags along the timeline or holds a key: the time since the last
    /// step.
    way: Option<Duration>,
    called_off: Option<CalledOff>,
    /// Where going back or a jump leads, and how long that may still take.
    going_to: Option<(f64, Duration)>,
    /// Where playback was the last time, `None` before it began.
    was_at: Option<f64>,
    credits_card: Card,
    ending_card: Card,
    /// Where that one came up. Dismissed, it stays away until playback goes
    /// back to before it.
    ending_from: f64,
}

impl Skipping {
    /// `kept_from`: played again from there, to see what was skipped.
    pub fn new(kept_from: Option<f64>) -> Self {
        Skipping { kept_from, ..Self::default() }
    }

    /// For the same video, opened once more at `position` after it broke off:
    /// what was called off stays that way.
    pub fn again(&self, position: f64) -> Self {
        let mut done = self.done.clone();
        done.extend((0..self.parts.len()).filter(|&i| self.is_kept(i)).map(|i| self.parts[i]));
        Skipping {
            done,
            kept_from: if self.plays_on_purpose(position) { Some(position) } else { self.kept_from },
            ending_card: if self.stops_after_this() { Card::Dismissed } else { Card::Idle },
            ending_from: self.ending_from,
            ..Self::default()
        }
    }

    pub fn parts(&self) -> &[MediaSegment] {
        &self.parts
    }

    /// The parts are known, or were changed. One that was skipped, or stayed
    /// after "Cancel", counts as the same only where it was. `changed_at`: a
    /// change, with the position. What plays there goes on, even if it is to be
    /// skipped from now on.
    pub fn set_parts(&mut self, parts: Vec<MediaSegment>, changed_at: Option<f64>) {
        if self.parts != parts {
            self.wait = None;
            self.offered.clear();
            self.button = None;
        }
        self.parts = parts;
        self.done.retain(|done| self.parts.contains(done));
        if let Some(at) = changed_at {
            self.wait = None;
            self.mark_done(|part| part.contains(at));
            self.forget_question();
        }
    }

    /// Whatever was to be asked about a part has been answered.
    pub fn forget_question(&mut self) {
        if let Some(back) = &mut self.way_back {
            back.ask = None;
        }
    }

    fn mark_done(&mut self, which: impl Fn(&MediaSegment) -> bool) {
        let new = self.parts.iter().filter(|part| which(part) && !self.done.contains(part));
        self.done.extend(new.copied().collect::<Vec<_>>());
    }

    /// The part at `position` that is acted on. `mode`: what to do at a kind
    /// of part, 0 nothing, 1 a button, 2 skip it by itself. Where two overlap,
    /// the one to skip by itself wins. A preview never does over another part,
    /// such as the credits.
    pub fn part_at(&self, position: f64, length: f64, mode: impl Fn(SegmentKind) -> u8) -> Option<usize> {
        let counts = |s: &MediaSegment| {
            // The end credits stay, or their card would go just before it is over.
            let until = match ends_with(s, length) {
                true if s.end_secs >= length - LAST_BIT => f64::INFINITY,
                true => s.end_secs,
                false => s.end_secs - LAST_BIT,
            };
            (s.start_secs..until).contains(&position)
        };
        self.parts
            .iter()
            .enumerate()
            .filter(|(_, s)| counts(s) && mode(s.kind) != 0)
            .min_by_key(|(_, s)| (s.kind == SegmentKind::Preview, Reverse(mode(s.kind))))
            .map(|(i, _)| i)
    }

    /// Whether part `i` may still be skipped by itself.
    fn may_skip(&self, i: usize) -> bool {
        !self.done.contains(&self.parts[i]) && !self.is_kept(i)
    }

    /// Where the parts end that follow each other from `at` with nothing in
    /// between. `at` itself: there are none. Only those that are over at
    /// `until` count.
    fn reach(&self, at: f64, until: f64) -> f64 {
        let mut end = at;
        // Each round can reach one more, whatever order they are in.
        for _ in &self.parts {
            let joined = self.parts.iter().filter(|s| s.end_secs > at && s.start_secs < end + NEAR && s.end_secs < until);
            end = joined.fold(end, |end, s| end.max(s.end_secs));
        }
        end
    }

    /// Whether part `i` is the one at `kept_from`, or comes after it with
    /// nothing in between (credits, then the preview), as one way back covers
    /// both.
    fn is_kept(&self, i: usize) -> bool {
        let Some(at) = self.kept_from else { return false };
        let end = self.reach(at, f64::INFINITY);
        let s = &self.parts[i];
        end > at && s.end_secs > at && s.end_secs <= end
    }

    /// Whether part `i` is one to skip by itself, still.
    fn goes_by_itself(&self, i: usize, mode: impl Fn(SegmentKind) -> u8) -> bool {
        mode(self.parts[i].kind) == 2 && self.may_skip(i)
    }

    /// Part `first`, and with it those that a skip by itself goes on over: each
    /// one that would be skipped by itself where the one before it ends.
    fn run_from(&self, first: usize, now: &Moment, mode: impl Fn(SegmentKind) -> u8 + Copy) -> Vec<usize> {
        let mut run = vec![first];
        if !now.joined || !self.goes_by_itself(first, mode) {
            return run;
        }
        while let Some(next) = self.after(&run, now.length, mode).filter(|&i| self.goes_by_itself(i, mode)) {
            run.push(next);
        }
        run
    }

    /// The part acted on where `run` ends, or straight after that.
    fn after(&self, run: &[usize], length: f64, mode: impl Fn(SegmentKind) -> u8 + Copy) -> Option<usize> {
        let end = self.end_of_all(run);
        let soon = || {
            let starts = self.parts.iter().filter(|s| mode(s.kind) != 0).map(|s| s.start_secs);
            let start = starts.filter(|start| (end..end + NEAR).contains(start)).min_by(f64::total_cmp)?;
            self.part_at(start, length, mode)
        };
        self.part_at(end, length, mode).or_else(soon).filter(|&i| self.parts[i].end_secs > end)
    }

    fn end_of_all(&self, run: &[usize]) -> f64 {
        run.iter().map(|&i| self.parts[i].end_secs).fold(0.0, f64::max)
    }

    /// Whether the part at `position` plays because someone wanted it to. Then
    /// it still does when the video has to be opened again there.
    pub fn plays_on_purpose(&self, position: f64) -> bool {
        (0..self.parts.len()).any(|i| {
            let part = &self.parts[i];
            let kept = part.kind == SegmentKind::Outro && self.credits_card == Card::Dismissed;
            part.contains(position) && (kept || !self.may_skip(i))
        })
    }

    /// Follows playback. `mode`: see [`part_at`](Self::part_at).
    pub fn follow(&mut self, now: &Moment, mode: impl Fn(SegmentKind) -> u8 + Copy) -> Turn {
        let turn = self.next_turn(now, mode);
        self.counting = matches!(turn.offer, Offer::Skip { seconds: 1.., .. });
        // The way back has the button's place.
        let waits = now.held || now.button_covered || self.way_back.is_some();
        self.note_button(turn.offer, if waits { Duration::ZERO } else { now.passed });
        turn
    }

    fn next_turn(&mut self, now: &Moment, mode: impl Fn(SegmentKind) -> u8 + Copy) -> Turn {
        // Also when a group is still going back, before anything is offered.
        self.note_jump(now);
        // The end of a drag can get lost.
        self.way = self.way.map(|since| since + now.passed).filter(|since| *since < LOST);
        if let Some(off) = self.called_off.as_mut().filter(|_| self.way.is_none()) {
            off.since += now.passed;
            if off.since >= SOON {
                self.called_off = None;
            }
        }
        let passed = if now.held { Duration::ZERO } else { now.passed };
        // The way back also stays while the next part counts down beside it.
        let runs = if now.way_back_held || self.wait.is_some() { Duration::ZERO } else { passed };
        let mut ask = None;
        if self.way_back.as_mut().is_some_and(|b| !b.tick(now.position, runs, now.way_back_for)) {
            ask = self.way_back.take().and_then(|b| b.ask);
        }
        // A group is still at the old spot, where a countdown would start over.
        if self.is_going_back(now) {
            return Turn { offer: Offer::Quiet, jump: None, ask };
        }
        if let Some((_, waited)) = &mut self.wait {
            *waited += passed;
        }
        let offer = self.pick(now, mode);
        let Some((part, waited)) = self.wait else { return Turn { offer, jump: None, ask } };
        match seconds_left(now.delay, waited) {
            0 => {
                let (jump, offer) = self.skip_by_itself(now, mode);
                Turn { offer, jump: Some(jump), ask }
            }
            seconds => Turn { offer: Offer::Skip { part, seconds }, jump: None, ask },
        }
    }

    /// What to show at this moment, also straight after a jump. Nothing is
    /// skipped by it, and no time passes.
    pub fn offer(&mut self, now: &Moment, mode: impl Fn(SegmentKind) -> u8 + Copy) -> Offer {
        let offer = self.pick(now, mode);
        self.note_button(offer, Duration::ZERO);
        offer
    }

    /// Follows how long a part's button is there. A countdown isn't counted,
    /// and another part, or the same one later, starts over.
    fn note_button(&mut self, offer: Offer, passed: Duration) {
        self.button = match (offer, self.button) {
            (Offer::Skip { part, seconds: 0 }, Some((of, shown))) if of == part => Some((part, shown + passed)),
            (Offer::Skip { part, seconds: 0 }, _) => Some((part, Duration::ZERO)),
            _ => None,
        };
    }

    /// Whether the button for a part was there for `after` seconds, so that it
    /// now only shows with the controls. 0: it always stays. Never while it
    /// counts down.
    pub fn hides_button(&self, after: u32) -> bool {
        after > 0 && self.button.is_some_and(|(_, shown)| shown >= Duration::from_secs(after.into()))
    }

    fn pick(&mut self, now: &Moment, mode: impl Fn(SegmentKind) -> u8 + Copy) -> Offer {
        self.note_jump(now);
        // Another part starts the wait over, unless playback went on into it
        // from one it is joined to.
        let waited = self.wait.take();
        let was_offered = std::mem::take(&mut self.offered);
        let part = self.part_at(now.position, now.length, mode).or_else(|| {
            // Between two of them that is the next one already, also once the
            // wait was called off there.
            let ahead = |i: &&usize| (now.position..now.position + NEAR + LAST_BIT).contains(&self.parts[**i].start_secs);
            was_offered.iter().find(ahead).copied().filter(|_| now.joined)
        });
        // An automatic skip goes before the card for the last seconds.
        let skips_itself = part.is_some_and(|i| self.goes_by_itself(i, mode));
        let next_in = now.next_in.filter(|seconds| *seconds > 0 && !now.in_group);
        let left = ending_seconds(now, next_in).filter(|_| !skips_itself);
        match self.follow_ending(now, left) {
            Ending::Show(left) => return Offer::Ending(left),
            Ending::Quiet => return Offer::Quiet,
            Ending::No => {}
        }
        // Not credits in the middle: ending the episode there would mark it
        // watched halfway through. Skipped by themselves, they aren't in the way
        // of the end; with nothing to do at them, they are left alone.
        let has_card = part.is_some_and(|i| {
            next_in.is_some() && mode(self.parts[i].kind) == 1 && ends_with(&self.parts[i], now.length)
        });
        if !has_card {
            // Out of the credits: the card comes back the next time they start.
            self.credits_card = Card::Idle;
        }
        match part {
            None if self.ending_card == Card::Idle => Offer::Nothing,
            None => Offer::Quiet,
            // No skip button after the card was dismissed to watch them.
            Some(i) if has_card && (self.credits_card == Card::Dismissed || self.is_kept(i)) => Offer::Quiet,
            Some(_) if has_card => {
                self.credits_card = Card::Shown;
                Offer::Next
            }
            Some(part) => {
                if self.counts_down(part, now, mode) {
                    let same = |of: usize| of == part || now.joined && was_offered.contains(&part);
                    let waited = waited.filter(|(of, _)| same(*of)).map_or(Duration::ZERO, |(_, waited)| waited);
                    self.wait = Some((part, waited));
                }
                self.offered = self.run_from(part, now, mode);
                let seconds = self.wait.map_or(0, |(_, waited)| seconds_left(now.delay, waited));
                Offer::Skip { part, seconds }
            }
        }
    }

    fn counts_down(&self, part: usize, now: &Moment, mode: impl Fn(SegmentKind) -> u8) -> bool {
        self.goes_by_itself(part, mode) && !now.group_paused && self.way.is_none()
    }

    /// What the skip button is for: the part acted on, then those joined to it.
    /// Empty: there is none.
    pub fn offered(&self) -> impl Iterator<Item = &MediaSegment> {
        self.offered.iter().map(|&i| &self.parts[i])
    }

    /// Where skipping what is [`offered`](Self::offered) lands.
    fn end_of_offered(&self, length: f64) -> f64 {
        let end = self.end_of_all(&self.offered);
        if length > 0.0 { end.min(length) } else { end }
    }

    /// Skips what is offered: where to, and what to show there.
    fn skip_by_itself(&mut self, now: &Moment, mode: impl Fn(SegmentKind) -> u8 + Copy) -> (f64, Offer) {
        let to = self.end_of_offered(now.length);
        let skipped: Vec<_> = self.offered().copied().collect();
        let start = skipped.first().map_or(now.position, |part| part.start_secs);
        let kinds = skipped.iter().map(|part| part.kind).collect();
        self.done.extend(skipped);
        // One that follows straight on another keeps that one's way back too.
        let before = match self.way_back.take() {
            Some(WayBack { mut before, last, playback: Playback::Landed, .. }) if (start - last.to).abs() < NEAR => {
                before.push(last);
                before
            }
            _ => Vec::new(),
        };
        let last = Step { kinds, from: now.position, to, automatic: true };
        self.way_back = Some(WayBack::new(before, last, None));
        // The next part's countdown shows from the start, so "Go back" doesn't
        // flash up in its place. A group may refuse the skip.
        let next = self.part_at(to, now.length, mode);
        let next = next.filter(|&i| !now.in_group && now.delay > 0 && self.counts_down(i, now, mode));
        self.wait = next.map(|i| (i, Duration::ZERO));
        self.offered = next.map(|i| self.run_from(i, now, mode)).unwrap_or_default();
        (to, next.map_or(Offer::Quiet, |part| Offer::Skip { part, seconds: now.delay }))
    }

    /// The skip button: where to. `None`: there is none.
    pub fn skip(&mut self, length: f64) -> Option<f64> {
        if self.offered.is_empty() {
            return None;
        }
        let to = self.end_of_offered(length);
        self.wait = None;
        self.counting = false;
        self.called_off = None;
        // No way back to an earlier part that waited behind it either.
        self.way_back = None;
        // Going back into it doesn't start the wait again.
        self.offer_is_done();
        self.offered.clear();
        Some(to)
    }

    fn offer_is_done(&mut self) {
        let offered: Vec<_> = self.offered().copied().collect();
        self.mark_done(|part| offered.contains(part));
    }

    /// Someone jumped over a part that moves.
    pub fn jumped_over(&mut self, kind: SegmentKind, from: f64, to: f64) {
        self.way_back = Some(WayBack::new(Vec::new(), Step { kinds: vec![kind], from, to, automatic: false }, None));
    }

    /// Calls off the skip counting down, if any. What it was for isn't skipped
    /// by itself again; each part has its button then.
    pub fn cancel(&mut self) -> bool {
        if self.wait.take().is_none() {
            return false;
        }
        self.counting = false;
        self.called_off = None;
        self.offer_is_done();
        // Staying here, so no way back to an earlier part either.
        self.way_back = None;
        true
    }

    /// The last skip, while it can be taken back.
    pub fn way_back(&self) -> Option<&Step> {
        self.way_back.as_ref().map(|b| &b.last)
    }

    /// Takes back the last skip: where to, and the part to ask about, which
    /// is the last one skipped at a time someone marked (`timed`). While an
    /// earlier skip can be taken back too, that offer comes first and the
    /// question later.
    pub fn go_back(&mut self, timed: impl Fn(SegmentKind) -> bool) -> Option<(f64, Option<SegmentKind>)> {
        let WayBack { mut before, last, ask, .. } = self.way_back.take()?;
        self.wait = None;
        self.counting = false;
        self.called_off = None;
        self.going_to = Some((last.from, PATIENCE));
        let marked = last.kinds.iter().rev().copied().find(|kind| last.automatic && timed(*kind));
        let ask = ask.or(marked);
        let Some(earlier) = before.pop() else { return Some((last.from, ask)) };
        self.way_back = Some(WayBack::new(before, earlier, ask));
        Some((last.from, None))
    }

    /// Someone goes elsewhere: the way back goes, and the part to ask about
    /// comes.
    pub fn leave_way_back(&mut self) -> Option<SegmentKind> {
        self.wait = None;
        self.way_back.take().and_then(|b| b.ask)
    }

    /// Someone jumps to `target`. If a skip counted down, it is called off, and
    /// the part they land in stays: a skip would take them away from there
    /// again. A part they only leave counts down the next time.
    /// `arrives`: false for a step on the way, as in a drag along the timeline.
    /// Nothing counts down until the last one.
    /// Returns the part to ask about, if the way back goes.
    pub fn jumps_to(&mut self, target: f64, arrives: bool) -> Option<SegmentKind> {
        self.wait = None;
        if std::mem::take(&mut self.counting) {
            self.called_off.get_or_insert_default().since = Duration::ZERO;
        }
        // A chapter's time may be a hair before the part that starts there.
        let lands_in = |part: &MediaSegment| part.contains(target + 0.01);
        if !self.offered().any(lands_in) {
            self.offered.clear();
        }
        if !arrives {
            self.way = Some(Duration::ZERO);
            return None;
        }
        self.way = None;
        // Until a group gets there, nothing counts down at the old spot.
        self.going_to = Some((target, PATIENCE));
        let off = self.called_off.take()?;
        self.done.retain(|part| !off.landed_in.contains(part));
        let before = self.done.len();
        self.mark_done(lands_in);
        self.called_off = Some(CalledOff { landed_in: self.done[before..].to_vec(), since: Duration::ZERO });
        // Staying here, as after "Cancel".
        if self.parts.iter().any(lands_in) { self.leave_way_back() } else { None }
    }

    /// A drag ended without a jump, or another jump took over from a held key.
    pub fn arrived(&mut self) {
        self.way = None;
    }

    /// The group goes to `target`, as one of its members jumped there.
    pub fn group_jumps_to(&mut self, target: f64) {
        // Playback is there: it was this member.
        let Some(was) = self.was_at.filter(|was| (was - target).abs() >= 0.5) else { return };
        // A part was skipped: see `note_jump`. That may be in its last bit.
        let skipped = target - was >= NEAR && target - self.reach(was, target + NEAR) < NEAR;
        let ended = self.parts.iter().any(|s| s.contains(was) && (s.end_secs - target).abs() < 0.5);
        if skipped || ended {
            return;
        }
        // This member may be dragging, and goes on with that.
        let way = self.way;
        self.jumps_to(target, true);
        self.way = way;
    }

    /// Whether a group hasn't got to where "Go back" leads yet.
    fn is_going_back(&mut self, now: &Moment) -> bool {
        self.going_to = self.going_to.take().and_then(|(to, left)| {
            let left = left.saturating_sub(now.passed);
            (now.in_group && (now.position - to).abs() > NEAR && !left.is_zero()).then_some((to, left))
        });
        self.going_to.is_some()
    }

    /// In a group another member's player may skip a part first. It counts as
    /// skipped here too, so going back to it isn't undone by this one. So do
    /// those joined to it, if that player went over them as well.
    fn note_jump(&mut self, now: &Moment) {
        let is = now.position;
        let Some(was) = self.was_at.replace(is) else { return };
        if now.in_group && is - was >= NEAR {
            let end = self.reach(was, is + NEAR);
            if is - end < NEAR {
                self.mark_done(|s| s.end_secs > was && s.end_secs <= end);
            }
        }
        // A wait goes on in a joined part only when playback did.
        if !(0.0..NEAR).contains(&(is - was)) {
            self.offered.clear();
        }
    }

    /// The skip that ended the video by itself, for the way back to it from
    /// the next episode's card. Credits and the preview after them play again
    /// together.
    pub fn skipped_end(&self, length: f64) -> Option<&Step> {
        let back = self.way_back.as_ref()?;
        let first = back.before.first().unwrap_or(&back.last);
        let ends = |kind: &SegmentKind| match kind {
            SegmentKind::Outro | SegmentKind::Preview => true,
            // It can be anywhere, so only if that led to the end.
            SegmentKind::Own(_) => back.last.to >= length - 1.0,
            _ => false,
        };
        first.kinds.last().is_some_and(ends).then_some(first)
    }

    /// Parts are being set: nothing is skipped and no card is up meanwhile.
    /// The cards come back afterwards, unless dismissed.
    pub fn hold(&mut self) {
        self.wait = None;
        self.counting = false;
        self.called_off = None;
        self.offered.clear();
        self.way_back = None;
        for card in [&mut self.credits_card, &mut self.ending_card] {
            if *card == Card::Shown {
                *card = Card::Idle;
            }
        }
    }

    /// The credits play on although there is a next episode.
    pub fn watch_credits(&mut self) {
        self.credits_card = Card::Dismissed;
    }

    /// "Stop after this" on the card over the last seconds.
    pub fn stop_after_this(&mut self) {
        self.ending_card = Card::Dismissed;
    }

    pub fn stops_after_this(&self) -> bool {
        self.ending_card == Card::Dismissed
    }

    /// Where to play on from after a pause at `at`, `rewind` seconds earlier.
    pub fn play_on_from(&self, at: f64, rewind: u32) -> f64 {
        let target = resume_position(at, rewind);
        // "Stop after this" holds until playback goes back to before the card.
        let kept = if self.ending_card == Card::Idle { target } else { target.max(self.ending_from) };
        // Not over the start or end of the credits: from there on it counts as
        // watched, and the next episode may have been called off.
        let credits = self.parts.iter().filter(|s| s.kind == SegmentKind::Outro);
        let edges = credits.flat_map(|s| [s.start_secs, s.end_secs]).filter(|edge| *edge <= at);
        edges.fold(kept, f64::max)
    }

    /// Before that goes back from `at` to `target`: what is over already isn't
    /// skipped now that it comes again, and the way back stays for its time.
    pub fn plays_again(&mut self, at: f64, target: f64) {
        if let Some(back) = &mut self.way_back {
            back.playback = Playback::Again;
        }
        self.mark_done(|part| target < part.end_secs && part.end_secs - LAST_BIT <= at);
    }

    /// Follows the last seconds. `left`: see [`ending_seconds`].
    fn follow_ending(&mut self, now: &Moment, left: Option<u32>) -> Ending {
        if self.ending_card == Card::Dismissed {
            // Not by time left: that also grows by playing slower.
            if now.position >= self.ending_from - 1.0 {
                return if left.is_some() { Ending::Quiet } else { Ending::No };
            }
            self.ending_card = Card::Idle;
        }
        // A skip to the end has its own card, with the way back.
        let Some(left) = left.filter(|_| self.skipped_end(now.length).is_none()) else {
            let was = std::mem::take(&mut self.ending_card);
            if was == Card::Shown && self.credits_card == Card::Shown {
                // It took over from the credits' card: that may come back.
                self.credits_card = Card::Idle;
            }
            return Ending::No;
        };
        // The card over the credits goes on, unless the video ends first.
        if self.ending_card == Card::Idle {
            if now.credits_left.is_some_and(|c| c <= left) {
                return Ending::No;
            }
            self.ending_card = Card::Shown;
            self.ending_from = now.position;
        }
        Ending::Show(left)
    }
}

/// What the card over the last seconds does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// Not in the last seconds, or the credits' own card has them.
    No,
    Show(u32),
    /// Dismissed: nothing comes up any more.
    Quiet,
}

/// The whole seconds left of `delay` after `waited`.
fn seconds_left(delay: u32, waited: Duration) -> u32 {
    Duration::from_secs(delay.into()).saturating_sub(waited).as_secs_f64().ceil() as u32
}

/// The whole seconds left of the video when the next episode's card belongs
/// over them: the last ones, as long as it is announced for, at the speed it
/// plays. Never 0, which would read as stopped.
fn ending_seconds(now: &Moment, next_in: Option<u32>) -> Option<u32> {
    let (speed, next_in) = (now.speed.filter(|s| *s > 0.0)?, next_in?);
    if now.length <= 0.0 {
        return None;
    }
    let left = ((now.length - now.position) / speed).max(0.0);
    (left < f64::from(next_in)).then(|| (left.ceil() as u32).max(1))
}

#[cfg(test)]
mod tests;
