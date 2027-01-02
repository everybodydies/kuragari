# Episodes and rewatching

Code: `ui/details-episodes.slint`, `src/library/season.rs`, `src/library/filler.rs`, `src/watched.rs`, `src/rewatch.rs`, `ios/Kuragari/Browse/Episodes.swift`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

### One list

All episodes of a season are in one grid, downloaded or not. A mark at the top left of the still says that one
is downloaded, and its size stands after its length; until it is, where the download is stands in
place of the summary ([downloads.md](downloads.md)). A download that the server no longer has stays
where its number puts it, and a season that only downloads are left of is among the others.

Select and **Filter** stand at the right end of the "Episodes" line, after the missing seasons' request.
Filter is the menu of Library and Downloads: Order (First to last, Last to first), Watched (All, Unwatched,
In progress, Watched), Only (Downloaded, with those on their way) and, only in a season that has some, Hide
(Filler). It stays on in another season and
is off once the page is left; an order alone doesn't light it. When it hides everything, "Nothing here matches"
stands there with Clear filters. Play and N go by the whole season: N first clears a filter that hides
the episode it goes to. A focused card that leaves the list hands the keyboard to the one in its place. Under 900 px the seasons take a line
of their own, under 1200 px the request does.

Every episode has the same menu (rows and order in [ACTIONS.md](../ACTIONS.md)). "Delete download" is the
last above the line and "Delete from server" is under it, both red, with different icons as they are easy to
mix up.

### Hide spoilers

**Hide spoilers** (Settings > Appearance): an episode you haven't started
shows a heavily blurred copy of its still, "Episode 3" for its title and no
summary, with no notice in their place, on its card (also in Downloads). Its
own page, and on the iPhone the sheet from "Episode Details", show all of it
at once: who opens them wants to read them. Where a line names it after its
number ("S2 · E5 · Low Water"), the name is left out: the Home banner and
cards, search, the Calendar, a series' "Up next" line and Next episode, and
the player with its controls, Up next card and list, the system's media
controls and lock screen, and the Watch Together window. In the player, one that
was new when it was opened stays without its name until it is opened again. A poster card of an episode takes the
show's name. Artwork that belongs to the show stays sharp. The number,
length and hover are as usual. Once it's started or marked watched the sharp
still fades up over the blur (240 ms); marked unwatched, it goes at once
(`Spoilers`, `SpoilerImage`, `images::blurred`). The `safe-` fields in
`ui/state.slint` hold what to show instead.

### Filler

An episode that the list in the app marks so says "Filler" or "Recap" in a pill right of its
number, and its own page says it before the length. It is quiet on purpose: neither warns.
The filter hides filler; recaps stay.

### Mark watched

**Mark watched** on a series marks its one season at once; with more it opens
the same menu as Download: "All seasons" (Specials aside), each season, then
Specials, with what is left on the right ("4 left", "10 episodes"). A finished
season is quiet and says "Watched". Once every season is watched the button
reads "Mark unwatched", its icon in the accent, and the menu does that. An
episode's menu has Mark watched and Mark watched up to here (only while one before it is
left; Specials aside). The cards and
season checks change at once. The toast ("Marked 14 episodes as watched, up to
S2 · E4") offers Undo for 8 s instead of asking first: it puts every episode
back as it was, resume points too.

### Rewatch

**Rewatch** shows once every season is watched (Specials aside), or on a
film AniList has as completed. With one season it starts at once; with more
it opens the same menu as Download: "All seasons", then each season with its
episode count. The toast offers Undo for 8 s instead of asking first, since
Undo puts everything back. While it lasts, the Watched pill reads
"Rewatching · 3 of 28" ("Rewatching Season 2 · 3 of 12") with the loop icon,
and Play, Next Up and Auto-download follow the rewatch. On a film it plays
from the start.

**"Start a rewatch?"** is asked in the player, before the video, when the first
episode of a finished show is played from a page. It is the error panel's
centred panel (`CentrePanel`) without an icon: what starting over does, then
"Just play" (secondary) and "Start rewatch" (primary, Enter). At the start of a
show with more seasons the lead is "All seasons", beside "Only this season",
and "Just play" sits apart on the left as a ghost, or on a line of its own under
560 px. Esc leaves the player. Clicks and Enter that start one don't count for
the first 400 ms, as it can come up under a double click on Play. Nothing else
asks: another episode is often played for one scene, and a film has its button.

### Opened at an episode

An episode opened from anywhere (Continue Watching, Next Up, Recently
Added, search, the calendar, the player) opens its series: its season is
picked, the page scrolls its card to the middle of the window, and the
card gets a 2 px light ring 3 px outside the still (`text`, not the
accent: that is keyboard focus). The ring stays until something plays or
the series is opened again. Only Settings' "Clicking an episode: Opens details"
shows an episode on a page of its own, from the series page.

### Animations

| What | How |
|---|---|
| Opened at an episode | The head arrives first, so the show is clear; 450 ms later the page glides to the episode (640 ms, out quint) and, as it lands, a light ring fades in round the still (240 ms) and closes in from 10 px to 3 px (400 ms). It stays on the episode while late rows push the grid down, until you scroll or 3 s pass. An episode that already shows in full isn't scrolled to. Reduce motion: it jumps there at once and the ring only fades |
| Season change | The old episodes stay, dimmed to 45 % as the library's posters are, at their height until the new season lands; the grid then eases to its new height (240 ms) and the episodes arrive in a diagonal wave, fading in and rising 8 px (24 ms a step, at most 144 ms behind the first). The dimmed episodes take no clicks or keys; reloading the same season (after playback) leaves the cards still |
| Filter, and one that joins or leaves | A pick fades the cards out (150 ms) and the others arrive in the season's wave. When one leaves or joins by itself (marked watched under Unwatched, a deleted download), the cards that stay glide to their new places (240 ms, out quint) and a new one fades in |
| Episode hover | Still zooms to 102 % (not with Reduce motion) and dims behind a play glyph, 180 ms; a press gives the frame to 97 % like a poster |

## iPhone

- **Episodes** run sideways, as in Infuse: the season is a heading that opens a
  menu, and the row starts at the one to watch next, which has a frame in the
  accent clear of its picture. A tap on another one brings the frame there, with
  a light tick and without moving the row; a tap on the one with the frame plays
  it. Play at the top stays with the episode it names. With VoiceOver or Switch
  Control one tap plays. "See All" opens the season as a list, at that
  episode, where a swipe marks or downloads one and the name in the bar changes
  the season.
- **An episode looks the same everywhere**, downloaded or not (`EpisodeLine`). After the
  time come the size and a filled arrow once it is here. While it downloads, how far it
  is stands under the picture of a card with a small ring, and in a list in place
  of the description, with a button that pauses it. In the list
  they always have room for two lines, so the rows under them stay where they are. When a
  card's need a second line, what is under it glides down (400 ms), and back once they
  have needed one less for 2 seconds. A picture only fades while the episode
  can't play: without the server, all that isn't here. A download that the server no longer has stays where
  its number puts it, and a season that only downloads are left of is among the others.
- **Hide spoilers** looks as on the desktop. When an episode is marked, only the blurred
  picture fades, in or out over the clear one (250 ms), and its title changes at once.
- **The filter of a season's list** stands left of the "…" and has the order, Watched (All,
  Unwatched, In Progress, Watched) and Only Downloaded, which has those on their way
  too. It stays on in another season and is off again once the list is left. The page of the
  show doesn't follow it. Select All only takes what shows.
- **Filler** and "Recap" stand before the length in the facts under an episode. The season's
  filter has a section Hide with Filler, only if the season has some; recaps stay.
- **Mark Watched** of a show opens a menu with "All Seasons" (Specials aside), each season,
  then Specials. The button says "Watched" once every season is, Specials aside. With
  everything watched, "Mark Unwatched" stands over the menu instead of a note on each.
- **Rewatch** is in the "…" once a title
  is finished: one season starts at a tap, more open a
  menu with "All seasons" and each season with its episode count. The
  message at the bottom offers Undo. While it lasts, "Rewatching · 3 of 28"
  with the loop icon stands under Play.
- **"Start a rewatch?"** is an alert over the dark player, before the video:
  "Start Rewatch", or "All Seasons" and "Only This Season", then "Just Play".
  Like the desktop's it only comes at the first episode of a finished show.
- **An episode** opened from Home, Search or the Calendar is the show's page with
  that episode at the top: its line under the title, its description, and Play
  plays it, already before the page has loaded. The background is the show's
  picture, from wherever it is opened. The episode's own picture is in the row of
  the season, which starts at it and has the frame there.
- **The menu of a season**: a tap on the season's name on a show's page has the
  seasons, then "Request 4 Missing Seasons" with a plus if Seerr can get some. None of these has a row or
  button on the page, and what doesn't apply isn't in the menu; with one season
  and nothing else the name is only a heading. Only a show without any season
  has the request as a button.
