# Downloads

Code: `ui/downloads.slint`, `ui/download-menu.slint`, `ui/finished-card.slint`, `ios/Kuragari/Downloads/`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

### Menu and select mode

Right-click a card, or any episode on a show's page (its menu is in
[episodes.md](episodes.md)), or press the Menu key on the one with the keyboard, for its menu
(`ui/download-menu.slint`; rows from `src/downloads/actions.rs`). It is the
card actions menu's panel and rows. Only what applies is listed: Play or
Resume (a show names the episode), Play from start once that was started, for a
film Mark watched and for a series "Mark episodes watched" (the downloaded ones, as its
card counts them; also offline), Add to favourites (not offline, nor before that is known), Open
details (not offline), Pause / Resume downloads or Try again (not
offline), Download again or "Download 2 newer files" (not offline), Turn off
auto-download, Select, then under a hairline Delete watched
episodes (when unwatched ones stay) and Delete downloads (a series) or Delete download.

The deletes are red, as in every menu. Picking one leaves
two rows, "Delete 6 episodes (8.1 GB)" in red and Cancel. The panel shrinks
away from the pointer and the red row ignores its first 400 ms, so a
double-click never deletes; from the keyboard Cancel has the ring. Undo
follows as for every delete here.

Select (the chip beside the filter menu; the menu's row, Ctrl+click or Ctrl+A) turns every card of the tab, or
every episode of the open season, into a check box (`SelectMark`): a 24 px box
at the artwork's top left, and the brand colour at 28 % over a picked picture
(not a ring, which means keyboard focus). A watched episode says "Watched" in
a pill meanwhile, as its check would look like the box's. Shift+click adds everything from the
last one clicked. The cards' own Play steps aside meanwhile.

The selection bar floats at the foot of the page (52 px, the toast's glass,
at most 760 px, 880 px for episodes; the toast moves above it): "3 series · 12.4 GB", Select all /
none, Download for episodes that aren't downloaded, Pause and Resume when they'd do something, Mark watched for episodes
(Mark unwatched once all picked are), Delete in red (it counts only what is downloaded, and rests without any), and Done. Below
640 px of room (880 px for episodes) the buttons are icons, and a window under 600 px drops the
Downloads page's Select chip (the menu still starts it, the bar ends it). Delete asks in place
with `ConfirmButtons`, without the count beside it below 520 px of room, and
any change to the selection takes the question back. A selection only ever
holds what shows: a filter drops what it hides, another season drops the one
before, and another tab or page ends it. Esc leaves the question, then the mode.

### Where a download is

There is no list of files. Until an episode is here, its card on the show's
page says where it is instead of the summary, and so does a movie's card under
its title (`DownloadLine`): "812 MB of 1.5 GB · 11 MB/s · 1 min left", "Paused ·
1.1 GB of 6.8 GB", "Waiting for space · 2.3 GB", or why it failed, in `danger`.
A finished episode has its size after its length ("47 min · 1.4 GB"). While
its progress still has to sync, a cloud with an arrow up (16 px, `UnsyncedMark`)
stands before that, or before a movie's size, and the card's tooltip says
"Progress waiting to sync"; the summary stays. The iPhone has the same symbol
after the size, and VoiceOver the words. When the server has a newer
file, the line says so ("Newer file on the server · 3.1 GB", on a movie's narrower
card "Newer file · 3.1 GB") in the accent after a turned arrow. Under the pointer the words turn into "Download again", which
a click does (`DownloadLine.action`). If "Auto-download newer files" gets to it by itself, the
line is Auto-download's icon and "Newer file", and its tooltip says "Newer file, downloads by itself soon". It isn't a Tab stop: the menu has it too. A
show's card and page count them ("2 newer files"). Offline none of this shows.
Two lines at most; a longer one is cut and a tooltip has all of it. A show's
card counts instead ("3 of 5 episodes"), and the line under the page's title
says how many are downloading. A movie that can't play yet opens its details
page; offline, its menu.

### A show's Download button

A series' button says "Download" and opens a menu with everything about its
downloads, also with one season: "Next episode" with its number on the right (the one
Play names; not for a show of one episode), "All seasons"
(Specials aside), each season, then Specials, with what each would add on
the right ("12", "4 more"). A season that is all in
downloads is quiet, can't be picked and has the mark of an episode's card in front:
downloaded with nothing on the right, downloading with "2 of 8", a clock with
"Waiting for space", "Paused" or "1 failed". All text starts at the same place, with or without a mark. Picking starts at once, and the toast
offers Undo for 8 s. Under a rule follows "Download settings", which opens to
Auto-download ("Off", "Next 3"), Quality and After watching, each with what it is set to on the right. After another rule come "Download 2 newer files" and Pause or Resume downloads,
as they apply, and in red "Delete all downloads" with the size, which asks on a page of its own
("Delete 6 episodes (8.1 GB)"). Auto-download's choices are "As in Settings" (the number of
"Episodes of each series", which the series then follows), Off, the next 1, 3, 6 or 12
episodes, and a number of one's own. A press swaps the list for its
choices; the row on top, Left or Esc goes back one list. After watching has as in Settings (with what that is on the right), Keep, Delete right away, after 1 day or 1 week,
Keep the last one, and a number or a time of one's own, which gets a row while it is the choice. When a choice would delete something now, the
question slides open under the page's buttons. While
the show auto-downloads the button has the `auto-download` icon in the accent and its tooltip says "Auto-download: next 3"; only a failed
download's alert goes before it. While anything runs the button reads
"Downloading 8 episodes", and the line shows how far the show's downloads are together, as on its card in Downloads. It is dimmed until the show's episodes are known; if they can't be
loaded, "Try again" ("Couldn't load episodes") stands in place of the seasons. Offline the menu has Download settings, with Auto-download off limits, and Delete all downloads.

With "Auto-download your AniList Watching list" or the switch for Simkl's on (Settings >
Auto-download), a show on that list auto-downloads by itself, and is
"As in Settings" ("Watching list, next 3" on the right) until it gets a choice of its own. Picking a number
gives the show its own; Off leaves it out, and Settings then lists it as
"Off" so it can be put back. Each switch's own line says what is on its list
("12 series on your AniList list are in your library.") or why it can't be read. "Episodes of each series" follows,
also without a list, as shows set to "As in Settings" go by it. Only while a list is on:
"Episodes in total", whose line says how much is used ("18 of 20 unwatched episodes downloaded or
waiting."), and "Continue with next season".

### A title opened from its downloads

A show has one page and one list of episodes ([episodes.md](episodes.md)). From Downloads, or a
card of the offline Home or Search, it opens at the next downloaded episode. It fills at once from
what is kept with the downloads, and the rest joins when the server answers. Without the server it
stays at that: the seasons and episodes that are downloaded, and above them, with the amber `offline`
icon, "Only downloaded episodes show while the server can't be reached." What isn't finished is faded
(40 %), as it can't play. Play is the next downloaded one then. Cast photos fall back to initials, and
the trackers' pills need a connection; Rate doesn't. When the last download goes, the page goes back.

A movie's page without the server is filled the same way from what is saved with its download. It
opens from Continue Watching and from "Open details" in a card's menu; elsewhere a click plays the movie.

### Animations

| What | How |
|---|---|
| Downloads | On another tab the old contents fade out (110 ms, ease-in) while the chip lights at once; the new ones slide in 12 px from the side of its chip (240 ms, out quint) as it fades in (180 ms), as the AniList lists do; cards arrive in the library's wave. When one is deleted or added, or the order or a filter changes, the cards that stay glide to their new places (240 ms, out quint) and only new ones arrive (`edit_model`; the AniList and Simkl lists keep theirs too, without the glide). Download bars glide to each new value in 400 ms; when one finishes its pill shows a green check, then fades out after 500 ms |
| Finished card | "Finished with Meridian?", in the rating offer's place, only without a tracking service: fades in and rises 12 px (400 ms, out quint), out in 140 ms. Not a sheet: it takes no focus, stays until answered and waits while the player is open. Delete ignores clicks for its first 400 ms |
| Downloads menu and select mode | The menu moves as every pop-up menu; a delete swaps its rows for the confirm, as every menu changes its rows. Check boxes fade in on the cards (180 ms) and the wash over a picked one in 110 ms. The selection bar fades in (180 ms) and rises 12 px (240 ms, out quint), and sinks out in 140 ms (ease-in) |

## iPhone

- **Downloads** is a tab, with posters like Library or as a list, picked in the filter
  menu. A poster has how many episodes there are under it, and while it downloads a
  ring on the picture that pauses it. A poster opens its title's usual page, that of a series at the
  next downloaded episode. In the list a film plays, as the sign on its row says. Without the server, only what is
  downloaded shows, and a line says why.
  At the top, the filter menu and Select (a tick in a circle) share a pill, as both are about the
  list. Beside it a round button pauses all downloads, also those that the filters hide, or resumes them with the arrow once
  nothing runs; without either it isn't there. While selecting, all three give way to Select All and Done.
  "See All" opens the season's list. Its "…" has Select, Download Season, Auto-download and
  Download Settings.
  A swipe to the right marks an episode watched or unwatched, one to the left
  shows Download or Delete Download, which has to be tapped, and holding one offers the
  same. Delete from Server is in that menu too, with a drive as its symbol, so the two aren't mixed up.
  A swipe shows Delete, which has to be tapped; holding a row or poster offers everything, also
  marking a film or a show's downloaded episodes watched, and favourites while the server is there. On a title the arrow under
  Play downloads a film at once, and for a show opens a menu: the next episode, the seasons, then Auto-download and
  Download Settings, then what is here already. While a show auto-downloads and nothing is on its way, that
  button has Auto-download's two arrows in the accent. A download's
  icon is the state everywhere: arrow (not here), clock (waiting), filling ring
  with the pause sign (coming, a tap in the list pauses), white ring that stands
  still with the arrow (paused), exclamation mark, filled arrow
  (here). The pause sign is only on what can be paused. An episode has it before its runtime.
  With a newer file on the server, a line in the accent with a turned arrow says so
  under a film or episode (Auto-download's two arrows and only "Newer file" if it comes by itself, which "Download Again" explains), and "Download Again" is in every menu that has Delete;
  a poster has only the menu. On a film's page that line is grey, under the version's,
  and opens the menu. Without the server
  none of it shows.
  Deleted posters fade first, and 0.15 s later those that stay glide to their new places
  (`Theme.move`). A download or a delete offers Undo instead of asking first. Only a choice
  under After watching that deletes something at once asks, as that has no
  Undo.
- **What a show is set to** (auto-download, after watching, quality) is one
  sheet, "Download Settings", in the show's download menu, in the "…" of
  its page and in the season list, on the same ground as Skip Settings. Auto-download is also in the menus themselves. Its icon is two
  arrows in a circle, with "Next 3 episodes" under the show's line in the list.
- **"Finished with Meridian?"** is a card above the bar of tabs, like the
  desktop's in the corner: it can come during something else, so it is neither
  a sheet nor an alert. It waits for Keep or Delete, takes no tap in its first
  half second, and gives way to the player and to Selecting several.
- **Selecting several**: The tick at the top, or two fingers down the list. The
  bar of tabs gives way to the system's bar with Pause, Resume and Delete, and the title counts. For
  episodes it also has Download, and Mark with watched and unwatched. A watched one says "Watched" on its picture then, as a tick
  would look like the one of a picked row. What
  another season hides is never picked.
