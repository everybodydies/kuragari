# Downloads

Code: `ui/downloads.slint`, `ui/download-menu.slint`, `ui/details-downloads.slint`, `ui/finished-card.slint`, `ios/Kuragari/Downloads/`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

### Menu and select mode

Right-click a card, or an episode on the Downloaded side of a show's page, or
press the Menu key on the card with the arrow ring, for its menu
(`ui/download-menu.slint`; rows from `src/downloads/actions.rs`). It is the
card actions menu's panel and rows. Only what applies is listed: Play or
Resume (a show names the episode), Play from start once that was started, for a
film Mark watched and for a show "Mark episodes watched" (the downloaded ones, as its
card counts them; also offline), Add to favourites (not offline, nor before that is known), for an episode Mark watched (or unwatched)
and Mark watched up to here (while one before it is left), also offline, Open
details (not offline), Pause / Resume downloads or Try again (not
offline), Download again or "Download 2 newer files" (not offline), Turn off
auto-download, Select, then under a hairline Delete watched
episodes (when unwatched ones stay) and Delete show or Delete download.

The deletes are as quiet as the other rows until they ask: picking one leaves
two rows, the red "Delete 6 episodes (8.1 GB)" and Cancel. The panel shrinks
away from the pointer and the red row ignores its first 400 ms, so a
double-click never deletes; from the keyboard Cancel has the ring. Undo
follows as for every delete here.

Select (the chip beside the filter menu, or at the end of the line
under a show's seasons; the menu's row, Ctrl+click or Ctrl+A) turns every card of the tab, or
every episode of the open season, into a check box (`SelectMark`): a 24 px box
at the artwork's top left, and the brand colour at 28 % over a picked picture
(not a ring, which means keyboard focus). A watched episode says "Watched" in
a pill meanwhile, as its check would look like the box's. Shift+click adds everything from the
last one clicked. The cards' own Play and Delete season step aside meanwhile.

The selection bar floats at the foot of the page (52 px, the toast's glass,
at most 760 px; the toast moves above it): "3 shows · 12.4 GB", Select all /
none, Pause and Resume when they'd do something, Mark watched for episodes
(Mark unwatched once all picked are), Delete, and Done. Below
640 px of room (760 px for episodes) the buttons are icons, and a window under 600 px drops the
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
card "Newer file · 3.1 GB") and its second line is the way to get it, "Download again" in the accent
colour (`DownloadLine.action`). It isn't a Tab stop: the menu has it too. A
show's card and page count them ("2 newer files"). Offline none of this shows.
Two lines at most; a longer one is cut and a tooltip has all of it. A show's
card counts instead ("3 of 5 episodes"), and the line under the page's title
says how many are downloading. A movie that can't play yet opens its details
page; offline, its menu.

### A show's Download button

A series' button says "Download" and opens a menu with everything about its
downloads, also with one season: "All seasons"
(Specials aside), each season, then Specials, with what each would add on
the right ("12 episodes", "4 more episodes"). A season that is all in
downloads is quiet, can't be picked and says where it stands
("Downloading, 2 of 8 done", "Downloaded"); "Show downloaded episodes" ends the
list once something is there. Picking starts at once, and the toast
offers Undo for 8 s. Under a rule follow Auto-download ("Off", "Next 3") and Quality, each with what
it is set to on the right. Auto-download's choices are "As in Settings" (the number of
"Episodes of each show", which the show then follows), Off, the next 1, 3, 6 or 12
episodes, and a number of one's own. A press swaps the list for its
choices; the row on top, Left or Esc goes back. Auto-download is only here on the
page, Quality also under "Settings for this show" on the Downloaded side. While
the show auto-downloads the button has the `auto-download` icon in the accent and its tooltip says "Auto-download: next 3"; only a failed
download's alert goes before it. While anything runs the button reads
"Downloading 8 episodes", and the line shows how far the show's downloads are together, as on its card in Downloads. It is dimmed until the show's episodes are known; if they can't be
loaded, "Try again" ("Couldn't load episodes") stands in place of the seasons. Offline, a press turns the page to Downloaded, and on that side the button rests.

With "Auto-download your AniList Watching list" or the switch for Simkl's on (Settings >
Auto-download), a show on that list auto-downloads by itself, and is
"As in Settings" ("Watching list, next 3" on the right) until it gets a choice of its own. Picking a number
gives the show its own; Off leaves it out, and Settings then lists it as
"Off" so it can be put back. Each switch's own line says what is on its list
("12 shows on your AniList list are in your library.") or why it can't be read. "Episodes of each show" follows,
also without a list, as shows set to "As in Settings" go by it. Only while a list is on:
"Episodes in total", whose line says how much is used ("18 of 20 unwatched episodes downloaded or
waiting."), and "Continue with next season".

### Downloaded and All episodes

A series with something downloaded has one page with two sides. A switch
(`SideSwitch`, a `Segments`) stands at the right end of the "Episodes"
line: Downloaded | All episodes. Opened from Downloads (or a card of the
offline Home or Search) it starts on Downloaded, from anywhere else on All
episodes, and an episode or season opened directly always on All episodes. The
head is the same on both and stays put, and both are on the same season as long
as it is in both. Downloaded has, in order: the seasons with downloads, a line
with what is on this computer ("6 episodes from 2 seasons downloaded · 8.1 GB",
and "2 newer files") and Delete season and Select at its end, the episodes
with their download state, then "Settings for this show" with Delete show.
Under 900 px the tools take a row of their own, under 640 px the switch does too. The
missing seasons' request stands before the switch, or under it below 1200 px. Play is the
series' next episode, from its file when it's here; without the server it is
the next downloaded one.

Without the server the page fills from what is kept with the downloads. If it
has nothing of the server's from before, there is no switch and the heading
says "Downloaded episodes". Cast photos fall back to initials, and the
trackers' pills need a connection; Rate doesn't. When the last download goes,
the page shows all episodes, or goes back if the server is away.

### Animations

| What | How |
|---|---|
| Downloaded / All episodes | The switch's pill slides (240 ms, out quint) and the episodes under it change at once, their cards in the library's wave without the page's 200 ms wait, while their room eases to its new height (240 ms, as for a season), so what is below glides instead of jumping. The seasons and the switch stay where they are; Downloaded adds its own line under them |
| Downloads | On another tab the old contents fade out (110 ms, ease-in) while the chip lights at once; the new ones slide in 12 px from the side of its chip (240 ms, out quint) as it fades in (180 ms), as the AniList lists do; cards arrive in the library's wave. When one is deleted or added, or the order or a filter changes, the cards that stay glide to their new places (240 ms, out quint) and only new ones arrive (`edit_model`; the AniList and Simkl lists keep theirs too, without the glide). Download bars glide to each new value in 400 ms; when one finishes its pill shows a green check, then fades out after 500 ms |
| Finished card | "Finished with Meridian?", in the rating offer's place, only without a tracking service: fades in and rises 12 px (400 ms, out quint), out in 140 ms. Not a sheet: it takes no focus, stays until answered and waits while the player is open. Delete ignores clicks for its first 400 ms |
| Downloads menu and select mode | The menu moves as every pop-up menu; a delete swaps its rows for the confirm, as every menu changes its rows. Check boxes fade in on the cards (180 ms) and the wash over a picked one in 110 ms. The selection bar fades in (180 ms) and rises 12 px (240 ms, out quint), and sinks out in 140 ms (ease-in) |

## iPhone

- **Downloads** is a tab, with posters like Library or as a list, picked in the filter
  menu. A poster has how many episodes there are under it, and while it downloads a
  ring on the picture that pauses it. A film plays. A show opens its usual page, at the
  next downloaded episode. Without the server, only what is
  downloaded shows, and a line says why.
  "See All" opens the season's list. Its "…" has Select, Download Season, Auto-download and
  Download Settings.
  A swipe to the right marks an episode watched or unwatched, one to the left
  shows Download or Delete Download, which has to be tapped, and holding one offers the
  same. Delete from Server is in that menu too, with a drive as its symbol, so the two aren't mixed up.
  A swipe shows Delete, which has to be tapped; holding a row or poster offers everything, also
  marking a film or a show's downloaded episodes watched, and favourites while the server is there. On a title the arrow under
  Play downloads a film at once, and for a show opens a menu: the seasons, then Auto-download and
  Download Settings, then what is here already. While a show auto-downloads and nothing is on its way, that
  button has Auto-download's two arrows in the accent. A download's
  icon is the state everywhere: arrow (not here), clock (waiting), filling ring
  (coming, a tap in the list pauses), pause, exclamation mark, filled arrow
  (here). An episode has it before its runtime.
  With a newer file on the server, a line in the accent with a turned arrow says so
  under a film or episode, and "Download Again" is in every menu that has Delete;
  a poster has only the menu. On a film's page that line is grey, under the version's,
  and opens the menu. Without the server
  none of it shows.
  A download or a delete offers Undo instead of asking first. Only a choice
  under After watching that deletes something at once asks, as that has no
  Undo.
- **What a show is set to** (auto-download, after watching, quality) is one
  sheet, "Download Settings", in the show's download menu, in the "…" of
  its page and in the season list. Auto-download is also in the menus themselves. Its icon is two
  arrows in a circle, with "Next 3 episodes" under the show's line in the list.
- **"Finished with Meridian?"** is a card above the bar of tabs, like the
  desktop's in the corner: it can come during something else, so it is neither
  a sheet nor an alert. It waits for Keep or Delete, takes no tap in its first
  half second, and gives way to the player and to Selecting several.
- **Selecting several**: Select at the top, or two fingers down the list. The
  bar of tabs gives way to the system's bar with Pause, Resume and Delete, and the title counts. For
  episodes it also has Download, and Mark with watched and unwatched. A watched one says "Watched" on its picture then, as a tick
  would look like the one of a picked row. What
  another season hides is never picked.
