//! One title from AniList's or Simkl's catalogue on a card, wherever it
//! shows: Discover, browsing, the search, a page's franchise.
//!
//! Simkl names most titles only by its own id. Those show at once, without
//! Request, and [`Matcher::learn`] matches them once their pages say who they
//! are.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use trackers::Ids;
use trackers::anilist::{Found, ListMedia, Title};
use trackers::simkl::{self, Catalog};

use super::scores::Known;
use super::{
    Bucket, EntryId, LibHit, LibraryIndex, LoadError, Request, Row, Target, first_request, format_of, library_by_season, match_media, match_title, movie_or_show,
};
use crate::tracking::{Host, Service};

/// The Add to Planning button of a title on no list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    Offer,
    Saving,
}

/// One title on a card.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub entry: EntryId,
    /// What a title of Simkl's is elsewhere, as far as that is known.
    pub ids: Ids,
    /// What kind of anime Simkl says it is: `tv`, `ova`, ...
    pub anime_type: Option<String>,
    pub title: String,
    /// Its names in other languages, as far as they are known.
    pub also: Vec<String>,
    pub year: Option<i32>,
    pub movie: bool,
    /// `MediaFormat`: "TV", "MOVIE", "OVA", ... Also for Simkl's anime.
    pub format: Option<String>,
    /// `MediaStatus`: "RELEASING", "NOT_YET_RELEASED", ...
    pub airing: Option<String>,
    pub episodes: Option<u32>,
    pub cover: Option<String>,
    pub hit: Option<LibHit>,
    pub target: Target,
    pub request: Request,
    /// The list it is on, if any.
    pub listed: Option<Bucket>,
    /// `None` once listed.
    pub plan: Option<Plan>,
    /// Everyone's average, 0 to 100.
    pub average: Option<u32>,
    /// The user's own score there, 1 to 100.
    pub own: Option<u32>,
    /// Leads the card's line: "Like Frieren" (For you), "Sequel" (a page's
    /// franchise), "24 Dec" (Coming soon).
    pub lead: Option<String>,
    /// The library couldn't be read, or it isn't known what to look for
    /// there: it may well have this, so no Request.
    pub unchecked: bool,
}

/// Whether a request for it is still held here.
pub type Held = Arc<dyn Fn(&Target) -> bool + Send + Sync>;

/// What titles are matched against, read once per load.
pub struct Matcher {
    pub library: LibraryIndex,
    /// The library couldn't be read, and `library` is empty.
    pub unchecked: bool,
    pub mapper: Option<animemap::Mapper>,
    /// The user's lists, as far as they are loaded.
    pub listed: HashMap<EntryId, Bucket>,
    /// The user's own scores of those, 1 to 100.
    pub scores: HashMap<EntryId, u32>,
    /// Requests made from the lists, so these cards agree.
    pub asked: HashMap<EntryId, (Request, Target)>,
    pub held: Held,
}

impl Matcher {
    /// Reads the library and the anime lists. `view`: what the loaded lists
    /// say ([`view_of`]). `held`: whether the request for a title is still held
    /// on this device. `favourite`: see [`library_index`].
    pub async fn load(app: &Arc<impl Host>, view: ListsView, held: Held, favourite: impl Fn(&LibHit) -> bool) -> Result<Matcher, LoadError> {
        let jf = app.jf().ok_or(LoadError::SignedOut)?;
        let (library, mapper) = library_by_season(app, &jf, false, favourite).await.map_err(LoadError::Jellyfin)?;
        let (listed, asked, scores) = view;
        Ok(Matcher { library, unchecked: false, mapper, listed, asked, scores, held })
    }

    /// Whether it knows all that tells an anime's seasons apart.
    pub fn is_whole(&self) -> bool {
        self.mapper.is_some() && !self.library.no_seasons && !self.library.no_episodes
    }

    /// For titles worth showing without the library, when that can't be read:
    /// nothing matches it, and nothing is said to be missing.
    pub fn bare((listed, asked, scores): ListsView, held: Held) -> Matcher {
        Matcher { library: LibraryIndex::default(), unchecked: true, mapper: None, listed, scores, asked, held }
    }

    /// [`Matcher::load`] for titles worth showing without the library: the
    /// [`Matcher::bare`] when that can't be read. `false`: match them again
    /// later.
    pub async fn load_or_bare(app: &Arc<impl Host>, view: ListsView, held: Held, favourite: impl Fn(&LibHit) -> bool, device: &str) -> (Matcher, bool) {
        match Matcher::load(app, view.clone(), held.clone(), favourite).await {
            Ok(m) => {
                let whole = m.is_whole();
                (m, whole)
            }
            Err(e) => {
                // The words also tell the load around this whether it can pass.
                log::warn!("couldn't read the library to match titles to: {}", e.text(device));
                (Matcher::bare(view, held), false)
            }
        }
    }

    pub fn pick(&self, found: Found, lead: Option<String>) -> Pick {
        let mut p = pick_of(found, lead, &self.listed, &self.library, self.mapper.as_ref(), &*self.held);
        // A list that is loaded also has what still waits to be sent.
        if self.listed.contains_key(&p.entry) {
            p.own = self.scores.get(&p.entry).copied();
        }
        p.unchecked = self.unchecked;
        self.with_asked(p)
    }

    fn with_asked(&self, mut p: Pick) -> Pick {
        if let Some((request, target)) = self.asked.get(&p.entry) {
            p.request = *request;
            p.target.or_known(target);
        }
        p
    }

    /// The same for a title of Simkl's. `known`: what its page said before.
    pub fn simkl(&self, catalog: Catalog, found: simkl::Found, known: Option<Known>, lead: Option<String>) -> Pick {
        let entry = EntryId::Simkl(catalog, found.id);
        let listed = self.listed.get(&entry).copied();
        let kind = found.anime_type.as_deref();
        let average = known.as_ref().map(|k| u32::from(k.score)).filter(|s| *s > 0).or(found.rating.map(|r| (r * 10.0).round() as u32));
        let mut p = Pick {
            entry,
            title: found.title.clone(),
            also: Vec::new(),
            year: found.year.and_then(|y| i32::try_from(y).ok()),
            movie: movie_or_show(catalog, kind) == Some(true),
            // Films are among themselves, or their line starts with it.
            format: format_of(kind),
            airing: None,
            episodes: None,
            cover: found.poster_url(),
            hit: None,
            target: Target::Search,
            request: Request::Missing,
            listed,
            plan: listed.is_none().then_some(Plan::Offer),
            average,
            own: self.scores.get(&entry).copied(),
            lead,
            unchecked: true,
            ids: found.ids,
            anime_type: found.anime_type,
        };
        match known {
            Some(k) => self.learn(&mut p, k.ids),
            None if knows_enough(&p) => self.learn(&mut p, Ids::default()),
            None => {}
        }
        self.with_asked(p)
    }

    /// Everything there is to know of `p`'s ids is in it and `ids`: it is
    /// looked up in the library.
    pub fn learn(&self, p: &mut Pick, ids: Ids) {
        let was = std::mem::take(&mut p.ids);
        p.ids = Ids {
            simkl: was.simkl.or(ids.simkl),
            tmdb: was.tmdb.or(ids.tmdb),
            tvdb: was.tvdb.or(ids.tvdb),
            imdb: was.imdb.or(ids.imdb),
            anilist: was.anilist.or(ids.anilist),
            mal: was.mal.or(ids.mal),
        };
        self.find(p);
    }

    /// Where `p` is on the user's lists, which couldn't be read before.
    /// Whether that changed.
    pub fn relist(&self, p: &mut Pick) -> bool {
        let Some(bucket) = self.listed.get(&p.entry).copied() else { return false };
        let own = self.scores.get(&p.entry).copied();
        let changed = p.listed != Some(bucket) || p.own != own;
        (p.listed, p.own, p.plan) = (Some(bucket), own, None);
        changed
    }

    /// Looks `p` up for the first time: the library couldn't be read before.
    pub fn find(&self, p: &mut Pick) {
        p.unchecked = self.unchecked;
        self.rematch(p);
        if p.request == Request::Missing {
            p.request = first_request(&p.target, &*self.held);
        }
    }

    /// Looks `p` up again after a load without the library. A title of
    /// Simkl's whose page has to be read for that first stays as it is.
    pub fn again(&self, p: &mut Pick) {
        if !p.unchecked {
            self.rematch(p);
        } else if knows_enough(p) {
            self.find(p);
        }
    }

    /// Looks `p` up in the library again, after a match was corrected.
    /// Whether that changed.
    pub fn rematch(&self, p: &mut Pick) -> bool {
        let hit = match p.entry {
            EntryId::AniList(id) => {
                let title = Title { english: Some(p.title.clone()), romaji: p.also.first().cloned(), ..Default::default() };
                let media = ListMedia { id, format: p.format.clone(), title, ..Default::default() };
                let (hit, target, _) = match_media(&media, &self.library, self.mapper.as_ref());
                if p.target == Target::Search {
                    p.target = target;
                }
                hit
            }
            // Not known enough of it to look.
            EntryId::Simkl(..) if p.unchecked && !self.unchecked => return false,
            EntryId::Simkl(catalog, id) => {
                let (hit, target, _) = match_title(catalog, id, p.anime_type.as_deref(), &p.ids, &self.library, self.mapper.as_ref());
                if p.target == Target::Search {
                    p.target = target;
                }
                hit
            }
        };
        let changed = hit != p.hit;
        p.hit = hit;
        changed
    }
}

/// Whether its ids are enough to look it up in the library. Simkl's anime are
/// told apart by their AniList id alone.
fn knows_enough(p: &Pick) -> bool {
    match p.entry {
        EntryId::AniList(_) => true,
        EntryId::Simkl(Catalog::Anime, _) => p.ids.anilist.is_some(),
        EntryId::Simkl(..) => p.ids.tmdb.is_some(),
    }
}

/// See [`Matcher`]'s `listed`, `asked` and `scores`.
pub type ListsView = (HashMap<EntryId, Bucket>, HashMap<EntryId, (Request, Target)>, HashMap<EntryId, u32>);

/// What a loaded list says about every title on it.
pub fn view_of(rows: &[Row]) -> ListsView {
    let listed = rows.iter().map(|r| (r.entry, r.bucket)).collect();
    let asked = rows
        .iter()
        .filter(|r| r.hit.is_none() && (r.request != Request::Missing || r.target != Target::Search))
        .map(|r| (r.entry, (r.request, r.target.clone())))
        .collect();
    let scores = rows.iter().filter_map(|r| Some((r.entry, r.score?))).collect();
    (listed, asked, scores)
}

fn bucket_of(found: &Found, listed: &HashMap<EntryId, Bucket>) -> Option<Bucket> {
    listed
        .get(&EntryId::AniList(found.media.id))
        .copied()
        .or_else(|| found.media_list_entry.as_ref().and_then(|e| e.status).map(Bucket::of))
}

pub fn pick_of(found: Found, lead: Option<String>, listed: &HashMap<EntryId, Bucket>, library: &LibraryIndex, mapper: Option<&animemap::Mapper>, held: impl Fn(&Target) -> bool) -> Pick {
    let bucket = bucket_of(&found, listed);
    let own = found.media_list_entry.as_ref().and_then(|e| e.score);
    let (hit, target, _) = match_media(&found.media, library, mapper);
    let m = found.media;
    let request = first_request(&target, held);
    Pick {
        entry: EntryId::AniList(m.id),
        ids: Ids::default(),
        anime_type: None,
        title: m.title.display().unwrap_or("Untitled").to_string(),
        also: super::names(&m.title).map(str::to_owned).collect(),
        year: m.year(),
        movie: m.is_movie(),
        cover: m.cover_url().map(str::to_owned),
        format: m.format,
        airing: m.status,
        episodes: m.episodes.filter(|n| *n > 0),
        average: m.average_score,
        own,
        hit,
        target,
        request,
        listed: bucket,
        plan: bucket.is_none().then_some(Plan::Offer),
        lead,
        unchecked: false,
    }
}

// ----- Presentation --------------------------------------------------------------------

/// "Movie", "OVA", ...; `None` for a plain TV show.
fn format_name(format: Option<&str>) -> Option<&'static str> {
    Some(match format? {
        "MOVIE" => "Movie",
        "OVA" => "OVA",
        "ONA" => "ONA",
        "SPECIAL" => "Special",
        "TV_SHORT" => "Short",
        "MUSIC" => "Music video",
        _ => return None,
    })
}

/// "2026 · Airing · On Planning", "2019 · Movie · Completed",
/// "Like Frieren · 2023", "Sequel · 2025 · On Planning".
pub fn subtitle(p: &Pick) -> String {
    let state = match p.airing.as_deref() {
        Some("RELEASING") => Some("Airing".to_string()),
        Some("NOT_YET_RELEASED") => Some("Upcoming".to_string()),
        Some("CANCELLED") => Some("Cancelled".to_string()),
        _ if p.movie => None,
        _ => p.episodes.map(|n| if n == 1 { "1 ep".to_string() } else { format!("{} eps", super::about::thousands(n)) }),
    };
    let year = p.year.map(|y| y.to_string());
    let listed = p.listed.map(|b| match (p.entry.on(), b) {
        (Service::AniList, Bucket::Planning) => "On Planning".to_string(),
        (service, other) => other.name_on(service).to_string(),
    });
    // The lead comes first, and the line has room for little else.
    if p.lead.is_some() {
        // A day to come has its year.
        let year = year.filter(|_| p.airing.is_none() || p.entry.on() == Service::AniList);
        return [p.lead.clone(), year, listed].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    }
    [year, format_name(p.format.as_deref()).map(str::to_owned), state, listed].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

pub fn list_add(p: &Pick) -> &'static str {
    match p.plan {
        Some(Plan::Offer) => "add",
        Some(Plan::Saving) => "adding",
        None => "",
    }
}

/// `Card.status` of a title.
pub fn status(p: &Pick, seerr: bool) -> &'static str {
    if p.hit.is_some() {
        return "in-library";
    }
    match p.request {
        Request::Requesting => "requesting",
        Request::Requested => "requested",
        Request::Missing if seerr && !p.unchecked => "missing",
        Request::Missing => "absent",
    }
}

// ----- Changes made here ---------------------------------------------------------------

/// Saves the service may not have known of yet when an answer left it.
const JUST_SAVED: Duration = Duration::from_secs(60);

/// What was changed of a title here; `None` is what wasn't.
struct Saved {
    entry: EntryId,
    /// The list it was put on, or `Some(None)` when it was taken off.
    listed: Option<Option<Bucket>>,
    /// The user's own score, or `Some(None)` when that was cleared.
    own: Option<Option<u32>>,
    at: Instant,
}

/// The changes made here a moment ago, for titles that were loading then.
/// After that the service knows best, also when the title was taken off the
/// list there.
#[derive(Default)]
pub struct JustSaved(Vec<Saved>);

impl JustSaved {
    pub const fn new() -> JustSaved {
        JustSaved(Vec::new())
    }

    /// Adds to what is known to be saved of `entry`.
    pub fn keep(&mut self, entry: EntryId, listed: Option<Option<Bucket>>, own: Option<Option<u32>>) {
        self.0.retain(|s| s.at.elapsed() < JUST_SAVED);
        let was = self.0.iter().position(|s| s.entry.same(entry)).map(|i| self.0.swap_remove(i));
        let (listed_was, own_was) = was.map_or((None, None), |s| (s.listed, s.own));
        self.0.push(Saved { entry, listed: listed.or(listed_was), own: own.or(own_was), at: Instant::now() });
    }

    /// Another account may sign in next: this one's saves aren't its.
    pub fn forget(&mut self, service: Service) {
        self.0.retain(|s| s.entry.on() != service);
    }

    /// Puts what was changed on a title that just loaded.
    pub fn apply(&self, p: &mut Pick) {
        let Some(saved) = self.0.iter().find(|s| s.at.elapsed() < JUST_SAVED && s.entry.same(p.entry)) else { return };
        if let Some(bucket) = saved.listed {
            p.listed = bucket;
            p.plan = bucket.is_none().then_some(Plan::Offer);
        }
        if let Some(own) = saved.own {
            p.own = own;
        }
    }
}

#[cfg(test)]
mod tests {
    use trackers::anilist::{ListRef, ListStatus};

    use super::*;

    fn found(id: u64, entry: Option<ListStatus>) -> Found {
        let media = ListMedia { id, ..Default::default() };
        Found { media, media_list_entry: entry.map(|status| ListRef { id: 1, status: Some(status), progress: None, score: None }), is_adult: false }
    }

    #[test]
    fn listed_picks_offer_no_planning() {
        let listed = HashMap::from([(EntryId::AniList(7), Bucket::Completed)]);
        let lib = LibraryIndex::default();
        let p = pick_of(found(7, None), None, &listed, &lib, None, |_| false);
        assert_eq!((p.listed, p.plan), (Some(Bucket::Completed), None));
        let p = pick_of(found(8, Some(ListStatus::Current)), None, &listed, &lib, None, |_| false);
        assert_eq!((p.listed, p.plan), (Some(Bucket::Watching), None));
        let p = pick_of(found(9, None), None, &listed, &lib, None, |_| false);
        assert_eq!((p.listed, p.plan), (None, Some(Plan::Offer)));
        assert_eq!(list_add(&p), "add");
    }
}
