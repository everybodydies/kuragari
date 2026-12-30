# Seerr requests

Code: `ui/request-sheet.slint`, `ui/requests.slint`, `ui/next-season-card.slint`, `src/titles.rs`, `ios/Kuragari/Seerr/`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

### The Requests tab in Downloads

A tab after Movies, only with Seerr connected (`ui/requests.slint`,
`src/request_list.rs`); then the tabs also show with nothing downloaded. Its
chip counts every request on Seerr, and the line under the title says where
the list is from instead of this computer's downloads. The page's own buttons, notices about
downloads, Select and the filter menu step aside; "Only mine" takes their
place while other people's requests are listed too.

Rows, newest first: a 56x84 poster, the title (14 / 600), a
secondary line ("2024 · Seasons 1 to 3 · Requested 3 days ago · by Mia"; the
name only when it wasn't you) and the status in `text` with a 14 px glyph
that carries the colour: Waiting for approval (`warning`, clock), Approved
(check in a circle), Downloading · 62% (`accent`, with a 200 px bar), Partly
available · 1 of 3 seasons (`partial`), Available (`success`), Declined, No
longer on the server, and Failed, all in `danger`. A click opens the title:
in the library if it is there, else its page from AniList, Simkl or Seerr.

Only what the account may do is there: Decline and Approve while it waits,
Try again when it failed, and the bin. Below 620 px of room the ones with words go under
the text; a lone bin stays at the end of the row. Approve is a secondary button, since a list of brand buttons would
shout. Decline and the bin ask in the row with `ConfirmButtons`, and the
status line turns into the question, which says what deleting does not do
("The download carries on in Sonarr."). There is no Undo: Seerr can't take a
deleted request back. A row being changed shows a spinner for its buttons.

The list is read when it comes on screen and every 30 s while it is, without
moving the page or the ring; older ones load as the end comes near. Up and Down move a ring, Enter opens, Delete
asks (with the ring on the red button), Esc leaves the question, then the
ring.

### Requesting from a show's page

A series whose seasons Seerr can still request gets a compact ghost
"Request 2 missing seasons" button at the end of the season chips; it
opens the season picker (narrower than 900 px it sits on its own line
under the chips). Chips that run past either edge fade out there under a
32 px paging arrow, and the picked season scrolls into view. On a
series, Simkl's pill says it counts the whole show ("Simkl Whole show ·
Watching · 14 of 36") beside AniList's season ("AniList Season 2 ·
Watching · 7 of 12", named only when the anime lists place that exact
season, otherwise unscoped); with both tracker pills
the airing pill takes its own line.

### The request sheet

The request sheet (`ui/request-sheet.slint`), "Dune on Seerr", with the cover and the year unless it opens from the title's own page, is the one window for
a title there, whether the library has it or not. It has a show's seasons, then
"Video quality": a `ChoiceRow` with "Seerr's default" first ("Usually
HD-1080p.") and then the profiles of the Radarr or Sonarr that gets the
request. It never holds up a request: until the profiles load, or if they
can't, the row is only a line saying so and the default goes out. With only one
to get, the row says which, on the right in grey, on the iPhone too. For a
show Seerr has seen in Sonarr the line says that it keeps its quality
there, since a request can't change it. While a sheet is open, another
title's sheet waits for it to close. A movie's sheet is only the quality, and Enter requests. With
"Ask for the quality of movies" off (Settings > Seerr), or only one profile in Radarr, a
movie is requested at once from a cover; its own page always opens the sheet. "Seasons ticked at
first" beside it picks All, First missing, Newest or None; the first and
the newest pass over seasons that haven't started. The Undo toast names a
picked quality ("Requested Dune in HD-1080p").

Opened from an entry of AniList or Simkl, the sheet is about that season: only
it is ticked, and none when Seerr doesn't list it or it isn't certain. One line
in `text` over the seasons says so ("Season 2 isn't on Seerr yet.", "Cour 2
belongs to Season 1 on Seerr, which is already in your library."). With nothing
left to request, the sheet has only that line, the seasons and Close.

A request takes the place of its seasons in the list, from the first season on. Under
the name it says who asked ("3 episodes · requested by you"), and it has no
check box. Several seasons of one request share a row ("Seasons 2 and 3") where
it has buttons, as Seerr only answers a whole request. The buttons are those of the Requests tab,
for the same accounts: Decline and Approve, Try again, Delete request. On
the desktop they are words, as a bin would read as deleting the season. On the iPhone they
are round icons (a tick, a cross, an arrow in a circle and a bin), so that they stay
beside the words, which take more lines instead. The question after the bin says that it
deletes the request and that the files stay. Approve is
the brand button here: there is rarely more than one. Decline and
Delete request ask in the row. Requests for 4K come last. Without a request that you may answer, the
sheet has none of this. "Manage on Seerr" in the menu of a title in the
library opens it too, for a movie with its requests alone.

In the season list each season you can request is a check row (a Tab stop;
the arrow keys step over the rows that can be ticked, however many are
between them). The others have no check box and say why in colour: "In library" and
"Partly in library" green, "Requested" and "On its way" accent. A failed load keeps the sheet with the reason and
Try again. Request closes the sheet at once with the Undo toast; if Seerr
refuses, the reason arrives as a toast whose Try again sends the same
seasons. A title on Seerr's blocklist has no Try again there. Opening the picker again before a request is in sends it straight
away, and the seasons load when it's done.

### Missing titles in the library

"Show missing titles in the library" (Settings > Seerr)
takes away what Seerr adds to the pages of titles and people: the button for missing seasons, the
films a collection row lacks and "Not in your library" on a person's page. The row then counts only what you have ("2
films"), and goes when that is one film.

### Asking for the next season

When nobody answered that on the Up next card, it is asked once more on the page
the player closes onto, in the rating offer's place and before it
(`ui/next-season-card.slint`): the poster, "Request season 3 of Meridian?", "2
episodes left in season 2", "No thanks" (ghost) and "Request" (primary). Either
answer is for good. Playing something else is no answer: it asks once more with
the next episode, or on the page again after the last one, and then no more.
"Automatic" asks nothing: the
Undo toast of a request comes up instead. The cards in that corner share one
frame (`ui/corner-card.slint`) and show one at a time.

### Page of a title you don't have

What a Seerr cover opens (Home's rows, Search, a person's page, a
collection): the page Lists has for the title, so there is no setting for it.
"Anime" (Settings > Tracking) decides whether AniList or Simkl has anime, everything else
is Simkl's, and the other service fills in for one that lacks the title or
doesn't answer. AniList opens the Anime page, a show at its first season.
Otherwise the same page is filled from Simkl: meta
"2026 · Series · Airing · TV-14 · 24 episodes · ★ 8.4", Simkl's pill (it
opens the list editor), the buttons of the Anime page,
"Related" for anime, "More like this" and Details. The genres are
chips that open Simkl's Browse, or a line in Details when Simkl can't filter by
one of them. With neither service
it holds what Seerr knows: no pill, trailer, Related or More like this.
With Seerr it also has, first of all, a show's "Seasons" as posters with their state
(a click opens the request sheet with only that one ticked), "Where to watch" in the
country the computer is set to, and "Cast & crew". While more of a show can be
requested, a pill with the clock before the services' pills says what was: "Season 3
requested", or "Partly in library". Cards open, play and request as on the Anime page.

- "Request season 3?" stands on the Up next card under a hairline, above the
  trackers' line, when a season that isn't on the server is worth asking for
  (Settings > Seerr > While you watch): "No thanks" (ghost) and "Request"
  (secondary, as "Play now" stays the card's one primary). The countdown runs
  on. It comes up over one episode of a season only.

### Animations

| What | How |
|---|---|
| Next season card | As the rating offer, which waits for it |

## iPhone

- **The next season to request** is a message at the top of the player as the
  next episode is announced, "2 episodes left in Season 2" with "Request Season
  3", for as long as an Undo. The next episode's card stays as it is. Left alone,
  a card over the tab bar asks once more after closing the player, in the
  rating's place and before it, with "No Thanks" and "Request". Playing something
  else is no answer, as on the desktop.
- **Seerr**: its rows are the last ones on Home, and in Search its titles come
  under the library's. A poster with a plus can be requested, also from the menu it has when held; the line under it says
  where any other stands. A tap opens its page (see "A title you don't have" below). The
  list of requests is behind the tray at the top of Home. Approve and Decline
  are buttons there, and Approve a swipe too; deleting is a swipe or a long press, and asks first.
- **A title you don't have** has one page (`MissingTitleView`), whether it opens from Seerr,
  Lists, Discover or the Calendar, laid out like one in the library: picture, title, facts, genres, where it
  streams, the white button in Play's place and as wide, the capsules, the description.
  With Seerr the white button is only about getting the title: "Request", "Request More" with where the
  title stands in small words under that (`StandLine`, in the brand colour once it was requested) and "Requested"
  all open the same sheet, for a film too, with the seasons, the quality and the requests there are.
  How a season or request stands is grey there, but "Failed" is red, as in the list.
  The sheet (`RequestSheet`) is as high as what is in it, or the whole screen for many seasons. Opened from anywhere but the
  title's own page, it is called "Request" and starts with the cover, the whole name and the year, for films and shows.
  "Open in Library" takes its place once all of it is there. For an
  anime only the season whose page it is counts. An account that can't request has a grey one that says so, with why under it.
  Without Seerr the button is only about your list: "Add to Planning", then "Edit List Entry".
  The capsules are always the bookmark, the star and the trailer. The rest is in the "…":
  Open in Library for a show that is partly there, Where to Watch, Browse Genre and Open in.
  Add to Planning isn't there: the bookmark opens the list editor with Planning picked.
  Under it come the seasons as posters, which open the same sheet with that one ticked (an anime's
  are under Related), the next episode, who is in it, the people you follow, what is related, what is like it, and the
  details. The top is only from the service it was opened from, so nothing in it changes as the others answer.
- **Genres** on the page of a title the library lacks are one line that opens a
  menu, as the file and the quality are, not a row of chips. With commas, as on
  the other titles' pages. On two lines they stay centred: the arrows follow the
  last word.
