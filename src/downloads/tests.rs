use super::*;

#[test]
fn transcoded_files_show_no_quality() {
    let stream = jellyfin::MediaStream { kind: jellyfin::StreamKind::Video, width: Some(1920), height: Some(1080), ..Default::default() };
    let source = jellyfin::MediaSource { media_streams: vec![stream], ..Default::default() };
    let mut e = Entry { media_source: Some(source), ..Default::default() };
    assert_eq!(badges_of(&e), ["1080p"]);
    e.quality = 8;
    assert!(badges_of(&e).is_empty());
}

#[test]
fn an_unanswered_change_saved_by_an_older_version_is_read() {
    let store = store::Store::open_in_memory().unwrap();
    assert!(unanswered(&store).is_empty());
    let one = Revert::Show("show".into(), Some(Cleanup::KeepLast(2)));
    store.set("download_cleanup_pending", &one).unwrap();
    assert_eq!(unanswered(&store), std::slice::from_ref(&one));
    let all = vec![Revert::Settings(Cleanup::Keep), one];
    store.set("download_cleanup_pending", &all).unwrap();
    assert_eq!(unanswered(&store), all);
}

#[test]
fn nothing_is_due_while_watched_downloads_are_kept() {
    let (one, other) = (keep_watched(), keep_watched());
    drop(one);
    assert!(pending());
    drop(other);
    // Other tests may have a question open, but none of these is left.
    assert_eq!(cleanup::KEEPING.load(Ordering::SeqCst), 0);
}

#[test]
fn only_another_account_doesnt_keep_its_progress_with_a_download() {
    let of = |server: &str, user: &str| (server.to_owned(), user.to_owned());
    let e = Entry { server_id: "server".into(), user_id: "kim".into(), ..Default::default() };
    assert!(!offline::of_another(&e, Some(&of("server", "kim"))));
    assert!(offline::of_another(&e, Some(&of("server", "sam"))));
    assert!(offline::of_another(&e, Some(&of("elsewhere", "kim"))));
    // Signed out, it goes on for its owner.
    assert!(!offline::of_another(&e, None));
    // From before the account was kept with it.
    assert!(!offline::of_another(&Entry::default(), Some(&of("server", "sam"))));
}

#[test]
fn only_a_show_filed_by_its_name_is_unknown_to_the_server() {
    let of = |kind, series_id: Option<&str>| Entry {
        item: Item { id: "e1".into(), kind, series_id: series_id.map(Into::into), ..Default::default() },
        ..Default::default()
    };
    assert!(show_page::known_to_server(&[of(ItemKind::Episode, Some("s1"))], "s1"));
    assert!(!show_page::known_to_server(&[of(ItemKind::Episode, None)], "Meridian"));
    // A movie is filed by its own id, and has no series.
    assert!(show_page::known_to_server(&[of(ItemKind::Movie, None)], "e1"));
    assert!(show_page::known_to_server(&[], "s1"));
}

#[test]
fn home_without_the_server_has_all_that_can_play() {
    let of = |id: &str, show: Option<&str>, n: i32, state| Entry {
        id: id.into(),
        state,
        item: Item {
            id: id.into(),
            kind: if show.is_some() { ItemKind::Episode } else { ItemKind::Movie },
            series_id: show.map(Into::into),
            series_name: show.map(Into::into),
            parent_index_number: Some(1),
            index_number: Some(n),
            run_time_ticks: Some(100),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut list = vec![
        of("a1", Some("a"), 1, State::Done),
        of("a2", Some("a"), 2, State::Downloading),
        of("b1", Some("b"), 1, State::Failed),
        of("film", None, 0, State::Done),
        of("other film", None, 0, State::Paused),
    ];
    // Seen before, and begun again.
    (list[3].played, list[3].position_ticks) = (true, 50);
    let group = |id: &str| DownloadGroup { id: id.into(), ..Default::default() };
    let rows = offline_rows(&list, |_| None, vec![group("a"), group("b")], vec![group("film"), group("other film")]);
    let shown: Vec<_> = rows.iter().map(|r| (r.key.to_string(), r.cards.iter().map(|c| c.id.to_string()).collect::<Vec<_>>())).collect();
    let row = |key: &str, ids: &[&str]| (key.to_owned(), ids.iter().map(|id| id.to_string()).collect::<Vec<_>>());
    assert_eq!(shown, [row("continue", &["film", "a1"]), row("downloads:shows", &["a"]), row("downloads:movies", &["film"])]);
    let film = rows[0].cards.row_data(0).unwrap();
    assert_eq!((film.progress, film.played), (0.5, false));
}

#[test]
fn home_without_the_server_goes_by_the_order_but_not_the_filters() {
    let of = |id: &str, played| Entry { id: id.into(), item: Item { id: id.into(), name: id.into(), kind: ItemKind::Movie, ..Default::default() }, played, state: State::Done, ..Default::default() };
    let list = [of("a", false), of("b", true), of("c", false)];
    let mut m = filters::downloads_menu();
    m.pick("sort", "title");
    m.pick("watched", "unwatched");
    let group = |id: &str| DownloadGroup { id: id.into(), ..Default::default() };
    let mut movies = vec![group("c"), group("b"), group("a")];
    menu::sort_as_picked(&m, &list, [&mut Vec::new(), &mut movies]);
    assert_eq!(movies.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
}

#[test]
fn pause_all_leaves_another_accounts_downloads_alone() {
    let entry = |id: &str, user: &str, state: State| Entry {
        id: id.into(),
        state,
        server_id: "server".into(),
        user_id: user.into(),
        ..Entry::default()
    };
    let list = [
        entry("a", "kim", State::Queued),
        entry("b", "sam", State::Queued),
        entry("c", "kim", State::Downloading),
        entry("d", "kim", State::Paused),
        entry("e", "sam", State::Paused),
        entry("f", "kim", State::Done),
    ];
    let kim = ("server".to_owned(), "kim".to_owned());
    assert_eq!(screen::own_in(&list, screen::PAUSABLE, Some(&kim)), ["a", "c"]);
    assert_eq!(screen::own_in(&list, screen::RESUMABLE, Some(&kim)), ["d"]);
}
