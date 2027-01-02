//! Adding to the queue, a series' download menu, pausing and resuming, and
//! [`pump`], which starts what may run.

use super::*;

/// Adds items to the queue (an id and a name are enough; those already in it stay), then saves and refreshes once.
/// Returns how many were added.
fn enqueue_many(app: &AppRef, w: &AppWindow, items: &[Item]) -> usize {
    finish_trashed(app, items.iter().map(|i| i.id.clone()).collect());
    let added = downloads().map_or(0, |d| d.add(items, &account(app).unwrap_or_default(), now_unix()));
    if added > 0 {
        save(app);
        refresh_ui(app, w);
        pump(app);
    }
    added
}

/// "Hide spoilers" hides what an unwatched episode is called (in the queue too,
/// until the details arrive with the file).
fn hides_name(played: bool, progress: f32) -> bool {
    crate::prefs::get().hide_spoilers && !played && progress <= 0.0
}

/// An episode of the open series' page, as far as the page knows it: enough to be
/// among the show's downloads from the start.
pub(super) fn item_on_page(w: &AppWindow, e: &Episode) -> Item {
    let d = w.global::<AppState>().get_details();
    let (home, number) = crate::library::season::place_of(&e.id);
    Item {
        id: e.id.to_string(),
        name: if hides_name(e.played, e.progress) { &e.safe_title } else { &e.title }.to_string(),
        kind: ItemKind::Episode,
        series_id: Some(d.id.to_string()),
        series_name: Some(d.title.to_string()),
        season_id: home.id,
        parent_index_number: home.number,
        index_number: number,
        ..Item::default()
    }
}

/// "Download" on a details page: a movie or an episode.
pub(super) fn download_from_details(app: &AppRef, w: &AppWindow, id: String) {
    if app.jf().is_none() {
        return;
    }
    let st = w.global::<AppState>();
    let d = st.get_details();
    if d.id != id.as_str()
        && let Some(e) = crate::library::season::episode_shown(&id)
    {
        let item = item_on_page(w, &e);
        let title = if hides_name(e.played, e.progress) {
            let season = st.get_seasons().row_data(st.get_selected_season().max(0) as usize).map(|s| s.name.to_string());
            crate::library::join(&[d.title.to_string(), season.unwrap_or_default(), item.name.clone()])
        } else {
            item.name.clone()
        };
        return download_one(app, w, item, &title);
    }
    let title = match () {
        _ if d.id != id.as_str() => String::new(),
        // An episode's subtitle: "Meridian · S1 · E3".
        _ if d.kind == "episode" && hides_name(d.played, d.progress) => d.subtitle.to_string(),
        _ => d.title.to_string(),
    };
    download_one(app, w, Item { id, name: title.clone(), ..Item::default() }, &title);
}

fn download_one(app: &AppRef, w: &AppWindow, item: Item, title: &str) {
    if enqueue_many(app, w, std::slice::from_ref(&item)) == 0 {
        return;
    }
    let id = &item.id;
    if lacks_space(id) {
        wake_sync();
        toast_no_space(app, title);
        return;
    }
    let what = if title.is_empty() { "it" } else { title };
    if held() {
        // It doesn't start, so that shows either way.
        app.toast(format!("{HELD_TOAST} {what}"), false);
    } else {
        app.toast_about(MessageGroup::Downloads, format!("Downloading {what}"));
    }
}

/// What the card menu offers for a title: "add", "show" for a movie or an
/// episode that is in Downloads, or "" when it can't be downloaded. A show
/// gets "add" also with some of it there: whether that is all is only known
/// once the server was asked.
pub(super) fn card_state(id: &str, kind: &str) -> &'static str {
    match kind {
        "series" if downloads().is_some() => "add",
        "movie" | "episode" => match with_entries(|es| es.iter().any(|e| !e.removed && e.has_version(id))) {
            Some(true) => "show",
            Some(false) => "add",
            None => "",
        },
        _ => "",
    }
}

/// "Show in Downloads" in a card's menu: an episode's show opens, and for a
/// movie the tab it is on.
pub(super) fn show_download(w: &AppWindow, id: &str) {
    let found = with_entries(|es| es.iter().find(|e| e.has_version(id)).map(|e| (e.item.kind, group_key(&e.item)))).flatten();
    let st = w.global::<AppState>();
    match found {
        Some((ItemKind::Episode, show)) => st.invoke_open_download_show(show.into()),
        _ => {
            st.set_downloads_tab(1);
            st.invoke_go_downloads();
        }
    }
}

/// "Download" in a card's menu: a movie, an episode, or what is left of a
/// show without its specials.
pub(super) fn download_card(app: &AppRef, id: &str, kind: &str, title: &str) {
    let (Some(client), Some(asked)) = (app.jf(), account(app)) else { return };
    let (app2, id, title) = (app.clone(), id.to_owned(), title.to_owned());
    let series = kind == "series";
    let ask = async move {
        // A card in Continue Watching has the show's name, not the episode's.
        if series { client.episodes(&id, None).await } else { client.item(&id).await.map(|item| vec![item]) }
    };
    app.spawn(ask, move |w, result| {
        // Somebody else signed in since.
        if account(&app2).as_ref() != Some(&asked) {
            return;
        }
        let items = match result {
            Ok(items) => items,
            Err(e) => return crate::library::report(&app2, w, "Couldn't download it", &e),
        };
        if !series {
            let hide = crate::prefs::get().hide_spoilers;
            for item in items {
                let title = shown_item_name(&item, hide);
                download_one(&app2, w, Item { name: title.clone(), ..item }, &title);
            }
            return;
        }
        let seasons = by_season(&items);
        // The first row is all of them, or the only season.
        match season_rows(&seasons, &all_states(), &no_space()).first() {
            Some(row) if row.left.is_empty() => app2.toast_info(format!("All of {title} is in Downloads already")),
            Some(row) => add_row(&app2, w, &title, row),
            None => app2.toast_info(format!("{title} has no episodes to download")),
        }
    });
}

thread_local! {
    /// The series on the details page and its seasons (UI thread).
    static PAGE_SEASONS: RefCell<(String, Vec<SeasonEpisodes>)> = const { RefCell::new((String::new(), Vec::new())) };
    /// The series whose episodes couldn't be loaded for that, or "".
    static SEASONS_FAILED: RefCell<String> = const { RefCell::new(String::new()) };
}

/// The menu's row that loads the episodes again.
const TRY_AGAIN: i32 = -2;
/// The one for the episode that Play names.
const NEXT: i32 = -3;

/// Reads that row for the series on the page, if it has one.
fn with_next_row<T>(series: &str, read: impl FnOnce(&SeasonRow) -> T) -> Option<T> {
    let next = crate::library::next_named(series)?;
    PAGE_SEASONS.with_borrow(|(id, seasons)| next_row(seasons, &next, &all_states(), &no_space()).filter(|_| id == series).map(|row| read(&row)))
}

/// A row of the Download button's menu; `value`: what a press is told by.
fn season_option(row: &SeasonRow, value: i32) -> Opt {
    Opt {
        label: row.name.as_str().into(),
        value,
        detail: row.status.short.as_str().into(),
        spoken: row.status.note.as_str().into(),
        icon: season_mark(row.status.state).into(),
        disabled: row.status.left == 0,
        ..Opt::default()
    }
}

/// Reads the rows for the series on the page; none until its episodes are
/// known.
fn with_season_rows<T>(series: &str, read: impl FnOnce(Vec<SeasonRow>) -> T) -> T {
    PAGE_SEASONS.with_borrow(|(id, seasons)| {
        read(if id == series && !seasons.is_empty() { season_rows(seasons, &all_states(), &no_space()) } else { Vec::new() })
    })
}

/// Every download on the list by id.
fn all_states() -> HashMap<String, State> {
    with_entries(|es| es.iter().filter(|e| !e.removed).map(|e| (e.id.clone(), e.state)).collect()).unwrap_or_default()
}

/// A season's mark in the Download button's menu: the one an episode's card has.
fn season_mark(state: &str) -> &'static str {
    match state {
        "done" => "downloaded",
        "downloading" => "download",
        "no-space" => "clock",
        "paused" => "pause",
        "failed" => "alert",
        _ => "",
    }
}

pub(super) fn show_season_rows(w: &AppWindow) {
    let st = w.global::<AppState>();
    let id = st.get_details().id;
    let failed = SEASONS_FAILED.with_borrow(|f| *f == id.as_str());
    let known = PAGE_SEASONS.with_borrow(|(of, _)| *of == id.as_str());
    let (whole, mut options) = with_season_rows(&id, |rows| {
        let status = rows.first().map(|r| r.status.clone()).unwrap_or_default();
        let whole = SeasonDownload {
            note: status.note.into(),
            left: status.left as i32,
            active: rows.iter().filter(|r| !r.all).map(|r| r.status.active).sum::<usize>() as i32,
            started: rows.iter().any(|r| r.status.started),
            state: status.state.into(),
            progress: coming(&show_entries(&id)).unwrap_or(-1.0),
        };
        let options: Vec<Opt> = rows.iter().enumerate().map(|(i, r)| season_option(r, i as i32)).collect();
        (whole, options)
    });
    st.set_season_download_count(options.len() as i32);
    if let Some(next) = with_next_row(&id, |row| season_option(row, NEXT)) {
        options.insert(0, next);
    }
    if failed && !known {
        options.push(Opt { label: "Try again".into(), value: TRY_AGAIN, detail: "Couldn't load episodes".into(), ..Default::default() });
    }
    st.set_season_downloads_loading(!known && !failed);
    if st.get_season_download() != whole {
        st.set_season_download(whole);
    }
    // Rows change in place, so an open menu keeps its place.
    let current = st.get_season_downloads();
    if current.row_count() == options.len() {
        for (i, o) in options.into_iter().enumerate() {
            if current.row_data(i).as_ref() != Some(&o) {
                current.set_row_data(i, o);
            }
        }
    } else {
        st.set_season_downloads(model(options));
    }
}

/// Finds the episodes of the series on the details page, for its download
/// button.
pub fn load_seasons(app: &AppRef, w: &AppWindow, series_id: &str) {
    let Some(client) = app.jf() else { return };
    if SEASONS_FAILED.with_borrow(|f| f == series_id) {
        SEASONS_FAILED.take();
        show_season_rows(w);
    }
    let id = series_id.to_string();
    let series = id.clone();
    let load = async move {
        // The button waits for this: a hiccup gets two more tries.
        for wait in [2, 6] {
            match client.episodes(&id, None).await {
                Err(e) if e.is_transient() => tokio::time::sleep(Duration::from_secs(wait)).await,
                result => return result,
            }
        }
        client.episodes(&id, None).await
    };
    app.spawn(load, move |w, result| {
        if w.global::<AppState>().get_details().id != series.as_str() {
            return;
        }
        match result {
            Ok(episodes) => {
                PAGE_SEASONS.set((series, by_season(&episodes)));
                show_season_rows(w);
            }
            // What was known stays; without any, the menu offers to try again.
            Err(e) => {
                log::warn!("couldn't list the show's episodes to download: {e}");
                SEASONS_FAILED.set(series);
                show_season_rows(w);
            }
        }
    });
}

/// Picking a season tries again when the show's episodes didn't load.
pub fn load_seasons_if_missing(app: &AppRef, w: &AppWindow, series_id: &str) {
    if PAGE_SEASONS.with_borrow(|(id, _)| id != series_id) {
        load_seasons(app, w, series_id);
    }
}

/// Downloads a row of the open series' menu: its episodes not in downloads
/// yet. The toast offers Undo.
pub(super) fn download_season(app: &AppRef, w: &AppWindow, row: i32) {
    if app.jf().is_none() {
        return;
    }
    let d = w.global::<AppState>().get_details();
    if row == TRY_AGAIN {
        load_seasons(app, w, &d.id);
        return;
    }
    if row == NEXT {
        let hide = crate::prefs::get().hide_spoilers;
        let item = with_next_row(&d.id, |row| row.left.first().map(|e| (*e).clone())).flatten();
        if let Some(item) = item {
            let title = shown_item_name(&item, hide);
            download_one(app, w, Item { name: title.clone(), ..item }, &title);
        }
        return;
    }
    with_season_rows(&d.id, |rows| {
        if let Some(row) = usize::try_from(row).ok().and_then(|at| rows.get(at)) {
            add_row(app, w, if row.all { &d.title } else { &row.name }, row);
        }
    });
}

/// Adds the episodes of `row` that aren't in downloads yet, and says so. `of`:
/// what the toast calls them.
fn add_row(app: &AppRef, w: &AppWindow, of: &str, row: &SeasonRow) {
    add(app, w, of, &row.episodes.iter().map(|e| e.id.as_str()).collect(), row.left.iter().map(|e| (*e).clone()).collect());
}

/// Downloads the picked episodes `all` of the open series, by their ids. `left`:
/// those that aren't in downloads yet.
pub(super) fn add_picked(app: &AppRef, w: &AppWindow, all: &HashSet<&str>, left: Vec<Item>) {
    let of = w.global::<AppState>().get_details().title;
    add(app, w, &of, all, left);
}

fn add(app: &AppRef, w: &AppWindow, of: &str, all: &HashSet<&str>, left: Vec<Item>) {
    // Auto-download queued some already: the user wants those too now.
    with_entries(|es| es.iter_mut().filter(|e| all.contains(e.id.as_str())).for_each(|e| e.auto = false));
    let n = enqueue_many(app, w, &left);
    if n == 0 {
        return;
    }
    let ids: Vec<String> = left.into_iter().map(|i| i.id).collect();
    let waiting = ids.iter().filter(|id| lacks_space(id)).count();
    let message = if waiting >= n {
        format!("Added {n} episode{} of {of}. Waiting for space{}", plural(n), under(room(), "computer"))
    } else {
        let now = n - waiting;
        let doing = if held() { HELD_TOAST } else { "Downloading" };
        format!("{doing} {now} episode{} of {of}{}", plural(now), and_waiting(waiting))
    };
    app.toast_undo_beside(
        message,
        crate::app::UNDO_DELETE,
        move |app, _| remove_entries(app, &ids),
        |_| {},
    );
}

pub(super) fn resume(app: &AppRef, w: &AppWindow, id: &str) {
    resume_ids(app, w, &[id.to_string()]);
}

pub(super) fn delete(app: &AppRef, w: &AppWindow, id: &str) {
    trash_ids(app, w, &[id.to_string()], Vec::new());
}

/// Pauses downloads, then saves and refreshes once.
pub(super) fn pause_ids(app: &AppRef, w: &AppWindow, ids: &[String]) {
    if let Some(d) = downloads() {
        d.pause(ids);
    }
    save(app);
    refresh_ui(app, w);
    pump(app);
}

/// Resumes paused or failed downloads, then saves and refreshes once.
pub(super) fn resume_ids(app: &AppRef, w: &AppWindow, ids: &[String]) {
    if let Some(d) = downloads() {
        d.resume(ids);
    }
    save(app);
    refresh_ui(app, w);
    pump(app);
}

/// Downloads the newer files the server has of these again. The ones there
/// stay until then if there is room; how far they were watched stays.
pub(super) fn download_again(app: &AppRef, _: &AppWindow, ids: &[String]) {
    let Some(client) = app.jf() else { return };
    let (app, ids) = (app.clone(), ids.to_vec());
    app.rt.clone().spawn(async move {
        // The old copy may have to go first: only while the server is there.
        match tokio::time::timeout(SERVER_CHECK_TIMEOUT, client.me()).await {
            Ok(Ok(_)) => app.clone().on_ui(move |w| start_again(&app, w, &ids)),
            Ok(Err(e)) => app.clone().on_ui(move |w| crate::library::report(&app, w, "Couldn't download it again", &e)),
            Err(_) => app.toast("Your server didn't answer. What you have stays.", true),
        }
    });
}

fn start_again(app: &AppRef, w: &AppWindow, ids: &[String]) {
    if held() {
        return app.toast(AGAIN_HELD, false);
    }
    let (Some(list), Some(acct)) = (downloads(), account(app)) else { return };
    let ids: Vec<String> = ids.iter().filter(|id| !list.is_playing(id)).cloned().collect();
    let again = list.download_again(&ids, &acct, &limits(), now_unix());
    let Some(text) = again_text(&again, room(), "computer", name_shown) else { return };
    let plain = again.is_plain();
    if !again.old.is_empty() {
        if let Some(files) = again.files {
            delete_files(app, files);
        }
        save(app);
        refresh_ui(app, w);
        pump(app);
    }
    if plain {
        app.toast_about(MessageGroup::Downloads, text);
    } else {
        app.toast(text, false);
    }
}

/// "Auto-download newer files": starts on the next one, if it's time for one.
pub(super) async fn replace_next(app: &AppRef) {
    if !crate::prefs::get().auto_newer {
        return;
    }
    let (Some(client), Some(acct), Some(list)) = (app.jf(), account(app), downloads()) else { return };
    let ready = || may_start() && server() == Server::Up;
    let again = list.replace_next(&client, &acct, &limits(), ready, |e| list.plays(e), |item| server_user_data(app, item), now_unix()).await;
    if !again.changed {
        return;
    }
    if let Some(files) = again.files {
        delete_files(app, files);
    }
    save(app);
    let app2 = app.clone();
    app.on_ui(move |w| {
        pump(&app2);
        refresh_ui(&app2, w);
    });
}

/// Deletes the copies of older files whose newer one is there by now.
pub(super) fn let_go(app: &AppRef) {
    if let Some(list) = downloads()
        && let Some(files) = list.let_go(|e| list.plays(e))
    {
        save(app);
        delete_files(app, files);
    }
}

/// Gets what the server had not made yet when something was downloaded: intro
/// and credits markers, and the pictures for the timeline.
pub(super) async fn fill_in(app: &AppRef) {
    let (Some(client), Some(acct), Some(list)) = (app.jf(), account(app), downloads()) else { return };
    // First, as they are small.
    if list.fill_markers(&client, &acct, now_unix(), || server() == Server::Up).await {
        save(app);
    }
    if crate::prefs::get().show_songs {
        let last = Arc::new(kuragari_core::songs::LastSeries::default());
        let heard = |item: Item| {
            let (app, last) = (app.clone(), last.clone());
            async move { kuragari_core::songs::heard(&app, &item, &last, crate::library::THIS_DEVICE).await }
        };
        if list.fill_songs(&acct, now_unix(), || server() == Server::Up, heard).await {
            save(app);
        }
    }
    list.fill_previews(&client, &acct, || may_start() && server() == Server::Up).await;
}

/// Starts waiting downloads, e.g. when more may run at once.
pub fn start_queued(app: &AppRef) {
    pump(app);
}

/// Signed out: what runs goes back to the queue, or it would hold up the next
/// account's downloads. It carries on once its own account signs in again.
pub fn hold_signed_out(app: &AppRef, w: &AppWindow) {
    if let Some(list) = downloads() {
        list.hold_running();
        save(app);
        refresh_ui(app, w);
    }
}

/// Goes up with each [`ask_anew`], which ends the audio tracks that are loading too.
pub(super) static ASKED_ANEW: AtomicU64 = AtomicU64::new(0);

/// The server is to be asked anew: what runs goes back to the queue, and carries
/// on once it answers.
pub fn ask_anew(app: &AppRef, w: &AppWindow) {
    ASKED_ANEW.fetch_add(1, Ordering::Relaxed);
    hold_signed_out(app, w);
    super::ask_server();
}

/// Starts queued downloads while there are free slots.
pub(super) fn pump(app: &AppRef) {
    let Some(list) = downloads() else { return };
    if app.jf().is_none() {
        return;
    }
    let account = account(app).unwrap_or_default();
    // Held as a whole: the space limit isn't what they wait for.
    let Some(started) = list.start_next(&account, &limits(), || may_start() && server() == Server::Up) else { return };
    for (id, flag) in started {
        app.rt.spawn(run_task(app.clone(), id, flag));
    }
    if let Some(client) = app.jf().filter(|_| may_start() && server() == Server::Up) {
        for job in list.next_audio(&client, &limits(), |e| e.belongs_to(&account)) {
            app.rt.spawn(run_audio(app.clone(), client.clone(), job));
        }
    }
    announce_no_space(app, true);
}
