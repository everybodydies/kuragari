# Menus, swipes and actions

What each place in both apps offers for a title, an episode, a download or a
request, so the same thing can be done wherever it is shown.
[BOTH-APPS.md](BOTH-APPS.md) says which app has which feature, and
[KEYS.md](KEYS.md) lists every key.

Before you add or change a menu entry, swipe, hold action, button or key, read
the whole table it belongs to, and the one for the other app. Add it at every
place there, or write why it doesn't fit. Change this list in the same pull
request.

- **Yes**: it is there, sometimes only when it makes sense (Resume for
  something that was started, Pause for a download that is coming).
- **No**: left out on purpose, and why.
- **Not yet**: missing by mistake, and to be added.
- **Open**: it differs, and nobody has decided yet.

While Jellyfin is away, only what works without it can be pressed, in both apps:

- **Works**: playing and deleting downloads, marking watched (sent when the server is back),
  rating and list entries, Seerr, Open in, and a trailer on the web.
- **Doesn't**: playing or downloading anything new, Resume and Download again of a download,
  favourites, Rewatch, picking a version, Fix match, Songs, Delete from server, Remove
  from Continue Watching, and a trailer or extra on the server.

While Seerr is away, Request, Request more, Requested, Manage on Seerr and what can be done
with a request don't work, as nothing is kept to be sent later. Without internet, a trailer
on the web doesn't either.

Buttons are dimmed then, and on the desktop their tooltip says why. Menus dim the rows on the iPhone; on the desktop they leave them
out, apart from Play. The desktop's keys for them do nothing.

## iPhone

### Covers of titles in your library

Hold a cover to open its menu. Home's covers, libraries, Search, a person's
page, a movie's collection, similar titles and extras share one menu
(`CardMenu`). In Seerr's rows, a title you already have gets it too. Holding a download
([below](#downloads)) has the same order: play, mark, favourite, the page, the entry on your
list, the download, and Delete last.

| Action | Those covers | Lists | Calendar |
|---|---|---|---|
| Play or Resume | Yes | Yes | Yes |
| Play from Start | Yes for a movie, an episode or an extra. No for a series: its cover doesn't know where Play goes on | Yes for a movie | Yes for a movie or an episode |
| Mark Watched or Unwatched | Yes | No: it could be taken for the entry on the list. The title's page does it | Yes for a movie or an episode. No for a series: the row is a single date |
| Add to or Remove from Favourites | Yes for a movie, series or collection | Yes | Yes |
| Open Details | Yes in Continue Watching when a tap plays there (a setting). No elsewhere: a tap does it | No: a tap does it | No: a tap does it |
| Request More, Add to Planning, Edit List Entry | No: they need the entry on the list | Yes | No: they need the entry on the list |
| Remove from Continue Watching | Yes, only in that row | No: it isn't that row | No: it isn't that row |
| Download, Pause, Resume, Try Again, Download Again, Delete Download | Yes for a movie or an episode | Yes for a movie | Yes for a movie or an episode |
| Download All Episodes, and Pause, Resume, newer files or Delete for a series' downloads | Yes for a series | Yes for a series | Yes for a series |

Home's banner has no menu: its buttons and the title's page do the same.

### Covers of titles you don't have

| Action | Seerr's covers (Home, Search, a person, a collection) | Lists, Discover, Related | Calendar |
|---|---|---|---|
| What the symbol on the poster means, such as "Requested", grey and first. Only to read | Yes | Yes | No: the row says it in words |
| Request, Request More | Yes | Yes | Yes |
| Add to Planning, Add to Another List, Edit List Entry | No: Seerr doesn't know the entry on the list | Yes | Edit List Entry for an anime. No for the others: it is on your list already, or a title from Seerr |

### The page of a title you don't have

One page, whether it opens from Seerr, Lists, Discover or the Calendar. With Seerr the
white button is only about getting the title, without it only about your list.

| Action | White button | Buttons under it | The "…" |
|---|---|---|---|
| Request, Request More, Requested: the window on Seerr | Yes, with Seerr | No: it is the white button | No: it is the white button |
| Open in Library | Yes, once all of it is there | No: the white button or the "…" has it | Yes, for a series that is partly there |
| Add to Planning | Yes, without Seerr | Yes, the bookmark: the list editor opens with Planning picked | No: the bookmark is always there |
| Edit List Entry | Yes, without Seerr, once it is on a list | Yes, the bookmark | No: the bookmark is always there |
| Rate | No: it isn't about your scores | Yes, the star | No: the star is always there |
| Trailer | No: it isn't what most come for | Yes, if there is one | No: it has a button |
| Where to Watch, Browse Genre | No | No: rarely used | Yes, for what AniList or Simkl knows |
| Open in AniList, MyAnimeList, Simkl or Seerr | No | No: rarely used | Yes, those connected that have it |

It has no Mark Watched, Download, Fix Match or Delete: there is no file, and its entry is known.

### Episodes on a series' page

Downloaded or not, an episode offers the same. In its menu Episode Details stands
above the download's own actions, of which Delete Download comes last, with only Delete from
Server under it, below a line.

| Action | Side by side | As a list ("See All") |
|---|---|---|
| Play or Resume | Yes. Not while only an unfinished download is there | The same |
| Play from Start | Yes | Yes |
| Mark Watched or Unwatched | Yes | Yes, also by swiping right |
| Mark Watched up to Here | Yes | Yes |
| Download, Pause, Resume, Try Again, Download Again, Delete Download | Yes | Yes; Download and Delete also by swiping left, Pause, Resume and Try Again also with the button of the row |
| Episode Details | Yes, or with a tap (a setting) | Yes, or with a tap (a setting) |
| Delete from Server | Yes, if Jellyfin lets this account and has the episode. Its symbol differs from Delete Download's | The same |
| Select several | No: a row to scroll sideways | Yes: Download, Pause, Resume, Mark, Delete |
| Sort and filter | No: a row to scroll sideways | Yes, left of the "…": the order, watched or not, only downloaded, without filler |
| Download Season | No: the title page's Download does it | Yes, in the "…" |
| Auto-download, Download Settings | No: the title page has them | Yes, in the "…" |
| Pause, resume or delete all downloads of the series | No: the title page's Download does it | No: the title page's Download and Downloads do it |

### The "…" of a title's page

What is needed now and then. The buttons on the page do the rest.

| Action | Movie | Series |
|---|---|---|
| Play from Start, or Rewatch once it is watched | Yes | Yes |
| Add to or Remove from Favourites | Yes | Yes |
| Trailer | Yes, if there is one | Yes, if there is one |
| Skip Settings, Download Settings | No: they are for a series' episodes | Yes |
| Fix Match | Yes, while a service is connected | Yes, while a service is connected |
| Manage on Seerr | Yes, while Seerr is connected | Yes, while Seerr is connected |
| Songs | Yes, for anime | Yes, for anime: those of the season that is picked |
| Open in AniList, MyAnimeList, Simkl or Seerr | Yes, those connected that have it | Yes, those connected that have it |
| Delete from Server | Yes, if Jellyfin lets this account | Yes, all of it or a season, if Jellyfin lets this account |

### Downloads

| Action | Hold a row or poster | Swipe a row | Select |
|---|---|---|---|
| Play or Resume | Yes | No: a tap does it, or opens the series; on a poster it opens the page of a movie too | No: one at a time |
| Play from Start | Yes | No: rarely used | No: one at a time |
| Mark Watched or Unwatched | Yes; of a series the downloaded episodes | No: Delete is the one swipe here | No: it is for the files |
| Add to or Remove from Favourites | Yes, with the server | No: rarely used | No: it is for the files |
| Open Details | Yes | No: rarely used | No: one at a time |
| Pause, Resume, Try Again | Yes | No: the row has a button | Yes, Pause and Resume |
| Auto-download | Yes for a series | No: it is a choice of several | No: it is set for each series |
| Download Again, newer files | Yes | No: rarely used | No: rarely used |
| Delete Watched Episodes | Yes for a series, while others aren't watched | No: it deletes all of the series | No: a series' menu does it |
| Delete | Yes | Yes | Yes |

A button at the top pauses or resumes all downloads at once. On the iPhone it is a symbol of its own
beside the pill with the filter menu and Select, and goes while there is nothing to pause or resume.

### Requests

| Action | Buttons | Hold | Swipe |
|---|---|---|---|
| Approve | Yes | No: the button is beside it | Yes, right |
| Decline | Yes | No: the button is beside it | No: too easy to do by mistake |
| Try Again | Yes | No: the button is beside it | No: rarely used |
| Delete Request | No: the row would get too full | Yes | Yes, left |

A title's sheet has the same for its own requests, all as buttons: Delete Request
too, as there is no picture or status line to share the row with. On the iPhone they are
icons. It opens with
Request, and with Manage on Seerr in the "…" of a title in your library. On the page
of a title you don't have the white button opens it, also once it says Requested. The menu
of a cover doesn't have Manage on Seerr: a cover doesn't know who asked for it.

### Swipes

Swiping all the way does the action at once. An action that deletes something
or starts a download needs a tap on its button instead.

| Row | Right | Left | All the way left |
|---|---|---|---|
| Episode | Mark Watched or Unwatched | Download, or Delete Download | No: needs a tap |
| Downloads | No | Delete | No: needs a tap |
| Request | Approve | Delete Request, which asks first | No: needs a tap |
| Recent search | No | Delete | Deletes: it is only a word |
| Part to skip | No | Remove | Removes it, with Undo |

### Download on a title's page

| Action | iPhone, the button under Play | Desktop, the Download button or `D` |
|---|---|---|
| Download a movie | Yes, at once | Yes, at once |
| Download the episode that Play names | Yes, first in a series' menu: "Next Episode", or "This Episode" where one was opened | Yes, first in a series' menu: "Next episode". An episode's own page has its own button |
| Download all seasons, or one | Yes, below it | Yes, below it |
| Auto-download: as in Settings, off, the next 1, 3, 6 or 12 episodes, or another number | Yes, below the seasons; another number in Download Settings | Yes, in Download settings |
| Quality | Yes, in Download Settings | Yes, in Download settings |
| After watching | Yes, in Download Settings | Yes, in Download settings |
| Pause, Resume, newer files, Delete | Yes, last in the menu | Yes, last in the menu |

## Desktop

### Covers

Right-click, or press the Menu key or `Shift`+`F10`. All screens share one menu
(`ui/card-menu.slint`).

| Action | Home, libraries, Search, a person, title pages, Lists, Discover | Calendar by week | Calendar by month |
|---|---|---|---|
| Play or Resume | Yes, also with `Space` or `P` | Yes, also with `Space` or `P` | Yes |
| Play from start | Yes for a movie, an episode or an extra. No for a series: its cover doesn't know where Play goes on | Yes for a movie or an episode | Yes for a movie or an episode |
| Mark watched or unwatched | Yes | Yes for a movie or an episode. No for a series: the card is a single date | As by week |
| Add to or remove from favourites | Yes for a movie, series or collection | Yes | Yes |
| Open details | Yes | Yes | Yes |
| Download, or Show in Downloads | Yes | Yes for a movie or an episode. No for a series: the card is a single date | As by week |
| Download all episodes | Yes | No: the card is a single date | No: the line is a single date |
| Remove from Continue Watching | Yes, only in that row | No: it isn't that row | No: it isn't that row |
| Request | Yes, also on hover and with `R` | Yes for a title you don't have, also with `R` | As by week |
| Edit the entry on your list | Yes for titles from your lists, also with `E` | Yes for an anime you don't have, also with `E` | As by week |
| Add to Planning | On hover, for titles from AniList or Simkl. No in the menu: Edit entry does it | Open | Open |
| Open in AniList, MyAnimeList or Simkl | Open: the title's page has it | Open | Open |

### The page of a title you don't have

With Seerr the main button is only about getting the title, without it only about your list.

| Action | Main button | Buttons beside it | The sliders menu |
|---|---|---|---|
| Request, Request more, Requested: the window on Seerr | Yes, with Seerr, also with `R` | No: it is the main button | No: it is the main button |
| Open in library | Yes, once all of it is there | No: the main button or the menu has it | Yes, for a series that is partly there |
| Add to Planning | Yes, without Seerr | Yes, until it is on a list | No: it has a button |
| Edit the entry on your list | Yes, without Seerr, once it is on a list | Yes, the pills under the title and `E` | No: the pills are there |
| Rate | No: it isn't about your scores | Yes | No: it has a button |
| Trailer | No: it isn't what most come for | Yes, if there is one | No: it has a button |
| Open in AniList, MyAnimeList, Simkl or Seerr | No | No: rarely used | Yes, those connected that have it |

A click on one of a series' seasons opens the same window with only that one ticked.

### Episodes on a series' page

Right-click, or press the Menu key or `Shift`+`F10` (`ui/download-menu.slint`). The rows are
in this order, downloaded or not.

| Action | Right-click | Select |
|---|---|---|
| Play or Resume | Yes; offline only what is downloaded | No: one at a time |
| Play from start | Yes, once it was started | No: one at a time |
| Mark watched or unwatched | Yes, also with the check on the card and `W` | Yes |
| Mark watched up to here | Yes, also with `Shift`+`W` | No: Select has all of them |
| Mark the season | No: the page's Mark watched does it. Select all also marks a finished one unwatched | Yes, with Select all |
| Episode details | Yes, unless a click opens them (a setting) | No: one at a time |
| Select | No: the button above the episodes starts it, or `Ctrl` and a click | |
| Download | Yes, also with the mark in the corner and `D` | Yes, those that aren't yet |
| Pause, Resume, Try again, Download again | Yes, once it is downloaded or on its way. The mark in the corner and `D` open the menu then | Yes, Pause and Resume |
| Delete download | Yes, once there is one | Yes |
| Delete from server | Yes, if Jellyfin lets this account | No: it can't be undone |

### The sliders menu of a title's page

What is set once, if ever. The buttons on the page do the rest.

| Action | Movie | Series |
|---|---|---|
| What to skip | No: a movie goes by Settings | Yes |
| Fix match | Yes, also with `M`, while a service is connected | Yes, also with `M`, while a service is connected |
| Manage on Seerr | Yes, while Seerr is connected | Yes, while Seerr is connected |
| Songs | Yes, for anime | Yes, for anime: those of the season that is picked |
| Open in AniList, MyAnimeList, Simkl or Seerr | Yes, those connected that have it | Yes, those connected that have it |
| Delete from server | Yes, if Jellyfin lets this account | Yes, all of it or a season, if Jellyfin lets this account |

A cover's menu has no Fix match: it is needed rarely, and the page is a click away.
Nor has it Open in, in both apps and also on Lists: the title's page and the list
editor have it. An episode has no page of its own on the services. Songs isn't in it
either: a cover may not say that it is anime. An episode's are in the player's menu.

Songs has a row per song, and in the player a ♪ for the one that plays. A press does what
"Picking a song" in Settings says (Spotify, YouTube or Copy the name), in both apps. The
other two are in the row's "…"; for the ♪ only on the iPhone, by holding it.

Delete from server is in no cover's menu, has no key or swipe and doesn't take
several titles at once, in both apps: it can't be undone, so it is only where the
title is open. An episode's is in the menu of the series' page.

### Downloads

| Action | Right-click | Select |
|---|---|---|
| Play or Resume | Yes | No: one at a time |
| Play from start | Yes | No: one at a time |
| Open details, or Show all episodes | Yes | No: one at a time |
| Mark watched or unwatched | Yes; of a series the downloaded episodes | No: it is for the files |
| Add to or remove from favourites | Yes, with the server | No: it is for the files |
| Pause, Resume | Yes | Yes |
| Turn off auto-download | Yes for a series. The rest is on its page | No: it is set for each series |
| Download again, newer files | Yes | No: rarely used |
| Delete watched episodes | Yes for a series | No: a series' menu does it |
| Delete | Yes, last: "Delete downloads" for a series | Yes |

### Requests

Decline, Approve, Try again and Delete are buttons on the row, so it has no
menu. `Delete` or `Backspace` asks to delete the one with the ring.

## Questions while you watch

| Question | Desktop | iPhone |
|---|---|---|
| Request the series' next season? | "Request" and "No thanks" on the Up next card, then on the card at the bottom right | "Request Season 3" on the message in the player, which goes away by itself, then "Request" and "No Thanks" on the card over the tab bar |

Without a card over the end (no next episode, autoplay off, a Watch Together
group) only the last card asks.

## Undo

| What was done | Desktop | iPhone |
|---|---|---|
| Marked a movie or an episode watched | Yes from a cover; on its page only if it had been started, as the button puts back the rest | Yes, wherever it was marked |
| Marked one unwatched | No: marking it watched again puts it back | No: marking it watched again puts it back |
| Marked a series, a season, several picked or up to an episode | Yes; a season only on its series' page | Yes |
| Marked something while the server is away | Yes | Yes |
| Removed from Continue Watching | Yes | Yes |
| Changed a favourite | Yes | No: the same button puts it back |
| Deleted downloads | Yes | Yes |
| Sent a request | Yes, until it goes out | Yes, until it goes out |
| Signed in again to a tracker, so what was watched meanwhile is sent | Yes, until it goes out | Yes, until it goes out |
| Kuragari requested the next season by itself | Yes, until it goes out | Yes, until it goes out |

## Between the apps

**Auto-download** in the menu of a series' downloads can be set to anything on the
iPhone, and only turned off in the desktop app, whose series page has the whole choice.
