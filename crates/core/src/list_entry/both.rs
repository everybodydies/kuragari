//! One editor for an anime on several services. The form is AniList's, which has
//! more of everything. This is what of a change made there goes to Simkl and
//! MyAnimeList too, and how the editor says so.

use trackers::simkl::NOTE_LENGTH;

use super::*;
use crate::tracking::{Service, Services};

/// The entry of another service beside the one in the form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Beside {
    pub service: Service,
    /// What that service has, or will have once a change that waits is there.
    pub there: Form,
    /// Its episodes; 0: not known.
    pub total: u32,
    /// How many of them can be marked, if that is known.
    pub out: Option<u32>,
    /// The day it counts as finished when it goes to Completed and AniList
    /// has none, "" if it can't be told.
    pub finish_day: String,
    /// Episodes of the AniList entry.
    pub anilist: Option<u32>,
    /// All of the form goes there, not only what is changed in it.
    pub same: bool,
}

impl Default for Beside {
    fn default() -> Self {
        Beside { service: Service::Simkl, there: form_of(None), total: 0, out: None, finish_day: String::new(), anilist: None, same: false }
    }
}

/// A part of a change that Simkl can't take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOut {
    /// It has the anime in pieces of another length, so an episode number
    /// there is another episode.
    Episodes,
    Note,
}

impl Beside {
    /// Whether both count the same episodes. Without one of the counts they
    /// pass for it: AniList doesn't know the end of a show that goes on.
    pub fn counts_alike(&self) -> bool {
        self.service != Service::Simkl || self.total == 0 || self.anilist.is_none_or(|n| n == 0 || n == self.total)
    }

    /// Whether taking the AniList entry off takes this one off too: not when
    /// it stands for other parts as well, whose history would go with it.
    pub fn goes_along(&self) -> bool {
        self.there.status >= 0 && self.counts_alike()
    }

    /// What a form starts from for an anime that is only there.
    pub fn as_start(&self) -> Form {
        let there = self.there.clone();
        let blank = form_of(None);
        if self.service != Service::Simkl {
            return there;
        }
        let progress = if self.counts_alike() { there.progress } else { blank.progress.clone() };
        Form { status: there.status, score: there.score, progress, finished: there.finished, ..blank }
    }

    /// Whether the service says something else than `anilist`, as far as it can.
    pub fn differs(&self, anilist: &Form) -> bool {
        let same = Beside { same: true, ..self.clone() };
        // Nothing was changed, so all that comes out is the difference.
        same.change(anilist, anilist).0.is_some()
    }

    /// The form the service should have after `was` became `now` on AniList.
    /// `None`: nothing changes there.
    pub fn change(&self, was: &Form, now: &Form) -> (Option<Form>, Vec<LeftOut>) {
        if self.service == Service::Simkl { self.change_simkl(was, now) } else { (self.change_alike(was, now), Vec::new()) }
    }

    /// For MyAnimeList, which has all that AniList has, the score in whole
    /// tens.
    fn change_alike(&self, was: &Form, now: &Form) -> Option<Form> {
        let there = &self.there;
        // Made the same, all but the notes: those may be meant for there.
        let from = if self.same { Form { status: -2, score: -1, notes: was.notes.clone(), ..Form::default() } } else { was.clone() };
        let to = keep_typed(&from, now.clone(), there);
        if to.status < 0 {
            // On no list there, and nothing puts it on one.
            return None;
        }
        let score = if tens(to.score) == tens(there.score) { there.score } else { to.score };
        let to = Form { score, ..to }.at_most(self.out);
        let count = |f: &Form| (parse_count(&f.progress), parse_count(&f.repeat));
        let same = count(&to) == count(there) && Form { progress: there.progress.clone(), repeat: there.repeat.clone(), ..to.clone() } == *there;
        (!same).then_some(to)
    }

    fn change_simkl(&self, was: &Form, now: &Form) -> (Option<Form>, Vec<LeftOut>) {
        let there = &self.there;
        let listed = there.status >= 0;
        let mut to = there.clone();
        let mut left = Vec::new();
        let alike = self.counts_alike();
        let sends = |changed: bool| changed || self.same;
        // Watching it again is no list there, and the episodes of a rewatch
        // aren't those that were watched first.
        let again = now.status == REWATCHING || was.status == REWATCHING;

        if sends(now.status != was.status) && now.status != REWATCHING {
            if now.status == COMPLETED && !alike && there.status != COMPLETED {
                // One part is over, not all that Simkl's entry has.
                left.push(LeftOut::Episodes);
            } else {
                to.status = now.status;
            }
        }
        if to.status < 0 {
            // On no list there, and nothing puts it on one.
            return (None, left);
        }
        if sends(now.score != was.score) {
            if tens(now.score) != tens(there.score) {
                to.score = now.score;
            }
        }
        let count = |f: &Form| parse_count(&f.progress);
        if sends(count(now) != count(was)) && !again && let Some(n) = count(now) {
            if alike {
                let n = self.out.map_or(n, |out| n.min(out));
                to.progress = n.to_string();
            } else if count(now) != count(was) && !left.contains(&LeftOut::Episodes) {
                left.push(LeftOut::Episodes);
            }
        }
        // It dates only what is finished, by the day, and always.
        let day = Some(&now.finished).filter(|d| d.trim().len() == 10);
        let ends = to.status == COMPLETED && there.status != COMPLETED;
        if to.status == COMPLETED && !again && (ends || sends(now.finished != was.finished)) {
            match day {
                Some(day) => to.finished.clone_from(day),
                None if ends => to.finished.clone_from(&self.finish_day),
                None => {}
            }
        }
        if now.notes != was.notes {
            if now.notes.trim().chars().count() > NOTE_LENGTH {
                left.push(LeftOut::Note);
            } else {
                to.notes = now.notes.clone();
            }
        }
        // A day alone is no reason to change what is completed there.
        let changed = if self.same && now == was { Form { finished: there.finished.clone(), ..to.clone() } != *there } else { to != *there };
        ((changed || !listed).then_some(to), left)
    }
}

/// 1 to 10 for 1 to 100, 0 for no score.
fn tens(score: i32) -> u8 {
    u8::try_from(score).map_or(0, crate::tracking::tens)
}

/// "Watching · 3 of 12 · scored 7", or "on no list".
pub fn standing(f: &Form, total: u32) -> String {
    let name = match f.status {
        WATCHING => "Watching",
        PLANNING => "Planning",
        COMPLETED => "Completed",
        REWATCHING => "Rewatching",
        PAUSED => "Paused",
        DROPPED => "Dropped",
        _ => return "on no list".into(),
    };
    let counts = !matches!(f.status, PLANNING | COMPLETED);
    let episodes = parse_count(&f.progress).filter(|n| counts && *n > 0).map(|n| if total > 0 { format!("{n} of {total}") } else { format!("{n} watched") });
    let score = u8::try_from(f.score).ok().filter(|s| *s > 0).map(|s| format!("scored {}", crate::tracking::to_ten(s)));
    [Some(name.to_owned()), episodes, score].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// What the editor says about the other service under the form. `down`: it
/// isn't answering, so a change waits.
pub fn line(beside: &Beside, was: &Form, now: &Form, down: bool) -> String {
    let (to, left) = beside.change(was, now);
    let there = standing(&beside.there, beside.total);
    let name = beside.service.name();
    let mut text = match &to {
        Some(to) => {
            let after = standing(to, beside.total);
            let when = if down { format!("When {name} answers again, it changes") } else { format!("When you save, {name} changes") };
            if beside.there.status < 0 {
                let puts = if down { format!("When {name} answers again, it puts this") } else { format!("When you save, {name} puts this") };
                format!("{puts} on {after}.")
            } else if after == there {
                format!("{when} too.")
            } else {
                format!("{when} from {there} to {after}.")
            }
        }
        None if beside.there.status < 0 => format!("{name} doesn't have it on a list."),
        None if beside.differs(was) || !left.is_empty() => format!("{name} has it as {there}."),
        None if down => format!("{name} isn't answering. What you change goes there when it's back."),
        None => String::new(),
    };
    for part in left {
        text.push_str(match part {
            LeftOut::Episodes => " It has this anime in other parts, so the episodes there stay as they are.",
            LeftOut::Note => " The note is too long for Simkl, so only AniList gets it.",
        });
    }
    text.trim_start().to_owned()
}

/// The entries of all the other services in one editor, and whether each isn't
/// answering.
pub struct Besides<'a>(pub Vec<(&'a Beside, bool)>);

impl Besides<'_> {
    fn those(&self, are: impl Fn(&Beside) -> bool) -> Services {
        Services::of(|s| self.0.iter().any(|(b, _)| b.service == s && are(b)))
    }

    pub fn services(&self) -> Services {
        self.those(|_| true)
    }

    /// What saving `now` changes on them, a line for each. `alone`: why others
    /// are left out.
    pub fn lines(&self, was: &Form, now: &Form, alone: &[String]) -> String {
        let lines = self.0.iter().map(|(b, down)| line(b, was, now, *down));
        lines.chain(alone.iter().cloned()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
    }

    /// Those that say something else than the form's entry, and can be made
    /// the same.
    pub fn differing(&self, was: &Form) -> Services {
        self.those(|b| was.status >= 0 && b.differs(was))
    }

    /// Those that have it on a list.
    pub fn listed(&self) -> Services {
        self.those(|b| b.there.status >= 0)
    }

    /// Those that taking it off takes it off too.
    pub fn goes_along(&self) -> Services {
        self.those(Beside::goes_along)
    }

    /// They get all of the form, not only what is changed in it.
    pub fn is_same(&self) -> bool {
        self.0.iter().any(|(b, _)| b.same)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(status: i32, progress: u32, score: i32) -> Form {
        Form { status, progress: progress.to_string(), score, repeat: "0".into(), ..Default::default() }
    }

    fn beside(there: Form) -> Beside {
        Beside { there, total: 12, out: Some(12), finish_day: "2026-12-01".into(), anilist: Some(12), ..Beside::default() }
    }

    #[test]
    fn only_what_was_changed_goes_there() {
        let b = beside(form(WATCHING, 3, 70));
        let was = form(PLANNING, 0, 80);
        assert_eq!(b.change(&was, &was), (None, vec![]), "what differed before stays");
        let scored = Form { score: 90, ..was.clone() };
        assert_eq!(b.change(&was, &scored).0, Some(form(WATCHING, 3, 90)));
        let paused = Form { status: PAUSED, ..was.clone() };
        assert_eq!(b.change(&was, &paused).0, Some(form(PAUSED, 3, 70)));
    }

    #[test]
    fn planning_goes_to_both() {
        let b = beside(form(-1, 0, 0));
        assert_eq!(b.change(&form(-1, 0, 0), &form(PLANNING, 0, 0)).0, Some(form(PLANNING, 0, 0)));
        let was = form(WATCHING, 2, 0);
        assert_eq!(b.change(&was, &Form { score: 80, ..was.clone() }).0, None, "a score doesn't put it on a list");
        let all = Beside { same: true, ..b };
        assert_eq!(all.change(&was, &was).0, Some(form(WATCHING, 2, 0)));
    }

    #[test]
    fn made_the_same_it_takes_all_but_the_notes() {
        let there = Form { notes: "mine".into(), ..form(WATCHING, 3, 70) };
        let b = Beside { same: true, ..beside(there) };
        let was = Form { notes: "other".into(), ..form(DROPPED, 5, 65) };
        assert_eq!(b.change(&was, &was).0, Some(Form { notes: "mine".into(), ..form(DROPPED, 5, 70) }));
        let equal = beside(form(DROPPED, 5, 70));
        assert!(!equal.differs(&form(DROPPED, 5, 65)), "Simkl rounds to whole scores");
    }

    #[test]
    fn parts_of_another_length_keep_their_episodes() {
        let b = Beside { total: 24, out: Some(24), ..beside(form(WATCHING, 14, 0)) };
        let was = form(WATCHING, 11, 0);
        let done = form(COMPLETED, 12, 80);
        assert_eq!(b.change(&was, &done), (Some(form(WATCHING, 14, 80)), vec![LeftOut::Episodes]));
        assert_eq!(b.change(&was, &form(DROPPED, 11, 0)), (Some(form(DROPPED, 14, 0)), vec![]));
    }

    #[test]
    fn a_rewatch_leaves_what_was_watched() {
        let b = beside(form(COMPLETED, 12, 80));
        let done = form(COMPLETED, 12, 80);
        let again = form(REWATCHING, 0, 80);
        assert_eq!(b.change(&done, &again).0, None);
        assert_eq!(b.change(&again, &Form { repeat: "1".into(), ..done }).0, None);
    }

    #[test]
    fn no_more_episodes_than_are_out_and_no_long_notes() {
        let b = Beside { out: Some(5), ..beside(form(WATCHING, 3, 0)) };
        let was = form(WATCHING, 3, 0);
        let now = Form { notes: "x".repeat(NOTE_LENGTH + 1), ..form(WATCHING, 6, 0) };
        assert_eq!(b.change(&was, &now), (Some(form(WATCHING, 5, 0)), vec![LeftOut::Note]));
    }

    #[test]
    fn the_line_says_what_happens_there() {
        let b = beside(form(WATCHING, 3, 70));
        let was = form(PLANNING, 0, 0);
        assert_eq!(line(&b, &was, &was, false), "Simkl has it as Watching · 3 of 12 · scored 7.");
        assert_eq!(line(&b, &was, &form(DROPPED, 0, 0), false), "When you save, Simkl changes from Watching · 3 of 12 · scored 7 to Dropped · 3 of 12 · scored 7.");
        assert_eq!(line(&beside(was.clone()), &was, &was, false), "");
        let none = beside(form(-1, 0, 0));
        assert_eq!(line(&none, &was, &was, false), "Simkl doesn't have it on a list.");
        assert_eq!(line(&none, &form(-1, 0, 0), &was, true), "When Simkl answers again, it puts this on Planning.");
    }

    #[test]
    fn what_ends_there_gets_a_day() {
        let b = beside(form(WATCHING, 12, 0));
        let on = |finished: &str| Form { finished: finished.into(), ..form(COMPLETED, 12, 0) };
        let finished = |b: &Beside, was: &Form, now: &Form| b.change(was, now).0.unwrap().finished;
        // Filled in before, so it isn't a change.
        let was = Form { finished: "2026-11-03".into(), ..form(WATCHING, 12, 0) };
        assert_eq!(finished(&b, &was, &on("2026-11-03")), "2026-11-03");
        // AniList has none, or only the month.
        let same = Beside { same: true, ..b };
        assert_eq!(finished(&same, &on(""), &on("")), "2026-12-01");
        assert_eq!(finished(&same, &on("2026-11"), &on("2026-11")), "2026-12-01");
    }

    #[test]
    fn nothing_out_there_yet_leaves_the_rest() {
        let b = Beside { out: Some(0), ..beside(form(PLANNING, 0, 0)) };
        assert_eq!(b.change(&form(PLANNING, 0, 0), &form(WATCHING, 1, 80)).0, Some(form(WATCHING, 0, 80)));
        let unknown = Beside { out: None, ..b };
        assert_eq!(unknown.change(&form(PLANNING, 0, 0), &form(WATCHING, 1, 80)).0, Some(form(WATCHING, 1, 80)));
    }

    #[test]
    fn other_parts_stay_when_one_is_taken_off() {
        let b = beside(form(WATCHING, 3, 0));
        assert!(b.goes_along());
        assert!(!Beside { total: 24, ..b.clone() }.goes_along());
        assert!(!Beside { there: form(-1, 0, 0), ..b }.goes_along());
    }

    #[test]
    fn myanimelist_takes_all_but_the_exact_score() {
        let mal = |there| Beside { service: Service::MyAnimeList, ..beside(there) };
        let done = form(COMPLETED, 12, 83);
        let b = mal(form(COMPLETED, 12, 80));
        assert!(!b.differs(&done), "it has whole scores");
        // Unlike Simkl it counts a rewatch, and the first day.
        let again = Form { started: "2026-12-01".into(), ..form(REWATCHING, 0, 83) };
        assert_eq!(b.change(&done, &again), (Some(Form { score: 80, ..again.clone() }), vec![]));
        let twice = Form { repeat: "1".into(), ..done.clone() };
        assert_eq!(b.change(&done, &twice).0.unwrap().repeat, "1");
    }

    #[test]
    fn every_other_service_has_its_line() {
        let mal = Beside { service: Service::MyAnimeList, ..beside(form(WATCHING, 3, 70)) };
        let simkl = beside(form(-1, 0, 0));
        let both = Besides(vec![(&mal, false), (&simkl, false)]);
        let was = form(WATCHING, 5, 0);
        assert_eq!(both.lines(&was, &was, &[]), "MyAnimeList has it as Watching · 3 of 12 · scored 7.\nSimkl doesn't have it on a list.");
        assert_eq!((both.listed(), both.goes_along()), (Services::of(|s| s == Service::MyAnimeList), Services::of(|s| s == Service::MyAnimeList)));
        assert_eq!(both.differing(&was), Services { anilist: false, mal: true, simkl: true });
        assert!(!both.differing(&form(-1, 0, 0)).any(), "on no list there is nothing to copy");
        // One that agrees is silent, one without the anime says so.
        let same = Beside { there: was.clone(), ..mal.clone() };
        assert_eq!(Besides(vec![(&same, false)]).lines(&was, &was, &["Simkl has no entry for this.".into()]), "Simkl has no entry for this.");
    }
}
