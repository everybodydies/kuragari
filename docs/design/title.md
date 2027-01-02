# Page of a title, and of a person

Code: `ui/details.slint`, `ui/details-actions.slint`, `ui/details-facts.slint`, `ui/details-pills.slint`, `ui/person.slint`, `ui/server-delete-sheet.slint`, `ios/Kuragari/Browse/DetailsView.swift`, `ios/Kuragari/Browse/PersonView.swift`, `ios/Kuragari/Shared/TitlePage.swift`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

### The head

A banner up to 480 px tall, fading left and down into `bg`; no artwork sits
behind the sections. Past 1920 px wide it looks as on
[Home](home.md#desktop), but uncut at the top. The
230 px poster overlaps the banner's lower edge; next to it the title, meta
line, actions and the description. Series get season chips and a grid of
episode cards. The chips stand beside the "Episodes" heading on every show,
with downloads or without; under 900 px they take the row below it, also on
every show. A show's only season is its name in `text-secondary`, not a chip, since
there is nothing to pick.

An episode's page has its own still, 16:9, where a title has its poster.
The show's name over it leads to the show, with the previous and next
episode beside it ([ and ]).

Under the meta line: file-quality badges (22 px tall, 4 px corners, a
faint outline: "4K", "Dolby Vision", "Atmos", "7.1"), then the AniList /
Simkl pills (borderless `fill-2` over an opaque `surface-raised` base at
0.9, so they read on any artwork; the service's icon in secondary, its name
in the tooltip, state in 600; completed turns `accent-soft` with a check; at the end a pencil,
as it opens the list editor). The backdrop's left
shade stays at ≥0.72 `bg` out to the end of the info column's text
(poster + up to 760 px), then falls off. When the info column
is under 760 px the pills drop
to their own row, and under 640 px to a line each. "Ends at 23:07" sits in
the badge row before a movie starts and joins the time-left line after.

AniList stands before Simkl wherever both are shown. The meta line above has
their averages the same way, after the server's star: icon and number in the
grey of the text ("84", "8.2"), with the genres last, which are cut first when
it gets narrow. After the averages stands what the title was made from, in the
same grey: an icon for the kind of work and its own score, or without one the
icon alone. The icons are comic panels for manga and comics, a quill for light
and web novels, an open book for books, a gamepad for games and visual novels,
and layers for anything else. The tooltip says the rest: "Based on the manga
Frieren", with the score written out below. If the work is known, icon and
score turn white on hover, and a click or Enter opens its page on AniList, or on
MyAnimeList if only that is connected; the tooltip names it. Under 540 px of
info column it is left to the Details panel. Every title has the line "Based on"
there, also an original story, with the kind of work and its name.

An airing anime (AniList) adds one more pill of the same kind: a clock,
"Episode 8 of 12 airs" in 500 secondary, the countdown ("in 3 days", "tomorrow",
"in 5 h") in 600, then "· Sat 18:30 · Ends around 30 Jan" in 500 secondary. Within a
day the countdown and clock turn `accent`. It sits with the tracker pills when the
row has room, otherwise on its own line right under them. In a narrow window the end goes on a second
line in the same pill. What AniList doesn't know is
left out, so a date is never a guess:

| What is known | The line |
|---|---|
| The last episode is on the schedule, which a break can still move | "Episode 8 of 12 airs in 3 days · Sat 18:30 · Ends around 30 Jan" |
| The season's end date is that day too | "… · Ends 30 Jan" |
| How many there are, but not when the last one airs | "Episode 8 of 12 airs in 3 days · Sat 18:30" |
| The next one is the last | "Episode 12 of 12 airs in 3 days · Sat 18:30 · Finale" |
| The last ones air on the same day | "Episodes 11 and 12 of 12 air in 3 days · Sat 18:30 · Finale" |
| Not how many | "Episode 8 airs in 3 days · Sat 18:30" |

The end of another running show is a line in Details, under "Next episode": "Season
ends", "S4 · E12 · Tue 12 Jan". It needs Simkl. A page of a title that the library lacks
doesn't have that line.

### Sections under the head

Below the head (after Episodes on a series), each hidden while empty:
- **Cast & crew:** "Directed by · Written by" line, then 96 px round headshots (initials
  without one) with name and role, scrolling sideways with the poster rows' paging arrows.
  A face opens that [page](#person): it zooms and presses like a poster and is a Tab stop
  with a round ring. Offline, or without a person on the server, it's only a face.
- **People you follow** (AniList): who has the title on a list, in the
  cast's row of faces: name, then "Watching" over "5 of 12". The score they
  gave is the posters' score bubble, centred on the photo's lower edge; no
  bubble without one. Beside the heading, in caption secondary, what it is
  about: "Season 2 on AniList". Whoever only plans to watch it comes last. A
  face opens the profile in the browser. It loads after the page, so it sits
  under the cast rather than push it down, and stays away while empty.
- **Extras:** deleted scenes, interviews, creditless openings and the like as
  wide cards (the still, its name, then "Interview · 12 min · Season 1"). They
  have no page, so a click anywhere on one plays it. A show's own come first,
  then each season's.
- **Collection** (movies): the collection name and "2 of 4 in your library", then its
  films in release order. The open film has a 2 px light ring (not the accent: that is
  keyboard focus) and "This movie". Films the library lacks are dimmed to 42 % with a
  quiet Request button (only the button requests; the cover opens [the film's
  page](requests.md#page-of-a-title-you-dont-have)), or an accent "Requested" pill.
- **More like this:** a standard poster row. Both rows' posters have the
  card actions menu.
- **Details:** label over value in 3 / 2 / 1 columns, each cell under a
  hairline.

### Buttons

Actions wrap group by group as the column narrows, never cutting a label: Play / Resume
("Resume from 55:20"), Version (several files), From start (a started movie) or Rewatch (a
finished title, see [episodes.md](episodes.md#rewatch)), Rate, then the tools: Download
("Downloading 38%" while it runs, "Download again" with the Try again arrow when the
server has a newer file, which its tooltip says; a series has [its
own](downloads.md#a-shows-download-button)), Mark watched (a check in a circle), Trailer
(the film), the heart, and what is set once (the sliders). When they all fit on one row
they are named secondary buttons; otherwise they become 50 px outlined icon buttons whose
tooltips name them and their key. Download has a 2 px progress line along its bottom while
it runs, named or not (`DownloadBar`, also under the mark on an episode's picture). A
series' Download keeps its name (in the narrowest windows it is an icon too). Mark watched
works at once; on a started movie the message has Undo, which puts the place back.
Keys on the page: P or Space plays, R rates, M opens Fix match, V opens the versions, W
marks watched, F adds to or takes out of favourites, D downloads, [ and ] step seasons, N
goes to the episode the page was opened at, or the next one to watch (its card takes focus
and scrolls into view). Closing the Rate sheet gives focus back to Rate; a saved rating
pops the star in and a toast says it's on its way to the trackers. Episode cards, the
cast's faces and arrows, "More" and the collection and similar cards are Tab stops; on an
episode W and D work on it, and Shift+W marks it and all before it watched.

Trailer is only there when the title has one. A file on the server plays in
Kuragari; a link opens the browser, which its tooltip says. Each is dimmed without what it needs. It
loses its name before the other tools do.

The heart (films and shows) is always the 50 px icon, also among named
buttons: an outline, or filled in the accent with the active fill once the
title is in Jellyfin's favourites, popping in from 60 % (240 ms) like a
rating's star. It changes at once, without a toast, and goes back with an
error toast if the server says no. Offline it is dimmed. Episodes and
seasons have none.

### The sliders menu

What is set once is behind the 50 px sliders icon at the end, also
among named buttons: "More for this series" or "More for this movie". For a series,
its menu starts with "What to skip in this series." and a row each for intros,
recaps, credits and previews with the choice on the right; a row opens "As in
Settings" (with what that is), "Never skip", "Show a skip button" and "Skip
automatically", and a pick goes back to the list. Any choice of its own lights
the icon in the accent and adds "Use Settings for all". Parts set in the player
follow under "Set by you while watching", one row each with "Remove" (and Undo).
Last, under a line, are Fix match and Manage on Seerr, with "1 waiting" on the
right while a request there waits for this account's answer, [Songs](songs.md) for anime, and Open
in. That leads to the title's web pages on AniList, MyAnimeList, Simkl and Seerr, each
with its logo, as far as they are connected and have it. A
single one is named instead: "Open in Simkl". Delete from server
stands by itself at the end, in `danger`, for an account that Jellyfin lets
delete the title. A movie has only what is under the line, and without that
no sliders. Every row has its icon: a note, a clock going back, rolling lines
and an eye for the four parts, the sliders for "Use Settings for all", a part
between two ends for what was set in the player, a magnifier for Fix match, a
list for Manage on Seerr, a note for Songs, an arrow out of a box for Open in and a bin for Delete.

### Version

**Version** shows only when the server has more than one file for the title:
"Version · 2160p", with the layers icon. Its menu is the choice menu at 420 px, largest
picture first: the version's name, and on the right what tells it apart ("4K ·
HDR10 · 62.0 GB", the resolution left out when the name is just that, "Downloaded"
last). When a name is too long for that, the details go under the names. The button changes at once; badges, file facts and the resume point
follow. On a series it is about the episode Play starts, which its tooltip names, and the
pick holds for the show's other episodes. The button cuts a name at 24
characters; the menu has more room.

### Opening

For its first half second the page takes no clicks: the second click of a double-click
on a card would press what comes in under the pointer, such as Play. The wheel and the
keys work at once, and so do the arrows from one episode to the next.

### Loading

A page that can't load says why in its place ("Couldn't load this
title", the reason naming the server) with Try again; a season
that can't load says so in place of its episodes, with Try again.
While a series loads, its season chips and a row of episodes show as
placeholders.

While Jellyfin is away, a page that was open since the app was started opens as it
was. One that was never opened shows what lists told of the title, and one line in
`text-secondary` under the buttons: "The rest shows when Jellyfin is back." A season
that was never opened has the same line in place of its episodes. The rest fills in by
itself. All of that shows as soon as the server is silent for a few seconds, also if the page
was opened before anyone knew. On the iPhone the line comes once the server is known to be
away, as until then it may only be slow. What needs the server is dimmed ([ACTIONS.md](../ACTIONS.md) says what that is),
and "Ends at" is left out for what can't play. If the server is back and doesn't have the title,
the page says so instead of the line. On the iPhone the same, with `WaitsLine`; a tap
on an episode that can't play opens its details. "Couldn't refresh" is there under the
buttons too, as it comes late and would push Play away from a finger.

### Delete from server

Delete from server (`ui/server-delete-sheet.slint`) is the one step that nobody can
take back, so it is slower than the rest on purpose. A centred panel (500 px) asks "Delete Caminandes from
the server?" with "What to delete" for a show (the whole show or a season), how many episodes and how
much, that they go for everyone, and whether Sonarr or Radarr lets go of it too. Cancel
has the keyboard. A whole show's name has to be typed before the red button works;
capitals and punctuation don't matter. That name is in the accent colour in the
question, and a click or tap copies it, for pasting into the field. On the desktop its tooltip says
"Click to copy", and "Copied" for 2 seconds after the click; on the iPhone a small bubble above
the name says "Copied" that long, without a hint before the tap. Then a toast offers Undo for 10 seconds, and
only after that is anything sent. The red button says what goes ("Delete 3 episodes").

### Person

Opened from a face in Cast & crew (`ui/person.slint`). The clicked photo
(144 px round, 96 px under 760 px) and the name show at once; the birth and
death line and a biography clamped like a title's follow. Then two poster
grids with their counts, laid out like the AniList lists:
- **In your library:** every movie and series with them, newest first, also
  shows they only guest in. "2021 · Elena Marsh" names the part once Seerr
  has answered.
- **Not in your library:** what Seerr can request, best known first, 60 at
  most ("The 60 best known"). Their posters are as bright as the others; talk
  shows, news and appearances as themselves are left out. Hidden without
  Seerr and while "Show missing titles in the library" is off.

One arrow-key ring covers both grids: Enter opens, Space or P plays, the Menu key
opens the card menu, R requests (Enter never does: it opens a missing
title's own page). While Seerr looks, a small spinner
says so under the library; if it fails, one line and Try again, and the
library stays. Scrolled past the photo, the name moves into a solid bar
beside Back.

### Animations

| What | How |
|---|---|
| Details arrival | Once the page loads, the banner fades up while settling from 105 % (1.1 s, out quint) and the title, the facts, the actions and the description fade in 40 ms apart as the column rises 8 px (about 600 ms in all); the sections below (cast, collection, similar, facts) follow 240 ms behind, fading in and rising 8 px, and any that load later fade in on their own (240 ms). The placeholders are laid out like the loaded head, and the poster frame stays put while its pulse fades off the artwork (180 ms). Poster and backdrop images fade in over their placeholders when they arrive. When a row of the head comes or goes (Watched, time left) the block eases to its new height (240 ms) so the title glides. A series' episodes start their wave with the section (200 ms in) instead of spending it unseen. It plays every time a title is opened: one the page still holds starts from the top and arrives at once, without placeholders, and so does one opened from Home's banner once it was loaded ahead. A reload in place (after playback) and Back don't replay it |
| Cast face | Hover or Tab zooms the photo to 105 % inside its circle (400 ms in, 240 ms out, out quint) and it presses like a card; a photo that loads late fades in over the initials (240 ms), as every late picture does; its page comes in with the usual page change. Reduce motion: no zoom |
| Details banner | Its left shade reaches further while the pointer is over the header, 500 ms |

## iPhone

- **A title** is laid out as in Infuse: the picture over the full width, fading
  into black, on it the title's logo (its name in large letters if the server
  has none), then in the middle what plays next, the facts and the quality in
  grey, and a white Play. Under it, as wide as it, stands a row of capsules with
  a symbol each, never more than four: watched, download, where it stands on your
  lists, rate. Three lines of the
  description end in "MORE". What is needed now and then is in the "…" at the
  top: Play from Start or Rewatch, Add to Favourites, Trailer, for a show Skip
  Settings and Download Settings, each a sheet, and Fix Match. A collection has
  only the "…". How far a title is stands in Play itself, as in Apple's
  TV app.
  It grows out of the card that was tapped and shows its picture, or for an
  episode's own one the show's, until the server has answered, and so does the page of a title from Seerr, AniList or Simkl. Home does so as the app starts, as it was last time.
  For its first 0.4 s a tap on it does nothing, as on every page a card opens:
  the second of two quick taps would start what comes in under the finger. Scrolling
  and closing it work from the start.
  From Home's banner it opens whole on Wi-Fi, and the
  banner's picture and logo stay: neither changes into another on the way.
  A logo that is still in memory is there from the first frame, wherever the page is
  opened from. Another fades in where nothing stood, without the name first. Only
  when it takes longer than 0.7 s, or there is none, the name shows.
  From Downloads it opens with what was kept, in the layout it has with the
  server: what only the server knows (quality, the buttons under Play) has its
  place until then, and closes up when there is no server. The bar's title fades in once the big one is gone.
- **Cast & crew** comes after the episodes: who directed and wrote it, then a
  row of square photos with round corners (initials without one), name and part in the middle under them. A
  face grows into that person's page: photo, name, birth and place, the
  description, then "In Your Library" and "Not in Your Library" as on the
  desktop. The photo and name stay when the rest can't be loaded.
- **People you follow** on AniList is a row like the cast's, right under it,
  with the score they gave under the name. A tap opens their page.
- **The file and the time**: the quality is a line of grey text under a
  title's facts, with "Ends at 23:07" for a film on the same line, or under it
  where both don't fit; once it is started, that joins the time left. An anime's next episode is a line with
  a clock under the episodes, in the desktop's words, its countdown in accent within a day.
  When the season ends stands under it where both don't fit. The
  page ends with the file's facts as plain grey text, without a card. A line
  that says "and 4 more" opens to name them all.
- **Extras** are a row of wide pictures under More Like This, once that
  is in, so neither moves the other from under a finger. They have the same
  triangle as in Continue Watching. A tap anywhere on one plays it.
- **A film's collection** and **More like this** come before them: the
  open film has the light ring and "This movie", and one the library lacks
  opens its page on Seerr.
- **Averages on a title**: after the server's star, the facts line has AniList's
  average ("84") and Simkl's ("8.2"), each behind the service's icon in the grey
  of the text, never in its own colour. Without a match only the star is there.
  When the line is too long it gets a little smaller, then the averages take a
  second line. The facts wait up to 0.8 s for them, so all of it fades in as one line,
  and nothing slides. Scores that come later take the line's place with a short fade. They dim while they are still about another season. Last comes what
  it was made from: an icon for the kind of work with its score, or alone without
  one. They are the desktop's, as system symbols, with a closed book for the
  quill. A tap opens a small popover, where the desktop has its tooltip: "Based
  on the manga Frieren". If the work is known, it ends with "Open in AniList ↗",
  or "Open in MyAnimeList ↗", in the accent, and a tap anywhere on it opens
  the page in the app. The details say it too.
