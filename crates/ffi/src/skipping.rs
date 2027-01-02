//! Skipping in the video that plays. The rules are in
//! [`kuragari_core::skipping`], for the desktop app too; here they get the
//! words that belong to each part.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use jellyfin::{MediaSegment, SegmentKind};
use kuragari_core::marks::in_a_row;
use kuragari_core::skipping::{self, Step};
use kuragari_core::songs::{Beside, SongCard};

use crate::songs::{HeardSongs, Song, SongPart};
use crate::{PartKind, Segment};

/// How things stand. See [`SkipRules::follow`].
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct SkipMoment {
    pub position: f64,
    /// Of the video. 0: not known yet.
    pub length: f64,
    /// Seconds since the last time.
    pub passed: f64,
    /// Something else has the place of the way back, so its time waits.
    pub way_back_held: bool,
    /// Seconds that the way back stays.
    pub way_back_for: f64,
    /// Something else has the place of a part's button, so its time waits.
    pub button_covered: bool,
    /// Seconds before a part is skipped by itself.
    pub delay: u32,
    /// Parts skipped by themselves that follow straight on each other go in
    /// one skip.
    pub joined: bool,
    pub in_group: bool,
    /// Someone in the group pressed pause.
    pub group_paused: bool,
    /// The next episode starts by itself, and is announced for so many
    /// seconds.
    pub next_in: Option<u32>,
    /// To announce it over the last seconds too: how fast this one plays.
    /// `None`: only over the credits, and once this one is over.
    pub speed: Option<f64>,
    /// What the card over the credits still counts, if it does.
    pub credits_left: Option<u32>,
}

/// The song to show that it is known.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SongNow {
    pub song: Song,
    /// Also without the controls.
    pub alone: bool,
}

/// What to show.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SkipOffer {
    /// There is room for [`Playback::part_ahead`](crate::Playback::part_ahead).
    Nothing,
    /// Nothing, and not that either.
    Quiet,
    /// The button for a part, or for several that are skipped together: then
    /// it says so, and ends where the last one does.
    Skip {
        part: Segment,
        /// Until it is skipped by itself. `None`: it isn't.
        seconds: Option<u32>,
    },
    /// The next episode, over the credits.
    Next,
    /// The same over the last seconds, with how many are left.
    Ending { seconds: u32 },
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SkipTurn {
    pub offer: SkipOffer,
    /// Jump here now: a part is skipped by itself.
    pub jump: Option<f64>,
    /// Nobody went back any further: ask where this part is.
    pub ask: Option<PartKind>,
}

/// A skip that can be taken back.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct WayBack {
    /// "Skipped intro", or "Skipped preview and intro"
    pub label: String,
    /// Where playback was, and where the skip went.
    pub from: f64,
    pub to: f64,
}

/// Where "Go back" leads.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct WentBack {
    pub to: f64,
    /// Ask where this part is.
    pub ask: Option<PartKind>,
}

/// The skip that ended the video by itself.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SkippedEnd {
    /// "Watch credits"
    pub watch: String,
    pub from: f64,
}

/// What is skipped, taken back and offered in one video.
#[derive(uniffi::Object)]
pub struct SkipRules {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    rules: skipping::Skipping,
    /// In the order the rules have them.
    parts: Vec<Segment>,
    /// The last one that moves which was jumped over, for the way back's words.
    jumped: Option<Segment>,
    song: SongCard,
}

impl State {
    /// The words for `kind`.
    fn named(&self, kind: SegmentKind) -> Option<&Segment> {
        self.parts.iter().chain(&self.jumped).find(|part| SegmentKind::from(part.kind) == kind)
    }

    fn shown(&self, offer: skipping::Offer) -> SkipOffer {
        match offer {
            skipping::Offer::Nothing => SkipOffer::Nothing,
            skipping::Offer::Quiet => SkipOffer::Quiet,
            skipping::Offer::Ending(seconds) => SkipOffer::Ending { seconds },
            skipping::Offer::Skip { part, seconds } => {
                SkipOffer::Skip { part: self.offered(&self.parts[part]), seconds: (seconds > 0).then_some(seconds) }
            }
            skipping::Offer::Next => SkipOffer::Next,
        }
    }

    /// `first` with the words and the end of all that is skipped with it.
    fn offered(&self, first: &Segment) -> Segment {
        let all: Vec<_> = self.rules.offered().collect();
        if all.len() < 2 {
            return first.clone();
        }
        let name = in_a_row(all.iter().filter_map(|part| Some(self.named(part.kind)?.name.clone())));
        let end = all.iter().map(|part| part.end_secs).fold(first.end, f64::max);
        Segment { label: format!("Skip {name}"), name, end, ..first.clone() }
    }
}

/// What to do at each kind of part: see [`skipping::Skipping::part_at`].
fn modes(parts: &[Segment]) -> impl Fn(SegmentKind) -> u8 + Copy {
    move |kind| match parts.iter().find(|part| SegmentKind::from(part.kind) == kind) {
        Some(part) if part.automatic => 2,
        Some(_) => 1,
        None => 0,
    }
}

fn moment(now: SkipMoment) -> skipping::Moment {
    let seconds = |s: f64| Duration::try_from_secs_f64(s).unwrap_or_default();
    skipping::Moment {
        position: now.position,
        length: now.length,
        passed: seconds(now.passed),
        way_back_held: now.way_back_held,
        way_back_for: seconds(now.way_back_for),
        button_covered: now.button_covered,
        delay: now.delay,
        joined: now.joined,
        in_group: now.in_group,
        group_paused: now.group_paused,
        next_in: now.next_in,
        speed: now.speed,
        held: false,
        credits_left: now.credits_left,
    }
}

#[uniffi::export]
impl SkipRules {
    /// `kept_from`: played again from there, to see what was skipped.
    #[uniffi::constructor]
    pub fn new(kept_from: Option<f64>) -> Arc<Self> {
        let rules = skipping::Skipping::new(kept_from);
        Arc::new(Self { state: Mutex::new(State { rules, ..State::default() }) })
    }

    /// For the same video, opened once more at `position` after it broke off:
    /// what was called off stays that way.
    pub fn again(&self, position: f64) -> Arc<Self> {
        let rules = self.state().rules.again(position);
        Arc::new(Self { state: Mutex::new(State { rules, ..State::default() }) })
    }

    /// The parts are known, or were changed. `changed_at`: a change, with the
    /// position. What plays there goes on, even if it is to be skipped from now
    /// on.
    pub fn set_parts(&self, parts: Vec<Segment>, changed_at: Option<f64>) {
        let mut state = self.state();
        let places = parts.iter().map(|part| MediaSegment { kind: part.kind.into(), start_secs: part.start, end_secs: part.end });
        state.rules.set_parts(places.collect(), changed_at);
        state.parts = parts;
    }

    /// Follows playback: call it with each new position while it plays.
    pub fn follow(&self, now: SkipMoment) -> SkipTurn {
        let mut state = self.state();
        let State { rules, parts, .. } = &mut *state;
        let turn = rules.follow(&moment(now), modes(parts));
        SkipTurn { offer: state.shown(turn.offer), jump: turn.jump, ask: turn.ask.map(PartKind::of) }
    }

    /// What to show straight after a jump. Nothing is skipped by it.
    pub fn look(&self, now: SkipMoment) -> SkipOffer {
        let mut state = self.state();
        let State { rules, parts, .. } = &mut *state;
        let offer = rules.offer(&moment(now), modes(parts));
        state.shown(offer)
    }

    /// The song of the opening or ending that plays or was just skipped. Call it
    /// after [`Self::follow`], with `button`: whether the button for a part, the
    /// way back or the next episode is in sight. `passed`: seconds since the last
    /// time.
    pub fn song(&self, position: f64, button: bool, counts: bool, passed: f64) -> Option<SongNow> {
        let State { rules, song, .. } = &mut *self.state();
        let at = rules.parts().iter().filter(|p| (p.start_secs..p.end_secs).contains(&position)).map(|p| p.kind);
        let skipped = rules.way_back().map(|step| step.kinds.as_slice()).unwrap_or_default();
        let beside = if counts {
            Beside::Countdown
        } else if button {
            Beside::Button
        } else {
            Beside::Nothing
        };
        song.follow(at, skipped, beside, Duration::try_from_secs_f64(passed).unwrap_or_default());
        song.shown().map(|s| SongNow { song: s.song.clone().into(), alone: s.alone })
    }

    /// They can come late, when the opening is over already.
    pub fn set_songs(&self, songs: Arc<HeardSongs>) {
        self.state().song.set_songs(songs.0.clone());
    }

    /// The settings say not to show them any more.
    pub fn clear_songs(&self) {
        self.state().song = SongCard::default();
    }

    /// Where the songs are heard, for the timeline.
    pub fn song_parts(&self) -> Vec<SongPart> {
        let State { rules, song, .. } = &mut *self.state();
        let parts = song.songs().parts(rules.parts());
        parts.map(|(part, song)| SongPart { name: song.name(), start: part.start_secs, end: part.end_secs }).collect()
    }

    /// For the next video, after `last`: the song of an ending that was skipped
    /// stays its time.
    pub fn goes_on_from(&self, last: Arc<Self>) {
        let song = last.state().song.clone().next();
        self.state().song = song;
    }

    /// The skip button was tapped: where to jump. `length`: of the video, 0:
    /// not known yet. `None`: there is nothing to skip any more.
    pub fn skip(&self, length: f64) -> Option<f64> {
        self.state().rules.skip(length)
    }

    /// Whether the button for a part was there for `after` seconds, so that it
    /// now only shows with the controls. 0: it always stays.
    pub fn hides_button(&self, after: u32) -> bool {
        self.state().rules.hides_button(after)
    }

    /// Someone jumped over `part`, one that moves. See
    /// [`Playback::jump_ahead`](crate::Playback::jump_ahead).
    pub fn jumped_over(&self, part: Segment) {
        let mut state = self.state();
        state.rules.jumped_over(part.kind.into(), part.start, part.end);
        state.jumped = Some(part);
    }

    /// Calls off the skip counting down. False: there was none.
    pub fn cancel(&self) -> bool {
        self.state().rules.cancel()
    }

    /// The last skip, while it can be taken back.
    pub fn way_back(&self) -> Option<WayBack> {
        let state = self.state();
        let Step { kinds, from, to, .. } = state.rules.way_back()?;
        // Gone once none of them is a part any more.
        kinds.iter().find_map(|kind| state.named(*kind))?;
        let names = in_a_row(kinds.iter().filter_map(|kind| Some(state.named(*kind)?.name.clone())));
        Some(WayBack { label: format!("Skipped {names}"), from: *from, to: *to })
    }

    /// Takes back the last skip.
    pub fn go_back(&self) -> Option<WentBack> {
        let State { rules, parts, .. } = &mut *self.state();
        let timed = |kind| parts.iter().any(|part| part.timed && SegmentKind::from(part.kind) == kind);
        let (to, ask) = rules.go_back(timed)?;
        Some(WentBack { to, ask: ask.map(PartKind::of) })
    }

    /// Someone goes elsewhere, and the way back goes. Returns the part to ask
    /// about.
    pub fn leave_way_back(&self) -> Option<PartKind> {
        self.state().rules.leave_way_back().map(PartKind::of)
    }

    /// Someone jumps to `target`: a skip counting down would take them away
    /// from there, so it is called off. Returns the part to ask about, if the
    /// way back goes.
    pub fn jumps_to(&self, target: f64) -> Option<PartKind> {
        self.state().rules.jumps_to(target, true).map(PartKind::of)
    }

    /// A finger is on the timeline, at `position`: nothing counts down until
    /// [`jumps_to`](Self::jumps_to) or [`lets_go`](Self::lets_go).
    pub fn drags(&self, position: f64) {
        self.state().rules.jumps_to(position, false);
    }

    /// It is off the timeline again, also without a jump.
    pub fn lets_go(&self) {
        self.state().rules.arrived();
    }

    /// The same by someone in the group.
    pub fn group_jumps_to(&self, target: f64) {
        self.state().rules.group_jumps_to(target);
    }

    /// Whatever was to be asked about a part has been answered.
    pub fn forget_question(&self) {
        self.state().rules.forget_question();
    }

    /// Parts are being set: nothing is skipped meanwhile.
    pub fn hold(&self) {
        self.state().rules.hold();
    }

    /// The credits play on although there is a next episode.
    pub fn watch_credits(&self) {
        self.state().rules.watch_credits();
    }

    /// "Stop After This" on the card over the last seconds.
    pub fn stop_after_this(&self) {
        self.state().rules.stop_after_this();
    }

    pub fn stops_after_this(&self) -> bool {
        self.state().rules.stops_after_this()
    }

    /// The skip that ended the video by itself, to see that after all.
    pub fn skipped_end(&self, length: f64) -> Option<SkippedEnd> {
        let state = self.state();
        let Step { kinds, from, .. } = state.rules.skipped_end(length)?;
        Some(SkippedEnd { watch: state.named(*kinds.first()?)?.watch.clone(), from: *from })
    }

    /// Where to play on from after a pause at `position`, `rewind` seconds
    /// earlier. What is over already isn't skipped now that it comes again.
    pub fn play_on(&self, position: f64, rewind: u32) -> f64 {
        let mut state = self.state();
        let from = state.rules.play_on_from(position, rewind);
        state.rules.plays_again(position, from);
        from
    }
}

impl SkipRules {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}
