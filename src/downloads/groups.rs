//! Downloads by show and movie, and their artwork.

use super::*;

/// Gets the artwork that downloads lack, when the server can be reached.
pub(super) fn fill_missing_art(app: &AppRef) {
    let (Some(client), Some(list)) = (app.jf(), downloads()) else { return };
    let app2 = app.clone();
    app.spawn(async move { list.fill_art(&client).await }, move |w, got| {
        if got {
            refresh_ui(&app2, w, true);
        }
    });
}

/// The show's own poster, for an episode. (Its card may carry a still of an
/// episode instead.)
pub fn show_poster(e: &Entry) -> Option<slint::Image> {
    load_image(&art_dir(&e.item, Path::new(&e.file))?.join("poster.jpg"))
}

pub(super) fn load_image(path: &Path) -> Option<slint::Image> {
    path.exists().then(|| slint::Image::load_from_path(path).ok()).flatten()
}

/// The cards on the Shows and Movies tabs.
pub fn groups_of(list: &[Entry], no_room: &HashSet<String>, old: &[DownloadGroup]) -> (Vec<DownloadGroup>, Vec<DownloadGroup>) {
    let mut shows = Vec::new();
    let mut movies = Vec::new();
    let rules = rules();
    let on_list = watching::shows();
    let auto = |key: &str| menu_value(rules.get(key), on_list.contains(key)) != 0;
    for group in group(list, no_room, waiting(), auto) {
        let newer = newer_on_card(&group);
        let Group { series, entries, .. } = group;
        let mut g = DownloadGroup {
            id: group.key.as_str().into(),
            kind: if series { "series" } else { "movie" }.into(),
            title: group.title.into(),
            subtitle: group.subtitle.into(),
            newer: newer.into(),
            poster: Default::default(),
            has_poster: false,
            played: group.played,
            unsynced: group.unsynced,
            active: group.active,
            failed: group.failed,
            state: group.state.into(),
            progress: group.progress,
            watched: group.watched,
            unwatched: group.unwatched as i32,
            selected: false,
        };
        if let Some(o) = old.iter().find(|o| o.id == g.id && o.has_poster) {
            g.poster = o.poster.clone();
            g.has_poster = true;
        } else {
            let art = entries
                .iter()
                .find_map(|e| art_dir(&e.item, Path::new(&e.file)).and_then(|d| load_image(&d.join("poster.jpg"))))
                .or_else(|| entries.iter().find_map(|e| e.thumb.as_deref().and_then(|t| load_image(Path::new(t)))));
            if let Some(img) = art {
                g.poster = img;
                g.has_poster = true;
            }
        }
        if series { shows.push(g) } else { movies.push(g) }
    }
    (shows, movies)
}
