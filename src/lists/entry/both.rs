//! One editor for an anime on several services: finding its entries on the
//! others, saying what they have, and changing them after the form's own.
//! What of a change goes there is up to [`kuragari_core::list_entry::both`].

use kuragari_core::list_entry::both::{Beside, Besides};
use kuragari_core::lists::editor::on_mal::OnMal;
use kuragari_core::lists::planning::{self, Twin};
use kuragari_core::tracking::Services;
use trackers::simkl::Client;

use super::*;
use crate::lists::mine;

/// The entries beside the one in the form.
#[derive(Default)]
pub(super) struct Sides {
    /// The services that are changed too.
    wanted: Services,
    /// Those that were asked and didn't answer yet.
    asking: Services,
    /// Its id on Simkl, when that is known before Simkl was asked.
    id: Option<EntryId>,
    simkl: Option<Found>,
    mal: Option<OnMal>,
    /// Why one of them is left alone.
    alone: Vec<(Tracked, String)>,
}

struct Found {
    id: EntryId,
    known: Known,
    /// What a change starts from. A change that waits is on top of it in
    /// `beside`.
    was: Form,
    source: Source,
    beside: Beside,
}

impl Sides {
    pub fn is_wanted(&self) -> bool {
        self.wanted.any()
    }

    fn besides(&self) -> Besides<'_> {
        let mal = self.mal.as_ref().map(|m| (&m.beside, m.source.down));
        Besides(mal.into_iter().chain(self.simkl.as_ref().map(|f| (&f.beside, f.source.down))).collect())
    }

    fn set_same(&mut self, same: bool) {
        if let Some(m) = &mut self.mal {
            m.beside.same = same;
        }
        if let Some(f) = &mut self.simkl {
            f.beside.same = same;
        }
    }
}

/// The parts of a save or removal that go after the form's own.
#[derive(Default)]
pub(super) struct Rest {
    /// `None` takes it off.
    pub mal: Option<(OnMal, Option<Form>)>,
    pub simkl: Option<Save>,
}

/// Simkl's part of a save or removal.
pub(super) struct Save {
    id: EntryId,
    known: Known,
    out: Option<u32>,
    source: Source,
    was: Form,
    /// `None` takes it off.
    now: Option<Form>,
}

impl Save {
    fn of(f: &Found, now: Option<Form>) -> Save {
        Save { id: f.id, known: f.known.clone(), out: f.beside.out, source: f.source, was: f.was.clone(), now }
    }

    pub fn send(self, app: &AppRef, w: &AppWindow, part: Part) {
        let Save { id, known, out, source, was, now } = self;
        match now {
            Some(now) => simkl::put(app, w, simkl::Change { id, known, episodes: out, source, was, now, part }),
            None => simkl::take_off(app, w, id, known, source, was, part),
        }
    }
}

/// MyAnimeList's part.
pub(super) fn send_mal(app: &AppRef, w: &AppWindow, on: OnMal, now: Option<Form>, part: Part) {
    part.begins(w);
    let (title, media_id) = (part.title().to_owned(), on.media_id);
    let score = now.as_ref().map_or(0, |f| f.score);
    let rescored = score != on.beside.there.score;
    let (app2, app3) = (app.clone(), app.clone());
    let change = async move { on.send(&app2, &title, now).await };
    app.spawn(change, move |w, did: Result<Option<Did>, String>| {
        if !crate::tracking::connected_services().mal {
            return part.gone(&app3, w);
        }
        match did {
            Ok(None) => part.next(&app3, w),
            Ok(Some(did)) => {
                if rescored {
                    crate::ratings::anime_scored(w, Tracked::MyAnimeList, media_id, u8::try_from(score).ok().filter(|s| *s > 0));
                }
                crate::extras::trackers_changed(&app3, w);
                if Service::AniList.lists().loaded() {
                    crate::lists::load(&app3, w, Service::AniList, false);
                }
                part.went(&app3, w, Tracked::MyAnimeList, did);
            }
            Err(why) => part.refused(&app3, w, Tracked::MyAnimeList, why),
        }
    });
}

/// The entry to open for `id`, whose it is, and what one editor changes with
/// it. `own`: whose the card is.
pub(super) fn pair(app: &AppRef, id: EntryId, own: Tracked) -> (EntryId, Tracked, Sides) {
    let sides = |own: Tracked, id: Option<EntryId>| {
        let wanted = Services { simkl: mine::together(), anilist: false, mal: OnMal::is_wanted(own) };
        Sides { wanted, asking: wanted, id, ..Sides::default() }
    };
    match id {
        EntryId::AniList(_) => (id, own, sides(own, None)),
        EntryId::Simkl(..) => match mine::anilist_of(app, id).filter(|_| mine::together()) {
            Some(anilist) => {
                let to = EntryId::AniList(anilist);
                (to, to.named_on(), sides(to.named_on(), Some(id)))
            }
            None => (id, own, Sides::default()),
        },
    }
}

fn with_sides<T>(f: impl FnOnce(&mut Sides) -> T) -> Option<T> {
    let mut o = OPEN.lock().ok()?;
    Some(f(&mut o.as_mut()?.beside))
}

/// Whether the open editor is for several.
pub(super) fn open() -> bool {
    with_sides(|s| s.is_wanted()).unwrap_or(false)
}

/// The sheet as it opens.
pub(super) fn reset(st: &AppState) {
    st.set_entry_beside_same(false);
    tell(st);
}

/// The Simkl entry of AniList entry `media_id`: `Ok(None)` when Simkl has none
/// of its own for it.
async fn find(app: &AppRef, client: &Client, media_id: u64) -> Result<Option<EntryId>, String> {
    match mine::simkl_of(app, media_id) {
        Some(id) => Ok(Some(id)),
        None => find_on_simkl(client, media_id, THIS_DEVICE).await,
    }
}

/// The same anime on the other service, when one change is for both.
pub(crate) async fn twin(app: &AppRef, entry: EntryId) -> Result<Twin, String> {
    if !mine::together() {
        return Ok(Twin::NotWanted);
    }
    let known = match entry {
        EntryId::AniList(media_id) => mine::simkl_of(app, media_id),
        EntryId::Simkl(Catalog::Anime, _) => mine::anilist_of(app, entry).map(EntryId::AniList),
        EntryId::Simkl(..) => None,
    };
    planning::twin(entry, known, THIS_DEVICE).await
}

/// Asks the others beside the form's own. The form can be filled in
/// meanwhile.
pub(super) fn read(app: &AppRef, w: &AppWindow, media_id: u64) {
    let Some((wanted, known)) = with_sides(|s| {
        (s.simkl, s.mal, s.asking) = (None, None, s.wanted);
        s.alone.clear();
        (s.wanted, s.id)
    }) else {
        return;
    };
    tell(&w.global::<AppState>());
    let generation = GEN.load(Ordering::SeqCst);
    if wanted.mal {
        let app2 = app.clone();
        app.spawn(async move { OnMal::read(&app2, media_id, THIS_DEVICE).await }, move |w, result| {
            if GEN.load(Ordering::SeqCst) == generation {
                answered(w, Tracked::MyAnimeList, result, |s, on| s.mal = Some(on));
            }
        });
    }
    if !wanted.simkl {
        return;
    }
    let (app2, app3) = (app.clone(), app.clone());
    let asked = async move {
        let client = crate::tracking::simkl_client().ok_or(CONNECT_SIMKL)?;
        let id = match known {
            Some(id) => Some(id),
            None => find(&app2, &client, media_id).await?,
        };
        match id {
            Some(EntryId::Simkl(catalog, id)) => simkl::read(&app2, catalog, id).await.map(Some),
            _ => Ok(None),
        }
    };
    app.spawn(asked, move |w, result: Result<Option<simkl::Entry>, String>| {
        if GEN.load(Ordering::SeqCst) == generation {
            answered(w, Tracked::Simkl, result, |s, e| s.simkl = found(&app3, e));
        }
    });
}

/// `service` said what it has, that it has none, or didn't.
fn answered<T>(w: &AppWindow, service: Tracked, result: Result<Option<T>, String>, keep: impl FnOnce(&mut Sides, T)) {
    with_sides(|s| {
        s.asking = Services::of(|a| a != service && s.asking.has(a));
        match result {
            Ok(Some(found)) => keep(s, found),
            Ok(None) => s.alone.push((service, has_none(service))),
            Err(why) => s.alone.push((service, unread(service, &why))),
        }
    });
    settle(w);
}

fn found(app: &AppRef, e: simkl::Entry) -> Option<Found> {
    let EntryId::Simkl(catalog, id) = e.id else { return None };
    let waiting = crate::tracking::waiting_simkl_change(&app.store, catalog, id);
    let source = Source { down: e.down, unread: e.down && waiting.as_ref().is_none_or(|c| c.unread), waiting: waiting.is_some() };
    // A change that waits was made from what was known better than now.
    let was = waiting.as_ref().filter(|_| e.down).map_or(e.form.clone(), |c| c.was.clone());
    let there = once_sent(e.form, waiting.as_ref(), e.down);
    let total = e.known.progress.total.max(e.known.progress.episodes.len() as u32);
    let out = Some(e.out as u32).filter(|n| !e.down || *n > 0);
    let finish_day = e.known.finish_day(kuragari_core::dates::today()).map(|d| d.to_string()).unwrap_or_default();
    let beside = Beside { there, total, out, finish_day, ..Beside::default() };
    Some(Found { id: e.id, known: e.known, was, source, beside })
}

/// Another of them has answered: a title that is only on the others' lists
/// starts from what it says there.
pub(super) fn settle(w: &AppWindow) {
    let st = w.global::<AppState>();
    let known = !st.get_entry_loading() && st.get_entry_load_error().is_empty();
    let was = was(&st);
    let start = OPEN.lock().ok().and_then(|mut o| {
        let o = o.as_mut()?;
        if !known {
            return None;
        }
        let (sides, episodes) = (&mut o.beside, o.episodes);
        if let Some(m) = &mut sides.mal {
            m.beside_form(&was);
        }
        if let Some(f) = &mut sides.simkl {
            f.beside.anilist = episodes;
        }
        // Not over a change that waits.
        let there = sides.besides().0.into_iter().find(|(b, _)| b.there.status >= 0).map(|(b, _)| b.as_start());
        there.filter(|_| !o.source.waiting)
    });
    let blank = Form { status: PLANNING, ..blank() };
    if let Some(there) = start
        && was.status < 0
        && form(&st) == blank
    {
        set_form(&st, &there);
    }
    tell(&st);
}

/// A save that failed partway: what Simkl has now is what the next one starts
/// from. `None` when it couldn't be read.
pub(super) fn now_known(app: &AppRef, w: &AppWindow, e: Option<simkl::Entry>) {
    let e = e.and_then(|e| found(app, e));
    let episodes = OPEN.lock().ok().and_then(|o| o.as_ref()?.episodes);
    with_sides(|s| {
        let Some(old) = &mut s.simkl else { return };
        if let Some(e) = e {
            let same = old.beside.same;
            *old = Found { beside: Beside { same, anilist: episodes, ..e.beside }, ..e };
        }
        old.known.begun = true;
    });
    tell(&w.global::<AppState>());
}

/// The window hears what is known of the other entries.
fn tell(st: &AppState) {
    let listed = st.get_entry_listed();
    let Some((services, asking, along, removal)) = OPEN.lock().ok().and_then(|o| {
        let o = o.as_ref()?;
        let (sides, besides) = (&o.beside, o.beside.besides());
        let services = Services::of(|s| s == o.own || (sides.wanted.has(s) && !sides.alone.iter().any(|(a, _)| *a == s)));
        let along = besides.goes_along();
        Some((services, sides.asking, along, removal(o.own, listed, besides.listed(), along)))
    }) else {
        return;
    };
    st.set_entry_services(services.names().into());
    st.set_entry_more_hint(if services.simkl && services.several() { "Not on Simkl" } else { "" }.into());
    st.set_entry_beside_asking(asking.names().into());
    st.set_entry_beside_goes_along(along.any());
    st.set_entry_removal(removal.into());
    st.set_entry_beside_round(st.get_entry_beside_round() + 1);
}

/// What saving `was` as `now` changes on the others.
pub(super) fn save(was: &Form, now: &Form) -> Rest {
    with_sides(|s| Rest {
        mal: s.mal.as_ref().and_then(|m| Some((m.clone(), Some(m.beside.change(was, now).0?)))),
        simkl: s.simkl.as_ref().and_then(|f| Some(Save::of(f, Some(f.beside.change(was, now).0?)))),
    })
    .unwrap_or_default()
}

/// Taking it off the others too, where it is on a list.
pub(super) fn remove() -> Rest {
    with_sides(|s| Rest {
        mal: s.mal.as_ref().filter(|m| m.beside.goes_along()).map(|m| (m.clone(), None)),
        simkl: s.simkl.as_ref().filter(|f| f.beside.goes_along()).map(|f| Save::of(f, None)),
    })
    .unwrap_or_default()
}

pub(super) fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    st.on_pills_alike(|a, b| crate::prefs::get().anime_on.together && crate::extras::pills_alike(&a, &b));
    let ui = app.ui.clone();
    // The round is its argument, so the window asks again when it changes.
    st.on_entry_beside_line(move |_, now| {
        let Some(w) = ui.upgrade() else { return SharedString::new() };
        let was = was(&w.global::<AppState>());
        let now = form_from(now);
        with_sides(|s| {
            let alone: Vec<String> = s.alone.iter().map(|(_, why)| why.clone()).collect();
            s.besides().lines(&was, &now, &alone)
        })
        .unwrap_or_default()
        .into()
    });
    let ui = app.ui.clone();
    st.on_entry_beside_differing(move |_| {
        let Some(w) = ui.upgrade() else { return Default::default() };
        let was = was(&w.global::<AppState>());
        with_sides(|s| {
            let besides = s.besides();
            let (differing, listed) = (besides.differing(&was), besides.listed());
            Differing { names: differing.names().into(), listed: Services::of(|s| differing.has(s) && !listed.has(s)) == Services::NONE }
        })
        .unwrap_or_default()
    });
    let ui = app.ui.clone();
    st.on_entry_beside_switch(move || {
        let Some(w) = ui.upgrade() else { return };
        let st = w.global::<AppState>();
        let same = !st.get_entry_beside_same();
        with_sides(|s| s.set_same(same));
        st.set_entry_beside_same(same);
        st.set_entry_beside_round(st.get_entry_beside_round() + 1);
    });
}
