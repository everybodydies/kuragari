use super::*;

#[test]
fn new_filter_groups_are_not_dropped_picks() {
    let mut before = Saved::default();
    before.picked.insert("sort".into(), vec!["added".into()]);
    before.picked.insert("quality".into(), vec![]);
    let mut after = before.clone();
    after.picked.insert("genre".into(), vec![]);
    after.picked.remove("quality");
    assert!(!picks_dropped(&before, &after));
    before.picked.insert("genre".into(), vec!["Drama".into()]);
    assert!(picks_dropped(&before, &after));
}

#[test]
fn counts_read_like_numbers() {
    assert_eq!(thousands(7), "7");
    assert_eq!(thousands(312), "312");
    assert_eq!(thousands(1204), "1,204");
    assert_eq!(thousands(1234567), "1,234,567");
    let mut lib = LibraryState { kinds: vec![ItemKind::Movie], ..Default::default() };
    lib.menu = filters::library_menu(LibraryShape::default(), &[], &[]);
    assert_eq!(library_counts(&lib, Some(312)), ("312".into(), "312 movies".into()));
    lib.menu.toggle(1, 1);
    lib.all_total = Some(1204);
    assert_eq!(library_counts(&lib, Some(48)), ("48 of 1,204".into(), "48 of 1,204 movies".into()));
    assert_eq!(library_counts(&lib, None), (String::new(), String::new()));
}

#[test]
fn a_library_set_aside_is_as_it_was_shown() {
    let mut lib = LibraryState { menu: filters::library_menu(LibraryShape::default(), &[], &[]), next_index: 300, total: 900, ..Default::default() };
    assert!(!lib.put_aside(), "nothing has loaded");
    lib.applied = Some(lib.menu.save());
    // A reload is on its way.
    (lib.shown_paging, lib.next_index, lib.loading, lib.quiet) = (Some((300, 900)), 0, true, true);
    assert!(lib.put_aside());
    assert_eq!((lib.next_index, lib.total, lib.loading, lib.quiet), (300, 900, false, false));
    assert!(lib.behind, "that reload is still due");
    assert_eq!(lib.shown_len(), Some(300), "reads as much again");
    // A reload failed and more was read since.
    (lib.shown_paging, lib.next_index) = (Some((300, 900)), 400);
    assert!(lib.put_aside());
    assert_eq!(lib.next_index, 400);
    // Its new filter hasn't loaded: the posters are of the old one.
    lib.menu.toggle(1, 1);
    assert!(!lib.put_aside());
}

#[test]
fn a_library_is_asked_for_again_after_a_while_or_a_change() {
    let mut lib = LibraryState::default();
    assert!(!lib.is_fresh());
    lib.read_at = Some(Instant::now());
    assert!(lib.is_fresh());
    lib.behind = true;
    assert!(!lib.is_fresh());
    if let Some(old) = Instant::now().checked_sub(Duration::from_secs(5 * 60 + 1)) {
        (lib.behind, lib.read_at) = (false, Some(old));
        assert!(!lib.is_fresh());
    }
}

#[test]
fn a_reload_keeps_the_length_of_the_grid_shown() {
    let mut lib = LibraryState { menu: filters::library_menu(LibraryShape::default(), &[], &[]), next_index: 300, ..Default::default() };
    lib.applied = Some(lib.menu.save());
    assert_eq!(lib.shown_len(), Some(300));
    // Again, while that reload is still on its way.
    lib.shown_paging = Some((300, 5000));
    lib.next_index = 0;
    assert_eq!(lib.shown_len(), Some(300));
    // The genres came in after the first titles.
    lib.menu = filters::library_menu(LibraryShape::default(), &["Drama".into()], &[]);
    assert_eq!(lib.shown_len(), Some(300));
    // The other way round, or changed picks, list other titles: from the start.
    let title = lib.menu.save();
    lib.menu.set_direction(0, 1);
    assert_eq!(lib.shown_len(), None);
    lib.menu.restore(&title);
    assert_eq!(lib.shown_len(), Some(300));
    lib.menu.toggle(1, 1);
    assert_eq!(lib.shown_len(), None);
}
