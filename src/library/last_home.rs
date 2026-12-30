//! Home as it was last loaded, kept between starts: it shows at once, and
//! what the server says since is put in place.

use kuragari_core::dates::{self, DateTime};
use kuragari_core::home::OnHome;

use super::*;

/// Followed by the server and the user it is of.
const KEY: &str = "home.last.";
/// Older ones say little about what there is now.
const GOOD_FOR: Duration = Duration::from_secs(14 * 24 * 60 * 60);

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct LastHome {
    heroes: Vec<HeroData>,
    rows: Vec<RowData>,
    /// What they were made of. Older versions of the app didn't keep it.
    #[serde(default)]
    sent: OnHome,
}

fn key(session: &jellyfin::Session) -> String {
    format!("{KEY}{}:{}", session.server_id, session.user_id)
}

/// Keeps `heroes` and `rows` for the next start.
pub(super) fn save(app: &AppRef, heroes: &[HeroData], rows: &[RowData], sent: &OnHome) {
    let Some(session) = app.jf().and_then(|c| c.session()) else { return };
    let home = LastHome { heroes: heroes.to_vec(), rows: rows.to_vec(), sent: sent.clone() };
    match serde_json::to_vec(&home) {
        Ok(bytes) => log_failure("saving Home", app.store.cache_put(&key(&session), &bytes)),
        Err(e) => log::warn!("saving Home: {e}"),
    }
}

/// The account left: nothing of what it watched stays.
pub(super) fn forget(app: &AppRef) {
    SENT.take();
    log_failure("forgetting Home", app.store.cache_clear(KEY).map(drop));
}

fn read(app: &AppRef) -> Option<(LastHome, Duration)> {
    let session = app.jf()?.session()?;
    let kept = app.store.cache_get_with_age(&key(&session)).inspect_err(|e| log::warn!("the last Home: {e}"));
    let (bytes, age) = kept.ok()??;
    // One from another version of the app may look different.
    let home: LastHome = serde_json::from_slice(&bytes).inspect_err(|e| log::info!("the last Home: {e}")).ok()?;
    (age < GOOD_FOR && home != LastHome::default()).then_some((home, age))
}

/// Shows the last Home in place of the placeholders. It is to be loaded
/// right after.
pub(super) fn show(app: &AppRef, w: &AppWindow) {
    let Some((home, age)) = read(app) else { return };
    let st = w.global::<AppState>();
    HOME_LOADED_AT.with(|t| *t.borrow_mut() = when(dates::now(), age));
    SENT.set(home.sent);
    st.set_home_enter(true);
    st.set_home_loading(false);
    st.set_home_rows(model(home.rows.iter().map(home_row).collect()));
    let cards: Vec<CardData> = home.rows.into_iter().flat_map(|(.., cards)| cards).collect();
    load_card_images(app, &cards, home_models);
    set_heroes(app, w, home.heroes);
    // The app was just opened: what can't play now shouldn't stay for long.
    late::asked(About::Home);
    show_unsent(app, w);
    crate::prefs::arrange_home(w);
}

/// "at 21:04", or "on 3 May at 21:04" on another day.
fn when(now: DateTime, age: Duration) -> String {
    let at = now.saturating_sub(age);
    at.strftime(if at.date() == now.date() { "at %H:%M" } else { "on %-d %B at %H:%M" }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_saved_comes_back() {
        let card = CardData { id: "e1".into(), kind: "episode", title: "Pilot".into(), progress: 0.25, ..Default::default() };
        let home = LastHome { heroes: Vec::new(), rows: vec![(home_rows::CONTINUE.into(), "Continue Watching".into(), true, vec![card])], sent: OnHome::default() };
        let bytes = serde_json::to_vec(&home).unwrap();
        assert_eq!(serde_json::from_slice::<LastHome>(&bytes).unwrap(), home);
        // What this version doesn't know opens like anything else.
        let odd = String::from_utf8(bytes).unwrap().replace("\"episode\"", "\"hologram\"");
        assert_eq!(serde_json::from_str::<LastHome>(&odd).unwrap().rows[0].3[0].kind, "other");
    }

    #[test]
    fn it_says_when_it_was_loaded() {
        let now = dates::date(2026, 5, 4).unwrap().at(9, 30, 0, 0);
        assert_eq!(when(now, Duration::from_secs(20 * 60)), "at 09:10");
        assert_eq!(when(now, Duration::from_secs(12 * 3600)), "on 3 May at 21:30");
    }
}
