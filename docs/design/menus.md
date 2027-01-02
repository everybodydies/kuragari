# Menus, filters and the keyboard

Code: `ui/menu.slint`, `ui/card-menu.slint`, `ui/filter-menu.slint`, `ui/filter-tags.slint`, `ui/shortcuts-sheet.slint`, `ios/Kuragari/Shared/FilterMenu.swift`, `ios/Kuragari/Shared/HoldMenu.swift`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

### Keyboard everywhere

Every button, chip, switch and choice menu is a Tab stop with the same
accent ring (2 px, 3 px outside the control); a click never shows it.
Enter or Space presses. A Tab stop that is scrolled away scrolls into
view; one in the rail, a bar or a sheet (`fixed` on the control) leaves the
page where it is. Only one ring shows: Tab hides the arrow keys' one, and an
arrow key brings it back. PageUp, PageDown, Home and End scroll the screen. Library,
Search and the Downloads cards take the arrow keys like Home (Down or
Enter in the search field moves onto the results; typing goes back to
the field). Settings' section list is one Tab stop, like a tab bar: Up,
Down, Home and End move between sections. Ctrl+PageDown and
Ctrl+PageUp step through Settings' sections and Downloads' tabs, and so do
[ and ]. Text
links ("Send now", "Edit as codes") are Tab stops too, with a 2 px ring. Rail: Ctrl+1
Home, Ctrl+2 to 9 the libraries, `/` Search, Ctrl+K Calendar, Ctrl+L Lists, Ctrl+D Downloads, Ctrl+,
Settings, Ctrl+G Watch Together (G in the player); tooltips show them as keycaps.
Sheets keep every key to themselves and give focus back when they close;
Tab goes round inside them (`SheetEnd`), never to the page behind.
Ctrl+Z presses Undo on the toast showing (outside text fields).

Every shortcut needs a way without Fn, for keyboards without F keys,
PageUp and the like: Alt+U and Alt+O are PageUp and PageDown everywhere, with
Shift Home and End; Backspace is Delete; Shift+Enter is the Menu key. The arrows
are the exception. Letters follow what the key types. [ ] and / also go by
place (Ü, + and - on QWERTZ), and `KeyCap` writes what the layout has there:
give it the US key, and take the pressed one from `KeyLayout.read`.

`?` (outside text fields) opens the keyboard shortcuts
sheet (`ui/shortcuts-sheet.slint`), also reachable from Settings >
General > Keyboard shortcuts: a `surface-raised` panel
(760 px) with the current screen's keys first (its name in accent, "On
this screen"), then "Everywhere", then "In the player", two columns of
key caps and actions from 640 px. The player's keys are in four groups
(Playback, Seeking, Sound and subtitles, Episodes and window), and over a
video the sheet has only those. Esc or `?` closes it; Up, Down,
PageUp and PageDown scroll it. While it is open the player's keys rest. The
key lists mirror app.slint and the screens' `handle-key`; change them together.

### Card actions menu

Right-click a card, or press the Menu key, Shift+F10 or Shift+Enter on the focused
one (Home, Library, Details, the Calendar's week and month, Search's library results, everything on AniList's
tabs, Discover and Browse), for a short menu (`ui/card-menu.slint`, one per screen; server
side in `src/card_menu.rs`). It is the shared panel and rows of every
pop-up menu (`MenuPanel` and `MenuRow` in `ui/menu.slint`):
288 px on `paper`, 12 px corners, hairline, soft shadow, 4 px inside
it, 36 px rows with a 16 px icon in `accent` and the action in 14 / 500 `text`. The row
under the pointer or keyboard is filled with `accent-soft`, and what deletes is red. A menu
that picks a value ticks the one that is set. The card's
title heads it in 12 / 600 `accent`, since the keyboard opens it away
from the pointer (over the artwork's top left; the pointer opens it where
it is; it always stays inside the window).

Only what applies is listed, in this order: Play (or "Resume from 62%"), Play from start
(what was started; not a show),
Mark watched / Mark unwatched, Add to favourites / Remove from favourites
(films, shows and collections; not offline), Download (films and episodes; "Show in Downloads" once one is there; "Download all episodes" for a show, which adds what is left and offers Undo), Remove from Continue Watching (that row
only), Open details (not on an extra; an episode's opens its show, at that episode;
"Open" for folders and collections), Request (Home's Seerr cards that can be requested), Edit AniList entry or Edit Simkl entry (cards of that service). A card
with nothing to offer opens no menu.

Changes are optimistic: the card changes at once and goes back, with an
error toast, if the server says no. Mark watched on something that plays
offers Undo ("Marked Dune as watched"; a series offers it for both marks), which puts back the resume point
it had (on the details page only when there was one); Remove from Continue Watching offers Undo the same way, and so do
both favourites actions ("Added Dune to your favourites"). Cards carry no
heart: the menu and Home's row say it. Jellyfin
has no "hide from resume" call: removing sets the resume point to 0.

Keys: Up and Down move the ring (the shared `FocusRing`, inside the row),
Home and End jump, Enter or Space picks, Esc or Tab closes, and focus goes
back where it was (the card, or the screen's arrow ring). The pointer
lights the row it is on.

### Top bar of a list

Library, the Calendar, Lists, Browse and Downloads have
the same bar: the title on the left, the filters that are on as removable
tags, and the Sort and filter button at the far right. The tags
(`FilterTags`, `ui/filter-tags.slint`) are 24 px pills on `fill-1` with a
close mark that brightens on hover. Clicking one takes that filter off, and
the keys go back to the screen; past what fits, a "+3" tag opens the menu.
They say why a list is short, so no notice line repeats it. Where the bar has
no room beside its title or tabs (less than 190 px) they get a line of their
own, 24 px with 8 px over it, and the bar grows by it (200 ms, out quint).
Search keeps the button beside its field, which is what it narrows.

### Sort and filter menu

One button opens a panel (`ui/filter-menu.slint`, state in
`src/filters.rs`), used by Library, Search and Downloads and meant for any
list that needs narrowing.

- Button: a 32 px chip with the filter icon, the current order ("Date
  added", or "Filter" where nothing sorts; Library adds the direction,
  "Date added · Newest") and a chevron. Beside Search's large field it is
  as tall as the field, 48 px (`large`). While a filter is on it turns
  `accent-soft` with an accent count badge. It is a Tab stop, with
  its tooltip under it, where the panel opens.
- Panel: 340 to 380 px on `paper`, 12 px corners, right edge on the
  button's (left edge beside the search field). Groups stack with their
  title in 13 / 600 secondary; chips fill an even grid (2 to 4 across).
  "Sort by" carries a two-way switch for the direction in words ("Newest
  first", "A to Z"). Long groups (genres) show 9 and "Show all 17".
  A footer says "Showing everything" or "2 filters on" beside "Clear
  filters", which keeps the order.
- Colour: the accent only marks picks that hide something. The order and
  the "All" / "Any" defaults light in grey (`fill-3`). Multi-choice picks
  carry a check, and the group title gets "2 selected" (or "Must have
  both" for Quality, where both must match).
- Library's "Show" (Everything / Favourites) comes after "Watched".
- Picks apply at once, and are remembered per screen (per library for
  Library). Keys: arrows or Tab move a focus ring, Enter or Space picks,
  Esc closes.

## iPhone

- **A menu with ticks** has an icon on every row or on none. iOS keeps a column for
  the ticks and puts icons in another one after it, so the words of a single row
  with an icon start further right than all others. That is why Clear Filters has
  none. Where an icon is needed, as the plus of the request in the menu of a season, the
  tick is an icon too and the other rows have a clear one (`SeasonHeading`).
- **Symbols** are white in every menu, and red like the words for what deletes. What
  opens by holding goes through `holdMenu`, and deletes with `DeleteButton`
  (`ios/Kuragari/Shared/HoldMenu.swift`, with `FavouriteButton` and `OpenInMenu`), as the accent would win otherwise.
- **Sorting and filtering** a page is one button at the top right, the same three
  lines everywhere, in a filled circle in the accent once something is left out. Only the button
  says so, not a word on the page. Its menu stays open
  while picking. Each group (Sort By, Watched, Genre) is a menu of its own with the
  picks under its name ("All" without any, so no row moves), and Clear Filters is always last. So the menu always fits:
  in one that scrolls, iOS moves the list with every pick. For the same reason
  Clear Filters never turns grey, which would send the open menu back to its top.
  Each library remembers its own.
  With another filter or order, posters whose new place is right beside, over or under the old one glide there
  (`Theme.move`, `PosterPlaces`). In a large library few do, so the others move too: the old ones
  sink back to 94 % as they fade, and the new ones rise 56 pt into their places, from the top left corner on, 40 ms a step
  and at most 240 ms (`Arrival`). None crosses the screen. A page of posters scrolled further down (not Downloads and
  Lists, which stay where they are) fades out, and the new posters arrive the same way at its top. With Reduce Motion
  all of it only fades. The button's picture fades
  between its two states. "Nothing Here Matches" stays, dimmed, until there are titles again.
