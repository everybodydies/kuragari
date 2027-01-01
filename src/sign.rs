//! The one notice in the side bar that something can't be reached. What it
//! says and when it slides out is `kuragari_core::sign`'s work; here it hears
//! who is away, and `ui/shell.slint` draws it. All of this is on the UI thread.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use kuragari_core::again::goes_on_itself;
use kuragari_core::sign::{self, Party, Sign};
use slint::{ComponentHandle, Timer, TimerMode};

use crate::{AppState, AppWindow, FindSection, Screen, SearchLacks};

thread_local! {
    static SIGN: RefCell<Sign> = RefCell::new(Sign::new(Instant::now()));
    static TIMER: Timer = Timer::default();
    static HAS_DOWNLOADS: Cell<fn() -> bool> = const { Cell::new(|| false) };
}

/// `has_downloads`: whether there are any to play. `ask` asks all that are
/// away whether they are back.
pub fn init(w: &AppWindow, has_downloads: fn() -> bool, ask: impl Fn() + 'static) {
    HAS_DOWNLOADS.set(has_downloads);
    let st = w.global::<AppState>();
    let weak = w.as_weak();
    st.on_reach_changed(move || {
        if let Some(w) = weak.upgrade() {
            heard(&w);
        }
    });
    let weak = w.as_weak();
    st.on_sign_clicked(move || {
        if let Some(w) = weak.upgrade() {
            change(&w, Sign::tries);
            // Their pages load again when they answer.
            ask();
        }
    });
    st.on_search_lacks(|library, offline, seerr, one, other| search_lacks(&library, offline, &seerr, [one, other]));
    heard(w);
}

/// Who is away now, and whether this computer has no connection at all.
fn away(w: &AppWindow) -> (Vec<Party>, bool) {
    let st = w.global::<AppState>();
    let jellyfin = st.get_offline();
    let who = [
        (Party::Jellyfin, jellyfin),
        (Party::Seerr, st.get_seerr_enabled() && st.get_seerr_away()),
        (Party::AniList, st.get_anilist_away()),
        (Party::Simkl, st.get_simkl_away()),
        (Party::MyAnimeList, st.get_mal_away()),
    ];
    // A Jellyfin at home answers without the internet too.
    (who.into_iter().filter(|(_, away)| *away).map(|(p, _)| p).collect(), jellyfin && st.get_no_internet())
}

fn heard(w: &AppWindow) {
    let (away, offline) = away(w);
    let playing = w.global::<AppState>().get_screen() == Screen::Player;
    change(w, |s, now| {
        s.plays(now, playing);
        s.heard(now, &away, offline);
    });
}

/// A page that the user refreshed got no answer.
pub fn asked(w: &AppWindow) {
    change(w, Sign::asked);
}

fn change(w: &AppWindow, f: impl FnOnce(&mut Sign, Instant)) {
    SIGN.with_borrow_mut(|s| f(s, Instant::now()));
    show(w);
}

fn show(w: &AppWindow) {
    let look = SIGN.with_borrow_mut(|s| s.look(Instant::now()));
    let st = w.global::<AppState>();
    // It stays as it is while the notice fades out.
    if look.shows() {
        let (title, text) = sign::words(&look, "this computer", HAS_DOWNLOADS.get()());
        st.set_sign_title(title.into());
        st.set_sign_text(text.into());
        st.set_sign_tries(look.tries);
    }
    st.set_sign_shows(look.shows());
    st.set_sign_open(look.open);
    TIMER.with(|t| match look.next {
        Some(next) => {
            let w = w.as_weak();
            // A little late rather than early: early, nothing would have changed.
            t.start(TimerMode::SingleShot, next + Duration::from_millis(5), move || {
                if let Some(w) = w.upgrade() {
                    show(&w);
                }
            });
        }
        None => t.stop(),
    });
}

/// The grey line under Search's results: whose titles are missing, why if
/// they can be reached, and whether the user has to ask again. `offline`: the downloads stand in for the library's.
fn search_lacks(library: &str, offline: bool, seerr: &str, finds: [FindSection; 2]) -> SearchLacks {
    let mut who = Vec::new();
    if offline || !library.is_empty() {
        who.push(Party::Jellyfin);
    }
    if !seerr.is_empty() {
        who.push(Party::Seerr);
    }
    who.extend(Party::ALL.into_iter().filter(|p| finds.iter().any(|f| f.silent.split(',').any(|name| name == p.name()))));
    let why = [library, seerr].into_iter().filter(|e| !kuragari_core::away::says_gone(e));
    let why: Vec<&str> = why.chain(finds.iter().map(|f| f.trouble.as_str())).filter(|e| !e.is_empty()).collect();
    SearchLacks { text: sign::missing_because(&who, &why.join(" ")).into(), again: why.iter().any(|e| !goes_on_itself(e)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_says_whose_titles_are_missing() {
        let find = |silent: &str, trouble: &str| FindSection { silent: silent.into(), trouble: trouble.into(), ..Default::default() };
        let none = || [find("", ""), find("", "")];
        let says = |library, offline, seerr, finds| {
            let lacks = search_lacks(library, offline, seerr, finds);
            (lacks.text.to_string(), lacks.again)
        };
        assert_eq!(says("", false, "", none()), ("".into(), false));
        assert_eq!(says("", true, "", none()), ("Jellyfin's titles are missing.".into(), false));
        assert_eq!(
            says("", false, "Couldn't search Seerr: it can't be reached. Kuragari keeps trying.", [find("AniList,Simkl", ""), find("", "")]),
            ("Titles from Seerr, AniList and Simkl are missing.".into(), false)
        );
        assert_eq!(
            says("", false, "", [find("AniList", "AniList is busy right now. Kuragari keeps trying."), find("", "")]),
            ("AniList's titles are missing. AniList is busy right now. Kuragari keeps trying.".into(), false)
        );
        let refused = "Couldn't load more from AniList. AniList answered with an error.";
        assert_eq!(says("", false, "", [find("", refused), find("", "")]), (refused.into(), true), "nobody else asks again");
    }
}
