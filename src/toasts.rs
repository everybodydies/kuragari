//! Which toasts are up and in what order, how long each stays, what its
//! button does, and what becomes of an Undo offer. Without the window and
//! without a clock: `App` shows what this says and tells it how much time
//! went by.
//!
//! They stack: the front one can be read, up to two show behind it, and the
//! rest wait. Undo offers are in front, then the newest. A toast's time only
//! runs while it can be read, so none is lost behind another; an offer's runs
//! as long as it is in the stack.
//!
//! An Undo offer can be all that stands between a file and its deletion, so it
//! ends exactly once: undone, or carried out. Its action and its commit leave
//! here together, and only one of the two is ever given out.

use std::time::Duration;

use kuragari_core::messages::{About, MessageGroup};
use kuragari_core::tracking::Told;

/// How many are in the stack. The others wait behind it.
pub const VISIBLE: usize = 3;

/// How long a toast stays: a plain one, one with a button, an error.
const PLAIN: Duration = Duration::from_secs(4);
const WITH_BUTTON: Duration = Duration::from_secs(6);
const ERROR: Duration = Duration::from_secs(8);

/// Less time than this isn't worth coming back for: such a toast was read
/// before another covered it.
const GLIMPSE: Duration = Duration::from_millis(1500);

/// How a toast reads: a success check, a neutral notice, or an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Info,
    Error,
}

/// What the services were told about `title`, "" for one without a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToldOf {
    pub title: String,
    pub told: Vec<Told>,
}

/// A toast to show. `A` is what its button does, `C` what an Undo offer makes
/// final when Undo isn't pressed.
#[derive(Debug, PartialEq, Eq)]
pub struct Toast<A, C> {
    pub message: String,
    /// `message` in parts, where it is about one title on the services.
    pub told: Option<ToldOf>,
    pub kind: ToastKind,
    pub button: Option<Button<A, C>>,
    /// It offers Undo for this long, with the countdown and Ctrl+Z.
    pub undo: Option<Duration>,
    /// The switch in Settings that turns it off.
    pub group: Option<MessageGroup>,
    pub about: Option<About>,
}

impl<A, C> Toast<A, C> {
    /// Whether it is to show. `on`: whether the user wants those of a group.
    /// Errors and anything with a button always do.
    pub fn wanted(&self, on: impl Fn(MessageGroup) -> bool) -> bool {
        self.kind == ToastKind::Error || self.button.is_some() || self.group.is_none_or(on)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Button<A, C> {
    pub label: String,
    pub action: A,
    pub commit: Option<C>,
}

/// A toast in the stack, as the window shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub number: u64,
    pub message: String,
    pub told: Option<ToldOf>,
    pub kind: ToastKind,
    /// Empty without a button.
    pub label: String,
    pub undo: bool,
    /// How much of its time is left, from 1 to 0.
    pub left: f32,
}

/// A new toast is up.
#[derive(Debug, PartialEq, Eq)]
pub struct Posted<C> {
    pub number: u64,
    /// To be carried out: the offer it took the place of.
    pub ended: Option<C>,
}

pub struct Toasts<A, C> {
    /// The number of the last one.
    number: u64,
    /// The front one first.
    up: Vec<Up<A, C>>,
}

struct Up<A, C> {
    number: u64,
    toast: Toast<A, C>,
    time: Duration,
    left: Duration,
}

impl<A, C> Up<A, C> {
    fn is_offer(&self) -> bool {
        self.toast.undo.is_some()
    }

    fn commit(self) -> Option<C> {
        self.toast.button.and_then(|b| b.commit)
    }
}

impl<A, C> Default for Toasts<A, C> {
    fn default() -> Self {
        Toasts { number: 0, up: Vec::new() }
    }
}

impl<A, C> Toasts<A, C> {
    /// A new toast. It goes in front, but behind any Undo offers: those are
    /// there for a moment only, and must stay in reach.
    pub fn post(&mut self, mut toast: Toast<A, C>) -> Posted<C> {
        let before = self.up.iter().position(|up| same(&up.toast, &toast)).map(|i| (i, self.up.remove(i)));
        if let Some((_, old)) = &before
            && let (Some(was), Some(now)) = (&old.toast.about, &mut toast.about)
            && let Some(message) = now.take_in(was)
        {
            toast.message = message;
            // It counts titles now.
            toast.told = None;
        }
        let at = if toast.undo.is_some() { 0 } else { self.offers() };
        // In place, its words just change. A click may still be meant for
        // the button of the one before, so that one goes.
        let stays = before.as_ref().filter(|(i, old)| *i == at && old.toast.button.is_none() && toast.button.is_none());
        let number = match stays {
            Some((_, old)) => old.number,
            None => {
                self.number += 1;
                self.number
            }
        };
        let time = toast.undo.unwrap_or(match toast.kind {
            ToastKind::Error => ERROR,
            _ if toast.button.is_some() => WITH_BUTTON,
            _ => PLAIN,
        });
        self.up.insert(at, Up { number, toast, time, left: time });
        Posted { number, ended: before.and_then(|(_, old)| old.commit()) }
    }

    /// How many offer Undo. They are the first ones.
    fn offers(&self) -> usize {
        self.up.iter().take_while(|up| up.is_offer()).count()
    }

    pub fn undo_offered(&self) -> bool {
        self.offers() > 0
    }

    pub fn len(&self) -> usize {
        self.up.len()
    }

    /// The ones in the stack, the front one first.
    pub fn shown(&self) -> Vec<Shown> {
        self.up
            .iter()
            .take(VISIBLE)
            .map(|up| Shown {
                number: up.number,
                message: up.toast.message.clone(),
                told: up.toast.told.clone(),
                kind: up.toast.kind,
                label: up.toast.button.as_ref().map(|b| b.label.clone()).unwrap_or_default(),
                undo: up.is_offer(),
                left: up.left.as_secs_f32() / up.time.as_secs_f32().max(f32::EPSILON),
            })
            .collect()
    }

    /// `time` went by. While the stack is `held` (the pointer or the focus is
    /// on it) no time runs; while the window is `away` (minimized) only that
    /// of the offers. The ones whose time is up go. Returns what
    /// they still have to carry out.
    pub fn pass(&mut self, time: Duration, held: bool, away: bool) -> Vec<C> {
        if held {
            // Not gone the moment the pointer leaves.
            self.up.iter_mut().filter(|up| !up.is_offer()).for_each(|up| up.left = up.left.max(GLIMPSE));
            return Vec::new();
        }
        for (i, up) in self.up.iter_mut().enumerate() {
            let runs = if up.is_offer() { i < VISIBLE } else { i == 0 && !away };
            if runs {
                up.left = up.left.saturating_sub(time);
            } else if i > 0 && !up.is_offer() && up.left < GLIMPSE {
                up.left = if up.toast.kind == ToastKind::Error { GLIMPSE } else { Duration::ZERO };
            }
        }
        self.up.extract_if(.., |up| up.left.is_zero()).filter_map(Up::commit).collect()
    }

    /// The button of the toast with this number was pressed: what it does.
    /// `None` when that toast is gone, or has no button.
    pub fn press(&mut self, number: u64) -> Option<A> {
        let i = self.up.iter().position(|up| up.number == number && up.toast.button.is_some())?;
        self.up.remove(i).toast.button.map(|b| b.action)
    }

    /// The front Undo offer, which Ctrl+Z presses.
    pub fn front_offer(&self) -> Option<u64> {
        self.up.first().filter(|up| up.is_offer()).map(|up| up.number)
    }

    /// Time is up for the toast with this number, it was closed, or what it
    /// offers no longer applies. Returns what is to be carried out now.
    pub fn end(&mut self, number: u64) -> Option<C> {
        let i = self.up.iter().position(|up| up.number == number)?;
        self.up.remove(i).commit()
    }

    /// The app quits: what the open offers still have to carry out, the
    /// oldest first.
    pub fn quit(&mut self) -> Vec<C> {
        std::mem::take(&mut self.up).into_iter().rev().filter_map(Up::commit).collect()
    }
}

/// `new` takes the place of `old`: about the same thing, or the same words.
fn same<A, C>(old: &Toast<A, C>, new: &Toast<A, C>) -> bool {
    match (&old.about, &new.about) {
        // Also an error: "Back online" ends "Can't reach the server".
        (Some(a), Some(b)) => a.what == b.what && old.undo.is_some() == new.undo.is_some(),
        (None, None) => old.button.is_none() && new.button.is_none() && old.kind == new.kind && old.message == new.message,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    type T = Toasts<&'static str, &'static str>;

    const SECOND: Duration = Duration::from_secs(1);

    fn notice(message: &str, kind: ToastKind) -> Toast<&'static str, &'static str> {
        Toast { message: message.into(), told: None, kind, button: None, undo: None, group: None, about: None }
    }

    fn button(message: &str, action: &'static str, commit: Option<&'static str>) -> Toast<&'static str, &'static str> {
        let button = Some(Button { label: "Undo".into(), action, commit });
        Toast { message: message.into(), told: None, kind: ToastKind::Success, button, undo: commit.map(|_| 8 * SECOND), group: None, about: None }
    }

    fn deleted(t: &mut T) -> u64 {
        t.post(button("Deleted", "restore", Some("delete"))).number
    }

    fn words(t: &T) -> Vec<String> {
        t.shown().into_iter().map(|s| s.message).collect()
    }

    /// `seconds` go by. Returns what was carried out.
    fn wait(t: &mut T, seconds: u32) -> Vec<&'static str> {
        (0..seconds * 10)
            .flat_map(|_| t.pass(SECOND / 10, false, false))
            .collect()
    }

    #[test]
    fn logos_go_once_it_counts_titles() {
        use kuragari_core::tracking::{Service, Services, Told};
        let mut t = T::default();
        let one = |item: &str| {
            let told = Told { services: Services::of(|s| s == Service::Simkl), short: "Marked watched".into(), full: "Marked watched on Simkl".into() };
            let about = Some(About::synced(vec![item.into()]));
            Toast { told: Some(ToldOf { title: "S1E1".into(), told: vec![told] }), about, ..notice("S1E1: Marked watched on Simkl", ToastKind::Success) }
        };
        t.post(one("a"));
        assert!(t.shown()[0].told.is_some());
        t.post(one("b"));
        assert_eq!((t.shown()[0].message.as_str(), &t.shown()[0].told), ("Synced 2 watched items to your trackers", &None));
    }

    #[test]
    fn an_offer_ends_undone_or_carried_out() {
        let mut t = T::default();
        let offer = deleted(&mut t);
        assert!(t.undo_offered());
        assert_eq!(t.press(offer), Some("restore"));
        assert!(!t.undo_offered());
        assert_eq!(t.end(offer), None, "its time runs out after that");
        assert_eq!(t.quit(), Vec::<&str>::new());

        let offer = deleted(&mut t);
        assert_eq!(wait(&mut t, 7), Vec::<&str>::new());
        assert_eq!(wait(&mut t, 1), ["delete"]);
        assert_eq!(t.press(offer), None, "a click that came too late");

        let offer = deleted(&mut t);
        assert_eq!(t.end(offer), Some("delete"));
        t.post(button("Deleted", "restore", Some("first")));
        t.post(button("Deleted", "restore", Some("second")));
        assert_eq!(t.quit(), ["first", "second"]);
    }

    #[test]
    fn the_newest_is_in_front_and_the_rest_wait() {
        let mut t = T::default();
        for m in ["A", "B", "C", "D"] {
            t.post(notice(m, ToastKind::Success));
        }
        assert_eq!(words(&t), ["D", "C", "B"]);
        wait(&mut t, 4);
        assert_eq!(words(&t), ["C", "B", "A"], "each has its whole time");
        wait(&mut t, 12);
        assert!(t.len() == 0);
    }

    #[test]
    fn offers_stay_in_front_and_each_keeps_its_own_time() {
        let mut t = T::default();
        t.post(button("Deleted", "restore one", Some("delete one")));
        t.post(notice("Couldn't save", ToastKind::Error));
        wait(&mut t, 2);
        let second = t.post(button("Deleted", "restore two", Some("delete two"))).number;
        assert_eq!(words(&t), ["Deleted", "Deleted", "Couldn't save"]);
        assert_eq!(t.front_offer(), Some(second), "Ctrl+Z takes back the newest");
        assert_eq!(wait(&mut t, 6), ["delete one"]);
        assert_eq!(wait(&mut t, 2), ["delete two"]);
        assert_eq!(words(&t), ["Couldn't save"]);
        wait(&mut t, 7);
        assert_eq!(words(&t), ["Couldn't save"], "its time only starts now");
        wait(&mut t, 1);
        assert!(t.len() == 0);
    }

    #[test]
    fn no_time_runs_while_it_is_held() {
        let mut t = T::default();
        deleted(&mut t);
        t.post(notice("Saved", ToastKind::Success));
        for _ in 0..100 {
            assert_eq!(t.pass(SECOND, true, false), Vec::<&str>::new());
        }
        assert_eq!(t.shown()[0].left, 1.0);
        for _ in 0..7 {
            assert_eq!(t.pass(SECOND, false, true), Vec::<&str>::new());
        }
        assert_eq!(t.pass(SECOND, false, true).len(), 1, "an offer ends in a minimized window too");
        t.pass(100 * SECOND, false, true);
        assert_eq!(words(&t), ["Saved"], "news waits until it can be seen");
    }

    #[test]
    fn one_that_was_read_does_not_flash_up_again() {
        let mut t = T::default();
        t.post(notice("Saved", ToastKind::Success));
        wait(&mut t, 3);
        t.post(notice("Synced", ToastKind::Success));
        wait(&mut t, 1);
        assert_eq!(words(&t), ["Synced"]);

        let mut t = T::default();
        t.post(notice("Couldn't save", ToastKind::Error));
        wait(&mut t, 7);
        t.post(notice("Synced", ToastKind::Success));
        wait(&mut t, 4);
        assert_eq!(words(&t), ["Couldn't save"], "an error does come back");
    }

    #[test]
    fn the_same_thing_is_one_toast() {
        fn synced(ids: &[&str]) -> Toast<&'static str, &'static str> {
            let about = Some(About::synced(ids.iter().map(|i| i.to_string()).collect()));
            Toast { about, ..notice("S1E1: Marked watched", ToastKind::Success) }
        }
        let mut t = T::default();
        let first = t.post(synced(&["a"])).number;
        assert_eq!(words(&t), ["S1E1: Marked watched"]);
        wait(&mut t, 3);
        assert_eq!(t.post(synced(&["b"])).number, first, "its words change in place");
        t.post(synced(&["c", "d"]));
        assert_eq!(words(&t), ["Synced 4 watched items to your trackers"]);
        wait(&mut t, 3);
        assert_eq!(words(&t).len(), 1, "and it has its whole time again");

        t.post(notice("Saved", ToastKind::Success));
        t.post(synced(&["e"]));
        assert_eq!(words(&t), ["Synced 5 watched items to your trackers", "Saved"], "it comes to the front");

        t.post(notice("Saved", ToastKind::Success));
        t.post(notice("Saved", ToastKind::Error));
        assert_eq!(words(&t), ["Saved", "Saved", "Synced 5 watched items to your trackers"], "an error is something else");
    }

    #[test]
    fn what_no_longer_holds_does_not_come_back() {
        let connection = |toast| Toast { about: Some(About::latest("connection")), ..toast };
        let mut t = T::default();
        t.post(connection(Toast { kind: ToastKind::Error, ..button("Can't reach the server", "again", None) }));
        t.post(connection(notice("Back online", ToastKind::Success)));
        assert_eq!(words(&t), ["Back online"]);
    }

    #[test]
    fn a_switch_turns_off_only_its_own_group() {
        let about = |group| Toast { group, ..notice("Saved", ToastKind::Success) };
        let on = |group| group != MessageGroup::Lists;
        assert!(!about(Some(MessageGroup::Lists)).wanted(on));
        assert!(about(Some(MessageGroup::Sync)).wanted(on));
        assert!(about(None).wanted(on));
        // Whatever the switch says.
        assert!(Toast { group: Some(MessageGroup::Lists), ..notice("Couldn't save", ToastKind::Error) }.wanted(on));
        assert!(Toast { group: Some(MessageGroup::Lists), ..button("Saved", "undo", None) }.wanted(on));
    }

    #[test]
    fn a_newer_offer_for_the_same_thing_makes_the_last_one_final() {
        let mut t = T::default();
        let reset = |commit| Toast { about: Some(About::latest("settings")), ..button("Reset", "back", Some(commit)) };
        let first = t.post(reset("one")).number;
        let posted = t.post(reset("two"));
        assert_eq!(posted.ended, Some("one"));
        assert_ne!(posted.number, first);
        assert_eq!(t.press(first), None, "a click meant for the one before");
        assert_eq!(words(&t).len(), 1);
    }

    #[test]
    fn deletes_with_the_same_words_stay_apart() {
        let mut t = T::default();
        deleted(&mut t);
        assert_eq!(t.post(button("Deleted", "restore", Some("other"))).ended, None);
        assert_eq!(words(&t).len(), 2);
    }

    proptest! {
        /// Whatever happens in whatever order, each offer is undone or carried
        /// out, never both, and none is left once the app has quit. Offers are
        /// always in front.
        #[test]
        fn every_offer_ends_exactly_once(steps in prop::collection::vec((0..8u8, 0..6u64), 0..60)) {
            let mut t: Toasts<usize, usize> = Toasts::default();
            let (mut offers, mut ends) = (0, Vec::new());
            for (step, back) in steps {
                let number = t.number.saturating_sub(back);
                match step {
                    0 | 1 => {
                        let button = Some(Button { label: "Undo".into(), action: offers, commit: Some(offers) });
                        offers += 1;
                        let about = (back > 2).then(|| About::latest("settings"));
                        ends.extend(t.post(Toast { message: String::new(), told: None, kind: ToastKind::Success, button, undo: Some(6 * SECOND), group: None, about }).ended);
                    }
                    2 | 3 => {
                        let kind = if step == 2 { ToastKind::Info } else { ToastKind::Error };
                        ends.extend(t.post(Toast { message: back.to_string(), told: None, kind, button: None, undo: None, group: None, about: None }).ended);
                    }
                    4 => ends.extend(t.press(number)),
                    5 => ends.extend(t.end(number)),
                    _ => ends.extend(t.pass(SECOND * back as u32, step == 6 && back == 1, back == 2)),
                }
                prop_assert!(t.up.iter().skip(t.offers()).all(|up| !up.is_offer()));
            }
            ends.extend(t.quit());
            ends.sort_unstable();
            prop_assert_eq!(ends, (0..offers).collect::<Vec<_>>());
        }
    }
}
