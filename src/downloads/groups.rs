//! Downloads by show and movie, and their artwork.

use std::cell::Cell;

use super::*;

/// Gets the artwork that downloads lack, when the server can be reached.
pub(super) fn fill_missing_art(app: &AppRef) {
    let (Some(client), Some(list)) = (app.jf(), downloads()) else { return };
    let app2 = app.clone();
    app.spawn(async move { list.fill_art(&client).await }, move |w, got| {
        if got {
            refresh_ui(&app2, w);
        }
    });
}

/// The show's own poster, for an episode. (Its card may carry a still of an
/// episode instead.)
pub fn show_poster(e: &Entry) -> Option<slint::Image> {
    load_image(&poster_path(e)?)
}

pub(crate) fn load_image(path: &Path) -> Option<slint::Image> {
    path.exists().then(|| slint::Image::load_from_path(path).ok()).flatten()
}

/// The first rows of a tab, whose posters are read soon after the start.
const FIRST_POSTERS: usize = 30;

/// So many posters are read at once, and shown together: each time some arrive,
/// the window is drawn again.
const POSTERS_AT_ONCE: usize = 24;

/// The cards whose posters are to be read, in order, and where each may be.
#[derive(Default)]
struct Posters {
    waiting: Vec<(String, Vec<PathBuf>)>,
    /// Some are being read.
    busy: bool,
}

impl Posters {
    /// These come first. What was known of them may be old: a download gets its
    /// file, and with it a poster, while others are read.
    fn want(&mut self, mut now: Vec<(String, Vec<PathBuf>)>) {
        let ids: HashSet<&str> = now.iter().map(|(id, _)| id.as_str()).collect();
        self.waiting.retain(|(id, _)| !ids.contains(id.as_str()));
        now.append(&mut self.waiting);
        self.waiting = now;
    }

    /// The next ones to read, unless some are.
    fn next(&mut self) -> Vec<(String, Vec<PathBuf>)> {
        if self.busy {
            return Vec::new();
        }
        let next: Vec<_> = self.waiting.drain(..self.waiting.len().min(POSTERS_AT_ONCE)).collect();
        self.busy = !next.is_empty();
        next
    }

    /// Those were read, and these `found`. One that was asked for again meanwhile
    /// is only read once more if that brought nothing.
    fn done<T>(&mut self, found: &[(String, T)]) {
        self.busy = false;
        self.waiting.retain(|(id, _)| found.iter().all(|(f, _)| f != id));
    }
}

thread_local! {
    /// The posters of all cards are wanted, not only the first ones: the
    /// Downloads screen was opened, or Home shows the downloads.
    static ALL_POSTERS: Cell<bool> = const { Cell::new(false) };
    static POSTERS: RefCell<Posters> = RefCell::default();
    /// The posters read so far, by show or movie.
    static LOADED: RefCell<HashMap<String, slint::Image>> = RefCell::default();
}

/// The cards of all downloads are about to be seen.
pub(super) fn posters_wanted() {
    ALL_POSTERS.set(true);
}

/// Reads them now, unless that has begun.
pub fn read_all_posters(app: &AppRef, w: &AppWindow) {
    if !ALL_POSTERS.replace(true) {
        fill_groups(app, w, &visible_entries());
    }
}

/// Where the poster saved with a download is.
pub(super) fn poster_path(e: &Entry) -> Option<PathBuf> {
    Some(art_dir(&e.item, Path::new(&e.file))?.join("poster.jpg"))
}

/// Where a card's picture may be saved, best first: its own poster, else a still
/// of one of its episodes.
fn poster_files(entries: &[&Entry]) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = entries.iter().filter_map(|e| poster_path(e)).collect();
    // Most often one folder for all of a show.
    files.dedup();
    files.extend(entries.iter().filter_map(|e| Some(PathBuf::from(e.thumb.as_deref()?))));
    files
}

/// Reads the posters that these cards of both tabs lack off the UI thread:
/// there can be hundreds. They show as they arrive.
pub(super) fn load_posters(app: &AppRef, list: &[Entry], cards: [&[DownloadGroup]; 2]) {
    let all = ALL_POSTERS.get();
    let lacks = |(at, g): &(usize, &DownloadGroup)| !g.has_poster && (all || *at < FIRST_POSTERS);
    let mut bare: Vec<(usize, &DownloadGroup)> = cards.iter().flat_map(|c| c.iter().enumerate()).filter(lacks).collect();
    if bare.is_empty() {
        return;
    }
    // The first rows of both tabs before the rest.
    bare.sort_by_key(|(at, _)| *at);
    let of: HashMap<&str, Vec<&Entry>> = grouped(list).into_iter().collect();
    let files = bare.into_iter().filter_map(|(_, g)| Some((g.id.to_string(), poster_files(of.get(g.id.as_str())?))));
    // What waits for its download has none.
    let wanted = files.filter(|(_, files)| !files.is_empty()).collect();
    POSTERS.with_borrow_mut(|p| p.want(wanted));
    read_next_posters(app);
}

/// Forgets the posters of what isn't in the list any more.
pub(super) fn forget_posters(list: &[Entry]) {
    let there: HashSet<&str> = list.iter().map(|e| group_key_ref(&e.item)).collect();
    LOADED.with_borrow_mut(|l| l.retain(|key, _| there.contains(key.as_str())));
}

fn read_next_posters(app: &AppRef) {
    let next = POSTERS.with_borrow_mut(Posters::next);
    if next.is_empty() {
        return;
    }
    let app2 = app.clone();
    let read = async move {
        let reading: Vec<_> = next
            .into_iter()
            .map(|(id, files)| {
                let read = move || files.iter().filter(|f| has_picture(f)).find_map(|f| crate::images::read_saved(f));
                (id, tokio::task::spawn_blocking(read))
            })
            .collect();
        let mut found = Vec::new();
        for (id, picture) in reading {
            // A picture that makes the decoder panic is one that isn't there.
            if let Ok(Some(picture)) = picture.await {
                found.push((id, picture));
            }
        }
        found
    };
    app.spawn(read, move |w, found| {
        POSTERS.with_borrow_mut(|p| p.done(&found));
        for (id, picture) in found {
            show_card_poster(w, &id, picture.into_image());
        }
        read_next_posters(&app2);
    });
}

/// Puts a poster on the card of a show or movie, on the Downloads screen and on
/// Home.
fn show_card_poster(w: &AppWindow, id: &str, poster: slint::Image) {
    LOADED.with_borrow_mut(|l| l.insert(id.to_string(), poster.clone()));
    let st = w.global::<AppState>();
    for cards in [st.get_download_shows(), st.get_download_movies()] {
        update_rows(&cards, |g| g.id == id, |g| (g.poster, g.has_poster) = (poster.clone(), true));
    }
    if !st.get_home_offline() {
        return;
    }
    for row in st.get_home_rows().iter().filter(|r| r.key.starts_with("downloads:")) {
        update_rows(&row.cards, |c| c.id == id, |c| (c.image, c.has_image) = (poster.clone(), true));
    }
}

/// Reads the posters `cards` still lack at once, for the few that a search
/// finds.
pub fn read_posters(list: &[Entry], cards: &mut [DownloadGroup]) {
    if cards.iter().all(|g| g.has_poster) {
        return;
    }
    let of: HashMap<&str, Vec<&Entry>> = grouped(list).into_iter().collect();
    for g in cards.iter_mut().filter(|g| !g.has_poster) {
        let Some(entries) = of.get(g.id.as_str()) else { continue };
        if let Some(poster) = poster_files(entries).iter().find_map(|f| load_image(f)) {
            LOADED.with_borrow_mut(|l| l.insert(g.id.to_string(), poster.clone()));
            (g.poster, g.has_poster) = (poster, true);
        }
    }
}

/// The cards on the Shows and Movies tabs, with the posters read so far.
pub fn groups_of(list: &[Entry], no_room: &HashSet<String>) -> (Vec<DownloadGroup>, Vec<DownloadGroup>) {
    let coming = coming_newer();
    let mut shows = Vec::new();
    let mut movies = Vec::new();
    let rules = rules();
    let on_list = watching::shows();
    let auto = |key: &str| menu_value(rules.get(key), on_list.contains(key)) != 0;
    for group in group(list, no_room, waiting(), auto) {
        let newer = newer_on_card(&group, &coming);
        let newer_comes = newer_comes(&group, &coming);
        let series = group.series;
        let mut g = DownloadGroup {
            id: group.key.as_str().into(),
            kind: if series { "series" } else { "movie" }.into(),
            title: group.title.into(),
            subtitle: group.subtitle.into(),
            newer: newer.into(),
            newer_comes,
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
        if let Some(poster) = LOADED.with_borrow(|l| l.get(g.id.as_str()).cloned()) {
            (g.poster, g.has_poster) = (poster, true);
        }
        if series { shows.push(g) } else { movies.push(g) }
    }
    (shows, movies)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(ids: &[(&str, &str)]) -> Vec<(String, Vec<PathBuf>)> {
        ids.iter().map(|(id, file)| (id.to_string(), vec![file.into()])).collect()
    }

    #[test]
    fn posters_are_read_a_few_at_a_time_where_they_were_last_said_to_be() {
        let mut p = Posters::default();
        assert!(p.next().is_empty());
        let many: Vec<String> = (0..POSTERS_AT_ONCE + 2).map(|i| i.to_string()).collect();
        p.want(asked(&many.iter().map(|id| (id.as_str(), "old")).collect::<Vec<_>>()));
        assert_eq!(p.next().len(), POSTERS_AT_ONCE);
        assert!(p.next().is_empty(), "some are being read");
        // These got their file meanwhile.
        p.want(asked(&[("0", "new"), ("1", "new"), (many.last().unwrap(), "new")]));
        p.done(&[("1".to_string(), ())]);
        let next = p.next();
        assert_eq!(next[0], asked(&[("0", "new")]).pop().unwrap(), "nothing was found before");
        let ids: Vec<&str> = next.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["0", &many[POSTERS_AT_ONCE + 1], &many[POSTERS_AT_ONCE]], "a poster that is there isn't read again");
        assert_eq!(next[1].1, [PathBuf::from("new")]);
        p.done::<()>(&[]);
        assert!(p.next().is_empty());
    }
}
