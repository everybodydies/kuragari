# Library

Code: `ui/library.slint`, `src/library/grid.rs`, `src/library/jump.rs`, `ios/Kuragari/Browse/LibraryView.swift`, `ios/Kuragari/Browse/LibraryParts.swift`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

Poster grid under a sticky glass bar: the library name with its count in
secondary ("Movies  312", "48 of 312" while filtered), the filter tags, and the
sort-and-filter menu on the right, labelled with the order and its
direction ("Date added · Newest"). Under 760 px of panel (the same
breakpoint as the page edge) the tokens drop to a second line and the bar
grows from 72 to 84 px. The title lines up with the grid edge. The grid's
right padding has no rail in it.

Card second lines follow the order: the year for Title, "Added 3 days
ago", "12 Mar 2021", "2021 · Rated 7.8", "Watched 2 weeks ago".

After the last row a quiet caption gives the count ("312 movies", "48 of
312 movies"). While there is more, the row keeps its room and shows
"Loading more…" with the spinner as a page loads.

Filters that leave nothing say "Nothing here matches" and name them
("No match for Unwatched · 1990s together"), with "Remove 1990s" (the
last pick that is alone in its group) beside "Clear filters". Clearing
several filters at once offers them back in a toast ("Filters cleared",
Undo). A sort or filter change that fails is taken back: the bar returns
to the picks the posters still show, and an amber strip (Home's stale
look, at most 720 px wide) says "Couldn't apply that change" over "These
are the earlier results." and the reason, with Try again, which applies
the change again. Over a full-page error the menu button dims to 40 % and
doesn't open. The button's badge counts picks, one per token.

Keys: as on Home, plus F opens the menu, Up from the first row (or Tab)
reaches its button and Down comes back. Home, End, PageUp and PageDown
move the ring with the page. The focused poster shows its Watch shade
("Watch · Space"). The ringed poster holds real keyboard focus, so a
screen reader reads it as the ring moves, and it is the grid's one Tab
stop. While sorted by title (either way round), a letter key goes to the first
title with it, as Jellyfin sorts it: "The Matrix" is under M. That title's row
lands under the bar with the ring on it, and everything before it is there to
scroll up to. F stays the menu's key, so Shift+F goes to F, and P is a letter
here, so only Space plays. A letter nothing starts with leaves the grid where
it is and says so in a toast ("Nothing here starts with X"). End goes to the
very last title in the same way, whatever the order, and shows no ring that
wasn't there. Scrolling, an
arrow, Esc or opening a menu calls off a jump still loading. Hovered or focused, a title cut short shows in full on two lines
over the subtitle. The first arrow press shows the keys once in a glass
pill at the bottom of the window ("Enter opens · Space plays · A to Z jumps · F sorts and filters ·
Esc hides · ? all keys"), which fades after 6 s (held while the pointer
is on it); ? brings it back. Calendar and the AniList lists show the same
pill with their own keys. The filter tokens' close mark is
`text-secondary` at rest (3:1 on `fill-1`) and `text` lit. "Couldn't load
Movies" draws its alert in `danger`, as Home's does.

While Jellyfin is away, a library that was open since the app was started keeps what was
loaded, and the list ends with "More titles show when Jellyfin is back." in
`text-secondary`, in both apps. It goes on by itself. The iPhone's letters are dimmed to
40 % and can't be touched until then.

### Animations

| What | How |
|---|---|
| Library grid | Cards fade in and rise 12 px as they arrive, in a diagonal wave across the rows (24 ms a step, at most 190 ms behind the first). Cards added by scrolling arrive the same way |
| Library sort and filter | The posters on screen stay and dim to 45 % (110 ms) while the new order loads, then the new page arrives in a shorter wave: 6 px, 240 ms, 16 ms a step, at most 96 ms. Placeholders only show for a library's first page |
| Library to a letter, or to the end | Glides there like the wheel (260 ms); past two and a half windows it glides only the last one, as on every page, with the ring already in place. If the titles take more than 180 ms to load, the posters dim to 45 % until then |
| Library to library | Same screen, so the grid and title replay the page entrance: fade in and rise 20 px, 400 ms out quint |
| Library refresh | A sort or filter change dims the posters to 45 %; when the new set lands, posters that were already shown stay where they are and un-dim (180 ms) while only new ones arrive in the short wave. A new filter token opens its slot (240 ms, out quint) and fades in from 90 %; a token taken off fades (140 ms, ease-in) while its slot closes (240 ms, out quint), and only then leaves, so the ones after it slide over. A change that leaves nothing fades the dimmed posters out (140 ms, ease-in) before the no-match state arrives; Browse does so too before a season or filter that keeps none of them. After 400 ms of loading, a 14 px spinner fades in (180 ms) in place of the menu button's chevron. On a library switch the new library opens at its top, or where it was left (what is new then comes in without dimming the posters), and the name and count rise 20 px with the grid |
| Library states | Error, empty and no-match blocks fade in (180 ms) and rise 8 px (240 ms); a block that appears above or under posters (the stale strip, "Couldn't load more") opens its slot over 240 ms before fading in, so the grid never drops in one frame; the load-more row keeps its 40 px while there is more, so its spinner fades in without pushing |

## iPhone

- **An open collection** has the filter menu of a library, starts with all of it,
  oldest first, and doesn't remember what was picked.
- **Library** opens on posters: those of the library picked last, from the bar at
  the top on. Its name is in the bar, with how many
  titles there are under it. Over the tabs, in the thumb's reach, the tab bar holds the
  system's segmented control: Library, Lists, Discover, without its grey ground, as the glass
  of the bar is its background. On the way down a page the tabs
  shrink to one button and all of it is one row, as in Apple Music; at the top they come
  back. In that row only the part that shows has its name, the others are a symbol: the books
  of "In library", a list and a compass. On a title's page the control is gone, and the tabs still
  shrink on the way down. As the page closes, the control is back from the start, and the
  tabs stay as they are: a row stays a row. Only Library does that, and before iOS 26.1 the
  control floats over the tab bar and stays. The part that shows has a small arrow: a tap on it opens a menu of all libraries, or
  of all lists with their counts, over the thumb. The control is only there with a tracking
  service connected; without it the library's name in the bar opens the menu. Each part keeps what it has loaded and its place, and when the server can't be
  reached, the lists are still there.
- **Library to a letter**: a spinner over the posters until those it lands on
  are there (at most a second), so it never cuts to a screen of empty ones.
  Scrolling by hand meanwhile calls it off.
