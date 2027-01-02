//! What the airing schedule and the lists share with the queue:
//! changes made there reach the waiting updates.

use super::*;

/// Refresh, by hand: AniList itself is asked next time, whatever was kept.
pub fn refresh_anilist(what: anilist::Refresh) {
    if let Some(t) = TRACKER.get() {
        t.refresh_anilist(what);
    }
}

/// The client that reads anime: of AniList's list with what is on
/// MyAnimeList's added to it, or of the only one there is. To change
/// something, see [`anime_client`].
pub fn anilist_client() -> Option<anilist::Client> {
    TRACKER.get()?.reading()
}

/// The client that changes the anime list of `s`, if that is connected.
pub fn anime_client(s: Service) -> Option<anilist::Client> {
    TRACKER.get()?.anime_client(s)
}

/// Whether a change made to AniList's entry goes to MyAnimeList too.
pub fn mal_goes_along() -> bool {
    let on = anime_on().among(connected_services());
    on.together && on.anilist && on.mal
}

/// Where the user has anime, with the connected services only.
pub fn anime_now() -> crate::my_list::AnimeOn {
    let connected = connected_services();
    if connected.any() { anime_on().among(connected) } else { anime_on() }
}

/// The connected services with the user's anime that keep it by season, the
/// one whose entry is shown first at the front.
pub fn anime_services() -> Vec<Service> {
    let Some(t) = TRACKER.get() else { return Vec::new() };
    let on = anime_on().among(Services::connected(t));
    Service::ANIME.into_iter().filter(|s| on.services().has(*s) && t.connected(*s)).collect()
}

/// The signed-in Simkl client, if Simkl is connected.
pub fn simkl_client() -> Option<simkl::Client> {
    TRACKER.get()?.simkl()
}

/// The next episode of an AniList entry, from the same answer as the page's
/// status and rating.
pub async fn anilist_next_airing(id: u64) -> Result<Option<anilist::Coming>, Arc<trackers::Error>> {
    let Some(t) = TRACKER.get() else { return Ok(None) };
    let Some(c) = t.anime_client(t.first_anime()).or_else(anilist_client) else { return Ok(None) };
    Ok(t.anilist_media(t.first_anime(), &c, id).await?.coming)
}

/// An entry of `s` was changed outside the queue (Add to Planning).
pub fn anilist_saved(s: Service, entry: &anilist::MediaListEntry) {
    if let Some(t) = TRACKER.get() {
        t.anilist_saved(s, entry);
    }
}

/// An entry was changed in the list editor. What it says now stands: a rated
/// season isn't completed behind it.
pub fn anilist_edited(app: &Arc<impl Host>, s: Service, entry: &anilist::MediaListEntry) {
    drop_completions_of(app, s, entry.media_id);
    drop_anilist_change(app, s, entry.media_id);
    rewatch_edited(app.store(), s, entry);
    anilist_saved(s, entry);
}

/// The entry says something else now, so completing it doesn't wait any more,
/// and what was sent before may be watched again.
pub(super) fn drop_completions_of(app: &Arc<impl Host>, s: Service, media_id: u64) {
    match drop_waiting(app.store(), s, |p| is_completion(p) && p["media_id"] == media_id) {
        Ok(0) => {}
        Ok(_) => {
            if let Some(t) = TRACKER.get() {
                refresh_sync_status(app, t);
            }
        }
        Err(e) => log::warn!("drop the completion of an edited entry on {}: {e}", s.name()),
    }
    allow_anilist_again(app.store(), s, media_id);
}

/// The entry was changed by hand, so an episode sent in the last day has to
/// go out again when it is watched again.
pub(super) fn allow_anilist_again(store: &store::Store, s: Service, media_id: u64) {
    crate::errors::log_failure("letting an edited entry be updated again", store.allow_again(s.as_str(), |p| p["media_id"] == media_id));
}

/// An entry was taken off the list in the list editor. What still waits to
/// be sent about it (an episode watched, a rating) would put it back, so it
/// is dropped.
pub fn anilist_removed(app: &Arc<impl Host>, s: Service, media_id: u64) {
    drop_anilist_change(app, s, media_id);
    gone_from_anilist(app, s, media_id);
}

/// [`anilist_removed`], but a list change that waits stays: it may be what
/// takes the entry off.
pub(super) fn gone_from_anilist(app: &Arc<impl Host>, s: Service, media_id: u64) {
    let Some(t) = TRACKER.get() else { return };
    t.keep_entry(s, media_id, None);
    if s == t.first_anime() || anilist::mal_only(media_id).is_some() {
        announce(Change::AniListRemoved(media_id));
    } else {
        announce(Change::AniListEntries);
    }
    match drop_anilist_jobs(app.store(), s, media_id) {
        Ok(0) => {}
        Ok(_) => refresh_sync_status(app, t),
        Err(e) => log::warn!("drop what waits for an entry removed from {}: {e}", s.name()),
    }
    allow_anilist_again(app.store(), s, media_id);
}

/// Takes everything about the entry `media_id` off the queue.
pub(super) fn drop_anilist_jobs(store: &store::Store, s: Service, media_id: u64) -> store::Result<usize> {
    drop_waiting(store, s, |p| p["media_id"] == media_id || p["rate"]["media_id"] == media_id)
}

/// A [`SeasonCheck`] or [`CompleteJob`].
pub(super) fn is_completion(p: &serde_json::Value) -> bool {
    p.get("season").is_some() || p.get("complete").is_some()
}

/// Takes the updates of `s` that `about` picks by their entry off the queue,
/// those waiting for Jellyfin included.
pub(super) fn drop_waiting(store: &store::Store, s: Service, about: impl Fn(&serde_json::Value) -> bool) -> store::Result<usize> {
    let ours = |p: &store::PendingUpdate| {
        p.service == s.as_str() || (p.service == SERVICE_LATER && p.payload["mal"].as_bool().unwrap_or(false) == (s == Service::MyAnimeList))
    };
    let mut dropped = 0;
    for p in store.pending(usize::MAX)? {
        if ours(&p) && about(&p.payload) {
            store.mark_done(p.id)?;
            dropped += 1;
        }
    }
    Ok(dropped)
}

/// The list editor set the score of `media_id` (`None`: cleared, or gone
/// with the entry). A rating still waiting to be sent would undo that, so it
/// is dropped.
pub fn anilist_scored(app: &Arc<impl Host>, s: Service, media_id: u64, score: Option<u8>) {
    let Some(t) = TRACKER.get() else { return };
    let key = anilist_rate_key(s, media_id);
    keep_score(app.store(), &key, score);
    match app.store().pending_by_key(&key) {
        Ok(Some(p)) => {
            if let Err(e) = app.store().mark_done(p.id) {
                log::warn!("drop a replaced rating on {}: {e}", s.name());
            }
            refresh_sync_status(app, t);
        }
        Ok(None) => {}
        Err(e) => log::warn!("look for a replaced rating on {}: {e}", s.name()),
    }
}

/// A title on Simkl, as the list editor knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimklTitleRef {
    pub simkl: u64,
    pub film: bool,
    pub seasons: Seasons,
    pub ids: Ids,
}

/// What of its show an entry is. Simkl keeps an anime's seasons apart, all
/// under the show's ids elsewhere.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Seasons {
    #[default]
    All,
    One(u32),
    Unknown,
}

impl SimklTitleRef {
    /// Whether something sent to Simkl under `ids` reaches this title: about
    /// `season`, or about the show, which means its first one. Ids of a film
    /// and a show can be the same number.
    pub(super) fn is(&self, film: bool, ids: &Ids, season: Option<u32>) -> bool {
        if let Some(id) = ids.simkl {
            return id == self.simkl;
        }
        let both = |a: Option<u64>, b: Option<u64>| a.is_some() && a == b;
        let own = &self.ids;
        let here = match self.seasons {
            Seasons::All => true,
            Seasons::One(n) => season.unwrap_or(1) == n,
            Seasons::Unknown => false,
        };
        both(own.anilist, ids.anilist)
            || both(own.mal, ids.mal)
            || (film == self.film && here && (both(own.tvdb, ids.tvdb) || both(own.tmdb, ids.tmdb) || (own.imdb.is_some() && own.imdb == ids.imdb)))
    }
}

/// An entry was changed in the list editor. A rating still waiting would undo
/// a new `scored`, and anything waiting would put one `removed` back, so
/// those are dropped. A waiting list change stays: see [`drop_simkl_change`]
/// for when all of the edit is in.
pub fn simkl_edited(app: &Arc<impl Host>, title: &SimklTitleRef, scored: bool, removed: bool) {
    let Some(t) = TRACKER.get() else { return };
    t.lookups.forget_simkl();
    if scored || removed {
        t.lookups.rated.clear();
        match drop_simkl_jobs(app.store(), title, removed) {
            Ok(0) => {}
            Ok(_) => refresh_sync_status(app, t),
            Err(e) => log::warn!("drop what waits for an edited Simkl entry: {e}"),
        }
    }
    // As for AniList: see [`allow_anilist_again`].
    let again = app.store().allow_again(store::SERVICE_SIMKL, |p| SimklJob::deserialize(p).is_ok_and(|j| is_watched_part(title, &j)));
    crate::errors::log_failure("letting an edited title be updated again", again);
}

/// A title was put on a Simkl list outside the editor: what was looked up
/// before may say it is on none.
pub fn simkl_added() {
    if let Some(t) = TRACKER.get() {
        t.lookups.forget_simkl();
    }
}

/// Whether `job` says that something of `title` was watched.
pub(super) fn is_watched_part(title: &SimklTitleRef, job: &SimklJob) -> bool {
    title.is(job.media.kind == trackers::MediaKind::Movie, &job.media.ids, job.media.season)
}

/// Takes the ratings of a title off the queue, or `all` about it.
pub(super) fn drop_simkl_jobs(store: &store::Store, title: &SimklTitleRef, all: bool) -> store::Result<usize> {
    let mut dropped = 0;
    for p in store.pending(usize::MAX)? {
        if p.service != store::SERVICE_SIMKL {
            continue;
        }
        let about = if p.payload.get("rate").is_some() {
            p.payload_as::<RateJob<SimklRate>>().is_ok_and(|j| title.is(!j.rate.show, &j.rate.ids, None))
        } else {
            all && p.payload_as::<SimklJob>().is_ok_and(|j| is_watched_part(title, &j))
        };
        if about {
            store.mark_done(p.id)?;
            dropped += 1;
        }
    }
    Ok(dropped)
}

/// The anime id lists, loaded once; `None` when they can't be loaded.
pub async fn anime_mapper(app: &Arc<impl Host>) -> Option<animemap::Mapper> {
    let t = TRACKER.get()?.clone();
    t.mapper(&anime_lists_dir(app)).await.inspect_err(|_| crate::again::note_unanswered()).ok()
}

/// Whether a movie or series of the library is anime, as far as that is known
/// without asking anyone: by what Jellyfin says, by a match corrected by hand, or by
/// the anime lists if they are loaded. Never a collection, which has the genres of its
/// titles.
pub fn known_anime(title: &Item) -> bool {
    if !matches!(title.kind, ItemKind::Movie | ItemKind::Series) {
        return false;
    }
    let ids = ids_of(title);
    // TMDB has no genre for it.
    let drawn = title.genres.iter().any(|g| g.eq_ignore_ascii_case("animation"));
    let japanese = title.production_locations.iter().any(|l| l.eq_ignore_ascii_case("japan"));
    if says_anime(title) || (drawn && japanese) || ids.anilist.is_some() || title.provider_id("AniDB").is_some() {
        return true;
    }
    if match_fixes::with(|f| f.is_anime(&title.id)) {
        return true;
    }
    let Some(mapper) = TRACKER.get().and_then(|t| t.loaded_mapper()) else { return false };
    let (tvdb, tmdb) = (parse_id(title, "Tvdb"), parse_id(title, "Tmdb"));
    match title.kind {
        ItemKind::Movie => mapper.resolve_movie(tmdb, imdb_id(title).as_deref()).is_some(),
        ItemKind::Series => !mapper.series_of_show(tvdb, tmdb).is_empty(),
        _ => false,
    }
}

/// Where a library episode is on AniList: the entry `wanted` accepts and its
/// number there. A correction (Fix match) decides alone; otherwise
/// Jellyfin's own AniList ids and the anime lists are asked in turn. The
/// lists win where they count anew: Jellyfin's id for a series doesn't know
/// that AniList splits its season in two.
/// `episodes`: all of the series', for absolute numbering.
pub fn anilist_place(
    mapper: &animemap::Mapper,
    item: &Item,
    series: &Item,
    episodes: &[Item],
    wanted: impl Fn(u64) -> bool,
) -> Option<(u64, u32)> {
    let job = match anilist_fix(item, Some(series)) {
        Some(choice) => anilist_from_fix(item, &choice).filter(|j| wanted(j.media_id)),
        None => {
            let from_lists = |absolute| anilist_from_mapper(mapper, item, Some(series), absolute);
            let listed = from_lists(season_one_absolute(item)).or_else(|| {
                let season = positive(item.parent_index_number).filter(|s| *s > 1)?;
                from_lists(Some(absolute_episode(episodes, season, last_episode(item)?)?))
            });
            let own = ids_of(item).anilist.is_some();
            let split = |j: &AniListJob| {
                let by = lists_or_series_id(mapper, item, Some(series), Some(j.clone()), listed.clone());
                by.is_some_and(|by| (by.media_id, by.episode) != (j.media_id, j.episode))
            };
            anilist_from_provider(item, Some(series))
                .filter(|j| own || !split(j))
                .filter(|j| wanted(j.media_id))
                .or(listed.filter(|j| wanted(j.media_id)))
        }
    }?;
    Some((job.media_id, job.episode))
}

/// The AniList entry a movie or series page is about (see
/// [`anilist_id_for`]): `episode` is the one Play starts.
pub async fn anilist_id_of(app: &Arc<impl Host>, item: &Item, episode: Option<&Item>) -> Option<u64> {
    let t = TRACKER.get()?.clone();
    anilist_id_for(app, &t, item, episode).await
}
