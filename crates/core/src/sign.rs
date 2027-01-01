//! The one notice that something can't be reached: when it slides out, when
//! only its small sign stays, and what it says. Each app tells it what it
//! hears and draws what it [looks](Sign::look) like.
//!
//! A short dropout goes unnoticed ([`WAIT`]). Then the notice slides out once
//! for each outage, not on every page, and after [`OPEN`] only the sign stays
//! until all are back. Nothing shows over the player: what went away meanwhile
//! is said on leaving it.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use crate::tracking::Service;

/// After a failure the first try comes after 5 seconds, so a short dropout is over by then.
const WAIT: Duration = Duration::from_secs(10);
/// The wait for what is away as the app starts: others are only asked just then.
const WAIT_AT_START: Duration = Duration::from_secs(2);
/// What goes away this soon was away before the app started.
const START: Duration = Duration::from_secs(20);
/// Long enough to read the text.
const OPEN: Duration = Duration::from_secs(6);
/// How long "Trying again…" shows while nobody answers.
const TRIES: Duration = Duration::from_secs(4);
/// How long a page that was refreshed by hand may take to find out who is away.
const ASKED: Duration = Duration::from_secs(20);
/// The page behind the player comes to rest first.
const AFTER_PLAYER: Duration = Duration::from_millis(800);

/// What Kuragari talks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Party {
    Jellyfin,
    Seerr,
    AniList,
    Simkl,
    MyAnimeList,
}

impl Party {
    pub const ALL: [Party; 5] = [Party::Jellyfin, Party::Seerr, Party::AniList, Party::Simkl, Party::MyAnimeList];

    pub fn name(self) -> &'static str {
        match self {
            Party::Jellyfin => "Jellyfin",
            Party::Seerr => "Seerr",
            Party::Simkl => Service::Simkl.name(),
            Party::AniList => Service::AniList.name(),
            Party::MyAnimeList => Service::MyAnimeList.name(),
        }
    }
}

impl From<Service> for Party {
    fn from(service: Service) -> Party {
        match service {
            Service::Simkl => Party::Simkl,
            Service::AniList => Party::AniList,
            Service::MyAnimeList => Party::MyAnimeList,
        }
    }
}

/// What the notice is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Cause {
    /// The device has no connection, which says it all.
    Device,
    Party(Party),
}

#[derive(Debug)]
pub struct Sign {
    started: Instant,
    /// Since when each can't be reached.
    away: BTreeMap<Cause, Instant>,
    /// Those the notice was out for.
    told: BTreeSet<Cause>,
    open_until: Option<Instant>,
    tries_until: Option<Instant>,
    /// Until then the user waits for an answer, not for [`WAIT`].
    asked_until: Option<Instant>,
    playing: bool,
    /// Nothing slides out before this.
    rests_until: Option<Instant>,
}

/// How the notice looks now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Look {
    /// Nothing shows if this is empty and `offline` isn't set.
    pub away: Vec<Party>,
    /// The device has no connection.
    pub offline: bool,
    /// With its text, and not only the sign.
    pub open: bool,
    /// The user asked to try again just now.
    pub tries: bool,
    /// When to look again, if nothing is heard until then.
    pub next: Option<Duration>,
}

impl Look {
    pub fn shows(&self) -> bool {
        self.offline || !self.away.is_empty()
    }
}

impl Sign {
    pub fn new(now: Instant) -> Self {
        Sign { started: now, away: BTreeMap::new(), told: BTreeSet::new(), open_until: None, tries_until: None, asked_until: None, playing: false, rests_until: None }
    }

    /// How it stands: those that can't be reached, and whether the device has
    /// no connection at all.
    pub fn heard(&mut self, now: Instant, away: &[Party], offline: bool) {
        // Without a connection nothing is known of them. Once it is there they
        // are asked at once, and have their time to answer.
        let causes: BTreeSet<Cause> = match offline {
            true => [Cause::Device].into(),
            false => away.iter().copied().map(Cause::Party).collect(),
        };
        self.away.retain(|c, _| causes.contains(c));
        self.told.retain(|c| causes.contains(c));
        for cause in causes {
            self.away.entry(cause).or_insert(now);
        }
        if self.away.is_empty() {
            (self.open_until, self.tries_until) = (None, None);
        }
    }

    /// The player is open, or was left.
    pub fn plays(&mut self, now: Instant, playing: bool) {
        if self.playing != playing {
            self.playing = playing;
            self.rests_until = (!playing).then(|| now + AFTER_PLAYER);
        }
    }

    /// A page that the user refreshed got no answer: that is said now, or as
    /// soon as it is known who is away.
    pub fn asked(&mut self, now: Instant) {
        self.asked_until = Some(now + ASKED);
    }

    /// The user asked to try again. The app asks them all.
    pub fn tries(&mut self, now: Instant) {
        if !self.told.is_empty() {
            self.tries_until = Some(now + TRIES);
            self.open_until = Some(now + TRIES + OPEN);
        }
    }

    fn is_due(&self, since: Instant) -> Instant {
        since + if since < self.started + START { WAIT_AT_START } else { WAIT }
    }

    pub fn look(&mut self, now: Instant) -> Look {
        for until in [&mut self.open_until, &mut self.tries_until, &mut self.asked_until, &mut self.rests_until] {
            until.take_if(|u| *u <= now);
        }
        let due = self.away.iter().filter(|(c, _)| !self.told.contains(c)).map(|(_, since)| self.is_due(*since)).min();
        let asked = self.asked_until.is_some() && !self.away.is_empty();
        let slides_out = !self.playing && self.rests_until.is_none() && (asked || due.is_some_and(|due| due <= now));
        if slides_out {
            self.asked_until = None;
            // With those that only just went, so that it doesn't come twice.
            self.told = self.away.keys().copied().collect();
            self.open_until = Some(now + OPEN);
        }
        if self.playing {
            return Look::default();
        }
        let waits = due.filter(|_| !slides_out).map(|due| due.max(self.rests_until.unwrap_or(due)));
        let next = [waits, self.open_until, self.tries_until].into_iter().flatten().min();
        let parties = self.told.iter().filter_map(|c| match c {
            Cause::Device => None,
            Cause::Party(p) => Some(*p),
        });
        Look {
            away: parties.collect(),
            offline: self.told.contains(&Cause::Device),
            open: self.open_until.is_some(),
            tries: self.tries_until.is_some(),
            next: next.map(|at| at - now),
        }
    }
}

/// "Seerr and AniList". More than three would be a list to read.
pub fn names(who: &[Party]) -> String {
    match who {
        [] => String::new(),
        [one] => one.name().into(),
        [one, two] => format!("{} and {}", one.name(), two.name()),
        [one, two, three] => format!("{}, {} and {}", one.name(), two.name(), three.name()),
        [one, rest @ ..] => format!("{} and {} others", one.name(), rest.len()),
    }
}

/// The notice's two lines. `device` is "this iPhone", and `downloads` whether
/// there are any to play.
pub fn words(look: &Look, device: &str, downloads: bool) -> (String, String) {
    let title = match look.offline {
        true => format!("{} is offline", crate::errors::capitalize(device)),
        false => format!("{} can't be reached", names(&look.away)),
    };
    let jellyfin = look.offline || look.away.contains(&Party::Jellyfin);
    let text = if look.tries {
        "Trying again…".into()
    } else if jellyfin && downloads {
        let back = match look.away.len() {
            0 => "you're back online",
            1 => "it's back",
            _ => "Jellyfin is back",
        };
        format!("Downloads still play. What you watch syncs when {back}.")
    } else if jellyfin {
        "What was loaded before still shows.".into()
    } else {
        format!("{} titles are missing for now.", if look.away.len() == 1 { "Its" } else { "Their" })
    };
    (title, text)
}

/// The grey line on a page that shows titles of several, and lacks those of
/// `who`.
pub fn missing(who: &[Party]) -> String {
    match who {
        [] => String::new(),
        [one] => format!("{}'s titles are missing.", one.name()),
        _ => format!("Titles from {} are missing.", names(who)),
    }
}

/// [`missing`] with what else went wrong: `why` is for those that did answer,
/// only not with titles.
pub fn missing_because(who: &[Party], why: &str) -> String {
    [missing(who).as_str(), why].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use Party::*;

    /// A sign of an app that has been open for a while, with seconds from then on.
    struct At(Sign, Instant);

    impl At {
        fn new() -> Self {
            let start = Instant::now();
            At(Sign::new(start), start + Duration::from_secs(60))
        }

        fn at(&self, secs: f64) -> Instant {
            self.1 + Duration::from_secs_f64(secs)
        }

        fn heard(&mut self, secs: f64, away: &[Party]) {
            let now = self.at(secs);
            self.0.heard(now, away, false);
        }

        fn look(&mut self, secs: f64) -> Look {
            let now = self.at(secs);
            self.0.look(now)
        }

        /// What shows: nothing, the sign, or the text.
        fn shows(&mut self, secs: f64) -> &'static str {
            match self.look(secs) {
                l if !l.shows() => "",
                l if l.open => "text",
                _ => "sign",
            }
        }
    }

    #[test]
    fn slides_out_once_and_leaves_the_sign() {
        let mut s = At::new();
        assert_eq!(s.look(0.), Look::default());
        s.heard(0., &[Jellyfin]);
        let waits = s.look(1.);
        assert!(!waits.shows());
        assert_eq!(waits.next, Some(Duration::from_secs(9)));
        let out = s.look(10.);
        assert_eq!((out.away, out.open, out.next), (vec![Jellyfin], true, Some(OPEN)));
        // Said again by every page that fails.
        s.heard(12., &[Jellyfin]);
        assert_eq!(s.shows(15.9), "text");
        let sign = s.look(16.);
        assert_eq!((sign.shows(), sign.open, sign.next), (true, false, None));
        assert_eq!(s.shows(4000.), "sign");
        s.heard(4001., &[]);
        assert_eq!(s.look(4001.), Look::default());
    }

    #[test]
    fn a_short_dropout_goes_unnoticed() {
        let mut s = At::new();
        s.heard(0., &[Jellyfin]);
        s.heard(9., &[]);
        s.heard(11., &[Jellyfin]);
        assert_eq!(s.shows(20.), "");
        assert_eq!(s.shows(21.), "text");
    }

    #[test]
    fn a_second_one_slides_it_out_again() {
        let mut s = At::new();
        s.heard(0., &[Jellyfin]);
        s.look(10.);
        assert_eq!(s.shows(20.), "sign");
        s.heard(20., &[Jellyfin, AniList]);
        // It isn't in the text before its time either.
        assert_eq!(s.look(25.).away, [Jellyfin]);
        let out = s.look(30.);
        assert_eq!((out.away, out.open), (vec![Jellyfin, AniList], true));
        // One is back: the sign stays for the other and says nothing new.
        s.heard(40., &[AniList]);
        let sign = s.look(40.);
        assert_eq!((sign.away, sign.open), (vec![AniList], false));
    }

    #[test]
    fn those_that_go_one_after_the_other_are_told_together() {
        let mut s = At::new();
        s.heard(0., &[Jellyfin]);
        s.heard(3., &[Jellyfin, Seerr]);
        assert_eq!(s.look(10.).away, [Jellyfin, Seerr]);
        assert_eq!(s.shows(16.), "sign");
        assert_eq!(s.look(16.).next, None);
    }

    #[test]
    fn away_from_the_start_is_said_soon() {
        let start = Instant::now();
        let mut sign = Sign::new(start);
        let at = |s| start + Duration::from_secs(s);
        sign.heard(at(5), &[Seerr], false);
        assert!(!sign.look(at(6)).shows());
        assert!(sign.look(at(7)).open);
    }

    #[test]
    fn nothing_shows_over_the_player() {
        let mut s = At::new();
        s.0.plays(s.at(0.), true);
        s.heard(1., &[Jellyfin]);
        assert_eq!(s.look(30.), Look::default());
        // Said once the page is at rest, and only then.
        s.0.plays(s.at(40.), false);
        let rests = s.look(40.);
        assert_eq!((rests.shows(), rests.next), (false, Some(AFTER_PLAYER)));
        assert_eq!(s.shows(41.), "text");
        assert_eq!(s.shows(47.), "sign");
        // It was told before the next episode, so the sign is there at once.
        s.0.plays(s.at(50.), true);
        assert_eq!(s.shows(51.), "");
        s.0.plays(s.at(60.), false);
        assert_eq!(s.shows(60.), "sign");
        assert_eq!(s.shows(70.), "sign");
    }

    #[test]
    fn a_device_without_a_connection_stands_for_all() {
        let mut s = At::new();
        s.heard(0., &[Seerr]);
        let now = s.at(2.);
        s.0.heard(now, &[Jellyfin, Seerr], true);
        let out = s.look(12.);
        assert_eq!((out.offline, out.away.len(), out.open), (true, 0, true));
        // Back online, they get their time to answer before it says more.
        s.heard(20., &[Jellyfin, Seerr]);
        assert_eq!(s.shows(20.), "");
        s.heard(22., &[Seerr]);
        assert_eq!(s.look(30.).away, [Seerr]);
    }

    #[test]
    fn trying_again_shows_the_text() {
        let mut s = At::new();
        // Nothing to try for.
        s.0.tries(s.at(0.));
        assert_eq!(s.look(0.), Look::default());
        s.heard(0., &[Jellyfin]);
        s.look(10.);
        s.0.tries(s.at(20.));
        let tries = s.look(20.);
        assert_eq!((tries.open, tries.tries, tries.next), (true, true, Some(TRIES)));
        let still = s.look(24.);
        assert_eq!((still.open, still.tries), (true, false));
        assert_eq!(s.shows(30.), "sign");
        s.0.tries(s.at(40.));
        s.heard(41., &[]);
        s.heard(42., &[Jellyfin]);
        assert!(!s.look(52.).tries, "that was over");
    }

    #[test]
    fn a_page_refreshed_by_hand_is_answered() {
        let mut s = At::new();
        s.heard(0., &[Jellyfin]);
        // Before the wait is over, and again while only the sign shows.
        for now in [3., 60.] {
            s.0.asked(s.at(now));
            assert_eq!(s.shows(now), "text");
            assert_eq!(s.shows(now + 7.), "sign");
        }
        // The check that finds it away is still on its way.
        s.heard(100., &[]);
        s.0.asked(s.at(110.));
        assert_eq!(s.shows(110.), "");
        s.heard(114., &[Seerr]);
        assert_eq!(s.shows(114.), "text");
        // All was well: a dropout much later has its wait.
        s.heard(120., &[]);
        s.0.asked(s.at(130.));
        s.look(130.);
        s.heard(160., &[Seerr]);
        assert_eq!(s.shows(161.), "");
    }

    #[test]
    fn says_who_and_what_is_left() {
        let says = |away: &[Party], downloads| words(&Look { away: away.to_vec(), ..Look::default() }, "this iPhone", downloads);
        let two = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(says(&[Jellyfin], true), two("Jellyfin can't be reached", "Downloads still play. What you watch syncs when it's back."));
        assert_eq!(says(&[Jellyfin], false).1, "What was loaded before still shows.");
        assert_eq!(says(&[Jellyfin, Seerr], true), two("Jellyfin and Seerr can't be reached", "Downloads still play. What you watch syncs when Jellyfin is back."));
        assert_eq!(says(&[Seerr], true), two("Seerr can't be reached", "Its titles are missing for now."));
        assert_eq!(says(&[Seerr, AniList, Simkl], true), two("Seerr, AniList and Simkl can't be reached", "Their titles are missing for now."));
        assert_eq!(says(&Party::ALL, true).0, "Jellyfin and 4 others can't be reached");
        let offline = Look { offline: true, ..Look::default() };
        assert_eq!(words(&offline, "this computer", true), two("This computer is offline", "Downloads still play. What you watch syncs when you're back online."));
        assert_eq!(words(&Look { tries: true, ..offline }, "this iPhone", true), two("This iPhone is offline", "Trying again…"));
    }

    #[test]
    fn names_whose_titles_are_missing() {
        assert_eq!(missing(&[]), "");
        assert_eq!(missing(&[AniList]), "AniList's titles are missing.");
        assert_eq!(missing(&[Seerr, AniList]), "Titles from Seerr and AniList are missing.");
        assert_eq!(missing_because(&[AniList], "AniList is busy."), "AniList's titles are missing. AniList is busy.");
        assert_eq!(missing_because(&[], "AniList is busy."), "AniList is busy.");
    }
}
