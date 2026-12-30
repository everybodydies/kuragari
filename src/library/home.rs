//! The Home screen: the hero, its rows and the library list.

use kuragari_core::again::{Passes, note, noting, said};
use kuragari_core::dates;
use kuragari_core::home::{OnHome, Unsent, go_on_with, keep_missing};

use super::*;
use crate::again::{self, Part};

struct HomeData {
    heroes: Vec<HeroData>,
    /// What the banner comes from didn't load: the one showing stays.
    heroes_missing: bool,
    rows: Vec<RowData>,
    /// Every row asked for, by key, as they go from the top.
    order: Vec<String>,
    sent: OnHome,
    /// Rows the server didn't answer for (key and title), and why.
    missing: Vec<(String, String)>,
    why: Option<jellyfin::Error>,
}

/// (key, title, wide, cards)
pub(super) type RowData = (String, String, bool, Vec<CardData>);

const CONTINUE_TITLE: &str = "Continue Watching";
const NEXT_UP_TITLE: &str = "Next Up";
const FAVOURITES_TITLE: &str = "Favourites";

/// How long a card that goes takes to fade out.
const FADE: Duration = Duration::from_millis(160);

/// What Home says when some of its rows didn't load: the strip's title and
/// message.
fn missing_text(missing: &[(String, String)], e: &jellyfin::Error) -> (String, String) {
    let what = match missing {
        [(_, one)] => one.clone(),
        [(_, one), (_, other)] => format!("{one} and {other}"),
        _ => format!("{} rows", missing.len()),
    };
    (format!("Couldn't load {what}"), format!("{}. The rest of Home is up to date.", capitalize(&friendly(e))))
}

/// The strip over rows that may be out of date.
fn say_stale(w: &AppWindow, title: &str, message: &str) {
    let st = w.global::<AppState>();
    st.set_home_stale_title(title.into());
    st.set_home_stale(message.into());
}

fn say_not_refreshed(w: &AppWindow, e: &jellyfin::Error) {
    let at = HOME_LOADED_AT.with(|t| t.borrow().clone());
    let when = if at.is_empty() { "earlier".to_string() } else { at };
    say_stale(w, "Couldn't refresh Home", &format!("{}. Showing what was loaded {when}.", capitalize(&friendly(e))));
}

/// Home shows what is downloaded. `retried`: the user asked the server again.
fn go_offline_home(app: &AppRef, w: &AppWindow, retried: bool) {
    errors::go_offline(w);
    late::answered(About::Home);
    w.global::<AppState>().set_home_stale(SharedString::new());
    crate::downloads::show_offline_home(app, w);
    if retried {
        let server = w.global::<AppState>().get_server_name();
        let server = if server.is_empty() { "your server".to_string() } else { server.to_string() };
        app.toast_latest_with_action(
            errors::CONNECTION,
            format!("Still can't reach {server}"),
            crate::app::ToastKind::Error,
            "Try again",
            |app, w| {
                w.global::<AppState>().set_reconnecting(true);
                load_home(app, w);
            },
        );
    }
}

/// `row` without the cards that are fading out.
fn staying(row: HomeRow) -> HomeRow {
    if !row.cards.iter().any(|c| c.status == "leaving") {
        return row;
    }
    HomeRow { cards: model(row.cards.iter().filter(|c| c.status != "leaving").collect()), ..row }
}

/// Takes out of Next Up what Continue Watching has, when the two come from
/// different loads.
fn make_room(rows: &mut Vec<HomeRow>, sent: &OnHome) {
    // Turned off, Next Up is where they show.
    if !crate::prefs::get().home_rows.shows(home_rows::CONTINUE) {
        return;
    }
    let resume: Vec<Card> = rows.iter().filter(|r| r.key == home_rows::CONTINUE).flat_map(|r| r.cards.iter()).collect();
    let resume: Vec<&str> = resume.iter().map(|c| c.id.as_str()).collect();
    for row in rows.iter_mut().filter(|r| r.key == home_rows::NEXT_UP) {
        row.cards = model(row.cards.iter().filter(|c| sent.next_up_beside(&c.id, &resume)).collect());
    }
    rows.retain(|r| r.cards.row_count() > 0);
}

pub(super) fn home_models(w: &AppWindow) -> Vec<ModelRc<Card>> {
    w.global::<AppState>()
        .get_home_rows()
        .iter()
        .map(|r| r.cards)
        .collect()
}

thread_local! {
    /// When Home last loaded ("at 21:04"), for the strip a failed reload shows.
    pub(super) static HOME_LOADED_AT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    /// What Home's rows and banner were made of.
    pub(super) static SENT: std::cell::RefCell<OnHome> = std::cell::RefCell::default();
    /// The libraries couldn't be loaded: they are asked for again once Home is.
    static LIBRARIES_FAILED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn load_home(app: &AppRef, w: &AppWindow) {
    let Some(client) = app.jf() else { return };
    let by_itself = again::begin(app, Part::Home);
    crate::discover::load(app, w, false);
    let generation = next_gen(&GEN.home);
    crate::favourites::take_home_behind();
    let st = w.global::<AppState>();
    let rows = crate::prefs::get().home_rows;
    if by_itself {
        // The page goes on showing what it has, or why it has nothing.
    } else if !home_showing(&st) {
        // Its placeholders are laid out like the rows to come.
        crate::prefs::arrange_home(w);
        st.set_home_loading(true);
    } else {
        st.set_home_refreshing(true);
    }
    let app2 = app.clone();
    app.spawn(
        noting(async move {
            let favourites = async {
                if !rows.shows(home_rows::FAVOURITES) {
                    return Ok(Vec::new());
                }
                client.items(&favourites_query(crate::favourites::ROW_LEN)).await.map(|p| p.items)
            };
            let (resume, next_up, favourites, views) = tokio::join!(
                client.resume_items(16),
                client.next_up(16),
                favourites,
                client.user_views()
            );
            let views = views.inspect_err(note)?;
            // A failing row shouldn't hide the others; Home says which one.
            let mut missing = Vec::new();
            let mut why = None;
            let mut or_missing = |row: Result<Vec<Item>, jellyfin::Error>, key: &str, title: &str| {
                row.unwrap_or_else(|e| {
                    log::warn!("{title} row: {e}");
                    if rows.shows(key) {
                        note(&e);
                        missing.push((key.to_owned(), title.to_owned()));
                        why.get_or_insert(e);
                    }
                    Vec::new()
                })
            };
            let (resume_failed, next_up_failed) = (resume.is_err(), next_up.is_err());
            let mut sent = OnHome::default();
            // The server may not know yet what was watched here a moment ago.
            let with_unsent = |i: Item| crate::downloads::with_unsent(&app2, i);
            let resume = or_missing(resume, home_rows::CONTINUE, CONTINUE_TITLE);
            sent.add(&resume);
            let resume = go_on_with(resume, with_unsent);
            let heroes_missing = resume_failed || (next_up_failed && resume.is_empty());
            let next_up = or_missing(next_up, home_rows::NEXT_UP, NEXT_UP_TITLE);
            // Shows being watched again go on from there.
            let next_up = kuragari_core::rewatch::with_next_up(&app2, &client, next_up).await;
            sent.add(&next_up);
            let next_up = go_on_with(next_up, with_unsent);
            let favourites = or_missing(favourites, home_rows::FAVOURITES, FAVOURITES_TITLE);
            sent.add(&favourites);
            let libraries: Vec<&Item> = views.iter().filter(|v| is_media_library(v)).collect();
            // Rows turned off in Settings aren't asked for.
            let latest_of: Vec<&Item> = libraries
                .into_iter()
                .filter(|v| rows.shows(&home_rows::latest_key(&v.id)))
                .collect();
            let latest = async {
                futures_join_all(
                    latest_of
                        .iter()
                        .map(|v| {
                            let client = client.clone();
                            let id = v.id.clone();
                            async move { client.latest(Some(&id), 16).await }
                        })
                        .collect(),
                )
                .await
            };
            let new = async {
                // Also with the banner off, which can be turned on without a reload.
                if heroes_missing || !resume.is_empty() || !next_up.is_empty() {
                    return Ok(Vec::new());
                }
                kuragari_core::home::new_titles(&client).await
            };
            let (latest, new) = tokio::join!(latest, new);
            let heroes_missing = heroes_missing || new.is_err();
            let new = new.unwrap_or_else(|e| {
                log::warn!("new titles for the banner: {e}");
                note(&e);
                Vec::new()
            });
            sent.add(&new);

            let source = [&resume, &next_up, &new].into_iter().find(|i| !i.is_empty()).unwrap_or(&new);
            let heroes: Vec<HeroData> =
                source.iter().take(kuragari_core::home::HEROES as usize).map(|i| hero_from(&client, i)).collect();
            let mut loaded = Vec::new();
            if !resume.is_empty() {
                loaded.push((
                    home_rows::CONTINUE.to_string(),
                    CONTINUE_TITLE.to_string(),
                    true,
                    resume.iter().map(|i| wide_card(&client, i)).collect(),
                ));
            }
            // With Continue Watching turned off, Next Up is where they show.
            let in_progress: &[Item] = if rows.shows(home_rows::CONTINUE) { &resume } else { &[] };
            let next: Vec<CardData> =
                next_up_beside(&next_up, in_progress).into_iter().map(|i| wide_card(&client, i)).collect();
            if !next.is_empty() {
                loaded.push((home_rows::NEXT_UP.to_string(), NEXT_UP_TITLE.to_string(), true, next));
            }
            if !favourites.is_empty() {
                loaded.push((
                    home_rows::FAVOURITES.to_string(),
                    FAVOURITES_TITLE.to_string(),
                    false,
                    favourites.iter().map(|i| poster_card(&client, i)).collect(),
                ));
            }
            let mut order: Vec<String> = [home_rows::CONTINUE, home_rows::NEXT_UP, home_rows::FAVOURITES].map(Into::into).into();
            for (view, items) in latest_of.iter().zip(latest) {
                let (key, title) = (home_rows::latest_key(&view.id), format!("Recently Added in {}", view.name));
                let items = or_missing(items, &key, &title);
                order.push(key.clone());
                if !items.is_empty() {
                    sent.add(&items);
                    loaded.push((key, title, false, items.iter().map(|i| poster_card(&client, i)).collect()));
                }
            }
            Ok::<_, jellyfin::Error>(HomeData { heroes, heroes_missing, rows: loaded, order, sent, missing, why })
        }),
        {
            let app = app.clone();
            move |w, (result, missed)| {
                if !is_current(&GEN.home, generation) {
                    return;
                }
                if let (Ok(home), None) = (&result, missed)
                    && !home.missing.iter().any(|(key, _)| key == home_rows::CONTINUE || key == home_rows::NEXT_UP)
                {
                    super::last_home::save(&app, &home.heroes, &home.rows, &home.sent);
                }
                again::settle(&app, Part::Home, missed, load_home);
                let st = w.global::<AppState>();
                // Rows arrive with their entrance only on a first load; a
                // reload swaps them in place.
                st.set_home_enter(st.get_home_loading() || !home_showing(&st));
                st.set_home_loading(false);
                st.set_home_refreshing(false);
                // "Try again" while offline: say how it went.
                let retried = st.get_reconnecting();
                st.set_reconnecting(false);
                let data = match result {
                    Ok(d) => {
                        st.set_home_error("".into());
                        if d.why.is_none() {
                            late::answered(About::Home);
                            st.set_home_stale("".into());
                        }
                        HOME_LOADED_AT.with(|t| *t.borrow_mut() = format!("at {}", dates::clock(dates::now())));
                        d
                    }
                    Err(e) => {
                        // Offline: Home shows what's downloaded instead. What
                        // it has goes on showing for a while, unless the user asked.
                        if e.is_away() && crate::downloads::has_downloads() {
                            if home_showing(&st) && !st.get_home_offline() {
                                crate::downloads::ask_server();
                                let (app, since) = (app.clone(), Instant::now());
                                late::fails(w, About::Home, move |w| {
                                    // It may be back since, though Home's last try got no answer.
                                    if since.elapsed() > Duration::from_secs(1) && crate::downloads::server_answers() {
                                        say_not_refreshed(w, &e);
                                    } else {
                                        go_offline_home(&app, w, retried);
                                    }
                                });
                            } else {
                                go_offline_home(&app, w, retried);
                            }
                            return;
                        }
                        // With nothing on screen, Home shows the error itself
                        // instead of an "empty server" message.
                        // Rows can be loaded and all turned off: a strip over
                        // nothing wouldn't show.
                        let drawn = st.get_home_view().row_count() > 0
                            || (st.get_has_hero() && crate::prefs::get().show_hero);
                        if !home_showing(&st) || !drawn {
                            let message = library_error_text(&e, &st.get_server_name(), THIS_DEVICE);
                            st.set_home_error(said(&message, missed).into());
                            // Seerr's rows stay away from an error.
                            crate::prefs::arrange_home(w);
                        } else if !matches!(e, jellyfin::Error::Unauthorized) {
                            // Rows on screen: they stay, and a strip over them
                            // says they may be out of date, with Try again.
                            late::fails(w, About::Home, move |w| say_not_refreshed(w, &e));
                            return;
                        }
                        // The page says it; only an expired sign-in is left to act on.
                        if matches!(e, jellyfin::Error::Unauthorized) || (!home_showing(&st) && !by_itself) {
                            report(&app, w, "Couldn't load Home", &e);
                        }
                        return;
                    }
                };
                if st.get_offline() {
                    st.set_offline(false);
                    back_online(&app, w);
                    // Said once; a "Synced…" toast may follow it.
                    app.toast_latest(errors::CONNECTION, "Back online", crate::app::ToastKind::Success);
                    crate::downloads::wake_sync();
                    crate::tracking::jellyfin_reachable(&app);
                } else if LIBRARIES_FAILED.take() {
                    load_libraries(&app, w);
                }
                // Coming back online, the downloads' rows are replaced, not reflowed.
                let was_offline = st.get_home_offline();
                st.set_home_offline(false);
                if let Some(e) = &data.why {
                    let (title, message) = missing_text(&data.missing, e);
                    // Nothing older stands in for what is missing.
                    if was_offline || st.get_home_enter() {
                        late::asked(About::Home);
                    }
                    late::fails(w, About::Home, move |w| say_stale(w, &title, &message));
                }
                SENT.with_borrow_mut(|sent| {
                    let old = std::mem::replace(sent, data.sent);
                    if !data.missing.is_empty() || data.heroes_missing {
                        sent.keep(&old);
                    }
                });
                let mut rows: Vec<HomeRow> = data.rows.iter().map(home_row).collect();
                // A row that didn't load stays as it was.
                if !was_offline {
                    let missing: Vec<String> = data.missing.iter().map(|(key, _)| key.clone()).collect();
                    keep_missing(&mut rows, &st.get_home_rows().iter().map(staying).collect::<Vec<_>>(), &missing, &data.order, |r| &r.key);
                    if !missing.is_empty() {
                        SENT.with_borrow(|sent| make_room(&mut rows, sent));
                    }
                }
                // A reload with rows on screen updates them in place, so
                // cards slide to their new places instead of the rows
                // being rebuilt.
                let all: Vec<CardData> = data.rows.iter().flat_map(|(_, _, _, c)| c.iter().cloned()).collect();
                // Cards a reflow inserts later ask again then (a cached
                // image answers at once, before the card is there).
                let settled = {
                    let app = app.clone();
                    let all = all.clone();
                    move || load_card_images(&app, &all, home_models)
                };
                if was_offline || !reflow_home_rows(&app, w, &rows, settled) {
                    st.set_home_rows(model(rows));
                }
                load_card_images(&app, &all, home_models);
                crate::airing::load_home(&app, w);
                if was_offline || !data.heroes_missing || !st.get_has_hero() {
                    set_heroes(&app, w, data.heroes);
                }
                // Watched while the rest was still loading.
                show_unsent(&app, w);
                crate::prefs::arrange_home(w);
                super::ahead::renew(&app, w);
            }
        },
    );
}

pub(super) fn home_row((key, title, wide, cards): &RowData) -> HomeRow {
    HomeRow {
        key: key.as_str().into(),
        title: title.as_str().into(),
        wide: *wide,
        cards: model(cards.iter().map(CardData::to_card).collect()),
        library: kuragari_core::home::library_of(key).unwrap_or_default().into(),
        ..Default::default()
    }
}

/// Home has something on screen from a load. Seerr's rows alone count only
/// once the server has answered (with the others turned off); they can also
/// be there before it does.
fn home_showing(st: &AppState) -> bool {
    st.get_home_rows().row_count() > 0
        || st.get_has_hero()
        || (st.get_home_view().row_count() > 0 && HOME_LOADED_AT.with(|t| !t.borrow().is_empty()))
}

impl crate::reflow::Keyed for Card {
    fn key(&self) -> &str {
        &self.id
    }
    fn status(&self) -> &str {
        &self.status
    }
    fn set_status(&mut self, status: &str) {
        self.status = status.into();
    }
    fn adopt(&mut self, old: &Self) {
        if old.has_image && !self.has_image {
            self.image = old.image.clone();
            self.image_blurred = old.image_blurred.clone();
            self.has_image = true;
        }
    }
}

/// Puts a reload's rows on Home in place of the ones showing: a row that
/// is still there keeps its cards (crate::reflow: they slide, fade in or
/// fade out), a new row is inserted where it goes (it opens its room like
/// a late row), and a row that went is taken out. Rows Home's load doesn't
/// make (Airing this week) stay where they are. Returns false (the caller
/// replaces the rows) when nothing is showing or the rows changed order.
/// `settled` runs once the cards are all in place.
fn reflow_home_rows(app: &AppRef, w: &AppWindow, rows: &[HomeRow], settled: impl FnOnce() + 'static) -> bool {
    const OTHER_ROWS: &[&str] = &["Airing this week"];
    thread_local! {
        /// Counts reflows, so an older one's delayed settle can't put its
        /// cards back over a newer reflow's.
        static REFLOW_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }
    let st = w.global::<AppState>();
    let home = st.get_home_rows();
    let Some(vec) = home.as_any().downcast_ref::<VecModel<HomeRow>>() else { return false };
    if vec.row_count() == 0 {
        return false;
    }
    let ours = |r: &HomeRow| !OTHER_ROWS.contains(&r.title.as_str());
    // Rows are matched by title: two with the same one (libraries with the
    // same name) can't be told apart.
    let unique = |titles: Vec<&str>| titles.iter().enumerate().all(|(i, t)| !titles[..i].contains(t));
    let old: Vec<HomeRow> = vec.iter().collect();
    if !unique(old.iter().map(|r| r.title.as_str()).collect())
        || !unique(rows.iter().map(|r| r.title.as_str()).collect())
    {
        return false;
    }
    // The rows that stay must keep their order, and every row's cards must
    // be a model that can change in place.
    let staying: Vec<&HomeRow> = old.iter().filter(|r| ours(r) && rows.iter().any(|n| n.title == r.title)).collect();
    let order: Vec<&HomeRow> = rows.iter().filter(|n| staying.iter().any(|r| r.title == n.title)).collect();
    if staying.is_empty()
        || staying.iter().zip(&order).any(|(a, b)| a.title != b.title || a.wide != b.wide)
        || staying.iter().any(|r| r.cards.as_any().downcast_ref::<VecModel<Card>>().is_none())
    {
        return false;
    }
    // Rows that went.
    for i in (0..vec.row_count()).rev() {
        if vec.row_data(i).is_some_and(|r| ours(&r) && !rows.iter().any(|n| n.title == r.title)) {
            vec.remove(i);
        }
    }
    // New rows go after the row before them in the reload (past the
    // Airing row when they are poster rows, as that sits after the wide ones).
    let mut pending = Vec::new();
    let mut after: Option<usize> = None;
    for row in rows {
        let at = (0..vec.row_count()).find(|&i| vec.row_data(i).is_some_and(|r| r.title == row.title));
        match at {
            Some(i) => {
                let cards = vec.row_data(i).map(|r| r.cards).unwrap_or_default();
                let new: Vec<Card> = row.cards.iter().collect();
                pending.push((cards.clone(), new.clone()));
                if let Some(m) = cards.as_any().downcast_ref::<VecModel<Card>>() {
                    crate::reflow::leave(m, &new);
                }
                after = Some(i);
            }
            None => {
                let mut i = after.map_or(0, |a| a + 1);
                while !row.wide && vec.row_data(i).is_some_and(|r| !ours(&r)) {
                    i += 1;
                }
                st.set_home_enter(true);
                vec.insert(i, row.clone());
                after = Some(i);
            }
        }
    }
    // Once the leaving cards have faded, the rest move.
    // Settled even if another load has started since: it reflows from
    // here, and a failing one would otherwise leave faded-out holes. Not
    // once a newer reflow has run: that one settles its own cards.
    let generation = REFLOW_GEN.with(|g| {
        g.set(g.get() + 1);
        g.get()
    });
    let settle = move || {
        if REFLOW_GEN.with(|g| g.get()) != generation {
            return;
        }
        for (cards, new) in pending {
            if let Some(m) = cards.as_any().downcast_ref::<VecModel<Card>>() {
                crate::reflow::settle(m, new);
            }
        }
        settled();
    };
    let leaving = home_models(w).iter().any(|m| m.iter().any(|c| c.status == "leaving"));
    if leaving {
        let ui = app.ui.clone();
        slint::Timer::single_shot(FADE, move || {
            if ui.upgrade().is_some() {
                settle();
            }
        });
    } else {
        settle();
    }
    true
}

/// Puts what was watched here, and the server hasn't been told, on the Home
/// that shows: it may not answer for a while.
pub(crate) fn show_unsent(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let unsent = unsent(app);
    if unsent.is_empty() || st.get_home_offline() {
        return;
    }
    if home_models(w).iter().any(|m| m.iter().any(|c| c.status == "leaving")) {
        // A reload is still putting its cards in place.
        let (app, ui) = (app.clone(), app.ui.clone());
        slint::Timer::single_shot(FADE * 2, move || {
            if let Some(w) = ui.upgrade() {
                show_unsent(&app, &w);
            }
        });
        return;
    }
    if let Some(rows) = rows_with(&unsent, st.get_home_rows().iter()) {
        if !reflow_home_rows(app, w, &rows, || {}) {
            st.set_home_rows(model(rows));
        }
        crate::prefs::arrange_home(w);
    }
    let old: Vec<Hero> = st.get_heroes().iter().collect();
    if let Some(heroes) = heroes_with(&unsent, &old) {
        swap_heroes(w, &old, heroes);
    }
}

fn unsent(app: &AppRef) -> Vec<Unsent> {
    let Some(client) = app.jf() else { return Vec::new() };
    SENT.with_borrow(|sent| sent.unsent(&client, |i| crate::downloads::with_unsent(app, i)))
}

/// `rows` with what was watched here. `None`: nothing changes.
fn rows_with(unsent: &[Unsent], rows: impl Iterator<Item = HomeRow>) -> Option<Vec<HomeRow>> {
    let mut changed = false;
    let mut out = Vec::new();
    for mut row in rows {
        let mut cards: Vec<Card> = row.cards.iter().collect();
        cards.retain(|c| !Unsent::leaves(unsent, &row.key, &c.id));
        changed |= cards.len() != row.cards.row_count();
        for card in &mut cards {
            if let Some(now) = Unsent::find(unsent, &card.id) {
                changed |= go_on_from(card, now.card(row.wide));
            }
        }
        if !cards.is_empty() {
            row.cards = model(cards);
            out.push(row);
        }
    }
    changed.then_some(out)
}

/// The same for the banner's titles.
fn heroes_with(unsent: &[Unsent], old: &[Hero]) -> Option<Vec<Hero>> {
    let mut heroes = old.to_vec();
    Unsent::leave_banner(unsent, &mut heroes, |h| &h.id);
    for hero in &mut heroes {
        if let Some(Unsent { hero: now, .. }) = Unsent::find(unsent, &hero.id) {
            hero.meta = now.meta.as_str().into();
            hero.safe_meta = now.safe_meta.as_str().into();
            hero.progress = now.progress;
            if !now.still {
                hero.backdrop_blurred = Default::default();
            }
        }
    }
    let as_before = |(a, b): (&Hero, &Hero)| a.id == b.id && a.meta == b.meta && a.progress == b.progress;
    (old.len() != heroes.len() || !old.iter().zip(&heroes).all(as_before)).then_some(heroes)
}

/// How far `card` was watched is as on `now`, a card of the same title.
/// Whether that changed it.
fn go_on_from(card: &mut Card, now: &CardData) -> bool {
    let before = (card.subtitle.clone(), card.progress, card.played);
    card.subtitle = now.subtitle.as_str().into();
    card.safe_subtitle = now.safe_subtitle.as_str().into();
    card.progress = now.progress;
    card.played = now.played;
    before != (card.subtitle.clone(), card.progress, card.played)
}

pub(super) fn set_heroes(app: &AppRef, w: &AppWindow, mut heroes: Vec<HeroData>) {
    // Before their pictures are asked for: an episode that was started has
    // none that is blurred.
    let unsent = unsent(app);
    Unsent::leave_banner(&unsent, &mut heroes, |h| &h.id);
    for hero in &mut heroes {
        if let Some(now) = Unsent::find(&unsent, &hero.id) {
            *hero = now.hero.clone();
        }
    }
    let st = w.global::<AppState>();
    // Keep images already loaded for heroes that are still there.
    let old: Vec<Hero> = st.get_heroes().iter().collect();
    let rows: Vec<Hero> = heroes
        .iter()
        .map(|h| {
            let prev = old.iter().find(|o| o.id == h.id.as_str());
            Hero {
                id: h.id.as_str().into(),
                kind: h.kind.into(),
                title: h.title.as_str().into(),
                meta: h.meta.as_str().into(),
                safe_meta: h.safe_meta.as_str().into(),
                overview: h.overview.as_str().into(),
                backdrop: prev.map(|p| p.backdrop.clone()).unwrap_or_default(),
                // Not kept once the episode is started.
                backdrop_blurred: prev.filter(|_| h.still).map(|p| p.backdrop_blurred.clone()).unwrap_or_default(),
                has_backdrop: prev.is_some_and(|p| p.has_backdrop),
                poster: prev.map(|p| p.poster.clone()).unwrap_or_default(),
                has_poster: prev.is_some_and(|p| p.has_poster),
                progress: h.progress,
            }
        })
        .collect();
    swap_heroes(w, &old, rows);
    load_hero_images(app, heroes);
}

/// Shows `rows` in the banner, in place of `old`.
fn swap_heroes(w: &AppWindow, old: &[Hero], rows: Vec<Hero>) {
    let st = w.global::<AppState>();
    st.set_has_hero(!rows.is_empty());
    if let Some(first) = rows.first() {
        st.set_hero(first.clone());
    }
    // A reload goes back to the first slide with the banner's cross-fade
    // (HomeBanner in ui/home.slint).
    let banner = w.global::<crate::HomeBanner>();
    let same = old.len() == rows.len() && old.iter().zip(&rows).all(|(a, b)| a.id == b.id);
    if same && !old.is_empty() {
        let heroes = st.get_heroes();
        for (i, row) in rows.into_iter().enumerate() {
            heroes.set_row_data(i, row);
        }
    } else {
        let shown = (!old.is_empty()).then(|| &old[banner.get_index().rem_euclid(old.len() as i32) as usize]);
        let keep = shown.is_some_and(|s| rows.first().is_some_and(|f| f.id == s.id));
        banner.set_keep_first(keep);
        if shown.is_some() {
            banner.set_swaps(banner.get_swaps().wrapping_add(1));
        }
        if let Some(s) = shown.filter(|_| !keep) {
            // As the slide showed it.
            let hide = crate::prefs::get().hide_spoilers;
            banner.set_ghost(match s.has_backdrop {
                true if hide && s.backdrop_blurred.size().width > 0 => s.backdrop_blurred.clone(),
                true => s.backdrop.clone(),
                false => Default::default(),
            });
            banner.set_ghost_title(s.title.clone());
            banner.set_ghost_meta(if hide { s.safe_meta.clone() } else { s.meta.clone() });
            banner.set_ghost_on(true);
        }
        st.set_heroes(model(rows));
    }
    banner.set_index(0);
}

fn load_hero_images(app: &AppRef, heroes: Vec<HeroData>) {
    for h in heroes {
        for (url, is_poster) in [(h.backdrop_url, false), (h.poster_url, true)] {
            let Some(url) = url else { continue };
            let ui = app.ui.clone();
            let id = h.id.clone();
            let still = h.still && !is_poster;
            app.images.load(url, move |img| {
                let Some(w) = ui.upgrade() else { return };
                let blurred = if still { crate::images::blurred(&img) } else { Default::default() };
                let st = w.global::<AppState>();
                let heroes = st.get_heroes();
                for i in 0..heroes.row_count() {
                    let Some(mut hero) = heroes.row_data(i) else { continue };
                    if hero.id != id.as_str() {
                        continue;
                    }
                    if is_poster {
                        hero.poster = img.clone();
                        hero.has_poster = true;
                    } else {
                        hero.backdrop = img.clone();
                        hero.backdrop_blurred = blurred.clone();
                        hero.has_backdrop = true;
                    }
                    if i == 0 {
                        st.set_hero(hero.clone());
                    }
                    heroes.set_row_data(i, hero);
                }
            });
        }
    }
}

/// The server answers again: loads the libraries if the app started without
/// it, and asks what couldn't be asked meanwhile.
pub fn back_online(app: &AppRef, w: &AppWindow) {
    if !crate::prefs::libraries_loaded() {
        // Learns about the downloads once they are there.
        load_libraries(app, w);
    } else {
        crate::item_library::learn_downloads(app);
    }
}

pub(super) fn load_libraries(app: &AppRef, _w: &AppWindow) {
    let Some(client) = app.jf() else { return };
    let by_itself = again::begin(app, Part::Libraries);
    let generation = next_gen(&GEN.libraries);
    app.spawn(async move { client.user_views().await }, {
        let app = app.clone();
        move |w, result| match result {
            _ if !is_current(&GEN.libraries, generation) => {}
            Ok(views) => {
                again::done(Part::Libraries);
                LIBRARIES_FAILED.set(false);
                let libs: Vec<Library> = views
                    .iter()
                    .filter(|v| is_media_library(v))
                    .map(|v| Library {
                        id: v.id.as_str().into(),
                        name: v.name.as_str().into(),
                        kind: collection_kind(v).into(),
                    })
                    .collect();
                crate::prefs::set_libraries(
                    w,
                    views
                        .iter()
                        .filter(|v| is_media_library(v))
                        .map(crate::prefs::LibraryView::from)
                        .collect(),
                );
                crate::item_library::learn_downloads(&app);
                let st = w.global::<AppState>();
                st.set_libraries(model(libs));
                // Home came first: it had none to ask ahead for.
                if !st.get_home_loading() && !st.get_home_refreshing() {
                    super::ahead::load(&app, w);
                }
            }
            Err(e) => {
                again::settle(&app, Part::Libraries, e.again(), load_libraries);
                LIBRARIES_FAILED.set(true);
                // While Home hasn't loaded either, it says why, and its next
                // load asks for these again.
                let st = w.global::<AppState>();
                let home_says = by_itself || st.get_home_loading() || st.get_home_refreshing() || st.get_home_error() != "" || late::is_wrong(About::Home);
                if home_says && !matches!(e, jellyfin::Error::Unauthorized) {
                    log::warn!("libraries: {e}");
                } else {
                    report(&app, w, "Couldn't load your libraries", &e);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_that_didnt_load_is_named() {
        let row = |title: &str| (title.to_string(), title.to_string());
        let down = jellyfin::Error::Status { status: 502, body: "<html>".into() };
        let one = missing_text(&[row(NEXT_UP_TITLE)], &down);
        assert_eq!(one.0, "Couldn't load Next Up");
        assert_eq!(one.1, "The server can't be reached. The rest of Home is up to date.");
        let both = missing_text(&[row(CONTINUE_TITLE), row(NEXT_UP_TITLE)], &down);
        assert_eq!(both.0, "Couldn't load Continue Watching and Next Up");
        let more = missing_text(&[row("a"), row("b"), row("c")], &down);
        assert_eq!(more.0, "Couldn't load 3 rows");
    }

    #[test]
    fn a_kept_row_leaves_out_what_is_going() {
        let card = |id: &str, status: &str| Card { id: id.into(), status: status.into(), ..Default::default() };
        let row = HomeRow { cards: model(vec![card("a", ""), card("b", "leaving")]), ..Default::default() };
        assert_eq!(staying(row).cards.iter().map(|c| c.id).collect::<Vec<_>>(), ["a"]);
    }

    #[test]
    fn home_goes_on_from_where_it_was_watched_here() {
        let device = jellyfin::DeviceInfo { client: "t".into(), device: "t".into(), device_id: "t".into(), version: "1".into() };
        let client = jellyfin::Client::new("http://localhost", device).unwrap();
        let film = |id: &str, minutes: i64, played| Item {
            id: id.into(),
            name: id.into(),
            kind: jellyfin::ItemKind::Movie,
            run_time_ticks: Some(6_000_000_000),
            user_data: Some(jellyfin::UserData { playback_position_ticks: minutes * 600_000_000, played, ..Default::default() }),
            ..Default::default()
        };
        let before = [film("a", 5, false), film("b", 5, false)];
        let row = |key: &str, wide| {
            let cards = before.iter().map(|i| if wide { wide_card(&client, i) } else { poster_card(&client, i) }).collect();
            home_row(&(key.to_string(), key.to_string(), wide, cards))
        };
        let rows = [row(home_rows::CONTINUE, true), row("latest:x", false)];
        let banner: Vec<Hero> =
            before.iter().map(|i| hero_from(&client, i)).map(|h| Hero { id: h.id.as_str().into(), meta: h.meta.as_str().into(), progress: h.progress, ..Default::default() }).collect();
        let shown = |r: &HomeRow| r.cards.iter().map(|c| format!("{} {}", c.id, c.subtitle)).collect::<Vec<_>>();

        let mut sent = OnHome::default();
        sent.add(&before);
        let watched = |now: Item| sent.unsent(&client, |i| if i.id == now.id { now.clone() } else { i });

        // As the server has it already.
        let same = watched(before[0].clone());
        assert!(rows_with(&same, rows.iter().cloned()).is_none() && heroes_with(&same, &banner).is_none());

        let further = watched(film("a", 7, false));
        let now = rows_with(&further, rows.iter().cloned()).unwrap();
        assert_eq!(shown(&now[0]), ["a 3 min left", "b 5 min left"]);
        assert_eq!(now[1].cards.row_data(0).unwrap().progress, 0.7);
        assert_eq!(heroes_with(&further, &banner).unwrap()[0].meta, "3 min left");

        let over = watched(film("a", 0, true));
        let now = rows_with(&over, rows.iter().cloned()).unwrap();
        assert_eq!(shown(&now[0]), ["b 5 min left"]);
        assert!(now[1].cards.row_data(0).unwrap().played, "it stays in the other rows");
        assert_eq!(heroes_with(&over, &banner).unwrap().len(), 1);
        // The last one stays until it is known what is next.
        assert_eq!(heroes_with(&over, &banner[..1]).unwrap().len(), 1);
    }
}
