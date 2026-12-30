//! Searching for a title by hand, and moving waiting updates to a corrected
//! match (the Fix match sheet, `matches.rs`).

use super::*;
use crate::lists::about::thousands;

/// A title on a tracker: a search result, or what Kuragari matched by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackerTitle {
    pub id: u64,
    pub title: String,
    /// "TV · 2024 · 12 episodes"
    pub note: String,
    pub poster: Option<String>,
    pub episodes: Option<u32>,
    /// The entry is for one season of a show, not the whole of it.
    pub seasonal: bool,
}

/// "TV", "Movie", "OVA" for either tracker's format names.
pub(crate) fn format_name(format: &str) -> String {
    match format.to_ascii_uppercase().as_str() {
        "TV" => "TV".into(),
        "TV_SHORT" => "TV short".into(),
        "MOVIE" => "Movie".into(),
        "SPECIAL" => "Special".into(),
        "MUSIC" | "MUSIC VIDEO" => "Music video".into(),
        other => other.replace('_', " "),
    }
}

fn title_note(kind: Option<String>, year: Option<String>, episodes: Option<u32>) -> String {
    let count = episodes.filter(|n| *n > 1).map(|n| format!("{} episodes", thousands(n)));
    [kind, year, count].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

fn simkl_result(t: simkl::Title, movie: bool) -> TrackerTitle {
    let kind = match (t.catalog, t.anime_type.as_deref()) {
        (simkl::Catalog::Movie, _) => "Movie".to_owned(),
        (simkl::Catalog::Tv, _) => "Series".to_owned(),
        (simkl::Catalog::Anime, None | Some("tv")) => "Anime".to_owned(),
        (simkl::Catalog::Anime, Some(f)) => format!("Anime {}", if f.len() > 3 { format_name(f).to_lowercase() } else { format_name(f) }),
    };
    TrackerTitle {
        id: t.id,
        note: title_note(Some(kind), t.year.map(|y| y.to_string()), t.episodes),
        poster: t.poster_url(),
        episodes: t.episodes,
        seasonal: !movie && t.catalog == simkl::Catalog::Anime,
        title: t.title,
    }
}

/// The catalog of a saved pick, which only its note tells ([`simkl_result`]).
pub(super) fn noted_catalog(note: &str, show: bool) -> simkl::Catalog {
    match note.split(' ').next() {
        Some("Anime") => simkl::Catalog::Anime,
        _ if show => simkl::Catalog::Tv,
        _ => simkl::Catalog::Movie,
    }
}

/// The services that are connected.
pub fn connected_services() -> Services {
    TRACKER.get().map_or(Services::NONE, |t| Services::connected(t))
}

/// Without a client for anime.
const NO_ANIME_LIST: &str = "Connect AniList or MyAnimeList in Settings first.";

/// Titles matching `text` for `item` (a movie or series), best first.
/// `anilist`: AniList's, which are MyAnimeList's too.
pub async fn search_titles(anilist: bool, movie: bool, text: &str) -> Result<Vec<TrackerTitle>, String> {
    let t = TRACKER.get().ok_or("Tracking isn't running.")?;
    if anilist {
        let c = anilist_client().ok_or(NO_ANIME_LIST)?;
        let found = c.search_anime(text, 30).await.map_err(|e| describe(Service::AniList, &e))?;
        return Ok(found
            .into_iter()
            .map(|f| TrackerTitle {
                id: f.media.id,
                title: f.media.title.display().unwrap_or("Untitled").to_owned(),
                note: title_note(f.media.format.as_deref().map(format_name), f.media.year().map(|y| y.to_string()), f.media.episodes),
                poster: f.media.cover_url().map(str::to_owned),
                episodes: f.media.episodes,
                seasonal: !movie,
            })
            .collect());
    }
    let c = t.simkl().ok_or("Connect Simkl in Settings first.")?;
    let kind = if movie { simkl::LookupKind::Movie } else { simkl::LookupKind::Show };
    let found = c.search(kind, text).await.map_err(|e| describe(Service::Simkl, &e))?;
    Ok(found.into_iter().map(|t| simkl_result(t, movie)).collect())
}

/// What Kuragari (AniList and MyAnimeList) or Simkl matches `item` to without a
/// correction. `first`: the first episode of the season it is about.
pub async fn automatic_match(app: &Arc<impl Host>, anilist: bool, item: &Item, first: Option<&Item>) -> Result<Option<TrackerTitle>, String> {
    let t = TRACKER.get().ok_or("Tracking isn't running.")?;
    let movie = item.kind == ItemKind::Movie;
    if anilist {
        let first_service = t.first_anime();
        let c = t.anime_client(first_service).ok_or(NO_ANIME_LIST)?;
        let (ep, series) = match (movie, first) {
            (true, _) => (item, None),
            (false, Some(ep)) => (ep, Some(item)),
            (false, None) => return Ok(None),
        };
        let job = automatic_anilist(app, t, &mut Looked::default(), ep, series, None, app.jf().as_ref())
            .await
            .map_err(|e| e.to_string())?;
        let Some(job) = job else { return Ok(None) };
        let m = match t.anilist_media(first_service, &c, job.media_id).await {
            Ok(m) => m,
            Err(e) if matches!(*e, trackers::Error::NotFound(_)) => return Ok(None),
            Err(e) => return Err(describe(Service::AniList, &e)),
        };
        return Ok(Some(TrackerTitle {
            id: m.id,
            title: m.title.display().unwrap_or("Untitled").to_owned(),
            note: title_note(m.format.as_deref().map(format_name), None, m.episodes),
            poster: None,
            episodes: m.episodes,
            seasonal: !movie,
        }));
    }
    let c = t.simkl().ok_or("Connect Simkl in Settings first.")?;
    let kind = if movie { simkl::LookupKind::Movie } else { simkl::LookupKind::Show };
    let mut ids = ids_of(item);
    if !movie {
        // A series' AniList id names its first season only.
        ids.anilist = None;
    }
    let found = c.title_for(kind, &ids).await.map_err(|e| describe(Service::Simkl, &e))?;
    Ok(found.map(|t| simkl_result(t, movie)))
}

/// What of `title` (its page) a corrected match changes.
pub struct Corrected<'a> {
    pub title: &'a Item,
    /// The movie, or the episodes the correction is about.
    pub items: &'a [Item],
    /// The season it is about; `None` for a movie.
    pub season: Option<u32>,
    /// The match on AniList, which MyAnimeList goes by too. Otherwise
    /// Simkl's.
    pub anilist: bool,
    /// The entry it went by before. On Simkl `None` is the automatic match,
    /// on AniList that it isn't known.
    pub before: Option<u64>,
    /// The AniList entry it goes by now, if there is one and it is known.
    pub now: Option<u64>,
    /// A rating waiting for the old entry goes with it.
    pub ratings: bool,
}

/// A match was corrected: updates still waiting go where they belong now.
pub fn match_changed(app: &Arc<impl Host>, c: &Corrected) {
    let Some(t) = TRACKER.get() else { return };
    if let Err(e) = resend(app.store(), c, account(app)) {
        log::warn!("couldn't move the waiting updates of {}: {e}", c.title.name);
    }
    t.wake.notify_one();
    refresh_sync_status(app, t);
}

/// Points waiting watched updates and ratings at the match in effect now
/// (or drops them, when it isn't tracked), and lets what was sent be sent
/// again when it is watched again. `account`: the Jellyfin account signed in.
pub(super) fn resend(store: &store::Store, c: &Corrected, account: Option<(String, String)>) -> store::Result<()> {
    if c.anilist && c.now != c.before {
        drop_completion(store, c)?;
    }
    let services: &[Service] = if c.anilist { &Service::ANIME } else { &[Service::Simkl] };
    services.iter().try_for_each(|s| resend_to(store, *s, c, &account))
}

fn resend_to(store: &store::Store, service: Service, c: &Corrected, account: &Option<(String, String)>) -> store::Result<()> {
    let item_of = |p: &serde_json::Value| {
        let id = p.get("item_id")?.as_str()?;
        c.items.iter().find(|i| i.id == id)
    };
    // The title's rating under the entry it went by.
    let rated = |p: &serde_json::Value, rate: &serde_json::Value| {
        let entry = if c.anilist { rate.get("media_id") } else { rate.get("ids").and_then(|i| i.get("simkl")) };
        p.get("item_id").and_then(|v| v.as_str()) == Some(c.title.id.as_str())
            && entry.and_then(|v| v.as_u64()) == c.before
    };
    // Those waiting for Jellyfin, which one going there must not undo.
    store.allow_again(SERVICE_LATER, |p| item_of(p).is_some())?;
    let later: HashMap<String, LaterJob> = store
        .pending(usize::MAX)?
        .into_iter()
        .filter(|p| p.service == SERVICE_LATER)
        .filter_map(|p| Some((p.dedupe_key.clone(), p.payload_as().ok()?)))
        .collect();
    store.revise(
        service.as_str(),
        |p| match p.get("rate") {
            Some(rate) => c.ratings && rated(p, rate),
            None => item_of(p).is_some(),
        },
        |old| {
            if old.payload.get("rate").is_some() {
                return revised_rating(c, service, old).into_iter().collect();
            }
            item_of(&old.payload).map(|i| revised_watch(c, service, old, i, &later, account)).unwrap_or_default()
        },
    )
}

fn revised<P: Serialize>(service: &str, dedupe_key: String, job: &P) -> Option<store::Revised> {
    Some(store::Revised { service: service.to_owned(), dedupe_key, payload: serde_json::to_value(job).ok()? })
}

fn revised_rating(c: &Corrected, service: Service, old: &store::PendingUpdate) -> Option<store::Revised> {
    if c.anilist {
        let mut job = old.payload_as::<RateJob<AniListRate>>().ok()?;
        job.rate.media_id = c.now?;
        // Counted in the old entry. Watching is right to go on from, while
        // Completed would take no more episodes.
        if c.now != c.before {
            job.rate.watched_to = job.rate.watched_to.map(|_| 0);
        }
        return revised(&old.service, anilist_rate_key(service, job.rate.media_id), &job);
    }
    let mut job = old.payload_as::<RateJob<SimklRate>>().ok()?;
    let (ids, title, year) = match simkl_title(c.title, c.season) {
        SimklTitle::Off => return None,
        SimklTitle::Auto(ids) => (ids, c.title.name.clone(), year_of(c.title)),
        SimklTitle::Fixed { ids, title, .. } => (ids, title, None),
    };
    job.rate = SimklRate { ids, title, year, ..job.rate };
    revised(&old.service, simkl_rate_key(&job.item_id, &job.rate.ids), &job)
}

fn revised_watch(c: &Corrected, service: Service, old: &store::PendingUpdate, item: &Item, later: &HashMap<String, LaterJob>, account: &Option<(String, String)>) -> Vec<store::Revised> {
    let series = (item.kind == ItemKind::Episode).then_some(c.title);
    if !c.anilist {
        let was = old.payload_as::<SimklJob>().ok();
        let rewatch = was.as_ref().and_then(|j| j.rewatch);
        let watched_at = was.and_then(|j| j.media.watched_at).or(u64::try_from(old.created_at).ok());
        return simkl_jobs(item, series)
            .into_iter()
            .filter_map(|(key, media)| {
                let media = MediaRef { watched_at, ..media };
                let job = SimklJob { item_id: item.id.clone(), label: label_of(item), media, rewatch };
                revised(&old.service, dedupe_key(Service::Simkl, &watch_id(&key, rewatch)), &job)
            })
            .collect();
    }
    let was = old.payload_as::<AniListJob>().ok();
    let rewatch = was.as_ref().and_then(|j| j.rewatch);
    let watched_at = was.and_then(|j| j.watched_at).or(Some(old.created_at));
    if let Some(choice) = anilist_fix(item, series) {
        let job = anilist_from_fix(item, &choice).map(|j| AniListJob { watched_at, rewatch, ..j });
        return job
            .and_then(|j| revised(&old.service, dedupe_key(service, &watch_id(&item.id, rewatch)), &j))
            .into_iter()
            .collect();
    }
    // The automatic match takes a lookup: like an episode finished offline.
    let mut job = LaterJob {
        item_id: item.id.clone(),
        label: label_of(item),
        item: item.clone(),
        simkl: false,
        anilist: service == Service::AniList,
        mal: service == Service::MyAnimeList,
        finished_at: watched_at,
        accepted: true,
        rewatch,
        account: account.clone(),
        away_since: None,
    };
    // One that waits for others too stays one.
    let both = later_key(&watch_id(&item.id, rewatch));
    let key = if later.contains_key(&both) { both } else { job.key() };
    if let Some(l) = later.get(&key) {
        let on = job.services().or(l.services());
        job = job.with(on);
        job.finished_at = l.finished_at.or(watched_at);
        job.account = l.account.clone().or(job.account);
    }
    revised(SERVICE_LATER, key, &job).into_iter().collect()
}

/// The Simkl updates of a finished item and their queue keys. The file's
/// first episode keeps the item's own; the rest of a multi-episode file get
/// theirs.
pub(super) fn simkl_jobs(item: &Item, series: Option<&Item>) -> Vec<(String, MediaRef)> {
    let episodes = match simkl_fix(item, series) {
        Some(fix) => simkl_from_fix(item, &fix),
        None => simkl_episodes(item, series),
    };
    let first = episodes.first().and_then(|m| m.episode);
    episodes
        .into_iter()
        .map(|m| match m.episode {
            Some(e) if m.episode != first => (format!("{}#e{e}", item.id), m),
            _ => (item.id.clone(), m),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_pick_keeps_its_catalog() {
        let note = |catalog| {
            let found = simkl::Title { id: 1, catalog, title: "Meridian".into(), year: Some(2019), episodes: Some(36), anime_type: None, poster: None };
            simkl_result(found, false).note
        };
        assert_eq!(note(simkl::Catalog::Tv), "Series · 2019 · 36 episodes");
        assert_eq!(noted_catalog(&note(simkl::Catalog::Tv), true), simkl::Catalog::Tv);
        assert_eq!(noted_catalog(&note(simkl::Catalog::Anime), true), simkl::Catalog::Anime);
    }
}
