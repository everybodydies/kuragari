//! The page of an anime the library lacks, on the Details screen: what
//! AniList says about it, with Seerr's Request, Add to Planning, the
//! trailer and where it streams. Its franchise and what people recommend
//! alongside it open the same way, or play from the library.
//!
//! The last few pages are kept, so Back is instant; what happens to a
//! title (a request, a save) reaches them too (see [`super::picks`]).

use slint::ModelRc;
use kuragari_core::away::says_gone;
use kuragari_core::lists::about::{self, About, relation_name, relation_rank};
use kuragari_core::lists::parts::Part;
use kuragari_core::lists::picks::Plan;
use trackers::anilist::AnimePage;

use super::picks::{Matcher, Pick, cards, list_add, status};
use super::*;
use crate::extras::Face;
use crate::hop::{self, FromAniList, ToSimkl};
use crate::tracking::{StatusLine, is_on_mal_too};
use crate::{Anime, AnimeLink, Card, TrackerLine};

/// How long a kept page is shown before it is read again.
const TTL: Duration = Duration::from_secs(30 * 60);
const KEPT: usize = 8;

/// Bumped by every page that starts to load.
static GEN: AtomicU64 = AtomicU64::new(0);
/// Bumped by every corrected match.
static MATCHES: AtomicU64 = AtomicU64::new(0);
/// Bumped each time MyAnimeList is asked: only its last answer counts.
static MAL_ASKED: AtomicU64 = AtomicU64::new(0);
/// The pages opened last, newest at the end.
static PAGES: Mutex<Vec<Kept>> = Mutex::new(Vec::new());

struct Kept {
    at: Instant,
    /// As AniList gave it.
    page: AnimePage,
    /// It is what was last known: AniList is asked again when it opens.
    old: bool,
    /// The library could be read, so what it has is marked (and no match
    /// was corrected since).
    matched: bool,
    main: Pick,
    /// Episodes watched, when it is on a list.
    progress: u32,
    /// The user's own score, 1 to 100.
    score: Option<u32>,
    /// Its entry on Simkl, and whether Simkl said (it may have none).
    hop: Option<ToSimkl>,
    hop_known: bool,
    /// Where that stands since a save, with the score there: the lists have
    /// no row for it until they are read again.
    saved: Option<(OnList, Option<u32>)>,
    /// Where it stands on MyAnimeList, once that said so. Shown only beside
    /// AniList's: see [`is_on_mal_too`].
    mal: Option<StatusLine>,
    related: Vec<Pick>,
    recommended: Vec<Pick>,
    about: About,
}

const CLOSEST: &str = "Simkl has no entry of its own for this one. This is the closest.";

fn page_id(id: u64) -> String {
    format!("al:{id}")
}

/// The AniList id of the page on screen, if it is one of these.
pub(super) fn shown(w: &AppWindow) -> Option<u64> {
    anilist_id(&w.global::<AppState>().get_details().id)
}

fn with_kept<T>(id: u64, f: impl FnOnce(&mut Kept) -> T) -> Option<T> {
    PAGES.lock().ok()?.iter_mut().find(|p| p.main.entry == EntryId::AniList(id)).map(f)
}

/// Whether `id`'s page is still known: signing out of AniList forgets it,
/// and its buttons would do nothing.
pub fn kept(id: u64) -> bool {
    with_kept(id, |_| ()).is_some()
}

/// Whether the anime of `id`'s page is a film.
pub(crate) fn is_film(id: u64) -> bool {
    with_kept(id, |k| k.main.movie) == Some(true)
}

/// Whether the anime of `id`'s page is a film, when it is on no list.
pub(super) fn on_no_list(id: u64) -> Option<bool> {
    with_kept(id, |k| k.main.listed.is_none().then_some(k.main.movie)).flatten()
}

/// What its main button is about: a card's status, or "refused" when the
/// account can't request it.
fn request_of(status: &'static str, movie: bool) -> &'static str {
    if status == "missing" && !crate::requests::may_request(movie) { "refused" } else { status }
}

/// What Seerr is asked, to open the anime of the page `card_id` there.
pub(crate) fn wanted(card_id: &str) -> Option<Wanted> {
    with_kept(anilist_id(card_id)?, |k| Wanted::from(&k.main))
}

/// Puts the links to the entries on Simkl and MyAnimeList in `a`.
fn link(a: &mut Anime, k: &Kept) {
    let hop = k.hop.filter(|_| crate::tracking::simkl_client().is_some());
    a.other = if hop.is_some() { "Simkl" } else { "" }.into();
    a.other_url = hop.map(|h| trackers::simkl::web_url(h.to.0, h.to.1)).unwrap_or_default().into();
    a.other_note = if hop.is_some_and(|h| h.closest) { CLOSEST } else { "" }.into();
    a.mal_url = mal_line(k).map(|l| l.url.as_str()).unwrap_or_default().into();
}

/// Shows or hides that link on the open page, and where the anime stands
/// there. Simkl is asked for the entry once the page is up; if it doesn't
/// answer, the next time it is shown.
pub(super) fn show_hop(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let Some(id) = shown(w).filter(|_| !st.get_details_loading()) else { return };
    let mut a = st.get_anime();
    let before = a.other_url.clone();
    let Some(known) = with_kept(id, |k| {
        link(&mut a, k);
        k.hop_known
    }) else {
        return;
    };
    if a.other_url != before {
        st.set_anime(a);
        refresh_head(w, id);
    }
    // Where it stands there is on them.
    if mine::on_both() {
        shelf::want_lists(app, w, Service::Simkl);
    }
    let Some(simkl) = crate::tracking::simkl_client().filter(|_| !known) else { return };
    let from = with_kept(id, |k| FromAniList {
        id,
        movie: k.main.movie,
        prequel: k.related.iter().find(|p| p.lead.as_deref() == Some("Prequel")).and_then(|p| p.entry.anilist()),
        tmdb: match k.main.target {
            Target::Tmdb { media_type, id, .. } => u64::try_from(id).ok().map(|id| (media_type == "movie", id)),
            Target::Search => None,
        },
    });
    let Some(from) = from else { return };
    again::begin(app, again::Part::Hop);
    let (app2, matches) = (app.clone(), MATCHES.load(Ordering::SeqCst));
    let asked = async move { hop::to_simkl(&simkl, crate::tracking::anilist_client().as_ref(), from).await.inspect_err(note) };
    app.spawn(noting(asked), move |w, (answer, missed)| {
        if shown(w) == Some(id) {
            again::settle(&app2, again::Part::Hop, missed, move |app, w| {
                if shown(w) == Some(id) {
                    show_hop(app, w);
                }
            });
        }
        match answer {
            // A correction made meanwhile may say otherwise.
            Ok(hop) if MATCHES.load(Ordering::SeqCst) == matches => {
                with_kept(id, |k| (k.hop, k.hop_known) = (hop, true));
                if shown(w) == Some(id) {
                    show_hop(&app2, w);
                }
            }
            Ok(_) => {}
            Err(e) => log::info!("Simkl's entry for an anime: {e}"),
        }
    });
}

/// Asks MyAnimeList where the anime of the open page stands there, if it is
/// used beside AniList. What was known stays until it answers.
pub(crate) fn ask_mal(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let Some(id) = shown(w).filter(|id| !st.get_details_loading() && is_on_mal_too(EntryId::AniList(*id))) else { return };
    let Some(movie) = with_kept(id, |k| k.main.movie) else { return };
    again::begin(app, again::Part::Trackers);
    let asked = MAL_ASKED.fetch_add(1, Ordering::SeqCst) + 1;
    let (app2, app3) = (app.clone(), app.clone());
    app.spawn(noting(async move { crate::tracking::mal_line(&app2, id, movie).await }), move |w, (stand, missed)| {
        if MAL_ASKED.load(Ordering::SeqCst) != asked {
            return;
        }
        if let Some(stand) = stand {
            with_kept(id, |k| {
                k.mal = said_by_mal(k.mal.take(), stand);
                offer_planning(k);
            });
        }
        if shown(w) == Some(id) {
            again::settle(&app3, again::Part::Trackers, missed, move |app, w| {
                if shown(w) == Some(id) {
                    ask_mal(app, w);
                }
            });
            if is_on_mal_too(EntryId::AniList(id)) {
                show_mal(w, id);
            } else {
                // AniList was switched off meanwhile: its line is the main one.
                refresh_head(w, id);
            }
        }
    });
}

/// Puts MyAnimeList's line on the open page. The others stay as they are: they
/// may say more than is kept, such as that it is watched again.
fn show_mal(w: &AppWindow, id: u64) {
    let st = w.global::<AppState>();
    let shown = st.get_tracker_lines();
    let on_mal = crate::tracking::Service::MyAnimeList.name();
    with_kept(id, |k| {
        let mut a = st.get_anime();
        link(&mut a, k);
        a.plan = list_add(&k.main).into();
        st.set_anime(a);
        let mut lines: Vec<_> = shown.iter().filter(|l| l.service != on_mal).collect();
        if let Some(line) = mal_line(k) {
            lines.insert(1.min(lines.len()), crate::extras::tracker_row(line));
        }
        if let Some(new) = crate::app::sync_model(&shown, lines, |l| l.id.clone()) {
            st.set_tracker_lines(new);
        }
    });
}

/// Add to Planning is for an anime on neither AniList's lists nor
/// MyAnimeList's.
fn offer_planning(k: &mut Kept) {
    if k.main.plan != Some(Plan::Saving) {
        let listed = k.main.listed.is_some() || k.mal.as_ref().is_some_and(|l| l.state != "none");
        k.main.plan = (!listed).then_some(Plan::Offer);
    }
}

/// MyAnimeList's line after its answer: what was `known` stays if there was
/// none.
fn said_by_mal(known: Option<StatusLine>, stand: crate::tracking::Stand) -> Option<StatusLine> {
    if !stand.silent {
        return stand.line;
    }
    let score = stand.rated.or(known.as_ref().and_then(|l| l.score));
    // Without an answer a line only has the change that waits.
    stand.line.map(|l| StatusLine { score: l.score.or(score), ..l }).or(known.map(|l| StatusLine { score, ..l }))
}

/// The entry of `id` on MyAnimeList was changed here: its page says so too.
pub(crate) fn set_mal(id: u64, line: &StatusLine) {
    with_kept(id, |k| {
        if let Some(l) = &mut k.mal {
            (l.state, l.label, l.score) = (line.state, line.label.clone(), line.score.or(l.score));
        }
        offer_planning(k);
    });
}

/// It was given another score there with the Rate button.
pub(crate) fn set_mal_score(id: u64, score: Option<u8>) {
    with_kept(id, |k| {
        if let Some(l) = &mut k.mal {
            l.score = Some(score);
        }
    });
}

/// Whether [`start`] shows `id`'s page at once, without asking AniList.
pub(crate) fn ready(id: u64) -> bool {
    with_kept(id, |k| !k.old && k.at.elapsed() < TTL) == Some(true)
}

pub(super) fn each(f: &mut dyn FnMut(&mut Pick)) {
    if let Ok(mut pages) = PAGES.lock() {
        for p in pages.iter_mut() {
            f(&mut p.main);
            p.related.iter_mut().chain(&mut p.recommended).for_each(&mut *f);
        }
    }
}

/// The page's rows; none while the Details screen shows something else.
pub(super) fn models(w: &AppWindow) -> Vec<ModelRc<Card>> {
    if shown(w).is_none() {
        return Vec::new();
    }
    let st = w.global::<AppState>();
    vec![st.get_collection(), st.get_similar()]
}

/// A match was corrected: the kept pages are read again when next opened.
pub(super) fn invalidate() {
    MATCHES.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut pages) = PAGES.lock() {
        for p in pages.iter_mut() {
            p.matched = false;
            // The old one does until Simkl was asked again.
            p.hop_known = false;
        }
    }
}

pub(super) fn clear(w: &AppWindow) {
    GEN.fetch_add(1, Ordering::SeqCst);
    [again::Part::TitleMatch, again::Part::Hop].into_iter().for_each(again::done);
    if shown(w).is_some() {
        // Titles of the library have the same part.
        again::done(again::Part::Trackers);
        again::done(again::Part::Title);
    }
    // A page still loading won't get its answer now.
    let st = w.global::<AppState>();
    if shown(w).is_some() && st.get_details_loading() {
        st.set_details_loading(false);
        super::show_details_error(&st, ANILIST_NOT_CONNECTED);
    }
    if let Ok(mut p) = PAGES.lock() {
        p.clear();
    }
}

// ----- Wording -------------------------------------------------------------------------

/// Its line for MyAnimeList, while that has one beside AniList's.
fn mal_line(k: &Kept) -> Option<&StatusLine> {
    k.mal.as_ref().filter(|_| is_on_mal_too(k.main.entry))
}

/// Where it stands on AniList, as on a library page, on MyAnimeList, and on
/// Simkl unless anime is only on AniList. Its pills open the list editor.
fn tracker_lines(k: &Kept) -> Vec<TrackerLine> {
    let p = &k.main;
    // AniList was switched off since: MyAnimeList's is the main one now.
    let main = match &k.mal {
        Some(l) if p.entry.named_on() == crate::tracking::Service::MyAnimeList => crate::extras::tracker_row(l),
        _ => tracker_line(p.entry, p.listed, k.progress, p.episodes, k.score),
    };
    let mal = mal_line(k).map(crate::extras::tracker_row);
    let simkl = p.entry.anilist().filter(|_| mine::on_both()).and_then(mine::on_simkl_list);
    let same = k.hop.filter(|h| !h.closest).map(|h| EntryId::Simkl(h.to.0, h.to.1));
    // An entry with more parts than this one: its editor would be about
    // another part on AniList, so the pill opens it on Simkl.
    let whole = || {
        let (catalog, id) = hop::whole(&p.entry.card_id())?;
        let r = mine::simkl_row(EntryId::Simkl(catalog, id))?;
        let line = tracker_line(r.entry, Some(r.bucket), r.progress, r.episodes, r.score);
        Some(TrackerLine { id: Default::default(), url: trackers::simkl::web_url(catalog, id).into(), ..line })
    };
    let saved = || same.zip(k.saved).map(|(entry, (now, score))| tracker_line(entry, Some(now.bucket), now.progress, None, score));
    let on_none = || match mine::together() {
        // On AniList's pill the editor puts it there.
        true => Some(TrackerLine { service: "Simkl".into(), id: Default::default(), ..tracker_line(p.entry, None, 0, None, None) }),
        // There it has an editor of its own, once Simkl said what it is.
        false => same.map(|entry| tracker_line(entry, None, 0, None, None)),
    };
    let simkl = simkl.and_then(|row| match row {
        Some(r) => Some(tracker_line(r.entry, Some(r.bucket), r.progress, r.episodes, r.score)),
        None => whole().or_else(saved).or_else(on_none),
    });
    std::iter::once(main).chain(mal).chain(simkl).collect()
}

fn tracker_line(entry: EntryId, listed: Option<Bucket>, progress: u32, episodes: Option<u32>, score: Option<u32>) -> TrackerLine {
    let (state, name) = match listed {
        Some(Bucket::Watching) => ("watching", "Watching"),
        Some(Bucket::Planning) => ("planned", "Planning"),
        Some(Bucket::Completed) => ("completed", "Completed"),
        Some(Bucket::Paused) => ("paused", "Paused"),
        Some(Bucket::Dropped) => ("dropped", "Dropped"),
        None => ("none", "Not on your list"),
    };
    let count = matches!(listed, Some(Bucket::Watching | Bucket::Paused | Bucket::Dropped)) && progress > 0;
    let label = match episodes {
        Some(total) if count => format!("{name} · {progress} of {total}"),
        None if count => format!("{name} · {progress} watched"),
        _ => name.to_owned(),
    };
    TrackerLine {
        service: entry.named_on().name().into(),
        state: state.into(),
        label: label.into(),
        id: entry.card_id().into(),
        url: Default::default(),
        scope: Default::default(),
        score: super::bubble(entry.named_on().name(), score.filter(|_| listed.is_some())).into(),
    }
}

// ----- Showing -------------------------------------------------------------------------

fn anime(k: &Kept, seerr: bool) -> Anime {
    let (library_id, library_kind) = k.main.hit.as_ref().map(|h| (h.id.as_str(), h.kind)).unwrap_or_default();
    let mut a = Anime {
        id: k.main.entry.card_id().into(),
        service: k.main.entry.named_on().name().into(),
        request: request_of(status(&k.main, seerr), k.main.movie).into(),
        plan: list_add(&k.main).into(),
        trailer: k.about.trailer.as_str().into(),
        url: k.main.entry.url().into(),
        library_id: library_id.into(),
        library_kind: library_kind.into(),
        note: hop::note(&k.main.entry.card_id()).into(),
        genre_key: "genre:".into(),
        genres: model(k.about.genres.iter().map(|g| g.as_str().into()).collect()),
        streams: model(k.about.streams.iter().map(|s| AnimeLink { name: s.site.as_str().into(), url: s.url.as_str().into() }).collect()),
        ..Default::default()
    };
    link(&mut a, k);
    a
}

/// Other services count for anime now: the kept pages are read again when next
/// opened.
pub(super) fn outdate() {
    if let Ok(mut pages) = PAGES.lock() {
        pages.iter_mut().for_each(|p| p.old = true);
    }
}

/// Simkl's lists changed, or whether they count for anime: the open page says
/// so too.
pub(super) fn refresh_open(w: &AppWindow) {
    if let Some(id) = shown(w) {
        refresh_head(w, id);
    }
}

/// The head of `id`'s page, if it is on screen, after a save.
pub(super) fn refresh_head(w: &AppWindow, id: u64) {
    if shown(w) != Some(id) {
        return;
    }
    let st = w.global::<AppState>();
    with_kept(id, |k| {
        let mut a = st.get_anime();
        a.plan = list_add(&k.main).into();
        link(&mut a, k);
        st.set_anime(a);
        // In place: the pill keeps the focus it has or gets back.
        if let Some(new) = crate::app::sync_model(&st.get_tracker_lines(), tracker_lines(k), |l| l.id.clone()) {
            st.set_tracker_lines(new);
        }
    });
}

/// The episodes watched of `id`'s page, after its editor saved, and the
/// `score` if that changed.
pub(super) fn set_entry(id: u64, progress: u32, score: Option<Option<u8>>) {
    with_kept(id, |k| k.progress = progress);
    if let Some(score) = score {
        set_score(id, score);
    }
}

/// `entry` on Simkl was saved, or taken off its lists: the pages of the same
/// anime say so.
pub(super) fn set_simkl(entry: EntryId, now: Option<OnList>, score: Option<Option<u8>>) {
    let Ok(mut pages) = PAGES.lock() else { return };
    for p in pages.iter_mut().filter(|p| p.hop.is_some_and(|h| !h.closest && EntryId::Simkl(h.to.0, h.to.1).same(entry))) {
        let before = p.saved.and_then(|(_, score)| score);
        p.saved = now.map(|n| (n, score.map_or(before, |s| s.map(u32::from))));
    }
}

pub(super) fn set_score(id: u64, score: Option<u8>) {
    with_kept(id, |k| k.score = score.map(u32::from));
}

/// The Request button of `id`'s page, if it is on screen.
pub(super) fn set_status(w: &AppWindow, id: u64, status: &str) {
    let status = if status == "missing" { request_of("missing", is_film(id)) } else { status };
    let st = w.global::<AppState>();
    let mut a = st.get_anime();
    if anilist_id(&a.id) == Some(id) {
        a.request = status.into();
        st.set_anime(a);
    }
}

/// Fills the Details screen, already blanked for this page.
fn render(app: &AppRef, w: &AppWindow, id: u64) {
    let st = w.global::<AppState>();
    let seerr = st.get_seerr_enabled();
    let page = page_id(id);
    let filled = with_kept(id, |k| {
        let mut d = st.get_details();
        d.kind = "anime".into();
        d.title = k.main.title.as_str().into();
        d.meta = k.about.meta.as_str().into();
        d.overview = k.about.overview.as_str().into();
        st.set_details(d);
        st.set_anime(anime(k, seerr));
        st.set_tracker_lines(model(tracker_lines(k)));
        st.set_facts(model(crate::extras::to_facts(k.about.facts.clone())));
        st.set_based_on(crate::extras::to_based_on(k.about.based_on.clone()));
        let (related, mut datas) = cards(&k.related, seerr);
        let (recommended, more) = cards(&k.recommended, seerr);
        datas.extend(more);
        st.set_collection_name("Related".into());
        st.set_collection(model(related));
        st.set_similar(model(recommended));
        (datas, k.main.cover.clone(), k.about.clone())
    });
    let Some((datas, cover, about)) = filled else { return };
    st.set_details_loading(false);
    if let Some(next) = about.next {
        crate::airing::show(w, &page, next);
    }
    let faces = about.faces.into_iter().map(|(name, role, image)| Face { name, role, image }).collect();
    crate::extras::show_faces(app, w, &page, faces);
    crate::extras::load_anime_friends(app, w, id);
    crate::library::load_details_image(app, page.clone(), cover, true);
    crate::library::load_details_image(app, page, about.banner, false);
    load_card_images(app, &datas, models);
    show_hop(app, w);
    ask_mal(app, w);
}

/// Opens the page of `id`. Should the library have it after all, the page
/// offers to open it there.
pub fn open(app: &AppRef, w: &AppWindow, id: u64) {
    hop::opened(&page_id(id));
    app.push(w, Route::Anime { id });
    crate::library::after_leaving(app, w, move |app, w| {
        start(app, w, id);
        crate::library::note_opened(w);
    });
}

/// F5: reads the page again under what it shows.
pub fn reload(app: &AppRef, w: &AppWindow, id: u64) {
    with_kept(id, |k| k.old = true);
    again::quietly(true, || start(app, w, id));
}

/// Loads the page of `id` on the Details screen (again, on Try again or
/// Back). A page opened a moment ago shows at once.
pub fn start(app: &AppRef, w: &AppWindow, id: u64) {
    let generation = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    // By itself: what shows stays until there is more, also the page as it was
    // last known, whose link to Simkl may be on its way.
    let by_itself = again::begin(app, again::Part::Title);
    if !by_itself {
        again::done(again::Part::Hop);
        again::done(again::Part::Trackers);
        crate::library::take_details(w, &page_id(id));
    }
    again::begin(app, again::Part::TitleMatch);
    if ready(id) {
        again::done(again::Part::Title);
        again::done(again::Part::TitleMatch);
        render(app, w, id);
        // A match was corrected since, or not everything was there to match.
        if with_kept(id, |k| k.matched) != Some(true) {
            match_again(app, id);
        }
        return;
    }
    let (app2, app3) = (app.clone(), app.clone());
    app.spawn(noting(async move { read(&app2, id).await }), move |w, (result, missed)| {
        if !is_open(w, id, generation) {
            return;
        }
        // With the page there, what was missed is the library's part of it.
        let (unread, unmatched) = if result.is_ok() { (None, missed) } else { (missed, None) };
        again::settle(&app3, again::Part::Title, unread, move |app, w| {
            if is_open(w, id, generation) {
                start(app, w, id);
            }
        });
        again::settle(&app3, again::Part::TitleMatch, unmatched, move |app, _| match_again(app, id));
        // Until here it may have shown as it was known before.
        let st = w.global::<AppState>();
        let waiting = st.get_details_loading();
        match result {
            Ok(mut loaded) => {
                super::show_details_error(&st, "");
                let kept = &mut loaded.kept;
                let same = !waiting
                    && with_kept(id, |k| {
                        let same = k.page == kept.page && k.matched == kept.matched;
                        if same {
                            // It stays on screen, with its link to Simkl.
                            (kept.hop, kept.hop_known, kept.saved) = (k.hop.take(), k.hop_known, k.saved);
                        }
                        same
                    }) == Some(true);
                keep_loaded(loaded);
                if same {
                    ask_mal(&app3, w);
                } else {
                    render(&app3, w, id);
                }
            }
            Err(e) if waiting => {
                let away = !missed.is_some_and(|m| m.is_limit());
                show_last_known(&app3, id, generation, Some(Failed { error: said(&e, missed), away }));
            }
            // Nothing shows but why, which may be another reason by now.
            Err(e) if !st.get_details_error().is_empty() => super::show_details_error(&st, &said(&e, missed)),
            Err(e) if !by_itself && !says_gone(&e) => app3.toast(said(&e, missed), true),
            Err(e) => late::page_failed(&app3, w, &said(&e, missed)),
        }
    });
    let app2 = app.clone();
    app.after(PATIENCE, move |w| {
        if is_open(w, id, generation) && w.global::<AppState>().get_details_loading() {
            show_last_known(&app2, id, generation, None);
        }
    });
}

/// No other page opened since, here or on the server's side.
fn is_open(w: &AppWindow, id: u64, generation: u64) -> bool {
    GEN.load(Ordering::SeqCst) == generation && shown(w) == Some(id)
}

/// Why AniList's page didn't load.
struct Failed {
    error: String,
    /// Not just for as long as AniList asked to wait.
    away: bool,
}

/// Shows the page as it was last known, while AniList is asked or because it
/// `failed`.
fn show_last_known(app: &AppRef, id: u64, generation: u64, failed: Option<Failed>) {
    let (app2, app3) = (app.clone(), app.clone());
    let read = async move {
        let anilist = crate::tracking::anilist_client().ok_or(ANILIST_NOT_CONNECTED)?.last_known();
        read_from(&app2, &anilist, id).await
    };
    app.spawn(read, move |w, result| {
        let st = w.global::<AppState>();
        // The answer came first.
        if !is_open(w, id, generation) || !st.get_details_loading() {
            return;
        }
        match (result, failed) {
            (Ok(mut loaded), failed) => {
                loaded.kept.old = true;
                keep_loaded(loaded);
                render(&app3, w, id);
                if let Some(f) = failed {
                    app3.toast(f.error, true);
                }
            }
            (Err(_), Some(f)) => {
                let why = move |w: &AppWindow| {
                    if is_open(w, id, generation) {
                        let st = w.global::<AppState>();
                        st.set_details_loading(false);
                        super::show_details_error(&st, &f.error);
                    }
                };
                // Simkl's page of it does while AniList is away.
                match mine::simkl_of(&app3, id).filter(|_| f.away && mine::on_both()) {
                    Some(simkl) => {
                        let app = app3.clone();
                        let instead = move |w: &AppWindow, id_there: &str| {
                            is_open(w, id, generation) && app.replace(w, &Route::Anime { id }, Route::Title { id: id_there.to_owned() })
                        };
                        crate::titles::stand_in(&app3, simkl.card_id(), instead, why);
                    }
                    None => why(w),
                }
            }
            (Err(_), None) => {}
        }
    });
}

/// The library couldn't be read with `id`'s page, or a match was corrected
/// since: finds its titles there now. They stay where they are.
fn match_again(app: &AppRef, id: u64) {
    again::begin(app, again::Part::TitleMatch);
    let (view, matches) = (picks::lists_view(Service::AniList), MATCHES.load(Ordering::SeqCst));
    let (app2, app3) = (app.clone(), app.clone());
    app.spawn(noting(async move { picks::matcher(&app2, view).await }), move |w, (matcher, missed)| {
        if shown(w) != Some(id) || MATCHES.load(Ordering::SeqCst) != matches {
            return;
        }
        again::settle(&app3, again::Part::TitleMatch, missed, move |app, _| match_again(app, id));
        let matcher = match matcher {
            Ok(m) => m,
            Err(e) => {
                log::info!("the library for an anime page, again: {e}");
                return;
            }
        };
        let st = w.global::<AppState>();
        let seerr = st.get_seerr_enabled();
        let datas = with_kept(id, |k| {
            for p in std::iter::once(&mut k.main).chain(&mut k.related).chain(&mut k.recommended) {
                matcher.find(p);
            }
            k.matched = missed.is_none();
            st.set_anime(anime(k, seerr));
            let (related, mut datas) = cards(&k.related, seerr);
            let (recommended, more) = cards(&k.recommended, seerr);
            datas.extend(more);
            super::set_cards(&st.get_collection(), related, |m| st.set_collection(m));
            super::set_cards(&st.get_similar(), recommended, |m| st.set_similar(m));
            datas
        });
        load_card_images(&app3, &datas.unwrap_or_default(), models);
    });
}

/// A page AniList answered with, not shown yet.
pub(crate) struct Loaded {
    kept: Kept,
    /// `MATCHES` when it was asked for.
    matches: u64,
}

impl Kept {
    fn part(&self) -> Part {
        Part::of(&self.main, &self.related)
    }
}

impl Loaded {
    pub fn part(&self) -> Part {
        self.kept.part()
    }
}

/// The same of a page that shows at once.
pub(crate) fn part(id: u64) -> Option<Part> {
    if ready(id) { with_kept(id, |k| k.part()) } else { None }
}

/// Asks AniList for the page of `id`.
pub(crate) async fn read(app: &AppRef, id: u64) -> Result<Loaded, String> {
    let anilist = crate::tracking::anilist_client().ok_or(ANILIST_NOT_CONNECTED)?;
    read_from(app, &anilist, id).await
}

async fn read_from(app: &AppRef, anilist: &trackers::anilist::Client, id: u64) -> Result<Loaded, String> {
    let matches = MATCHES.load(Ordering::SeqCst);
    let view = picks::lists_view(Service::AniList);
    let ((matcher, whole), page) = tokio::join!(picks::matcher_or_bare(app, view), anilist.anime_page(id));
    let page = page.map_err(|e| match e {
        trackers::Error::NotFound(_) => "AniList no longer has this title.".to_string(),
        e => anilist_error(&e),
    })?;
    Ok(Loaded { kept: keep(page, &matcher, whole), matches })
}

fn keep_loaded(Loaded { mut kept, matches }: Loaded) {
    kept.matched &= MATCHES.load(Ordering::SeqCst) == matches;
    picks::carry_over(std::iter::once(&mut kept.main).chain(&mut kept.related).chain(&mut kept.recommended));
    if let Ok(mut pages) = PAGES.lock() {
        if let Some(i) = pages.iter().position(|p| p.main.entry == kept.main.entry) {
            // MyAnimeList is asked anew: its pill stays until then.
            kept.mal = pages.remove(i).mal.or(kept.mal);
        }
        if pages.len() >= KEPT {
            pages.remove(0);
        }
        pages.push(kept);
    }
}

/// Shows a page read with [`read`], on a Details screen that is already
/// `id`'s.
pub(crate) fn show(app: &AppRef, w: &AppWindow, loaded: Loaded) {
    GEN.fetch_add(1, Ordering::SeqCst);
    [again::Part::Title, again::Part::TitleMatch, again::Part::Hop, again::Part::Trackers].into_iter().for_each(again::done);
    let Some(id) = loaded.kept.main.entry.anilist() else { return };
    crate::library::take_details(w, &page_id(id));
    let whole = loaded.kept.matched;
    keep_loaded(loaded);
    render(app, w, id);
    if !whole {
        match_again(app, id);
    }
}

fn keep(mut page: AnimePage, matcher: &Matcher, matched: bool) -> Kept {
    let (about, whole) = (about::of_anilist(&page), page.clone());
    page.related.sort_by_key(|r| relation_rank(&r.relation));
    let entry = page.found.media_list_entry.clone();
    let of_mal = entry.as_ref().is_some_and(|e| e.is_from_mal()) && is_on_mal_too(EntryId::AniList(page.found.media.id));
    let mut main = matcher.pick(page.found, None);
    // It is on MyAnimeList's list and on none of AniList's, whose line this
    // isn't then. MyAnimeList says the rest once it is asked.
    let (entry, mal) = if of_mal { (None, entry.map(|e| line_on_mal(&main, &e))) } else { (entry, None) };
    if of_mal {
        (main.listed, main.own) = (None, None);
    }
    Kept {
        at: Instant::now(),
        page: whole,
        old: false,
        matched,
        main,
        progress: entry.as_ref().and_then(|e| e.progress).unwrap_or(0),
        score: entry.and_then(|e| e.score),
        hop: None,
        hop_known: false,
        saved: None,
        mal,
        related: page.related.into_iter().map(|r| matcher.pick(r.found, Some(relation_name(&r.relation)))).collect(),
        recommended: page.recommended.into_iter().map(|f| matcher.pick(f, None)).collect(),
        about,
    }
}

fn line_on_mal(p: &Pick, e: &trackers::anilist::ListRef) -> StatusLine {
    let on = crate::tracking::Service::MyAnimeList;
    let (state, label) = crate::tracking::anilist_standing(Some(e.status), e.progress, p.episodes);
    let score = e.score.and_then(|s| u8::try_from(s).ok());
    StatusLine { service: on.name(), state, label, entry: p.entry.card_id_on(on), url: p.entry.page_on(on), score: Some(score), ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracking::Stand;

    #[test]
    fn a_silent_myanimelist_keeps_its_line() {
        let line = |state, score| StatusLine { service: "MyAnimeList", state, score, ..Default::default() };
        let known = || Some(line("planned", Some(Some(70))));
        let silent = || Stand::silent("MyAnimeList", "mal:7".into(), None);
        assert_eq!(said_by_mal(known(), silent()), known());
        // A new score waits for it.
        let rated = Stand { rated: Some(Some(90)), ..silent() };
        assert_eq!(said_by_mal(known(), rated), Some(line("planned", Some(Some(90)))));
        assert_eq!(said_by_mal(None, silent()), None);
        // A new list waits for it: the score is as it was.
        let paused = Stand::silent("MyAnimeList", "mal:7".into(), Some(line("paused", None)));
        assert_eq!(said_by_mal(known(), paused), Some(line("paused", Some(Some(70)))));
        assert_eq!(said_by_mal(known(), Stand::said("MyAnimeList", None)), None, "it doesn't have the anime");
        let now = line("watching", Some(None));
        assert_eq!(said_by_mal(known(), Stand::said("MyAnimeList", Some(now.clone()))), Some(now));
    }
}
