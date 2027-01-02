use std::path::Path;

use super::*;

/// What counts as watched, as Settings start out.
const COUNT: WatchedAt =
    WatchedAt { rule: crate::progress::WatchedRule { share: 0.9, at_credits: true }, by_chapters: true };

#[test]
fn mkv_last_cluster() {
    // EBML header, then a Segment Info TimecodeScale of 1 ms.
    let head = [0x1A, 0x45, 0xDF, 0xA3, 0x84, 0, 0, 0, 0, 0x2A, 0xD7, 0xB1, 0x83, 0x0F, 0x42, 0x40];
    // Two clusters (unknown and 2-byte sizes): timecodes 5 s and 1330 s.
    let mut tail = vec![0x55; 10];
    tail.extend([0x1F, 0x43, 0xB6, 0x75, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xE7, 0x82, 0x13, 0x88]);
    tail.extend([0xAA; 20]);
    tail.extend([0x1F, 0x43, 0xB6, 0x75, 0x40, 0x10, 0xE7, 0x83, 0x14, 0x4B, 0x50]);
    tail.extend([0xA3, 0x81, 0x00]);
    assert_eq!(mkv_last_cluster_secs(&head, &tail), Some(1330.0));
    // As ffmpeg writes it: a CRC-32 before the Timecode (0x7419 ms).
    let mut ff = vec![0x55; 4];
    ff.extend([0x1F, 0x43, 0xB6, 0x75, 0x4B, 0x3B, 0xBF, 0x84, 0x94, 0x76, 0xEF, 0x78, 0xE7, 0x82, 0x74, 0x19]);
    assert_eq!(mkv_last_cluster_secs(&head, &ff).map(|s| (s * 1000.0).round()), Some(29721.0));
    // Not Matroska, or no cluster: unknown.
    assert_eq!(mkv_last_cluster_secs(&[0, 1, 2, 3], &tail), None);
    assert_eq!(mkv_last_cluster_secs(&head, &[0xAA; 32]), None);
    // A cluster id inside other data, not followed by a Timecode, is
    // skipped; a stray one that looks real but is earlier doesn't win.
    let mut fake = tail.clone();
    fake.extend([0x1F, 0x43, 0xB6, 0x75, 0x81, 0x00]);
    fake.extend([0x1F, 0x43, 0xB6, 0x75, 0x85, 0xE7, 0x82, 0x01, 0x00]);
    assert_eq!(mkv_last_cluster_secs(&head, &fake), Some(1330.0));
    // 22 minutes of a 45-minute episode is short; 44 of 45 is not.
    assert!(transcode_cut_short(1330.0, 2700.0));
    assert!(!transcode_cut_short(2640.0, 2700.0));
}

fn trash_entry(id: &str, state: State) -> Entry {
    Entry { id: id.into(), state, item: Item { name: id.into(), ..Item::default() }, ..Entry::default() }
}

#[test]
fn a_show_is_announced_once_when_its_last_episode_is_done() {
    let ep = |id: &str, show: &str, state| {
        let item = Item { id: id.into(), kind: ItemKind::Episode, series_id: Some(show.into()), ..Item::default() };
        Entry { id: id.into(), item, state, ..Entry::default() }
    };
    let ids = |g: &[Vec<(Item, bool)>]| -> Vec<Vec<String>> {
        g.iter().map(|v| v.iter().map(|(i, _)| i.id.clone()).collect()).collect()
    };
    let mut es = vec![ep("a1", "a", State::Done), ep("a2", "a", State::Downloading), trash_entry("film", State::Done)];
    es[2].item.id = "film".into();
    let mut finished = vec!["a1".to_string(), "film".into(), "deleted".into()];
    let none = HashSet::new();
    let me = ("server".to_string(), "me".to_string());
    // The film doesn't wait for the show.
    assert_eq!(ids(&take_finished(&mut finished, &es, |e| is_coming(e, Some(&me), true, &none))), [["film"]]);
    assert_eq!(finished, ["a1"]);
    es[1].state = State::Done;
    finished.push("a2".into());
    assert_eq!(ids(&take_finished(&mut finished, &es, |e| is_coming(e, Some(&me), true, &none))), [["a1", "a2"]]);
    assert!(finished.is_empty());
    // The rest failing, or paused, doesn't hold back what finished.
    es[1].state = State::Failed;
    finished.push("a1".into());
    assert_eq!(ids(&take_finished(&mut finished, &es, |e| is_coming(e, Some(&me), true, &none))), [["a1"]]);
    // Nor does one held back by the space limit or cellular, or one
    // for another account.
    es[1].state = State::Queued;
    finished.push("a1".into());
    assert!(take_finished(&mut finished, &es, |e| is_coming(e, Some(&me), true, &none)).is_empty());
    let full = HashSet::from(["a2".to_string()]);
    assert_eq!(ids(&take_finished(&mut finished, &es, |e| is_coming(e, Some(&me), true, &full))), [["a1"]]);
    finished.push("a1".into());
    assert_eq!(ids(&take_finished(&mut finished, &es, |e| is_coming(e, Some(&me), false, &none))), [["a1"]]);
    // Nor one that broke off and waits to start again.
    es[1].broke_off(STALLED.into());
    finished.push("a1".into());
    assert_eq!(ids(&take_finished(&mut finished, &es, |e| is_coming(e, Some(&me), true, &none))), [["a1"]]);
    es[1].queue_again();
    es[1].user_id = "other".into();
    finished.push("a1".into());
    assert_eq!(ids(&take_finished(&mut finished, &es, |e| is_coming(e, Some(&me), true, &none))), [["a1"]]);
}

#[test]
fn trash_takes_entries_off_the_list_and_undo_puts_them_back() {
    let mut es = vec![trash_entry("a", State::Done), trash_entry("b", State::Downloading), trash_entry("c", State::Done)];
    es.push(Entry { removed: true, pending_sync: true, ..trash_entry("d", State::Done) });
    let ids: Vec<String> = ["a", "b", "d"].iter().map(|s| s.to_string()).collect();
    let taken = take_for_trash(&mut es, &ids);
    // A deleted one waiting to sync stays as it is.
    assert_eq!(es.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["c", "d"]);
    assert_eq!(taken.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    // A running one goes back to the queue for Undo.
    assert_eq!(taken[1].state, State::Queued);

    let mut trash = vec![TrashBatch { id: 1, entries: taken.into_iter().map(|entry| Trashed { entry, extra: Vec::new() }).collect() }];
    let back = take_from_trash(&mut trash, |b, _| b == 1);
    assert!(trash.is_empty());
    let (n, clash) = restore_into(&mut es, back);
    assert_eq!(n, 2);
    assert!(clash.is_empty());
    assert!(es.iter().any(|e| e.id == "a") && es.iter().any(|e| e.id == "b"));
}

#[test]
fn a_trashed_batch_is_taken_once() {
    let mk = |id: u64, names: &[&str]| TrashBatch {
        id,
        entries: names.iter().map(|n| Trashed { entry: trash_entry(n, State::Done), extra: Vec::new() }).collect(),
    };
    let mut trash = vec![mk(1, &["a", "b"]), mk(2, &["c"])];
    // Downloading "b" again finishes its delete alone.
    let one = take_from_trash(&mut trash, |_, e| e.id == "b");
    assert_eq!(one.len(), 1);
    assert_eq!(trash[0].entries.len(), 1);
    // Undo and the commit can't both get batch 1.
    assert_eq!(take_from_trash(&mut trash, |b, _| b == 1).len(), 1);
    assert!(take_from_trash(&mut trash, |b, _| b == 1).is_empty());
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].id, 2);
}

#[test]
fn undo_skips_ids_back_on_the_list() {
    let mut es = vec![trash_entry("a", State::Queued)];
    let back = vec![Trashed { entry: trash_entry("a", State::Done), extra: Vec::new() }];
    let (n, clash) = restore_into(&mut es, back);
    assert_eq!(n, 0);
    assert_eq!(clash.len(), 1);
    assert_eq!(es.len(), 1);
}

#[test]
fn trashed_files_stay_until_committed() {
    let dir = std::env::temp_dir().join(format!("kuragari-trash-test-{}", std::process::id()));
    let shows = dir.join("Shows").join("Show");
    std::fs::create_dir_all(&shows).unwrap();
    let file = shows.join("S01E01.mkv");
    std::fs::write(&file, b"x").unwrap();
    let mut es = vec![Entry { file: file.display().to_string(), ..trash_entry("a", State::Done) }];
    let taken = take_for_trash(&mut es, &["a".to_string()]);
    assert!(file.exists(), "trashing leaves the files");
    let mut trash = vec![TrashBatch { id: 7, entries: taken.into_iter().map(|entry| Trashed { entry, extra: Vec::new() }).collect() }];
    // While parked, the trash keeps its files in use for other deletes.
    let parked: Vec<Entry> = trash[0].entries.iter().map(|t| t.entry.clone()).collect();
    assert!(InUse::of(&parked, &HashSet::new()).paths.contains(&file));
    for t in take_from_trash(&mut trash, |b, _| b == 7) {
        remove_files(&t.entry, &t.extra, InUse::default);
    }
    assert!(!file.exists());
    // The empty show folder goes too, up to Shows.
    assert!(!shows.exists());
    // Saved and read back as the trash key holds it.
    let saved = serde_json::to_value(vec![TrashBatch { id: 1, entries: vec![Trashed::default()] }]).unwrap();
    let read: Vec<TrashBatch> = serde_json::from_value(saved).unwrap();
    assert_eq!(read[0].entries.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_download_finished_as_it_was_deleted_comes_back_done() {
    let dir = std::env::temp_dir().join(format!("kuragari-trash-done-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Movie.mkv");
    std::fs::write(&file, b"x").unwrap();
    let mut es = Vec::new();
    let back = vec![Trashed { entry: Entry { file: file.display().to_string(), ..trash_entry("m", State::Queued) }, extra: Vec::new() }];
    restore_into(&mut es, back);
    assert_eq!(es[0].state, State::Done);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sanitizes_names() {
    assert_eq!(sanitize("AC/DC: Live?"), "AC DC Live");
    assert_eq!(sanitize("  ..hidden.. "), "hidden");
    assert_eq!(sanitize(""), "Untitled");
    assert_eq!(sanitize("CON"), "_CON");
    assert_eq!(sanitize("com1.txt"), "_com1.txt");
    assert_eq!(sanitize("Console"), "Console");
    assert_eq!(sanitize(&"x".repeat(300)).len(), 120);
}

#[test]
fn episode_and_movie_paths() {
    let ep = Item {
        name: "The One: Part 2".into(),
        kind: ItemKind::Episode,
        series_name: Some("Show/Name".into()),
        parent_index_number: Some(1),
        index_number: Some(2),
        ..Item::default()
    };
    assert_eq!(
        relative_base(&ep),
        PathBuf::from("Shows/Show Name/Season 01/Show Name - S01E02 - The One Part 2")
    );
    let special = Item { parent_index_number: Some(0), ..ep.clone() };
    assert!(relative_base(&special).starts_with("Shows/Show Name/Specials"));
    let movie = Item {
        name: "Heat".into(),
        kind: ItemKind::Movie,
        production_year: Some(1995),
        ..Item::default()
    };
    assert_eq!(relative_base(&movie), PathBuf::from("Movies/Heat (1995)/Heat (1995)"));
}

/// The longest name that sits next to a download, in bytes.
fn longest_sibling(file: &Path) -> usize {
    let part = with_ext(file, "part");
    let subtitle = with_ext(&base_of(file), "zh-Hant-TW.123.srt");
    [part, subtitle].iter().map(|p| p.file_name().unwrap().len()).max().unwrap()
}

#[test]
fn long_names_fit_on_disk() {
    // Linux allows 255 bytes for a name; a Japanese character takes 3.
    for series in ["転生したら第七王子だったので、".repeat(12), "Long Show ".repeat(30), "🎬".repeat(90)] {
        let ep = Item {
            id: "abcdef1234567890".into(),
            name: series.clone(),
            kind: ItemKind::Episode,
            series_name: Some(series.clone()),
            parent_index_number: Some(1),
            index_number: Some(2),
            ..Item::default()
        };
        let movie = Item {
            name: series.clone(),
            kind: ItemKind::Movie,
            production_year: Some(1995),
            ..ep.clone()
        };
        for (item, keeps) in [(&ep, " - S01E02"), (&movie, " (1995)")] {
            for taken in [false, true] {
                let file = new_file_path(Path::new("/dl"), item, "m2ts", |_| taken, |_| taken);
                assert!(longest_sibling(&file) <= 255, "{file:?}");
                assert!(file.iter().all(|part| part.len() <= 255), "{file:?}");
                // The end that tells episodes and remakes apart survives the cut.
                assert!(file.file_name().unwrap().to_string_lossy().contains(keeps), "{file:?}");
            }
        }
    }
}

#[test]
fn cut_names_end_cleanly() {
    // Windows drops a dot or space at the end of a name.
    for name in [format!("{} b", "a".repeat(119)), format!("{}. b", "a".repeat(118))] {
        let cut = sanitize(&name);
        assert!(!cut.ends_with([' ', '.']), "{cut:?}");
        assert_eq!(sanitize(&cut), cut);
    }
    assert!(fits_on_disk(Path::new("/dl/Movies/Heat/Heat.mkv")));
    let old = format!("/dl/Movies/Heat/{}.mkv", "魔".repeat(120));
    assert_eq!(fits_on_disk(Path::new(&old)), !cfg!(target_os = "linux"));
    // A name that fits keeps its own dots.
    let movie = Item { name: "Wait...".into(), kind: ItemKind::Movie, production_year: Some(1995), ..Item::default() };
    assert_eq!(relative_base(&movie), PathBuf::from("Movies/Wait... (1995)/Wait... (1995)"));
    // A year in the name isn't added again.
    for (name, base) in [("Wait... (1995)", "Wait... (1995)"), ("Heat(1995)", "Heat(1995)"), ("Heat\u{3000}(1995)", "Heat (1995)"), ("(1995)", "(1995)")] {
        let named = Item { name: name.into(), ..movie.clone() };
        assert_eq!(relative_base(&named), Path::new("Movies").join(base).join(base));
    }
}

#[test]
fn dotted_names_keep_their_full_name() {
    let ep = Item {
        id: "abcdef1234567890".into(),
        name: "eps1.0_hellofriend.mov".into(),
        kind: ItemKind::Episode,
        series_name: Some("Mr. Robot".into()),
        parent_index_number: Some(1),
        index_number: Some(1),
        ..Item::default()
    };
    let root = Path::new("/dl");
    let file = new_file_path(root, &ep, "mkv", |_| false, |_| false);
    assert_eq!(
        file,
        PathBuf::from("/dl/Shows/Mr. Robot/Season 01/Mr. Robot - S01E01 - eps1.0_hellofriend.mov.mkv")
    );
    assert_eq!(base_of(&file), PathBuf::from("/dl/Shows/Mr. Robot/Season 01/Mr. Robot - S01E01 - eps1.0_hellofriend.mov"));
    // Two episodes no longer share one file.
    let ep2 = Item { id: "x2".into(), name: "eps1.1_ones-and-zer0es.mpeg".into(), index_number: Some(2), ..ep.clone() };
    assert_ne!(new_file_path(root, &ep2, "mkv", |_| false, |_| false), file);

    let movie = Item {
        name: "Dr. Strangelove".into(),
        kind: ItemKind::Movie,
        production_year: Some(1964),
        ..Item::default()
    };
    let file = new_file_path(root, &movie, "mp4", |_| false, |_| false);
    assert_eq!(file, PathBuf::from("/dl/Movies/Dr. Strangelove (1964)/Dr. Strangelove (1964).mp4"));
    assert_eq!(base_of(&file), PathBuf::from("/dl/Movies/Dr. Strangelove (1964)/Dr. Strangelove (1964)"));
    // A path saved by an older build (cut at the dot) keeps working.
    assert_eq!(base_of(Path::new("/dl/Movies/Dr. Strangelove (1964)/Dr.mp4")), PathBuf::from("/dl/Movies/Dr. Strangelove (1964)/Dr"));
}

#[test]
fn same_name_gets_an_id_suffix() {
    let movie = Item { id: "1a2b-3c4d-5e6f".into(), name: "Heat".into(), kind: ItemKind::Movie, ..Item::default() };
    let plain = PathBuf::from("/dl/Movies/Heat/Heat.mkv");
    let file = new_file_path(Path::new("/dl"), &movie, "mkv", |f| f == plain, |_| false);
    assert_eq!(file, PathBuf::from("/dl/Movies/Heat [1a2b3c4d]/Heat [1a2b3c4d].mkv"));
    let ep = Item { kind: ItemKind::Episode, series_name: Some("Show".into()), index_number: Some(1), ..movie };
    let plain = PathBuf::from("/dl/Shows/Show/Specials/Show - S00E01 - Heat.mkv");
    let file = new_file_path(Path::new("/dl"), &ep, "mkv", |f| f == plain, |_| false);
    assert_eq!(file, PathBuf::from("/dl/Shows/Show/Specials/Show - S00E01 - Heat [1a2b3c4d].mkv"));
}

/// Where `item` would go, with the downloads `es` on the list.
fn chosen(list: &Downloads, item: &Item, ext: &str) -> PathBuf {
    list.with_entries(|es| es.push(Entry { id: item.id.clone(), item: item.clone(), ..Entry::default() }));
    list.choose_file(&item.id, Path::new("/dl"), item, ext, 0, &item.id).unwrap().file
}

#[test]
fn shows_with_one_name_keep_their_own_pictures() {
    let ep = |show: &str, n: i32| Item {
        id: format!("{show}{n}"),
        name: format!("Episode {n}"),
        kind: ItemKind::Episode,
        series_id: Some(format!("{show}-2001-2019")),
        series_name: Some("Fruits Basket".into()),
        parent_index_number: Some(1),
        index_number: Some(n),
        ..Item::default()
    };
    let art = |item: &Item, file: &Path| art_dir(item, file).unwrap();
    let list = Downloads::default();
    let old = chosen(&list, &ep("aa", 1), "mkv");
    assert_eq!(art(&ep("aa", 1), &old), PathBuf::from("/dl/Shows/Fruits Basket"));
    let new = chosen(&list, &ep("bb", 2), "mkv");
    assert_eq!(art(&ep("bb", 2), &new), PathBuf::from("/dl/Shows/Fruits Basket [bb200120]"));
    assert_eq!(new.file_name().unwrap(), "Fruits Basket - S01E02 - Episode 2.mkv");
    assert_eq!(art(&ep("aa", 3), &chosen(&list, &ep("aa", 3), "mkv")), PathBuf::from("/dl/Shows/Fruits Basket"));
    // One that may come back with Undo still has its folder.
    list.trash(&["aa1".into(), "aa3".into()]);
    assert_eq!(art(&ep("bb", 4), &chosen(&list, &ep("bb", 4), "mkv")), PathBuf::from("/dl/Shows/Fruits Basket [bb200120]"));
    // While its files are being deleted too.
    let going = list.commit(|_, _| true, false).unwrap().files.unwrap();
    assert_eq!(art(&ep("cc", 1), &chosen(&list, &ep("cc", 1), "mkv")), PathBuf::from("/dl/Shows/Fruits Basket [cc200120]"));
    list.delete(&going);
    assert_eq!(art(&ep("dd", 1), &chosen(&list, &ep("dd", 1), "mkv")), PathBuf::from("/dl/Shows/Fruits Basket"));
    // The others gone, a show stays together.
    assert_eq!(art(&ep("bb", 5), &chosen(&list, &ep("bb", 5), "mkv")), PathBuf::from("/dl/Shows/Fruits Basket [bb200120]"));
}

#[test]
fn a_show_keeps_its_folder_when_others_came_later_or_have_no_id() {
    let ep = |show: Option<&str>, id: &str, n: i32| Item {
        id: id.into(),
        name: format!("Episode {n}"),
        kind: ItemKind::Episode,
        series_id: show.map(Into::into),
        series_name: Some("Fruits Basket".into()),
        parent_index_number: Some(1),
        index_number: Some(n),
        ..Item::default()
    };
    let saved = |item: Item, added: i64| Entry {
        id: item.id.clone(),
        file: format!("/dl/Shows/Fruits Basket/Season 01/{}.mkv", item.id),
        item,
        added,
        ..Entry::default()
    };
    let dir = Path::new("/dl/Shows/Fruits Basket");
    // Both are in one folder, from before they were kept apart.
    let es = [saved(ep(Some("bb"), "b1", 1), 20), saved(ep(None, "x1", 1), 5), saved(ep(Some("aa"), "a1", 1), 10)];
    assert!(!is_shared(dir, &ep(Some("aa"), "a2", 2), es.iter()));
    assert!(is_shared(dir, &ep(Some("bb"), "b2", 2), es.iter()));
    assert!(!is_shared(dir, &ep(Some("aa"), "a2", 2), es[1..2].iter()));
}

#[test]
fn films_with_one_name_keep_their_own_pictures() {
    let film = |id: &str| Item { id: id.into(), name: "Heat".into(), kind: ItemKind::Movie, ..Item::default() };
    let list = Downloads::default();
    assert_eq!(chosen(&list, &film("one"), "mkv"), PathBuf::from("/dl/Movies/Heat/Heat.mkv"));
    assert_eq!(chosen(&list, &film("two"), "mp4"), PathBuf::from("/dl/Movies/Heat [two]/Heat [two].mp4"));
}

#[test]
fn downloads_that_shared_a_file_start_again() {
    let mk = |id: &str, state: State, bytes: u64| Entry {
        id: id.into(),
        file: "/dl/Shows/Mr. Robot/Season 01/Mr.mkv".into(),
        bytes,
        state,
        ..Entry::default()
    };
    let mut es = vec![
        mk("a", State::Paused, 10),
        mk("b", State::Queued, 10),
        mk("c", State::Done, 30),
        mk("e", State::Done, 40),
        Entry { id: "d".into(), file: "/dl/Movies/Heat/Heat.mkv".into(), bytes: 5, ..Entry::default() },
    ];
    // The shared file holds 40 bytes: it is episode "e".
    let parts = split_shared_files(&mut es, |f| f.ends_with("Mr.mkv").then_some(40));
    assert_eq!(parts, [PathBuf::from("/dl/Shows/Mr. Robot/Season 01/Mr.mkv.part")]);
    assert!(es[0].file.is_empty() && es[0].bytes == 0);
    assert!(es[1].file.is_empty());
    // The finished one that doesn't match downloads again; the match keeps the file.
    assert!(es[2].file.is_empty() && es[2].state == State::Queued);
    assert!(!es[3].file.is_empty() && es[3].state == State::Done);
    // A download with a file of its own is left alone.
    assert_eq!(es[4].bytes, 5);
}

#[test]
fn shared_finished_file_of_unknown_owner_is_redownloaded() {
    let mk = |id: &str| Entry {
        id: id.into(),
        file: "/dl/Mr.mkv".into(),
        bytes: 30,
        state: State::Done,
        ..Entry::default()
    };
    let mut es = vec![mk("a"), mk("b")];
    let gone = split_shared_files(&mut es, |_| Some(30));
    assert_eq!(gone, [PathBuf::from("/dl/Mr.mkv")]);
    assert!(es.iter().all(|e| e.file.is_empty() && e.state == State::Queued));
}

#[test]
fn unreadable_saved_entries_are_kept() {
    let raw = serde_json::json!([
        {"id": "a", "state": "Paused"},
        {"id": 5},
        {"id": "b", "state": "SomethingNew"},
    ]);
    let (entries, unreadable) = parse_list(raw).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1].state, State::Unknown);
    assert_eq!(unreadable, [serde_json::json!({"id": 5})]);
    assert!(parse_list(serde_json::json!({"not": "a list"})).is_err());
}

#[test]
fn downloads_belong_to_their_account() {
    let acct = ("srv".to_string(), "me".to_string());
    assert!(Entry::default().belongs_to(&acct));
    let mine = Entry { server_id: "srv".into(), user_id: "me".into(), ..Entry::default() };
    assert!(mine.belongs_to(&acct));
    let other_user = Entry { user_id: "you".into(), ..mine.clone() };
    assert!(!other_user.belongs_to(&acct));
    let other_server = Entry { server_id: "srv2".into(), ..mine };
    assert!(!other_server.belongs_to(&acct));
}

#[test]
fn empty_folders_go_up_to_movies_or_shows() {
    let root = std::env::temp_dir().join(format!("kuragari-dl-test-{}", std::process::id()));
    let season = root.join("Shows/Show/Season 01");
    std::fs::create_dir_all(&season).unwrap();
    remove_empty_dirs(&season.join("Show - S01E01.mkv"), &InUse::default());
    assert!(!root.join("Shows/Show").exists());
    // The download folder itself stays, even with an empty Shows.
    assert!(root.is_dir());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn container_extensions() {
    assert_eq!(extension(Some("mkv")), "mkv");
    assert_eq!(extension(Some("mov,mp4,m4a,3gp,3g2,mj2")), "mp4");
    assert_eq!(extension(Some("avi")), "avi");
    assert_eq!(extension(Some("mp4")), "mp4");
    assert_eq!(extension(Some("m4v,mp4")), "mp4");
    assert_eq!(extension(Some("mkv,mp4")), "mkv");
    assert_eq!(extension(None), "mkv");
    assert_eq!(sub_extension(Some("subrip")), "srt");
    assert_eq!(sub_extension(Some("ass")), "ass");
}

#[test]
fn byte_sizes() {
    assert_eq!(format_bytes(0), "0 KB");
    assert_eq!(format_bytes(500), "1 KB");
    assert_eq!(format_bytes(5 * 1024 * 1024), "5 MB");
    assert_eq!(format_bytes(3 * 1024 * 1024 * 1024 / 2), "1.5 GB");
}

#[test]
fn a_missed_check_keeps_the_last_answer() {
    use netcost::Link;
    let mut misses = 0;
    assert_eq!(connection_after(Connection::NotChecked, None, &mut misses), Connection::Unknown);
    assert_eq!(connection_after(Connection::Unknown, Some(Link::Cellular), &mut misses), Connection::Cellular);
    assert_eq!(connection_after(Connection::Cellular, None, &mut misses), Connection::Cellular);
    assert_eq!(connection_after(Connection::Cellular, None, &mut misses), Connection::Cellular);
    assert_eq!(connection_after(Connection::Cellular, None, &mut misses), Connection::Unknown);
    assert_eq!(connection_after(Connection::Cellular, Some(Link::Offline), &mut misses), Connection::None);
    assert_eq!(connection_after(Connection::None, Some(Link::Other), &mut misses), Connection::NotCellular);
}

#[test]
fn cellular_puts_running_downloads_back_in_the_queue() {
    let flag = Arc::new(RunFlag::default());
    let running = HashMap::from([("a".to_string(), flag.clone())]);
    let mut es = vec![
        Entry { bytes: 5, speed: 9.0, ..trash_entry("a", State::Downloading) },
        trash_entry("b", State::Paused),
        trash_entry("c", State::Done),
    ];
    shared::requeue(&running, &mut es);
    assert!(flag.is_cancelled());
    assert_eq!(es.iter().map(|e| e.state).collect::<Vec<_>>(), [State::Queued, State::Paused, State::Done]);
    // Kept, so an original-quality file carries on where it stopped.
    assert_eq!((es[0].bytes, es[0].speed), (5, 0.0));
}

fn broken_off(id: &str, bytes: u64) -> Entry {
    let mut e = Entry { bytes, ..trash_entry(id, State::Downloading) };
    e.broke_off(STALLED.into());
    e
}

#[test]
fn server_trouble_is_retried_and_other_errors_are_not() {
    let status = |status| jellyfin::Error::Status { status, body: "<html>".into() };
    for e in [status(500), status(503), status(429), jellyfin::Error::Unauthorized, jellyfin::Error::NotSignedIn] {
        let text = e.to_string();
        assert!(matches!(RunError::from(e), RunError::BrokeOff(_)), "{text}");
    }
    for e in [status(400), jellyfin::Error::NotFound("x".into()), jellyfin::Error::Forbidden("x".into())] {
        let text = e.to_string();
        assert!(matches!(RunError::from(e), RunError::Failed(_)), "{text}");
    }
    let disk = std::io::Error::from(std::io::ErrorKind::StorageFull);
    assert!(matches!(RunError::from(disk), RunError::DiskFull));
}

#[test]
fn a_check_tells_away_from_signed_out() {
    let status = |status| Err(jellyfin::Error::Status { status, body: String::new() });
    assert_eq!(server_after(Ok(())), Server::Up);
    assert_eq!(server_after(status(503)), Server::Away);
    // Cloudflare, with the server behind it off.
    assert_eq!(server_after(status(530)), Server::Away);
    assert_eq!(server_after(Err(jellyfin::Error::Unauthorized)), Server::SignedOut);
    assert_eq!(server_after(Err(jellyfin::Error::Forbidden(String::new()))), Server::Up);
}

#[test]
fn downloads_carry_on_once_the_server_is_back() {
    let now = Instant::now();
    let mut es = vec![
        broken_off("a", 5),
        Entry { server_fault: true, error: Some(UNREACHABLE.into()), ..trash_entry("b", State::Failed) },
        Entry { error: Some("The server no longer has this item".into()), ..trash_entry("c", State::Failed) },
        Entry { state: State::Paused, ..broken_off("d", 5) },
    ];
    assert!(es[0].waits_to_retry(now), "nothing starts before the server was asked");
    assert!(server_answered(&mut es, true, |_| true, now, false).is_empty());
    let states: Vec<State> = es.iter().map(|e| e.state).collect();
    assert_eq!(states, [State::Queued, State::Queued, State::Failed, State::Paused]);
    assert!(!es[0].waits_to_retry(now) && !es[1].waits_to_retry(now));
    // Kept, so an original-quality file carries on where it stopped.
    assert_eq!((es[0].bytes, es[1].error.as_deref()), (5, None));
}

#[test]
fn a_download_that_keeps_breaking_off_fails_in_the_end() {
    let mut now = Instant::now();
    let mut es = vec![broken_off("a", 5)];
    for wait in RESTARTS {
        assert!(server_answered(&mut es, false, |_| true, now, false).is_empty());
        // A later check changes nothing about one already waiting.
        assert!(server_answered(&mut es, false, |_| true, now, false).is_empty());
        assert!(es[0].waits_to_retry(now + wait - Duration::from_secs(1)));
        now += wait;
        assert!(!es[0].waits_to_retry(now));
        es[0].broke_off(STALLED.into());
    }
    assert_eq!(server_answered(&mut es, false, |_| true, now, false), [("a".to_string(), STALLED.to_string())]);
    assert_eq!((es[0].state, es[0].error.as_deref()), (State::Failed, Some(STALLED)));
    // The server went away and came back since: worth another try.
    server_answered(&mut es, true, |_| true, now, false);
    assert_eq!((es[0].state, es[0].server_fault), (State::Queued, false));
}

#[test]
fn another_accounts_download_is_not_blamed() {
    let now = Instant::now();
    let mut es = vec![broken_off("mine", 5), broken_off("other", 5)];
    server_answered(&mut es, false, |e| e.id == "mine", now, false);
    assert!(es[0].waits_to_retry(now));
    assert!(!es[1].waits_to_retry(now));
}

#[test]
fn undo_brings_a_broken_off_download_back_ready_to_start() {
    let mut es = Vec::new();
    restore_into(&mut es, vec![Trashed { entry: broken_off("a", 5), extra: Vec::new() }]);
    assert!(!es[0].waits_to_retry(Instant::now()));
}

#[test]
fn a_download_waiting_to_start_again_keeps_its_room() {
    let mut first = sized("e1", "show", State::Queued, 4);
    first.broke_off(STALLED.into());
    let es = [first, sized("e2", "show", State::Queued, 4), sized("m", "other", State::Queued, 1)];
    let (start, no_room) = plan_of(&es, Some(5), 2);
    assert_eq!((start, no_room), (vec!["m".to_string()], vec!["e2".to_string()]));
    // Without a limit the others don't wait for it.
    assert_eq!(plan_of(&es, None, 2).0, ["e2", "m"]);
}

#[test]
fn a_file_that_starts_over_each_time_fails_in_the_end() {
    let now = Instant::now();
    let mut e = broken_off("a", 40);
    let mut failed = false;
    for bytes in [40, 30, 35, 20, 30, 25] {
        e.bytes = bytes;
        failed = failed || e.retry_later(now);
    }
    assert!(failed);
}

#[test]
fn getting_further_gives_a_download_its_restarts_back() {
    let now = Instant::now();
    let mut e = broken_off("a", 5);
    let mut converted = Entry { quality: 4, ..broken_off("b", 5) };
    for step in 0..RESTARTS.len() as u64 {
        e.bytes += 1 + step;
        converted.bytes += 1 + step;
        assert!(!e.retry_later(now) && !converted.retry_later(now));
    }
    e.bytes += 1;
    converted.bytes += 1;
    assert!(!e.retry_later(now));
    assert!(converted.retry_later(now), "a conversion starts from zero each time");
}

#[test]
fn live_reports_are_not_offline_progress() {
    let t = Instant::now();
    let mut e = Entry { state: State::Done, position_ticks: 10, ..Entry::default() };
    // Playing online: noted, then reported.
    e.note_local(false, t);
    assert!(e.pending_sync && !e.waits_for_sync(t));
    assert!(e.take_report(10));
    assert!(!e.pending_sync);
    // A report of an older position doesn't cover a newer one.
    e.position_ticks = 20;
    e.note_local(false, t);
    assert!(!e.take_report(10));
    assert!(e.pending_sync);
    // Playback stopped without reaching the server.
    assert!(e.waits_for_sync(t + LIVE_GRACE));
    e.live = Live::No;
    assert!(e.waits_for_sync(t));
}

#[test]
fn progress_shows_as_waiting_soon_after_playback_stopped() {
    let t = Instant::now();
    let mut e = Entry { state: State::Done, position_ticks: 10, ..Entry::default() };
    e.note_local(false, t);
    assert!(!e.shows_unsent(t + UNSENT_AFTER), "it still plays");
    for live in [Live::Stopped(t), Live::Finished(t)] {
        e.live = live;
        assert!(!e.shows_unsent(t), "the server gets a moment");
        assert!(e.shows_unsent(t + UNSENT_AFTER));
        assert!(!e.waits_for_sync(t + UNSENT_AFTER), "the report may still arrive");
    }
    // Played again at once, or a late report arrives: as before the stop.
    e.live = Live::Stopped(t);
    assert!(e.clone().take_report(10));
    e.note_local(false, t);
    assert_eq!(e.live, Live::Playing(t));
}

#[test]
fn watched_offline_survives_a_replay() {
    let t = Instant::now();
    let mut e = Entry { state: State::Done, played: true, ..Entry::default() };
    e.note_local(true, t);
    // The "stopped" report is on its way.
    assert!(!e.waits_for_sync(t));
    assert!(!e.take_report(0));
    // Played again without it having arrived: the sync pass sends it.
    e.note_local(false, t);
    assert!(!e.take_report(0));
    assert!(e.waits_for_sync(t));
}

#[test]
fn earlier_offline_progress_still_syncs_while_playing() {
    let t = Instant::now();
    // Watched offline, played again before that was sent: a progress
    // report says nothing about it having been watched.
    let mut e = Entry { state: State::Done, played: true, pending_sync: true, position_ticks: 10, ..Entry::default() };
    e.note_local(false, t);
    assert!(e.waits_for_sync(t));
    assert!(!e.take_report(10));
    assert!(e.pending_sync);
}

#[test]
fn a_rewatched_download_is_news_when_watched_again() {
    let seen = jellyfin::UserData { played: true, ..Default::default() };
    // Queued when it was already watched, to see it again.
    let mut e = episode("again", 1, 1, true, Some(100));
    e.item.user_data = Some(seen.clone());
    e.position_ticks = 50;
    assert_eq!(e.watch_again(), Some(Some(100)));
    assert!(!e.played && e.watched_at.is_none());
    assert_eq!(e.position_ticks, 50, "it may have been begun already");
    assert_eq!(e.watch_again(), None);
    // Finished on another device.
    let list = Downloads::default();
    let show = ["show".to_string()];
    list.hold(&show);
    list.hold(&show);
    for _ in 0..2 {
        assert_eq!(list.take_watch(&mut e, &seen, COUNT), (false, false), "not while a mark of it can be undone");
        list.release(&show);
    }
    assert_eq!(list.take_watch(&mut e, &seen, COUNT), (true, true));
}

#[test]
fn play_on_a_shows_page_finds_the_episode_on_the_disk() {
    let mut list = vec![episode("e1", 1, 1, false, None), episode("e2", 1, 2, false, None), episode("e3", 1, 3, false, None)];
    list[2].item.season_id = Some("season".into());
    let next = |list: &[Entry], id: &str, named| next_in(list, id, named).map(|e| e.id.clone());
    assert_eq!(next(&list, "show", None).as_deref(), Some("e1"));
    // The one the button names if it is here, or the next one once it was
    // watched, but not an older one.
    assert_eq!(next(&list, "show", Some("e2")).as_deref(), Some("e2"));
    assert_eq!(next(&list, "show", Some("e9")).as_deref(), Some("e1"));
    list[1].played = true;
    assert_eq!(next(&list, "show", Some("e2")).as_deref(), Some("e3"));
    list[0].state = State::Queued;
    assert_eq!(next(&list, "show", None).as_deref(), Some("e3"));
    assert_eq!(next(&list, "season", None).as_deref(), Some("e3"));
    assert_eq!(next(&list, "another", None), None);
}

fn episode(id: &str, season: i32, n: i32, played: bool, watched_at: Option<i64>) -> Entry {
    Entry {
        id: id.into(),
        item: Item {
            id: id.into(),
            kind: ItemKind::Episode,
            series_id: Some("show".into()),
            parent_index_number: Some(season),
            index_number: Some(n),
            ..Item::default()
        },
        state: State::Done,
        played,
        watched_at,
        ..Entry::default()
    }
}

#[test]
fn play_on_a_show_starts_a_special_only_once_its_seasons_are_watched() {
    // As they are listed: Specials first.
    let mut list = vec![episode("special", 0, 1, false, None), episode("e1", 1, 1, true, None), episode("e2", 1, 2, false, None)];
    let next = |list: &[Entry]| next_of(list).map(|e| e.id.clone());
    assert_eq!(next(&list).as_deref(), Some("e2"));
    list[0].position_ticks = 5;
    assert_eq!(next(&list).as_deref(), Some("special"), "begun, so it goes on");
    list[0].position_ticks = 0;
    list[2].played = true;
    assert_eq!(next(&list).as_deref(), Some("special"));
    list[0].played = true;
    assert_eq!(next(&list).as_deref(), Some("e1"), "all are watched: from the start");
    assert_eq!(next(&list[..1]).as_deref(), Some("special"));
}

#[test]
fn after_a_downloaded_special_comes_the_next_unwatched_episode() {
    let mut list = vec![episode("special", 0, 1, false, None), episode("e2", 1, 2, false, None), episode("e1", 1, 1, true, None)];
    let special = list[0].item.clone();
    let next = |list: &[Entry]| next_downloaded(list, &special, None).map(|e| e.id);
    assert_eq!(next(&list).as_deref(), Some("e2"));
    list[1].played = true;
    assert_eq!(next(&list), None, "all are watched");
    list.iter_mut().for_each(|e| e.user_id = "me".into());
    let other = ("server".to_string(), "you".to_string());
    assert_eq!(next_downloaded(&list, &special, Some(&other)).map(|e| e.id).as_deref(), Some("e1"), "but not by this account");
    assert_eq!(next_downloaded(&list, &list[2].item, None).map(|e| e.id).as_deref(), Some("e2"), "as ever after the others");
}

#[test]
fn continue_watching_has_what_was_begun_then_the_next_of_each_show() {
    let of = |show: &str, mut e: Entry| {
        e.item.series_id = Some(show.into());
        e
    };
    let mut list = vec![
        of("a", episode("a0", 0, 1, false, None)),
        of("a", episode("a1", 1, 1, true, None)),
        of("a", episode("a2", 1, 2, false, None)),
        of("b", episode("b1", 1, 1, false, None)),
        of("c", episode("c1", 1, 1, false, None)),
        of("c", episode("c2", 1, 2, false, None)),
        Entry { id: "film".into(), item: Item { id: "film".into(), kind: ItemKind::Movie, ..Item::default() }, state: State::Done, ..Entry::default() },
    ];
    let ids = |list: &[Entry]| go_on(list).iter().map(|e| e.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&list), ["a2", "b1", "c1"], "no special, and no film that wasn't begun");
    // Of the show watched last first.
    list[3].last_played = Some("2026-12-24T20:00:00Z".into());
    assert_eq!(ids(&list), ["b1", "a2", "c1"]);
    // Begun, the last one first. The one that was seen before is seen again.
    (list[5].position_ticks, list[5].last_played) = (5, Some("2026-12-20T20:00:00Z".into()));
    (list[6].position_ticks, list[6].played, list[6].last_played) = (5, true, Some("2026-12-21T20:00:00Z".into()));
    assert_eq!(ids(&list), ["film", "c2", "b1", "a2"]);
    // Another device can have been later.
    let there = jellyfin::UserData { playback_position_ticks: 5, last_played_date: Some("2026-12-22T08:00:00.1234567Z".into()), ..Default::default() };
    list[5].position_ticks = 1;
    assert!(take_server_state(&mut list[5], &there, 0.9, false));
    assert_eq!(ids(&list), ["c2", "film", "b1", "a2"]);
    list[5].played_there = None;
    // One without a season is listed under Specials, so it comes last too.
    list[0].item.parent_index_number = None;
    assert_eq!(ids(&list), ["film", "c2", "b1", "a2"]);
}

#[test]
fn a_file_that_went_away_is_noticed_while_the_app_runs() {
    let list = Downloads::default();
    let with = |id: &str, state| Entry { file: format!("/{id}.mkv"), ..trash_entry(id, state) };
    list.with_entries(|es| es.extend([with("gone", State::Done), with("here", State::Done), Entry { bytes: 1, ..with("waits", State::Queued) }]));
    let state = |id: &str| list.with_entry(id, |e| e.state).unwrap();
    assert!(!list.has_files_to_find(true));
    assert!(list.has_files_to_find(false));
    // Finished after the look began, so it says nothing about this one.
    let look = |file: &str| {
        list.with_entry("waits", |e| e.state = State::Done);
        // The one before is told already.
        assert!(file != "/here.mkv" || state("gone") == State::Failed);
        (file == "/here.mkv").then_some(7)
    };
    assert!(list.look_for_files(false, look));
    assert_eq!((state("here"), state("gone"), state("waits")), (State::Done, State::Failed, State::Done));
    assert!(!list.look_for_files(true, |f| { assert_eq!(f, "/gone.mkv"); None }), "nothing new");
    assert!(list.look_for_files(true, |_| Some(7)));
    assert_eq!(state("gone"), State::Done);
}

#[test]
fn a_queued_download_whose_whole_file_is_back_needs_no_room() {
    let list = Downloads::default();
    let limits = Limits { space: None, at_once: 1, quality: 0 };
    // Tried again while its drive was away.
    list.with_entries(|es| es.push(Entry { file: "/film.mkv".into(), ..sized("film", "a", State::Queued, 20) }));
    list.note_free(Some(5 * GB));
    let starts = || list.start_next(&Account::default(), &limits, || true).expect("may").len();
    assert_eq!(starts(), 0);
    assert!(list.look_for_files(true, |_| Some(20 * GB)));
    list.note_free(Some(5 * GB));
    assert_eq!(starts(), 1);
}

#[test]
fn files_on_a_drive_that_is_away_still_take_their_space() {
    let top = std::env::temp_dir().join(format!("kuragari-away-{}", std::process::id()));
    let list = Downloads::default();
    let file = top.join("Movies/Film/Film.mkv").display().to_string();
    list.with_entries(|es| es.push(Entry { file, bytes: 50, total: Some(50), ..trash_entry("film", State::Done) }));
    let takes = || list.with_entry("film", |e| e.committed()).unwrap();
    assert!(list.look_for_files(false, file_len));
    assert_eq!(takes(), 50, "the drive isn't connected");
    // Nor at the next start. The folder it is mounted in stays.
    std::fs::create_dir_all(&top).expect("folder");
    list.with_entries(|es| {
        es[0].away = false;
        carry_on(es, file_len);
    });
    assert_eq!(takes(), 50);
    // It is there, but the films were deleted by hand.
    std::fs::create_dir_all(top.join("Shows")).expect("folder");
    assert!(!list.look_for_files(true, file_len));
    assert_eq!(takes(), 0);
    std::fs::remove_dir_all(&top).expect("removed");
}

#[test]
fn cleanup_after_days() {
    let now = 100 * DAY;
    let list = [
        episode("old", 1, 1, true, Some(now - 8 * DAY)),
        episode("recent", 1, 2, true, Some(now - DAY)),
        episode("unwatched", 1, 3, false, None),
    ];
    assert_eq!(due_for_cleanup(&list, now, |_| Cleanup::AfterDays(7)), ["old"]);
    assert_eq!(due_for_cleanup(&list, now, |_| Cleanup::RightAway), ["old", "recent"]);
    assert!(due_for_cleanup(&list, now, |_| Cleanup::Keep).is_empty());
}

#[test]
fn cleanup_after_hours() {
    let now = 100 * DAY;
    let hour = DAY / 24;
    let list = [
        episode("due", 1, 1, true, Some(now - 6 * hour)),
        episode("not yet", 1, 2, true, Some(now - 6 * hour + 1)),
        episode("unwatched", 1, 3, false, None),
    ];
    assert_eq!(due_for_cleanup(&list, now, |_| Cleanup::AfterHours(6)), ["due"]);
}

#[test]
fn cleanup_hours_are_days_when_whole() {
    for (hours, is, says, saved) in [
        (1, Cleanup::AfterHours(1), "Delete 1 hour after watching", (1, 1)),
        (36, Cleanup::AfterHours(36), "Delete 36 hours after watching", (2, 36)),
        (24, Cleanup::AfterDays(1), "Delete 1 day after watching", (1, 0)),
        (MAX_CLEANUP_HOURS, Cleanup::AfterDays(365), "Delete 365 days after watching", (365, 0)),
    ] {
        assert_eq!(Cleanup::after_hours(hours), is);
        assert_eq!(is.describe(), says);
        assert_eq!(cleanup_settings(hours), saved);
        assert_eq!(cleanup_hours(saved.0, saved.1), hours);
    }
    assert_eq!(Cleanup::AfterHours(6).sentence(), "Watched episodes are deleted 6 hours after watching.");
}

#[test]
fn cleanup_keeps_the_last_few_per_show() {
    let now = 100 * DAY;
    let mut other = episode("other", 1, 1, true, Some(now - 9 * DAY));
    other.item.series_id = Some("other show".into());
    let mut movie = episode("movie", 0, 0, true, Some(now - 9 * DAY));
    movie.item.kind = ItemKind::Movie;
    let list = [
        episode("e1", 1, 1, true, Some(now - 3 * DAY)),
        episode("e2", 1, 2, true, Some(now - 2 * DAY)),
        // Watched at the same time: the later episode counts as newer.
        episode("e3", 1, 3, true, Some(now - DAY)),
        episode("e4", 1, 4, true, Some(now - DAY)),
        episode("e5", 1, 5, false, None),
        other,
        movie,
    ];
    let mut due = due_for_cleanup(&list, now, |_| Cleanup::KeepLast(2));
    due.sort();
    assert_eq!(due, ["e1", "e2"]);
}

#[test]
fn cleanup_modes_round_trip() {
    for c in [Cleanup::Keep, Cleanup::RightAway, Cleanup::AfterDays(14), Cleanup::AfterHours(6), Cleanup::KeepLast(3)] {
        let (m, d, k) = c.parts(Cleanup::Keep);
        assert_eq!(Cleanup::from_parts(m, d as u32, k as u32), c);
    }
    assert_eq!(Cleanup::AfterDays(7).describe(), "Delete 1 week after watching");
    assert_eq!(Cleanup::KeepLast(2).describe(), "Keep the last 2");
    assert_eq!(Cleanup::Keep.sentence(), "Watched episodes are kept.");
    assert_eq!(Cleanup::KeepLast(1).sentence(), "Only the last watched episode is kept.");
}

#[test]
fn a_show_can_have_its_own_cleanup() {
    let own = ShowRule { cleanup: Some(Cleanup::Keep), ..Default::default() };
    let rules: HashMap<String, ShowRule> = [("show".to_owned(), own), ("plain".to_owned(), ShowRule::default())].into();
    let of = |series: &str, kind| {
        let mut e = episode("e", 1, 1, true, None);
        (e.item.series_id, e.item.kind) = (Some(series.into()), kind);
        cleanup_for(&e, &rules, Cleanup::RightAway)
    };
    assert_eq!(of("show", ItemKind::Episode), Cleanup::Keep);
    assert_eq!([of("plain", ItemKind::Episode), of("other", ItemKind::Episode)], [Cleanup::RightAway; 2]);
    assert_eq!(of("show", ItemKind::Movie), Cleanup::RightAway, "films go by Settings");
}

#[test]
fn a_picked_download_belongs_to_who_picked_it() {
    let d = Downloads::new(Default::default(), Default::default());
    let me = ("server".to_owned(), "me".to_owned());
    assert_eq!(d.add(&[Item { id: "a".into(), ..Item::default() }], &me, 5), 1);
    let added = d.with_entries(|es| es.iter().map(|e| (e.server_id.clone(), e.user_id.clone(), e.added, e.state)).collect::<Vec<_>>());
    assert_eq!(added.unwrap(), [(me.0, me.1, 5, State::Queued)]);
}

/// iOS carries transfers on while the app is closed.
#[test]
fn only_a_download_that_waits_takes_its_transfer_back() {
    let one = |id: &str, state| Entry { file: format!("{id}.mkv"), media_source: Some(Default::default()), ..trash_entry(id, state) };
    let list = vec![one("waits", State::Queued), one("paused", State::Paused), trash_entry("no file", State::Queued)];
    let d = Downloads::new((list, Vec::new()), Default::default());
    assert!(["paused", "no file", "unknown"].iter().all(|id| d.adopt(id).is_none()));
    assert!(d.adopt("waits").is_some());
    assert!(d.adopt("waits").is_none(), "it runs already");
}

fn server_episode(id: &str, season: i32, n: i32, played: bool) -> Item {
    Item {
        id: id.into(),
        kind: ItemKind::Episode,
        parent_index_number: Some(season),
        index_number: Some(n),
        user_data: Some(jellyfin::UserData { played, ..Default::default() }),
        ..Item::default()
    }
}

#[test]
fn season_menu_says_what_a_press_downloads() {
    let ep = |id: &str, season: i32| Item { season_id: Some(format!("s{season}")), ..server_episode(id, season, 1, false) };
    let mut missing = ep("s2e2", 2);
    missing.location_type = Some("Virtual".into());
    let eps = [ep("sp", 0), ep("s1e1", 1), ep("s1e2", 1), ep("s2e1", 2), missing];
    let seasons = by_season(&eps);
    let rows = |states: &[(&str, State)]| {
        let states = states.iter().map(|(id, s)| (id.to_string(), *s)).collect();
        season_rows(&seasons, &states, &HashSet::new())
            .into_iter()
            .map(|r| format!("{}|{}|{}|{}", r.name, r.status.note, r.status.short, r.left.len()))
            .collect::<Vec<_>>()
    };
    // Specials go last and aren't part of "All seasons"; an episode
    // without a file isn't counted.
    assert_eq!(rows(&[]), [
        "All seasons|3 episodes|3|3",
        "Season 1|2 episodes|2|2",
        "Season 2|1 episode|1|1",
        "Specials|1 episode|1|1",
    ]);
    assert_eq!(rows(&[("s1e1", State::Done), ("s2e1", State::Queued), ("sp", State::Failed)]), [
        "All seasons|1 more episode|1 more|1",
        "Season 1|1 more episode|1 more|1",
        "Season 2|Downloading, 0 of 1 done|0 of 1|0",
        "Specials|1 failed|1 failed|0",
    ]);
    assert_eq!(rows(&[("s1e1", State::Done), ("s1e2", State::Done), ("s2e1", State::Paused)]), [
        "All seasons|Paused|Paused|0",
        "Season 1|Downloaded||0",
        "Season 2|Paused|Paused|0",
        "Specials|1 episode|1|1",
    ]);
    // What Play names, over them.
    let next = |id: &str, states: &[(&str, State)]| {
        let states = states.iter().map(|(id, s)| (id.to_string(), *s)).collect();
        next_row(&seasons, id, &states, &HashSet::new()).map(|r| format!("{}|{}|{}|{}", r.name, r.status.note, r.status.short, r.left.len()))
    };
    assert_eq!(next("s1e2", &[]).as_deref(), Some("Next episode|S1 · E1|S1 · E1|1"));
    assert_eq!(next("s1e2", &[("s1e2", State::Done)]).as_deref(), Some("Next episode|S1 · E1, downloaded|S1 · E1|0"));
    assert_eq!(next("s2e2", &[]), None, "it has no file");
    assert!(next_row(&by_season(&eps[1..2]), "s1e1", &HashMap::new(), &HashSet::new()).is_none(), "the only one");
    // One season: its row alone, for a button without a menu.
    let one = by_season(&eps[1..3]);
    assert_eq!(season_rows(&one, &HashMap::new(), &HashSet::new()).len(), 1);
    // Held back by the space limit: not "downloading".
    let states = HashMap::from([("s1e1".to_string(), State::Done), ("s1e2".to_string(), State::Queued)]);
    let row = &season_rows(&one, &states, &HashSet::from(["s1e2".to_string()]))[0];
    assert_eq!((row.status.state, row.status.note.as_str(), row.status.active), ("no-space", "Waiting for space, 1 of 2 done", 0));
}

#[test]
fn a_show_counts_as_deleted_once_nothing_of_it_is_left() {
    let ep = |id: &str, show: &str, season| Entry {
        id: id.into(),
        item: Item {
            kind: ItemKind::Episode,
            series_id: Some(show.into()),
            parent_index_number: Some(season),
            ..Item::default()
        },
        ..Entry::default()
    };
    let movie = Entry { item: Item { kind: ItemKind::Movie, id: "m".into(), ..Item::default() }, ..Entry::default() };
    let list = [
        ep("a1", "a", 1),
        ep("a2", "a", 2),
        ep("b1", "b", 1),
        // Deleted before, kept until its progress syncs.
        Entry { removed: true, ..ep("b2", "b", 2) },
        Entry { removed: true, ..ep("c1", "c", 1) },
        movie,
    ];
    let set = |keys: &[&str]| keys.iter().map(|k| k.to_string()).collect::<HashSet<_>>();
    assert_eq!(emptied_shows(&list, |_| true), set(&["a", "b"]));
    assert_eq!(emptied_shows(&list, |e| group_key(&e.item) == "a"), set(&["a"]));
    // One of two seasons, then the only season left.
    assert_eq!(emptied_shows(&list, |e| group_key(&e.item) == "a" && season_of(&e.item) == 1), set(&[]));
    assert_eq!(emptied_shows(&list, |e| group_key(&e.item) == "b" && season_of(&e.item) == 1), set(&["b"]));
}

#[test]
fn deleting_picked_files_only_stops_shows_given_up_on() {
    let list = [
        episode("e1", 1, 1, true, None),
        episode("e2", 1, 2, false, None),
    ];
    assert_eq!(abandoned_shows(&list, |_| true), HashSet::from(["show".to_string()]));
    // One stays; all watched; or just the one episode there was.
    assert!(abandoned_shows(&list, |e| e.id == "e1").is_empty());
    assert!(abandoned_shows(&[episode("e1", 1, 1, true, None), episode("e2", 1, 2, true, None)], |_| true).is_empty());
    assert!(abandoned_shows(&list[1..], |_| true).is_empty());
}

#[test]
fn deleting_a_show_stops_its_auto_download_and_undo_resumes_it() {
    let rule = |sync, cleanup| ShowRule { title: "Show".into(), sync, as_in_settings: false, cleanup, quality: None, error: None, left_out: false, synced_by: None };
    let before = HashMap::from([
        ("plain".to_string(), rule(3, None)),
        ("own-cleanup".to_string(), rule(5, Some(Cleanup::Keep))),
        ("not-synced".to_string(), rule(0, Some(Cleanup::RightAway))),
        ("other".to_string(), rule(2, None)),
    ]);
    let keys: HashSet<String> = ["plain", "own-cleanup", "not-synced", "no-rule"].map(String::from).into();
    let mut rules = before.clone();
    let stopped = stop_rules(&mut rules, &keys);
    assert_eq!(stopped.len(), 2);
    assert!(!rules.contains_key("plain"));
    assert_eq!(rules["own-cleanup"], rule(0, Some(Cleanup::Keep)));
    assert_eq!(rules["not-synced"], before["not-synced"]);
    assert_eq!(rules["other"], before["other"]);
    assert_eq!(stopped_text(&stopped), " and turned off auto-download for 2 series");
    assert_eq!(stopped_text(&stopped[..1]), " and turned off auto-download for Show");
    assert_eq!(stopped_text(&[]), "");

    let mut undone = rules.clone();
    resume_rules(&mut undone, stopped.clone());
    assert_eq!(undone, before);

    // Changed again before Undo: the newer choice stays.
    rules.insert("plain".into(), rule(10, None));
    rules.remove("own-cleanup");
    resume_rules(&mut rules, stopped);
    assert_eq!(rules["plain"].sync, 10);
    assert_eq!(rules["own-cleanup"], rule(5, None));
}

#[test]
fn shows_as_in_settings_follow_the_number_there() {
    let rule = |sync, as_in_settings| ShowRule { sync, as_in_settings, ..ShowRule::default() };
    let key = |s: &str| HashSet::from([s.to_string()]);
    let mut rules = HashMap::from([("own".to_string(), rule(3, false)), ("follows".to_string(), rule(3, true))]);
    assert!(follow_settings(&mut rules, 12, &key("own")));
    assert_eq!((rules["own"].sync, rules["follows"].sync), (3, 12));
    assert!(!follow_settings(&mut rules, 12, &HashSet::new()), "nothing new");
    // Deleting the show turns it off, and Undo brings it back as it was.
    let stopped = stop_rules(&mut rules, &key("follows"));
    assert!(!rules.contains_key("follows"));
    resume_rules(&mut rules, stopped);
    assert_eq!(rules["follows"], rule(12, true));
    // On a Watching list it goes by that, and by the number again after it.
    assert!(follow_settings(&mut rules, 12, &key("follows")));
    assert_eq!(rules["follows"], rule(0, true));
    let left = leave_out_rules(&mut rules, &[&"follows".to_string()], &HashMap::new());
    assert!(!follow_settings(&mut rules, 12, &HashSet::new()), "left out for good");
    resume_rules(&mut rules, left);
    assert!(follow_settings(&mut rules, 12, &HashSet::new()));
    assert_eq!(rules["follows"], rule(12, true));
}

#[test]
fn undo_puts_a_left_out_show_back_on_the_watching_list() {
    // Left out by deleting it: with a cleanup of its own, and with nothing.
    let own = ShowRule { title: "Show".into(), cleanup: Some(Cleanup::Keep), ..ShowRule::default() };
    let plain = ShowRule { title: "Show".into(), ..ShowRule::default() };
    let mut rules = HashMap::from([
        ("own".to_string(), ShowRule { left_out: true, ..own.clone() }),
        ("plain".to_string(), ShowRule { left_out: true, ..plain.clone() }),
    ]);
    assert!(!rules["plain"].is_default());
    let stopped = vec![("own".to_string(), own.clone()), ("plain".to_string(), plain)];
    resume_rules(&mut rules, stopped);
    assert_eq!(rules, HashMap::from([("own".to_string(), own)]));
}

#[test]
fn sync_picks_the_next_unwatched_episodes() {
    let mut missing = server_episode("s2e2", 2, 2, false);
    missing.location_type = Some("Virtual".into());
    let eps = [
        server_episode("special", 0, 1, false),
        server_episode("s1e1", 1, 1, false), // skipped before the last watched one
        server_episode("s1e2", 1, 2, true),
        server_episode("s1e3", 1, 3, false),
        server_episode("s2e1", 2, 1, false),
        missing,
        server_episode("s2e3", 2, 3, false),
    ];
    let ids = |v: Vec<&Item>| v.into_iter().map(|e| e.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(sync_targets(&eps, &HashSet::new(), 2)), ["s1e3", "s2e1"]);
    // Watched here, not yet on the server.
    let here: HashSet<String> = ["s1e3".to_string()].into();
    assert_eq!(ids(sync_targets(&eps, &here, 5)), ["s2e1", "s2e3"]);
    // Nothing watched yet: from the start.
    let fresh: Vec<Item> = eps.iter().cloned().map(|mut e| { e.user_data = None; e }).collect();
    assert_eq!(ids(sync_targets(&fresh, &HashSet::new(), 1)), ["s1e1"]);
}

#[test]
fn episodes_set_back_to_unwatched_are_found() {
    let eps = [("skipped", false), ("back1", false), ("back2", false), ("watched", true), ("after", false)];
    let eps: Vec<Item> = eps.into_iter().zip(1..).map(|((id, played), n)| server_episode(id, 1, n, played)).collect();
    let set = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<HashSet<_>>();
    let got = |here: &[&str], there: &[&str], n| {
        let back = set(&["back1", "back2", "after"]);
        set_back(&eps, &set(here), &set(there), &back, n).into_iter().map(|e| e.id.as_str()).collect::<Vec<_>>()
    };
    assert_eq!(got(&[], &[], 5), ["back1", "back2"], "what comes after the last watched one is for sync_targets");
    assert_eq!(got(&[], &[], 1), ["back1"]);
    // Watched again here, which the server doesn't know yet.
    assert_eq!(got(&["back1"], &[], 5), ["back2"]);
    // AniList still has the last one.
    assert_eq!(got(&[], &["after"], 5), ["back1", "back2", "after"]);
}

/// An episode of show `show` in `state`: on disk, or a size asked for.
fn sized(id: &str, show: &str, state: State, gb: u64) -> Entry {
    let mut e = episode(id, 1, 1, false, None);
    e.item.series_id = Some(show.into());
    e.item.name = id.into();
    e.state = state;
    match state {
        State::Done => (e.bytes, e.total) = (gb * GB, Some(gb * GB)),
        _ if gb > 0 => e.expected = Some(Expected { quality: 0, bytes: gb * GB }),
        _ => {}
    }
    e
}

fn plan_of(es: &[Entry], limit: Option<u64>, slots: usize) -> (Vec<String>, Vec<String>) {
    let p = plan(es, 0, limit.map(|l| Room { most: l * GB, disk: false }), limit.map(|l| l * GB), slots, |_| true, |_| 0);
    let mut no_room: Vec<String> = p.no_room.into_iter().collect();
    no_room.sort();
    (p.start, no_room)
}

#[test]
fn the_space_limit_holds_new_downloads_back() {
    let es = [
        sized("done", "a", State::Done, 6),
        sized("running", "a", State::Downloading, 2),
        sized("a1", "a", State::Queued, 3),
        sized("a2", "a", State::Queued, 1),
        sized("b1", "b", State::Queued, 2),
        sized("b2", "b", State::Queued, 1),
    ];
    // No limit: the queue in order, as far as the slots go.
    assert_eq!(plan_of(&es, None, 2), (vec!["a1".into(), "a2".into()], vec![]));
    // 8 of 10 GB are taken (a running one counts in full). a1 doesn't
    // fit and a2 waits behind it; b1 takes the rest, so b2 is held too.
    let (start, no_room) = plan_of(&es, Some(10), 2);
    assert_eq!(start, ["b1"]);
    assert_eq!(no_room, ["a1", "a2", "b2"]);
    // Room for everything again.
    assert_eq!(plan_of(&es, Some(15), 9).1, Vec::<String>::new());
    // Already over a lowered limit: nothing starts.
    assert_eq!(plan_of(&es, Some(5), 9).0, Vec::<String>::new());
}

#[test]
fn a_download_of_unknown_size_starts_while_there_is_room() {
    let mut es = vec![sized("done", "a", State::Done, 9), sized("new", "a", State::Queued, 0)];
    assert_eq!(plan_of(&es, Some(10), 1).0, ["new"]);
    assert_eq!(plan_of(&es, Some(9), 1).1, ["new"]);
    // One bigger than the whole limit doesn't keep its show waiting.
    es.push(sized("huge", "b", State::Queued, 20));
    es.push(sized("small", "b", State::Queued, 1));
    assert_eq!(plan_of(&es, Some(10), 9), (vec!["new".into(), "small".into()], vec!["huge".into()]));
}

#[test]
fn a_shows_next_download_waits_for_the_size_of_the_one_before() {
    let mut es =
        vec![sized("a1", "a", State::Queued, 0), sized("a2", "a", State::Queued, 0), sized("b1", "b", State::Queued, 0)];
    // Not held back for space, only not started yet.
    assert_eq!(plan_of(&es, Some(10), 3), (vec!["a1".into(), "b1".into()], vec![]));
    assert_eq!(plan_of(&es, None, 3).0, ["a1", "a2", "b1"]);
    es[0].state = State::Downloading;
    assert_eq!(plan_of(&es, Some(10), 3).0, ["b1"]);
    // One that waits to start again keeps its room meanwhile.
    es[1] = sized("a2", "a", State::Queued, 8);
    es[1].broke_off("gone".into());
    es[2] = sized("b1", "b", State::Queued, 5);
    assert_eq!(plan_of(&es, Some(10), 3).1, ["b1"]);
    es[1] = sized("a2", "a", State::Queued, 0);
    es[2] = sized("b1", "b", State::Queued, 0);
    // The server has answered, with a size or without one.
    es[0].measured = Some(Instant::now());
    assert_eq!(plan_of(&es, Some(10), 3).0, ["a2", "b1"]);
}

#[test]
fn a_download_is_back_when_its_file_is() {
    let mut e = Entry { bytes: 5, file: "/drive/a.mkv".into(), ..trash_entry("a", State::Done) };
    assert!(!e.look_for_file(|_| Some(5)));
    assert!(e.look_for_file(|_| None));
    assert_eq!((e.state, e.bytes), (State::Failed, 0));
    assert!(!e.look_for_file(|_| None));
    assert!(e.look_for_file(|_| Some(5)));
    assert_eq!((e.state, e.bytes, e.error.clone()), (State::Done, 5, None));
    // As an older build marked it.
    e.state = State::Failed;
    e.error = Some("The file is missing. Download it again.".into());
    assert!(e.look_for_file(|_| Some(5)));
    // Failed for another reason: a file there may be another's.
    e.state = State::Failed;
    e.error = Some("Couldn't write the file".into());
    assert!(!e.look_for_file(|_| Some(5)));
    assert_eq!(e.state, State::Failed);
}

#[test]
fn a_part_file_counts_once() {
    let mut half = sized("half", "a", State::Queued, 4);
    half.bytes = 2 * GB;
    let es = [sized("done", "a", State::Done, 6), half];
    assert_eq!(plan_of(&es, Some(10), 1).0, ["half"]);
    assert_eq!(plan_of(&es, Some(9), 1).1, ["half"]);
}

#[test]
fn a_conversion_needs_no_more_than_the_original() {
    let video = |codec: &str| jellyfin::MediaStream {
        kind: jellyfin::StreamKind::Video,
        codec: Some(codec.into()),
        ..Default::default()
    };
    let found_as = |codec: &str, estimate, size| Measured {
        item: Item::default(),
        start: PlaybackStart {
            item_id: String::new(),
            stream_url: String::new(),
            play_session_id: String::new(),
            media_source_id: String::new(),
            play_method: PlayMethod::DirectPlay,
            media_source: MediaSource { size, media_streams: vec![video(codec)], ..Default::default() },
            external_subtitles: Vec::new(),
            more_audio: Vec::new(),
        },
        mbit: 20,
        estimate,
    };
    let found = |estimate, size| found_as("h264", estimate, size);
    assert_eq!(found(Some(17 * GB), Some(3 * GB)).space(), Some(3 * GB));
    // From HEVC the result can be bigger than the original.
    assert_eq!(found_as("hevc", Some(17 * GB), Some(3 * GB)).space(), Some(6 * GB));
    assert_eq!(found(Some(2 * GB), Some(3 * GB)).space(), Some(2 * GB));
    assert_eq!(found(None, Some(3 * GB)).space(), Some(3 * GB));
    assert_eq!(found(None, None).space(), None);
}

#[test]
fn deleted_downloads_keep_their_space_until_undo_ends() {
    let es = [sized("done", "a", State::Done, 4), sized("new", "a", State::Queued, 4)];
    let no_room = |parked: u64| plan(&es, parked * GB, Some(Room { most: 10 * GB, disk: false }), Some(10 * GB), 1, |_| true, |_| 0).no_room.len();
    assert_eq!((no_room(3), no_room(2)), (1, 0));
}

#[test]
fn a_size_only_counts_for_its_quality() {
    let mut e = sized("e", "a", State::Queued, 4);
    assert_eq!(e.size_at(0), Some(4 * GB));
    assert_eq!(e.size_at(6), None);
    e.expected = None;
    e.total = Some(GB);
    e.quality = 6;
    assert_eq!((e.size_at(6), e.size_at(0)), (Some(GB), None));
}

#[test]
fn a_show_can_have_its_own_quality() {
    let rule = |quality| ShowRule { quality, ..ShowRule::default() };
    let q = Qualities { rules: HashMap::from([("a".into(), rule(Some(6))), ("b".into(), rule(Some(0)))]), global: 10 };
    let of = |show: &str| q.of(&sized("e", show, State::Queued, 0).item);
    assert_eq!((of("a"), of("b"), of("c")), (6, 0, 10));
    assert_eq!(q.of(&Item { id: "a".into(), kind: ItemKind::Movie, ..Item::default() }), 10);
    assert!(rule(None).is_default() && !rule(Some(0)).is_default());
    // Rules saved before shows had a quality.
    let old: ShowRule = serde_json::from_value(serde_json::json!({"title": "A", "sync": 3})).unwrap();
    assert_eq!(old.quality, None);
}

#[test]
fn a_rewatch_goes_ahead_of_a_held_new_episode() {
    let entry = |id: &str, auto| Entry { id: id.into(), auto, ..Entry::default() };
    let mut es = vec![entry("new", true), entry("movie", false), entry("again2", true), entry("again1", true)];
    order_synced(&mut es, &["again1", "again2", "new"]);
    let ids: Vec<&str> = es.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["again1", "movie", "again2", "new"]);
}

#[test]
fn one_broken_item_does_not_stop_the_others_being_measured() {
    let status = |status| jellyfin::Error::Status { status, body: String::new() };
    assert!(!server_is_away(&status(500)));
    assert!(!server_is_away(&jellyfin::Error::NotFound("x".into())));
    assert!(server_is_away(&status(503)));
    assert!(server_is_away(&jellyfin::Error::Unauthorized));
}

#[test]
fn the_notice_says_what_waits_and_what_is_left() {
    let text = |es: &[Entry], limit: u64| {
        let no_room = plan(es, 0, Some(Room { most: limit * GB, disk: false }), Some(limit * GB), 0, |_| true, |_| 0).no_room;
        no_space_text(es, &no_room, es.iter().map(Entry::committed).sum(), Room { most: limit * GB, disk: false }, |_| 0)
    };
    let es = [sized("done", "a", State::Done, 8), sized("e1", "a", State::Queued, 3), sized("e2", "a", State::Queued, 3)];
    assert_eq!(text(&es[..1], 10), "");
    assert_eq!(text(&es[..2], 10), "e1 needs 3.0 GB, and 2.0 GB of your 10 GB limit is left. Delete something or raise the limit.");
    assert_eq!(text(&es, 8), "2 downloads are waiting: your 8 GB limit is used up. Delete something or raise the limit.");
    assert_eq!(text(&es[1..2], 2), "e1 is 3.0 GB, more than your whole 2 GB limit. Raise the limit to download it.");
}

#[test]
fn downloads_wait_for_the_disk_and_carry_on() {
    let list = Downloads::default();
    let limits = Limits { space: None, at_once: 1, quality: 0 };
    let account = Account::default();
    list.with_entries(|es| es.extend([sized("done", "a", State::Done, 8), sized("film", "b", State::Queued, 3), sized("small", "c", State::Queued, 1)]));
    let waits = |list: &Downloads| {
        let mut ids: Vec<_> = list.no_room(&limits, |_| true).into_iter().collect();
        ids.sort();
        ids
    };
    assert_eq!(list.room(&limits), None, "nobody looked at the disk");
    list.note_free(Some(KEPT_FREE + 2 * GB));
    assert_eq!(list.room(&limits), Some(Room { most: 10 * GB, disk: true }));
    assert_eq!(waits(&list), ["film"], "the small one fits");
    // The lower one counts.
    assert_eq!(list.room(&Limits { space: Some(9 * GB), ..limits }), Some(Room { most: 9 * GB, disk: false }));
    // The film would go over that limit, so free space alone doesn't start it.
    assert_eq!(list.short_of(&Limits { space: Some(10 * GB), ..limits }), Some(Room { most: 10 * GB, disk: false }));
    assert_eq!(list.short_of(&Limits { space: Some(50 * GB), ..limits }), Some(Room { most: 10 * GB, disk: true }));
    // Its show's later ones wait behind an episode the disk may get room for.
    let show = [sized("e1", "a", State::Queued, 8), sized("e2", "a", State::Queued, 2)];
    let start = |limit: Option<u64>| plan(&show, 0, Some(Room { most: 5 * GB, disk: true }), limit, 2, |_| true, |_| 0).start;
    assert_eq!(start(None).len(), 0);
    assert_eq!(start(Some(7 * GB)), ["e2"], "the first never fits under that limit");
    // Something else filled the disk.
    list.note_free(Some(KEPT_FREE / 2));
    assert_eq!(waits(&list), ["film", "small"]);
    assert_eq!(list.start_next(&account, &limits, || true).expect("may").len(), 0);
    // A deleted download leaves its room, without another look.
    list.with_entries(|es| es.retain(|e| e.id != "done"));
    let started = list.start_next(&account, &limits, || true).expect("may");
    assert_eq!(started.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["film"]);
    // It counts as it grows, so another look finds the same room.
    let most = list.room(&limits);
    list.with_entry("film", |e| e.bytes = 2 * GB);
    list.note_free(Some(KEPT_FREE + 6 * GB));
    assert_eq!(list.room(&limits), most);
}

#[test]
fn one_that_filled_the_disk_waits_until_there_is_more() {
    let list = Downloads::default();
    let limits = Limits { space: None, at_once: 1, quality: 0 };
    // Its size was never known.
    list.with_entries(|es| es.push(Entry { state: State::Queued, total: None, expected: None, ..sized("film", "a", State::Queued, 0) }));
    let start = || list.start_next(&Account::default(), &limits, || true).expect("may").pop();
    list.note_free(Some(KEPT_FREE + GB));
    let (id, flag) = start().expect("there is room");
    list.with_entry("film", |e| e.bytes = GB);
    let (_, entry) = list.ended(&id, &flag, Err(RunError::DiskFull), false);
    assert_eq!(entry.map(|e| (e.state, e.error)), Some((State::Queued, None)));
    assert!(start().is_none());
    // What it left there doesn't make room for itself.
    list.note_free(Some(KEPT_FREE));
    assert!(start().is_none());
    // The disk says there is room, but there never is: a quota, for example.
    for state in [State::Queued, State::Failed] {
        list.note_free(Some(2 * KEPT_FREE));
        let (id, flag) = start().expect("there is room");
        let (result, entry) = list.ended(&id, &flag, Err(RunError::DiskFull), false);
        assert_eq!(entry.map(|e| e.state), Some(state));
        assert_eq!(matches!(result, Err(RunError::Failed(_))), state == State::Failed, "it is told");
    }
}

#[test]
fn undoing_unwatched_brings_back_progress() {
    let before = Before { id: "e".into(), watched: Some(Some(5)), again: true, position_ticks: 40, pending_sync: true, unplaced: false, aside: None };
    let mut e = Entry::default();
    before.put_back(&mut e);
    assert!((e.played, e.watched_at, e.position_ticks, e.pending_sync) == (true, Some(5), 40, true));
    assert!(e.again);
    // Played on since: that stays.
    let mut e = Entry { position_ticks: 70, ..Default::default() };
    before.put_back(&mut e);
    assert_eq!((e.position_ticks, e.pending_sync), (70, false));
}

#[test]
fn a_download_counts_as_watched_at_its_credits() {
    let mut at = COUNT;
    let mut e = Entry::default();
    assert_eq!(watched_share(at, &e), 0.9);
    e.item.run_time_ticks = Some(jellyfin::secs_to_ticks(1000.0));
    assert_eq!(watched_share(at, &e), 0.9);
    // By the chapter's name where the server marked nothing.
    e.item.chapters = vec![jellyfin::Chapter::new(950.0, "Ending")];
    assert_eq!(watched_share(at, &e), 0.95);
    e.segments = vec![SavedSegment { kind: "outro".into(), start: 970.0, end: 1000.0 }];
    assert_eq!(watched_share(at, &e), 0.97);
    at.rule.at_credits = false;
    assert_eq!(watched_share(at, &e), 0.9);
}

#[test]
fn segment_kinds_round_trip() {
    for k in [SegmentKind::Intro, SegmentKind::Outro, SegmentKind::Recap, SegmentKind::Preview, SegmentKind::Commercial] {
        assert_eq!(segment_kind(segment_kind_str(k)), k);
    }
}

/// As Download adds an item Jellyfin already has as watched.
fn watched_before(id: &str, n: i32) -> Entry {
    let last_played = Some("2023-01-01T00:00:00Z".to_string());
    let mut e = Entry { added: 1_700_000_000, last_played, ..episode(id, 1, n, true, None) };
    e.note_watched_before();
    e
}

#[test]
fn downloaded_to_see_again_stays_until_it_was() {
    let now = 100 * DAY;
    let list = [watched_before("a", 1), watched_before("b", 2), episode("seen", 1, 3, true, Some(now - 9 * DAY))];
    for rule in [Cleanup::RightAway, Cleanup::AfterDays(7)] {
        assert_eq!(due_for_cleanup(&list, now, |_| rule), ["seen"], "{rule:?}");
    }
    // Nor do they push out what was watched here.
    assert!(due_for_cleanup(&list, now, |_| Cleanup::KeepLast(1)).is_empty());
}

#[test]
fn a_show_with_downloads_left_to_see_is_not_done() {
    let me = ("server".to_string(), "me".to_string());
    let done = |list: &[Entry]| watched_shows(list, &me).into_iter().map(|(_, _, all, seasons)| (all, seasons.len())).collect::<Vec<_>>();
    let seen = || episode("e1", 1, 1, true, Some(5));
    assert_eq!(done(&[seen()]), [(true, 1)]);
    assert_eq!(seen_show(&[seen()], &me, "show"), Some(vec!["e1".to_string()]));
    for state in [State::Queued, State::Downloading, State::Paused, State::Failed, State::Done] {
        let next = Entry { state, ..episode("e2", 2, 1, false, None) };
        let list = [seen(), next];
        assert_eq!(done(&list), [(false, 1)], "{state:?}");
        assert_eq!(seen_show(&list, &me, "show"), None, "{state:?}");
    }
    // A finished show downloaded to see it again: the first one is there.
    let queued = Entry { state: State::Queued, ..episode("e2", 1, 2, false, None) };
    assert!(done(&[watched_before("e1", 1), queued]).is_empty());
    // Someone else's downloads aren't this account's to judge.
    let theirs = Entry { server_id: "server".into(), user_id: "other".into(), ..seen() };
    assert!(done(&[theirs]).is_empty());
}

#[test]
fn cancel_takes_back_every_change_not_answered_yet() {
    let settings = Revert::Settings(Cleanup::Keep);
    let show = Revert::Show("show".into(), None);
    let mut waiting = Vec::new();
    note_change(&mut waiting, settings.clone());
    note_change(&mut waiting, show.clone());
    // Changed again: Cancel goes back to before the first change.
    note_change(&mut waiting, Revert::Settings(Cleanup::RightAway));
    note_change(&mut waiting, Revert::Show("show".into(), Some(Cleanup::RightAway)));
    assert_eq!(waiting, [settings, show]);
}

#[test]
fn seen_again_counts_from_then() {
    let now = 100 * DAY;
    let mut e = watched_before("a", 1);
    e.watched_at = Some(now - 30 * DAY);
    assert!(!e.seen());
    e.finish(now);
    assert!(e.seen());
    assert_eq!(e.watched_at, Some(now));
    assert!(due_for_cleanup(std::slice::from_ref(&e), now + DAY, |_| Cleanup::AfterDays(7)).is_empty());
    assert_eq!(due_for_cleanup(&[e], now + 7 * DAY, |_| Cleanup::AfterDays(7)), ["a"]);
    // Auto-download fetches nothing to be seen again.
    let mut e = Entry { auto: true, ..watched_before("b", 2) };
    e.note_watched_before();
    assert!(e.seen());
    // Paused, streamed to the end, and then resumed: seen since.
    let mut e = Entry { last_played: Some("2024-01-01T00:00:00Z".into()), ..watched_before("c", 3) };
    e.note_watched_before();
    assert!(e.seen());
}

#[test]
fn seen_again_on_another_device_counts() {
    let list = Downloads::default();
    let server = |played, date: &str| jellyfin::UserData { played, last_played_date: Some(date.into()), ..Default::default() };
    let done = |id| {
        let mut e = watched_before(id, 1);
        e.item.user_data = Some(jellyfin::UserData { played: true, ..Default::default() });
        e
    };
    let mut e = done("again-a");
    assert_eq!(list.take_watch(&mut e, &server(true, "2023-01-01T00:00:00Z"), COUNT), (false, false));
    assert!(!e.seen(), "nothing new");
    // Stopped part of the way through, which Jellyfin still calls watched.
    let partly = jellyfin::UserData { playback_position_ticks: 5000, ..server(true, "2024-01-01T00:00:00Z") };
    assert_eq!(list.take_watch(&mut e, &partly, COUNT), (true, false));
    assert!(!e.seen());
    assert_eq!(list.take_watch(&mut e, &server(true, "2024-01-01T01:00:00Z"), COUNT), (true, true));
    assert!(e.seen() && e.watched_at.is_some());
    // Marked unwatched first, then watched.
    let mut e = done("again-b");
    assert_eq!(list.take_watch(&mut e, &server(false, "2023-01-01T00:00:00Z"), COUNT), (true, false));
    assert_eq!(list.take_watch(&mut e, &server(true, "2023-01-01T00:00:00Z"), COUNT), (true, true));
    assert!(e.seen());
}

#[test]
fn a_list_saved_by_an_older_version_keeps_what_is_to_be_seen_again() {
    let saved = |played_before: bool, again: Option<bool>| {
        let mut e = episode("a", 1, 1, true, None);
        e.item.user_data = Some(jellyfin::UserData { played: played_before, ..Default::default() });
        let mut v = serde_json::to_value(e).unwrap();
        v.as_object_mut().unwrap().remove("again");
        if let Some(again) = again {
            v["again"] = again.into();
        }
        parse_list(serde_json::json!([v])).unwrap().0[0].again
    };
    assert!(saved(true, None));
    assert!(!saved(false, None));
    assert!(!saved(true, Some(false)));
}

#[test]
fn a_download_is_found_by_any_version_of_its_title() {
    let source = |id: &str| jellyfin::MediaSource { id: id.into(), ..Default::default() };
    let mut film = Entry { id: "4k".into(), media_source: Some(source("720p")), ..Default::default() };
    film.item.media_sources = vec![source("720p"), source("4k")];
    let mut other = Entry { id: "other".into(), media_source: Some(source("other")), ..Default::default() };
    other.item.media_sources = vec![source("other")];
    let es = [other, film];
    // Continue Watching lists the film as its 720p version.
    assert_eq!(position_of(&es, "720p"), Some(1));
    assert_eq!(position_of(&es, "4k"), Some(1));
    assert_eq!(position_of(&es, "gone"), None);
    // The resume point goes to the file that was watched.
    assert_eq!((es[0].place(), es[1].place()), (None, Some("720p".into())));
}

#[test]
fn a_place_in_another_cut_is_not_the_downloads() {
    let source = |id: &str, secs: i64| jellyfin::MediaSource { id: id.into(), run_time_ticks: Some(secs * 10_000_000), ..Default::default() };
    let mut e = Entry { id: "a".into(), position_ticks: 500, media_source: Some(source("a", 7200)), ..Default::default() };
    e.item.media_sources = vec![source("a", 7200), source("b", 7203), source("long", 8000)];
    let at = |id: &str, ticks, played| jellyfin::UserData { item_id: Some(id.into()), playback_position_ticks: ticks, played, ..Default::default() };
    // Another cut is picked: neither its place nor its lack of one counts.
    take_server_state(&mut e, &at("long", 9000, false), 0.9, false);
    take_server_state(&mut e, &at("long", 0, false), 0.9, false);
    assert_eq!(e.position_ticks, 500);
    take_server_state(&mut e, &at("b", 700, false), 0.9, false);
    assert_eq!(e.position_ticks, 700, "the same cut in another file");
    take_server_state(&mut e, &at("00000000000000000000000000000000", 800, false), 0.9, false);
    assert_eq!(e.position_ticks, 800, "the server doesn't say which");
    take_server_state(&mut e, &at("long", 0, true), 0.9, false);
    assert!(e.played && e.position_ticks == 0, "watched is watched");
}

#[test]
fn show_page_meta() {
    assert_eq!(show_meta(6, 6, 2, 8_697_308_774), "6 episodes from 2 seasons downloaded · 8.1 GB");
    assert_eq!(show_meta(1, 1, 1, 943_718_400), "1 episode downloaded · 900 MB");
    assert_eq!(show_meta(2, 4, 1, 943_718_400), "2 of 4 episodes downloaded · 900 MB");
    assert_eq!(show_meta(1003, 1122, 1, 943_718_400), "1,003 of 1,122 episodes downloaded · 900 MB");
}

#[test]
fn status_lines() {
    let mut e = Entry { state: State::Downloading, bytes: 512 * 1024 * 1024, total: Some(1024 * 1024 * 1024), ..Entry::default() };
    assert_eq!(status_text(&e, None), "512 MB of 1.0 GB");
    assert!((e.fraction() - 0.5).abs() < f32::EPSILON);
    e.speed = 10.0 * 1024.0 * 1024.0;
    assert!(status_text(&e, None).starts_with("512 MB of 1.0 GB · 10 MB/s · "), "{}", status_text(&e, None));
    e.state = State::Paused;
    e.quality = 4;
    assert!(status_text(&e, None).ends_with("(restarts when resumed)"));
    e.state = State::Done;
    e.pending_sync = true;
    assert_eq!(status_text(&e, None), "1.0 GB · 4 Mbit/s");
    assert!(e.is_unsynced());
    assert!((e.fraction() - 1.0).abs() < f32::EPSILON);
}

#[test]
fn a_show_with_downloads_to_come_doesnt_look_finished() {
    let mut es = [("a1", State::Done), ("a2", State::Queued)].map(|(id, state)| {
        let item = Item { id: id.into(), kind: ItemKind::Episode, series_id: Some("a".into()), ..Item::default() };
        Entry { id: id.into(), item, state, ..Entry::default() }
    });
    es[0].bytes = GB;
    es[0].total = Some(GB);
    let progress = |es: &[Entry]| group(es, &HashSet::new(), None, |_| false)[0].progress;
    assert_eq!(progress(&es), 0.5);
    es[1].total = Some(3 * GB);
    assert_eq!(progress(&es), 0.25);
}

#[test]
fn a_show_says_how_far_it_is_only_while_something_is_coming() {
    let mut es = [("a1", State::Done), ("a2", State::Downloading)].map(|(id, state)| {
        let item = Item { id: id.into(), kind: ItemKind::Episode, series_id: Some("a".into()), ..Item::default() };
        Entry { id: id.into(), item, state, bytes: GB, total: Some(GB), ..Entry::default() }
    });
    es[1].total = Some(3 * GB);
    assert_eq!(coming(&es), Some(0.5));
    es[1].state = State::Paused;
    assert_eq!(coming(&es), Some(0.5));
    es[1].state = State::Failed;
    assert_eq!(coming(&es), None, "it waits for nobody but you");
    es[1].state = State::Done;
    assert_eq!(coming(&es), None);
    assert_eq!(coming(&[]), None);
}

#[test]
fn auto_download_says_what_it_added() {
    let of = |shows: &[(&str, usize)]| shows.iter().map(|(s, n)| (s.to_string(), *n)).collect::<Vec<_>>();
    assert_eq!(new_episodes_text(&of(&[("Glasshouse", 0)]), false), None, "no space for any");
    assert_eq!(new_episodes_text(&of(&[("Glasshouse", 1), ("Foxglove", 0)]), false).unwrap(), "Downloading 1 new episode of Glasshouse");
    assert_eq!(new_episodes_text(&of(&[("Glasshouse", 2), ("Foxglove", 1)]), true).unwrap(), "Waiting for Wi-Fi to download 3 new episodes of 2 synced series");
    let (limit, disk) = (Room { most: 50 * GB, disk: false }, Room { most: 50 * GB, disk: true });
    assert_eq!(short_of_space_text(1, Some(limit), "computer"), ". 1 waits for space under your 50 GB limit");
    assert_eq!(short_of_space_text(2, Some(disk), "iPhone"), ". 2 wait for space on this iPhone");
    assert_eq!(no_room_text("Meridian", Some(disk), "computer"), "No room for Meridian on this computer. Waiting for space.");
}

#[test]
fn a_show_that_begins_to_fail_is_told_once() {
    let d = Downloads::new(Default::default(), Default::default());
    d.change_rule("s", "Glasshouse", |r| r.sync = 2);
    let fails = || vec![("s".to_string(), Some("no".to_string())), ("other".to_string(), Some("no".to_string()))];
    assert_eq!(d.note_checks(fails()), (vec!["Glasshouse".to_string()], true));
    assert_eq!(d.note_checks(fails()), (vec![], false));
    assert_eq!(d.note_checks(vec![("s".into(), None)]), (vec![], true));
    assert_eq!(d.rules()["s"].error, None);
    // A rule that says nothing is dropped.
    d.change_rule("s", "", |r| r.sync = 0);
    assert!(d.rules().is_empty());
}

#[test]
fn a_show_whose_rule_cannot_be_read_keeps_its_downloads() {
    let seen = |id: &str, series: &str| {
        let mut e = trash_entry(id, State::Done);
        (e.item.kind, e.item.series_id) = (ItemKind::Episode, Some(series.into()));
        e.finish(1);
        e
    };
    let rules = parse_rules(serde_json::json!({ "s": { "cleanup": "in_a_way_of_its_own" } }));
    let d = Downloads::new((vec![seen("a", "s"), seen("b", "other")], Vec::new()), rules);
    assert_eq!(d.would_clean_up(2, None, |_| Cleanup::RightAway).0, 1);
    assert_eq!(d.would_clean_up(2, Some("s"), |_| Cleanup::RightAway).0, 2, "it is set anew");
    let (gone, _) = d.clean_up(2, |_| Cleanup::RightAway, || false);
    assert_eq!(gone.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["b"]);
    d.change_rule("s", "", |r| r.cleanup = Some(Cleanup::RightAway));
    assert_eq!(d.clean_up(2, |_| Cleanup::RightAway, || false).0.len(), 1);
}

#[test]
fn a_download_seen_again_is_not_cleaned_up_while_it_plays() {
    let mut e = trash_entry("a", State::Done);
    e.finish(1);
    let d = Downloads::new((vec![e], Vec::new()), Default::default());
    let clean_up = || d.clean_up(2, |_| Cleanup::RightAway, || false).0.len();
    // From when it opens, before it has got anywhere.
    d.note_playing("a");
    assert_eq!(clean_up(), 0);
    d.note_progress("a", 5, false, true, String::new());
    assert_eq!(clean_up(), 0);
    // Finished: it goes at once.
    d.note_progress("a", 9, true, true, String::new());
    assert_eq!(clean_up(), 1);
}

#[test]
fn another_download_playing_holds_up_no_clean_up() {
    let mut e = trash_entry("a", State::Done);
    e.finish(1);
    let d = Downloads::new((vec![e, trash_entry("b", State::Done)], Vec::new()), Default::default());
    d.note_playing("b");
    assert_eq!(d.clean_up(2, |_| Cleanup::RightAway, || false).0.len(), 1);
}

/// Back to the episode before, from the credits of this one.
#[test]
fn a_download_being_opened_stays_when_the_one_before_it_ends() {
    let mut before = trash_entry("before", State::Done);
    before.finish(1);
    let d = Downloads::new((vec![before, trash_entry("now", State::Done)], Vec::new()), Default::default());
    d.note_progress("now", 5, false, true, String::new());
    d.note_playing("before");
    d.note_progress("now", 9, true, true, String::new());
    assert_eq!(d.clean_up(2, |_| Cleanup::KeepLast(1), || false).0.len(), 0);
    let gone = d.clean_up(2, |_| Cleanup::RightAway, || false).0;
    assert_eq!(gone.iter().map(|e| &e.id).collect::<Vec<_>>(), ["now"]);
}

#[test]
fn a_films_card_says_where_its_download_is() {
    let gb = 1024 * 1024 * 1024;
    let item = Item { id: "m".into(), kind: ItemKind::Movie, production_year: Some(2020), ..Item::default() };
    let mut e = Entry { id: "m".into(), item, state: State::Downloading, bytes: gb / 2, total: Some(gb), ..Entry::default() };
    let says = |e: &Entry, no_room: bool, waits: Option<&str>| {
        let list = [e.clone()];
        let no_room = no_room.then(|| e.id.clone()).into_iter().collect();
        group(&list, &no_room, waits, |_| false)[0].subtitle.clone()
    };
    assert_eq!(says(&e, false, None), "512 MB of 1.0 GB");
    e.state = State::Paused;
    assert_eq!(says(&e, false, None), "Paused · 512 MB of 1.0 GB");
    e.state = State::Queued;
    assert_eq!(says(&e, false, Some("Waiting for Wi-Fi")), "Waiting for Wi-Fi · 512 MB of 1.0 GB");
    assert_eq!(says(&e, true, None), "Waiting for space · 1.0 GB");
    e.state = State::Failed;
    assert_eq!(says(&e, false, None), "Download failed");
    e.error = Some("No permission".into());
    assert_eq!(says(&e, false, None), "No permission");
    e.state = State::Done;
    assert_eq!(says(&e, false, None), "2020 · 1.0 GB");
}

#[test]
fn the_list_goes_by_show_season_and_episode() {
    let ep = |id: &str, show: &str, season, n| Entry {
        id: id.into(),
        item: Item {
            id: id.into(),
            kind: ItemKind::Episode,
            series_name: Some(show.into()),
            parent_index_number: Some(season),
            index_number: Some(n),
            ..Item::default()
        },
        ..Entry::default()
    };
    let mut es = [ep("e", "beta", 1, 1), ep("d", "Alpha", 2, 1), ep("c", "Alpha", 1, 10), ep("b", "Alpha", 1, 9), ep("a", "alpha", 1, 2)];
    es.sort_by_key(Entry::sort_key);
    assert_eq!(es.map(|e| e.id), ["a", "b", "c", "d", "e"]);
}

/// Two finished downloads say they are in one file. One that is no longer on
/// the list, or not finished, has no say in whose it is.
#[test]
fn a_shared_file_stays_with_the_only_one_it_can_be() {
    let e = |id: &str, state, bytes, removed| Entry { id: id.into(), file: "Mr.mkv".into(), state, bytes, removed, ..Entry::default() };
    let mut es = [
        e("fits", State::Done, 10, false),
        e("other", State::Done, 20, false),
        e("removed", State::Done, 10, true),
        e("half", State::Paused, 10, false),
    ];
    assert_eq!(split_shared_files(&mut es, |_| Some(10)), [PathBuf::from("Mr.mkv.part")]);
    assert_eq!(es.each_ref().map(|e| e.file.is_empty()), [false, true, false, true]);
    assert_eq!(es.each_ref().map(|e| e.state), [State::Done, State::Queued, State::Done, State::Paused]);
}

#[test]
fn a_start_goes_on_only_with_what_was_interrupted() {
    let states = [State::Downloading, State::Unknown, State::Paused, State::Queued];
    let mut es = states.map(|state| Entry { state, ..Entry::default() });
    carry_on(&mut es, |_| None);
    assert_eq!(es.map(|e| e.state), [State::Queued, State::Paused, State::Paused, State::Queued]);
}

#[test]
fn a_show_without_a_title_takes_it_from_its_own_downloads() {
    let ep = |id: &str, show: &str, name: &str| {
        let item = Item { id: id.into(), kind: ItemKind::Episode, series_id: Some(show.into()), series_name: Some(name.into()), ..Item::default() };
        Entry { id: id.into(), item, ..Entry::default() }
    };
    let list = vec![ep("a", "other", "Severance"), ep("b", "show", "Glasshouse")];
    let d = Downloads::new((list, Vec::new()), Default::default());
    d.change_rule("show", "", |r| r.sync = 2);
    assert_eq!(d.with_rules(|r| r["show"].title.clone()).unwrap(), "Glasshouse");
}

/// Deleted ones count until Undo is over: their files are there, and what was
/// watched of them is still to be sent.
#[test]
fn deleted_downloads_count_until_undo_is_over() {
    let account: Account = ("server".into(), "me".into());
    let seen = |id: &str, season: &str| {
        let mut e = Entry { pending_sync: true, file: format!("/d/{id}.mkv"), ..episode(id, 1, 1, true, None) };
        (e.server_id, e.user_id, e.item.season_id) = (account.0.clone(), account.1.clone(), Some(season.into()));
        e
    };
    let sent = Entry { pending_sync: false, ..seen("sent", "s") };
    let begun = Entry { played: false, ..seen("begun", "s") };
    let d = Downloads::new((vec![seen("a", "s"), seen("other", "s2"), sent, begun], Vec::new()), Default::default());
    assert!(d.trashed_files().is_empty());
    d.with_trash(|t| t.push(TrashBatch { id: 1, entries: vec![Trashed { entry: seen("b", "s"), extra: Vec::new() }] })).unwrap();
    assert_eq!(d.trashed_files(), HashSet::from([PathBuf::from("/d/b.mkv")]));
    assert_eq!(d.trashed_ids(), HashSet::from(["b".to_owned()]));
    let ids = |account: &Account| d.unsynced_watched("s", account).into_iter().map(|i| i.id).collect::<Vec<_>>();
    assert_eq!(ids(&account), ["a", "b"]);
    assert!(ids(&("server".into(), "you".into())).is_empty());
}

#[test]
fn nobody_sees_what_another_user_watched() {
    let me = ("s".to_string(), "me".to_string());
    let of = |id: &str, user: &str| Entry {
        id: id.into(),
        state: State::Done,
        position_ticks: 700,
        pending_sync: true,
        server_id: "s".into(),
        user_id: user.into(),
        ..Entry::default()
    };
    let list = [of("mine", "me"), Entry { played: true, ..of("theirs", "you") }];
    let seen = |viewer| in_order(&list, viewer).iter().map(|e| (e.id.clone(), e.position_ticks, e.played, e.pending_sync)).collect::<Vec<_>>();
    assert_eq!(seen(Some(&me)), [("mine".into(), 700, false, true), ("theirs".into(), 0, false, false)]);
    assert_eq!(seen(None)[1], ("theirs".into(), 700, true, true), "signed out");
}

#[test]
fn an_episode_is_behind_only_those_before_it_that_are_unwatched() {
    let of = |id: &str, season: Option<i32>, number: Option<i32>, played| Entry {
        id: id.into(),
        played,
        item: Item { id: id.into(), kind: ItemKind::Episode, parent_index_number: season, index_number: number, ..Default::default() },
        ..Default::default()
    };
    let list = [
        of("special 1", Some(0), Some(1), true),
        of("special 2", Some(0), Some(2), false),
        of("special 3", Some(0), Some(3), false),
        of("1x1", Some(1), Some(1), true),
        of("1x2", Some(1), Some(2), false),
        of("1x3", Some(1), Some(3), true),
        of("2x1", Some(2), Some(1), false),
        of("without a number", None, None, false),
    ];
    let unwatched = Unwatched::of(&list);
    let behind: Vec<_> = list.iter().filter(|e| unwatched.is_before(e)).map(|e| e.id.as_str()).collect();
    assert_eq!(behind, ["special 3", "1x3", "2x1"]);
    assert!(!Unwatched::of(&[]).is_before(&list[6]));
}

#[test]
fn a_show_by_itself_is_in_the_order_it_has_among_all() {
    let of = |id: &str, show: Option<&str>, number: i32| Entry {
        id: id.into(),
        removed: id == "gone",
        item: Item {
            id: id.into(),
            name: id.into(),
            kind: if show.is_some() { ItemKind::Episode } else { ItemKind::Movie },
            series_id: show.map(Into::into),
            series_name: show.map(Into::into),
            index_number: Some(number),
            ..Default::default()
        },
        ..Default::default()
    };
    let list = [of("a film", None, 0), of("b2", Some("b"), 2), of("a1", Some("a"), 1), of("b1", Some("b"), 1), of("gone", Some("b"), 0)];
    let ids = |list: Vec<Entry>| list.into_iter().map(|e| e.id).collect::<Vec<_>>();
    assert_eq!(ids(in_order(&list, None)), ["a1", "b1", "b2", "a film"]);
    assert_eq!(ids(in_order_where(&list, None, |e| group_key_ref(&e.item) == "b")), ["b1", "b2"]);
}
