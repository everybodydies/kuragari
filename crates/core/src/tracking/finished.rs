//! Which shows are finished and rated, for deleting downloads.

use super::*;

/// Where a show counts as done: Completed on the tracker's list and rated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    /// `None`: the whole show (Simkl); `Some(n)`: season `n` (AniList and
    /// MyAnimeList, which have one entry per season or cour).
    pub season: Option<i32>,
    pub service: &'static str,
}

/// The same title: any shared id.
pub(super) fn same_title(a: &Ids, b: &Ids) -> bool {
    (a.simkl.is_some() && a.simkl == b.simkl)
        || (a.tvdb.is_some() && a.tvdb == b.tvdb)
        || (a.tmdb.is_some() && a.tmdb == b.tmdb)
        || (a.imdb.is_some() && a.imdb == b.imdb)
        || (a.anilist.is_some() && a.anilist == b.anilist)
}

/// The saved sign-ins have been read (or there were none).
pub(super) static RESTORED: AtomicBool = AtomicBool::new(false);

/// Waits until the saved sign-ins have been read, for `most` at the longest.
/// Doesn't wait if tracking never started.
pub async fn restored(most: Duration) {
    let read = async {
        while TRACKER.get().is_some() && !RESTORED.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let _ = tokio::time::timeout(most, read).await;
}

/// Whether any service is connected. `None`: not known yet, the saved
/// sign-ins are still being read.
pub fn any_connected() -> Option<bool> {
    let t = TRACKER.get().filter(|_| RESTORED.load(Ordering::SeqCst))?;
    Some(Services::connected(t).any())
}

/// Whether the trackers say `series` is done: Completed and rated on
/// Simkl (the whole show), or on AniList or MyAnimeList for the season of each of
/// `seasons` (season number, one of its episodes). Services that aren't
/// connected, can't match the title or fail are left out.
pub async fn finished(app: &Arc<impl Host>, series: &Item, seasons: &[(i32, Item)]) -> Vec<Finished> {
    let Some(t) = TRACKER.get().cloned() else { return Vec::new() };
    let (simkl_c, anime) = (t.simkl(), Service::ANIME.map(|s| (s, t.anime_client(s))));
    let mut out = Vec::new();
    if let Some(c) = simkl_c {
        // Only an entry for the whole show can say the show is done. With
        // seasons matched by hand (or not tracked) Simkl has no say.
        let ids = match simkl_title(series, None) {
            _ if match_fixes::with(|f| f.simkl_by_season(&series.id)) => Ids::default(),
            SimklTitle::Auto(ids) | SimklTitle::Fixed { ids, season: None, .. } => ids,
            SimklTitle::Off | SimklTitle::Fixed { .. } => Ids::default(),
        };
        // Files are deleted on the answer: ask whether anything changed now.
        t.lookups.activities.clear();
        if !ids.is_empty()
            && t.simkl_activities(&c).await.is_some()
            && let Some(rated) = t.simkl_rated(&c, simkl::LookupKind::Show).await
            && rated.iter().any(|r| same_title(&r.ids, &ids))
        {
            match t.simkl_watch(&c, simkl::LookupKind::Show, &ids).await {
                Ok(w) if w.list.as_deref() == Some("completed") => {
                    out.push(Finished { season: None, service: "Simkl" });
                }
                Ok(_) => {}
                Err(e) => log::info!("simkl status of {}: {e}", series.name),
            }
        }
    }
    if anime.iter().any(|(_, c)| c.is_some()) {
        let mut entries: Vec<(i32, u64)> = Vec::new();
        for (season, ep) in seasons {
            // No fallback to season 1: its rating must not count for this season.
            if let Some(id) = anilist_id_matching(app, &t, series, Some(ep), false).await {
                entries.push((*season, id));
            }
        }
        let mut ids: Vec<u64> = entries.iter().map(|e| e.1).collect();
        ids.sort_unstable();
        ids.dedup();
        // Every season in one request, asked afresh: files are deleted on
        // the answer.
        let on = |s: Service, c: Option<anilist::Client>| {
            let ids = &ids;
            async move {
                let Some(c) = c.filter(|_| !ids.is_empty()) else { return Vec::new() };
                c.media_list_now(ids).await.unwrap_or_else(|e| {
                    log::info!("{} status of {}: {e}", s.name(), series.name);
                    Vec::new()
                })
            }
        };
        let [(first, a), (second, b)] = anime;
        let (a, b) = tokio::join!(on(first, a), on(second, b));
        for (service, media) in [(first, a), (second, b)] {
            let done = |id: u64| {
                media.iter().filter(|m| m.id == id).filter_map(|m| m.media_list_entry.as_ref()).any(|e| {
                    e.status == Some(ListStatus::Completed) && e.rated()
                })
            };
            out.extend(entries.iter().filter(|e| done(e.1)).map(|e| Finished { season: Some(e.0), service: service.name() }));
        }
    }
    out
}
