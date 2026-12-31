//! One title from AniList's or Simkl's catalogue on a card, wherever it
//! shows: Discover's rows, the Browse grid, and the page of an anime the
//! library lacks (its head, its franchise and its recommendations).
//!
//! What a title is and offers is up to [`kuragari_core::lists::picks`]. Each
//! place keeps its own [`Pick`]s. What happens to a title (a Seerr
//! request, Add to Planning) is applied to all of them here, so a title
//! reads the same everywhere.
//!
//! Simkl names most titles only by its own id. Those show at once, without
//! Request, and [`learned`] matches them once their pages say who they are.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub(super) use kuragari_core::lists::picks::{ListsView, Matcher, Pick, list_add, status};
use kuragari_core::lists::picks::{Held, JustSaved, Plan, subtitle, view_of};
use kuragari_core::lists::planning::{self, Added, Other, Planned, plan_toast};
use kuragari_core::lists::scores::Known;
use kuragari_core::messages::MessageGroup;
use slint::ModelRc;
use trackers::simkl::ListName;

use super::entry::twin;
use super::*;
use crate::Card;

fn held() -> Held {
    Arc::new(crate::requests::is_asked)
}

/// What titles are matched against. `view`: see [`lists_view`].
pub(super) async fn matcher(app: &AppRef, view: ListsView) -> Result<Matcher, String> {
    Matcher::load(app, view, held(), LibHit::is_favourite).await.map_err(|e| e.text(THIS_DEVICE))
}

/// The same for a page that is worth showing without the library: when that
/// can't be read nothing matches it. `false`: match it again later.
pub(super) async fn matcher_or_bare(app: &AppRef, view: ListsView) -> (Matcher, bool) {
    Matcher::load_or_bare(app, view, held(), LibHit::is_favourite, THIS_DEVICE).await
}

/// What the loaded lists say about every title on them; empty while they
/// haven't loaded (AniList then says itself what is listed).
pub(super) fn lists_view(service: Service) -> ListsView {
    let Ok(state) = service.lists().state.lock() else { return Default::default() };
    let Some(l) = state.as_ref() else { return Default::default() };
    view_of(&l.rows)
}

// ----- Presentation --------------------------------------------------------------------

pub(super) fn card_data(p: &Pick) -> CardData {
    let (id, kind, image_url) = match &p.hit {
        Some(hit) => (hit.id.clone(), hit.kind, hit.poster.clone()),
        None => (p.entry.card_id(), "request", p.cover.clone()),
    };
    let favourite = p.hit.as_ref().is_some_and(LibHit::is_favourite);
    let service = p.entry.named_on();
    CardData {
        id,
        kind,
        title: p.title.clone(),
        subtitle: subtitle(p),
        image_url,
        favourite,
        score: super::bubble(service.name(), p.average),
        own_score: super::bubble(service.name(), p.own),
        of_hundred: service == crate::tracking::Service::AniList,
        ..Default::default()
    }
}

fn card_of(p: &Pick, data: &CardData, seerr: bool) -> Card {
    let mut card = data.to_card();
    card.status = status(p, seerr).into();
    card.list_add = list_add(p).into();
    card.list_id = p.entry.card_id().into();
    card
}

/// The cards of some titles, with what loads their artwork.
pub(super) fn cards<'a>(picks: impl IntoIterator<Item = &'a Pick>, seerr: bool) -> (Vec<Card>, Vec<CardData>) {
    picks
        .into_iter()
        .map(|p| {
            let data = card_data(p);
            (card_of(p, &data, seerr), data)
        })
        .unzip()
}

// ----- Every place at once -------------------------------------------------------------

/// The card models that show picks now.
fn card_models(w: &AppWindow) -> Vec<ModelRc<Card>> {
    let mut models = discover::row_models(w);
    models.extend(browse::models(w));
    models.extend(search::models(w));
    models.extend(page::models(w));
    models
}

/// Applies `f` to every card of a title the library lacks, by card id.
pub(super) fn update_cards(w: &AppWindow, id: &str, f: impl Fn(&mut Card)) {
    for m in card_models(w) {
        update_rows(&m, |c| c.id == id, &f);
    }
}

/// Sets every Request button again, after Seerr came or went.
pub(super) fn refresh_statuses(w: &AppWindow) {
    let seerr = w.global::<AppState>().get_seerr_enabled();
    let mut now: HashMap<EntryId, &'static str> = HashMap::new();
    each(&mut |p| {
        now.insert(p.entry, status(p, seerr));
    });
    for m in card_models(w) {
        for i in 0..m.row_count() {
            let Some(mut card) = m.row_data(i) else { continue };
            if let Some(s) = EntryId::parse(&card.id).and_then(|id| now.get(&id)).filter(|s| card.status != **s) {
                card.status = (*s).into();
                m.set_row_data(i, card);
            }
        }
    }
    if let Some((id, s)) = page::shown(w).and_then(|id| Some((id, now.get(&EntryId::AniList(id))?))) {
        page::set_status(w, id, s);
    }
}

/// Another account may sign in next: this one's saves aren't its.
pub(super) fn clear(service: Service) {
    if let Ok(mut s) = SAVED.lock() {
        s.forget(service.tracked());
    }
}

/// Calls `f` on each pick everywhere, one place's lock at a time.
fn each(f: &mut dyn FnMut(&mut Pick)) {
    discover::each(f);
    browse::each(f);
    search::each(f);
    page::each(f);
}

fn with_picks(entry: EntryId, mut f: impl FnMut(&mut Pick)) {
    each(&mut |p| {
        if p.entry.same(entry) {
            f(p);
        }
    });
}

fn first_pick<T>(mut f: impl FnMut(&Pick) -> Option<T>) -> Option<T> {
    let mut out = None;
    each(&mut |p| {
        if out.is_none() {
            out = f(p);
        }
    });
    out
}

static SAVED: Mutex<JustSaved> = Mutex::new(JustSaved::new());

/// Keeps what happened to titles while `picks` were loading (a request, a
/// save), from wherever they already show. Call before they are stored.
/// Only a recent save counts: after that the service knows best, also when the
/// title was taken off the list there.
pub(super) fn carry_over<'a>(picks: impl IntoIterator<Item = &'a mut Pick>) {
    let mut known: HashMap<EntryId, Pick> = HashMap::new();
    each(&mut |p| {
        known.entry(p.entry).or_insert_with(|| p.clone());
    });
    let saved = SAVED.lock().unwrap_or_else(|e| e.into_inner());
    for p in picks {
        saved.apply(p);
        let Some(o) = known.get(&p.entry) else { continue };
        p.request = o.request;
        p.target.or_known(&o.target);
        if o.plan == Some(Plan::Saving) && p.plan.is_some() {
            p.plan = Some(Plan::Saving);
        }
    }
}

// ----- Requests and Add to Planning ----------------------------------------------------

pub(super) fn want_of(entry: EntryId) -> Option<(Wanted, Request)> {
    first_pick(|p| (p.entry.same(entry) && p.hit.is_none()).then(|| (Wanted::from(p), p.request)))
}

pub(super) fn set_want(entry: EntryId, request: Request, target: Option<&Target>) {
    with_picks(entry, |p| {
        p.request = request;
        if let Some(t) = target {
            p.target = t.clone();
        }
    });
}

/// Calls `f` on every title the library lacks.
pub(super) fn each_missing(f: &mut dyn FnMut(EntryId, &Target)) {
    each(&mut |p| {
        if p.hit.is_none() {
            f(p.entry, &p.target);
        }
    });
}

pub(super) fn title_of(is_it: impl Fn(&Target) -> bool) -> Option<String> {
    first_pick(|p| is_it(&p.target).then(|| p.title.clone()))
}

/// Rewrites every card of `entry` from its pick (after a save).
fn refresh_cards(w: &AppWindow, entry: EntryId) {
    // By place: the same title's line differs ("Sequel · 2025", "Like …").
    let mut lines: HashMap<Option<String>, (SharedString, SharedString)> = HashMap::new();
    let mut own = SharedString::new();
    with_picks(entry, |p| {
        own = super::bubble(p.entry.named_on().name(), p.own).into();
        lines.insert(p.lead.clone(), (subtitle(p).into(), list_add(p).into()));
    });
    for m in card_models(w) {
        update_rows(&m, |c| entry.is_card(&c.list_id), |c| {
            // The card's own line starts with its pick's lead.
            let line = lines
                .iter()
                .find(|(lead, _)| lead.as_ref().is_some_and(|l| c.subtitle.starts_with(l.as_str())))
                .or_else(|| lines.iter().find(|(lead, _)| lead.is_none()))
                .or_else(|| lines.iter().next());
            if let Some((_, (subtitle, add))) = line {
                c.subtitle = subtitle.clone();
                c.list_add = add.clone();
                c.own_score = own.clone();
            }
        });
    }
    if let Some(id) = entry.anilist() {
        page::refresh_head(w, id);
    }
}

/// The service has it on `bucket`'s list now, or on none.
pub(super) fn remember(entry: EntryId, bucket: Option<Bucket>) {
    // Off the list its score is gone too.
    keep_saved(entry, Some(bucket), bucket.is_none().then_some(None));
}

/// Adds to what is known to be saved of `entry`.
fn keep_saved(entry: EntryId, listed: Option<Option<Bucket>>, own: Option<Option<u32>>) {
    if let Ok(mut s) = SAVED.lock() {
        s.keep(entry, listed, own);
    }
}

/// The title is on `bucket`'s list now, or on none: every card and page
/// showing it follows. `score`: the user's new one, if that changed.
pub(super) fn now_on(w: &AppWindow, entry: EntryId, bucket: Option<Bucket>, score: Option<Option<u8>>) {
    let own = if bucket.is_none() { Some(None) } else { score.map(|s| s.map(u32::from)) };
    keep_saved(entry, Some(bucket), own);
    with_picks(entry, |p| {
        p.listed = bucket;
        if let Some(own) = own {
            p.own = own;
        }
        p.plan = bucket.is_none().then_some(Plan::Offer);
    });
    refresh_cards(w, entry);
}

/// Whether a title the Rate button calls `rated` is `entry`. It only tells
/// films from shows, and Simkl keeps anime films (`movie`) among the anime.
fn is_rated(rated: EntryId, entry: EntryId, movie: bool) -> bool {
    let anime_film = matches!((rated, entry), (EntryId::Simkl(Catalog::Movie, a), EntryId::Simkl(Catalog::Anime, b)) if a == b && movie);
    entry.same(rated) || anime_film
}

/// The user gave `rated` another score: its cards and list rows follow.
pub(super) fn scored(app: &AppRef, w: &AppWindow, rated: EntryId, score: Option<u8>) {
    let own = score.map(u32::from);
    let service = rated.service();
    let mut entries = HashSet::new();
    let mut listed = false;
    if let Ok(mut state) = service.lists().state.lock()
        && let Some(l) = state.as_mut()
    {
        for r in l.rows.iter_mut().filter(|r| is_rated(rated, r.entry, r.movie)) {
            r.score = own;
            listed = true;
            entries.insert(r.entry);
        }
    }
    each(&mut |p| {
        if is_rated(rated, p.entry, p.movie) {
            p.own = own;
            entries.insert(p.entry);
        }
    });
    // On no card yet: one that is loading now gets it too.
    if entries.is_empty() {
        entries.insert(rated);
    }
    for entry in entries {
        keep_saved(entry, None, Some(own));
        refresh_cards(w, entry);
    }
    if listed {
        super::refresh(app, w, service);
    }
}

/// Add to Planning on a card or a page (an [`EntryId`]).
pub fn plan(app: &AppRef, list_id: &str) {
    let Some(w) = app.ui.upgrade() else { return };
    if crate::titles::plan(app, &w, list_id) {
        return;
    }
    let Some(entry) = EntryId::parse(list_id) else { return };
    let Some(title) = first_pick(|p| (p.entry == entry && p.plan == Some(Plan::Offer)).then(|| p.title.clone())) else {
        return;
    };
    let service = entry.service();
    if !service.connected() {
        app.toast(format!("Connect {} in Settings > Tracking first", service.name()), true);
        return;
    }
    with_picks(entry, |p| p.plan = Some(Plan::Saving));
    refresh_cards(&w, entry);
    let app2 = app.clone();
    let (app3, name) = (app.clone(), title.clone());
    app.spawn(async move { planning::add(&app3, entry, &name, twin(&app3, entry), THIS_DEVICE).await }, move |w, result| {
        match result {
            Ok(p) => added(&app2, w, &title, p),
            Err(e) => {
                // Unless the list editor put it on a list meanwhile.
                with_picks(entry, |p| {
                    if p.plan == Some(Plan::Saving) {
                        p.plan = Some(Plan::Offer);
                    }
                });
                refresh_cards(w, entry);
                not_planned(&app2, entry, &title, &e);
            }
        }
    });
}

fn added(app: &AppRef, w: &AppWindow, title: &str, a: Added) {
    let (text, error) = plan_toast(title, &a);
    if a.is_plain() {
        app.toast_about(MessageGroup::Lists, text);
    } else {
        app.toast(text, error);
    }
    planned(app, w, a.entry, a.on);
    if a.mal.is_some() {
        super::ask_mal(app, w);
    }
    if let Other::Went(twin, on) = a.other {
        planned(app, w, twin, on);
    }
}

/// `entry` is on a list now, or will be.
fn planned(app: &AppRef, w: &AppWindow, entry: EntryId, Planned { bucket, later, .. }: Planned) {
    let service = entry.service();
    now_on(w, entry, Some(bucket), None);
    if later {
        return;
    }
    if let EntryId::Simkl(catalog, id) = entry {
        mark_stale(service);
        crate::tracking::simkl_added();
        if bucket == Bucket::Planning {
            let line = crate::tracking::simkl_line_for(catalog, id, Some(ListName::PlanToWatch), None, None, None);
            crate::everywhere::standing(w, entry, &line);
        }
        crate::titles::ask_standing(app, entry);
    }
    // The list's count and cards.
    super::load(app, w, service, false);
}

fn not_planned(app: &AppRef, entry: EntryId, title: &str, why: &str) {
    app.toast(format!("Couldn't add {title} to {}. {why}", Bucket::Planning.name_on(entry.named_on())), true);
}

/// Puts a title of Simkl's on Planning from its own page, which `done`
/// is for.
pub(crate) fn plan_simkl(app: &AppRef, entry: EntryId, title: String, done: impl FnOnce(&AppWindow) + Send + 'static) {
    let app2 = app.clone();
    let (app3, name) = (app.clone(), title.clone());
    app.spawn(async move { planning::add(&app3, entry, &name, twin(&app3, entry), THIS_DEVICE).await }, move |w, result| {
        match result {
            Ok(p) => added(&app2, w, &title, p),
            Err(e) => not_planned(&app2, entry, &title, &e),
        }
        done(w);
    });
}

// ----- What Simkl's pages add ------------------------------------------------------------

/// The pages of some titles were read ([`scores`]): their cards follow, and
/// the ones that weren't told apart yet are looked up in the library.
pub(super) fn learned(app: &AppRef, found: Vec<(EntryId, Known)>) {
    let mut open = false;
    each(&mut |p| {
        if let Some((_, k)) = found.iter().find(|(entry, _)| *entry == p.entry) {
            p.average = Some(u32::from(k.score)).filter(|s| *s > 0).or(p.average);
            open |= p.unchecked;
        }
    });
    if !open {
        return;
    }
    let (app2, app3) = (app.clone(), app.clone());
    let view = lists_view(Service::Simkl);
    app.spawn(async move { matcher(&app2, view).await }, move |w, matcher| match matcher {
        Ok(m) => learn(&app3, w, &m, &found),
        Err(e) => log::warn!("couldn't match titles of Simkl's to the library: {e}"),
    });
}

fn learn(app: &AppRef, w: &AppWindow, matcher: &Matcher, found: &[(EntryId, Known)]) {
    let seerr = w.global::<AppState>().get_seerr_enabled();
    let mut now: HashMap<EntryId, (CardData, &'static str)> = HashMap::new();
    each(&mut |p| {
        let Some((_, k)) = found.iter().find(|(entry, _)| p.unchecked && *entry == p.entry) else { return };
        matcher.learn(p, k.ids.clone());
        now.insert(p.entry, (card_data(p), status(p, seerr)));
    });
    let mut missing_art = Vec::new();
    for m in card_models(w) {
        for i in 0..m.row_count() {
            let Some(mut card) = m.row_data(i) else { continue };
            let Some((data, status)) = EntryId::parse(&card.list_id).and_then(|e| now.get(&e)) else { continue };
            // Its line and cover stay: only what it opens and offers changes.
            card.id = data.id.as_str().into();
            card.kind = data.kind.into();
            card.favourite = data.favourite;
            card.status = (*status).into();
            if !card.has_image {
                missing_art.push(data.clone());
            }
            m.set_row_data(i, card);
        }
    }
    load_card_images(app, &missing_art, card_models);
}

/// Asks for the pages of the titles that aren't told apart yet, or have no
/// score.
pub(super) fn want_pages<'a>(app: &AppRef, picks: impl IntoIterator<Item = &'a Pick>) {
    let (mut ids, mut read) = (Vec::new(), Vec::new());
    for p in picks.into_iter().filter(|p| p.entry.service() == Service::Simkl && p.hit.is_none() && (p.unchecked || p.average.is_none())) {
        let id = p.entry.card_id();
        // The library couldn't be read when its page was.
        read.extend(scores::page(app, &id).filter(|_| p.unchecked).map(|k| (p.entry, k)));
        ids.push(id);
    }
    scores::want(app, ids.iter().map(String::as_str));
    if !read.is_empty() {
        let app2 = app.clone();
        // Later: the caller holds the picks.
        app.spawn(std::future::ready(()), move |_, ()| learned(&app2, read));
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use trackers::Ids;
    use trackers::anilist::Found;
    use trackers::simkl as simkl_api;

    use super::*;

    fn pick(format: &str, airing: &str, listed: Option<Bucket>, lead: Option<&str>) -> Pick {
        Pick {
            entry: EntryId::AniList(1),
            ids: Ids::default(),
            anime_type: None,
            title: "Frieren".into(),
            also: Vec::new(),
            year: Some(2023),
            movie: format == "MOVIE",
            format: Some(format.into()),
            airing: Some(airing.into()),
            episodes: Some(28),
            average: Some(91),
            own: None,
            cover: None,
            hit: None,
            target: Target::Search,
            request: Request::Missing,
            listed,
            plan: listed.is_none().then_some(Plan::Offer),
            lead: lead.map(str::to_owned),
            unchecked: false,
        }
    }

    #[test]
    fn subtitles() {
        assert_eq!(subtitle(&pick("TV", "FINISHED", None, None)), "2023 · 28 eps");
        assert_eq!(subtitle(&pick("TV", "RELEASING", Some(Bucket::Planning), None)), "2023 · Airing · On Planning");
        assert_eq!(subtitle(&pick("MOVIE", "FINISHED", Some(Bucket::Watching), None)), "2023 · Movie · Watching");
        assert_eq!(subtitle(&pick("TV", "FINISHED", Some(Bucket::Completed), None)), "2023 · 28 eps · Completed");
        assert_eq!(subtitle(&pick("OVA", "NOT_YET_RELEASED", None, Some("Like Mushishi"))), "Like Mushishi · 2023");
        assert_eq!(subtitle(&pick("TV", "FINISHED", Some(Bucket::Planning), Some("Sequel"))), "Sequel · 2023 · On Planning");
    }

    #[test]
    fn what_a_card_offers() {
        let mut p = pick("TV", "FINISHED", None, None);
        assert_eq!((status(&p, true), status(&p, false)), ("missing", "absent"));
        // The library may have it: nothing to request until that is known.
        p.unchecked = true;
        assert_eq!(status(&p, true), "absent");
        p.request = Request::Requested;
        assert_eq!(status(&p, false), "requested");
        p.hit = Some(LibHit { id: "x".into(), kind: "series", poster: None, favourite: false, read: Instant::now() });
        assert_eq!((status(&p, true), card_data(&p).id.as_str()), ("in-library", "x"));
    }

    #[test]
    fn cards_carry_the_average() {
        let mut p = pick("TV", "FINISHED", None, None);
        assert_eq!(cards(std::slice::from_ref(&p), true).0[0].score, "91");
        p.average = None;
        assert_eq!(cards(&[p], true).0[0].score, "");
    }

    #[test]
    fn cards_carry_the_users_own_score() {
        let found = |score| -> Found {
            serde_json::from_value(serde_json::json!({
                "id": 7, "title": {}, "mediaListEntry": { "id": 1, "status": "COMPLETED", "score": score }
            }))
            .unwrap()
        };
        let own = |p: &Pick| {
            let card = cards(std::slice::from_ref(p), true).0.remove(0);
            (card.own_score.to_string(), card.of_hundred)
        };
        let mut m = simkl_matcher(&[]);
        assert_eq!(own(&m.pick(found(85.0), None)), ("85".into(), true));
        assert_eq!(own(&m.pick(found(0.0), None)).0, "");
        // The loaded list goes first: a change may wait there.
        m.listed.insert(EntryId::AniList(7), Bucket::Completed);
        assert_eq!(own(&m.pick(found(85.0), None)).0, "");
        m.scores.insert(EntryId::AniList(7), 90);
        assert_eq!(own(&m.pick(found(85.0), None)).0, "90");
        // Simkl's come from its lists alone.
        assert_eq!(own(&m.simkl(Catalog::Movie, film(None), None, None)), ("".into(), false));
        m.scores.insert(EntryId::Simkl(Catalog::Movie, 7), 70);
        assert_eq!(own(&m.simkl(Catalog::Movie, film(None), None, None)).0, "7");
    }

    #[test]
    fn a_rating_is_for_a_film_or_a_show() {
        let simkl = |catalog| EntryId::Simkl(catalog, 5);
        let film = |entry, movie| is_rated(simkl(Catalog::Movie), entry, movie);
        assert!(film(simkl(Catalog::Movie), true) && film(simkl(Catalog::Anime), true));
        assert!(!film(simkl(Catalog::Tv), false) && !film(simkl(Catalog::Anime), false));
        let show = |entry| is_rated(simkl(Catalog::Tv), entry, false);
        assert!(show(simkl(Catalog::Tv)) && show(simkl(Catalog::Anime)));
        assert!(!is_rated(simkl(Catalog::Tv), simkl(Catalog::Movie), true));
        assert!(!is_rated(EntryId::AniList(5), simkl(Catalog::Anime), false));
    }

    #[test]
    fn a_score_given_meanwhile_outlives_a_load() {
        let id = EntryId::AniList(987_654);
        let loaded = || Pick { entry: id, own: Some(50), ..pick("TV", "FINISHED", Some(Bucket::Completed), None) };
        let after = || {
            let mut p = loaded();
            carry_over([&mut p]);
            (p.listed, p.own)
        };
        assert_eq!(after(), (Some(Bucket::Completed), Some(50)));
        keep_saved(id, None, Some(Some(80)));
        assert_eq!(after(), (Some(Bucket::Completed), Some(80)));
        // The list it goes on next doesn't change that; taking it off does.
        remember(id, Some(Bucket::Watching));
        assert_eq!(after(), (Some(Bucket::Watching), Some(80)));
        remember(id, None);
        assert_eq!(after(), (None, None));
    }

    #[test]
    fn rematching_follows_the_library() {
        let hit = LibHit { id: "x".into(), kind: "series", poster: None, favourite: false, read: Instant::now() };
        let mut library = LibraryIndex::default();
        library.hits.push(hit.clone());
        library.by_anilist.insert(1, 0);
        let mut m = Matcher { library, unchecked: false, mapper: None, listed: HashMap::new(), asked: HashMap::new(), scores: HashMap::new(), held: held() };
        let mut p = pick("TV", "FINISHED", None, None);
        assert!(m.rematch(&mut p));
        assert_eq!(p.hit, Some(hit));
        assert!(!m.rematch(&mut p));
        // Reading the library again changes nothing by itself, a favourite does.
        m.library.hits[0].read += Duration::from_secs(60);
        assert!(!m.rematch(&mut p));
        m.library.hits[0].favourite = true;
        assert!(m.rematch(&mut p));
        assert!(card_data(&p).favourite);
        m.library = LibraryIndex::default();
        assert!(m.rematch(&mut p));
        assert_eq!(p.hit, None);
    }

    fn simkl_matcher(movies: &[(u32, &str)]) -> Matcher {
        let mut library = LibraryIndex::default();
        for (i, (tmdb, id)) in movies.iter().enumerate() {
            library.hits.push(LibHit { id: (*id).into(), kind: "movie", poster: None, favourite: false, read: Instant::now() });
            library.by_tmdb_movie.insert(*tmdb, i);
        }
        Matcher { library, unchecked: false, mapper: None, listed: HashMap::new(), asked: HashMap::new(), scores: HashMap::new(), held: held() }
    }

    #[test]
    fn matching_later_waits_for_a_page_it_needs() {
        let m = simkl_matcher(&[(20, "film")]);
        let bare = Matcher { library: LibraryIndex::default(), unchecked: true, ..simkl_matcher(&[]) };
        let later = |tmdb| {
            let mut p = bare.simkl(Catalog::Movie, film(tmdb), None, None);
            assert!(p.unchecked);
            m.again(&mut p);
            (p.unchecked, p.hit.map(|h| h.id))
        };
        assert_eq!(later(Some(20)), (false, Some("film".into())));
        assert_eq!(later(None), (true, None));
    }

    fn film(tmdb: Option<u64>) -> simkl_api::Found {
        simkl_api::Found { id: 7, title: "Harbour Nine".into(), year: Some(2021), rating: Some(8.44), ids: Ids { simkl: Some(7), tmdb, ..Ids::default() }, ..Default::default() }
    }

    #[test]
    fn a_title_known_only_to_simkl_offers_no_request_until_its_page_was_read() {
        let m = simkl_matcher(&[(603, "x")]);
        let mut p = m.simkl(Catalog::Movie, film(None), None, None);
        assert_eq!((status(&p, true), card_data(&p).id.as_str(), p.average), ("absent", "sk:movie:7", Some(84)));
        assert_eq!(subtitle(&p), "2021");
        assert!(!m.rematch(&mut p), "nothing to go by yet");
        m.learn(&mut p, Ids { tmdb: Some(603), ..Ids::default() });
        assert_eq!((status(&p, true), card_data(&p).id.as_str()), ("in-library", "x"));
        // The same when the page says it is something the library lacks.
        let mut p = m.simkl(Catalog::Movie, film(None), None, None);
        m.learn(&mut p, Ids { tmdb: Some(604), ..Ids::default() });
        assert_eq!((status(&p, true), &p.target), ("missing", &Target::movie(604)));
    }

    #[test]
    fn a_title_with_its_ids_is_matched_at_once() {
        let mut m = simkl_matcher(&[(603, "x")]);
        assert_eq!(status(&m.simkl(Catalog::Movie, film(Some(603)), None, None), true), "in-library");
        // An anime without its AniList id could be any season.
        let anime = m.simkl(Catalog::Anime, film(Some(603)), None, None);
        assert_eq!((anime.unchecked, status(&anime, true)), (true, "absent"));
        // Without the library nothing is offered, whatever is known.
        m.unchecked = true;
        assert_eq!(status(&m.simkl(Catalog::Movie, film(Some(604)), None, None), true), "absent");
    }

    #[test]
    fn simkl_names_its_lists_its_way() {
        let mut m = simkl_matcher(&[]);
        m.listed.insert(EntryId::Simkl(Catalog::Movie, 7), Bucket::Planning);
        let p = m.simkl(Catalog::Movie, film(None), None, None);
        assert_eq!((subtitle(&p).as_str(), list_add(&p)), ("2021 · Planning", ""));
        let soon = Pick { airing: Some("NOT_YET_RELEASED".into()), lead: Some("24 Dec · Movie".into()), ..p };
        assert_eq!(subtitle(&soon), "24 Dec · Movie · Planning");
    }
}
