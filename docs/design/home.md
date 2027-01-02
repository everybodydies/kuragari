# Home

Code: `ui/home.slint`, `ui/banner-art.slint`, `src/library/home.rs`, `src/home_rows.rs`, `src/discover.rs`, `ios/Kuragari/Browse/HomeView.swift`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

A resume banner about 38 % of the window tall (300 to 560 px) that
rotates through up to five Continue Watching items (Rust's `heroes`
list), without any through Next Up, and without that through the newest films
and shows you haven't watched, whose button says "Play". Bottom left: the title, then the episode or time-left line
("S2 · E5 · Low Water · 24 min left") with a short progress bar, then a
primary "Resume" (or, with no progress, "Play next" for a Next Up episode and "Play" otherwise) and a secondary "Open details".
The pager bars sit on the right (14x4 px bars in 22x24 px targets; the
showing one is 36 px and fills as its 8 s run out, and hovering one names
its title). Each bar is a Tab stop; Enter or Space shows its slide. Resume
and Details have their key in their tooltip (`P`, `Enter`) and
their screen-reader label names the title ("Resume Meridian").
Clicking the artwork opens the item.
In a banner wider than 1920 px the picture isn't stretched across: it stands at
the right, 1920 px wide or 3.5 times the banner's height if that is more, so it
stays sharp and half of it or more shows. The rest is filled by its own colours, much blurred
and dimmer towards the left, and the picture melts into them over its left 65 %
(`ui/banner-art.slint`, `wash` in `src/images.rs`). Of what doesn't fit in the height,
only a fifth is cut off at the top, because heads are up there. Under the banner, the "Continue Watching"
row as three big 2:1 stills across the page, then Next Up as four, then
poster rows. A wide screen fits more stills instead of growing them:
at most 640 px wide in the first row and 500 px in the others
(`Theme.still-width`), so they stay in scale with the posters.
Clicking a still opens the item; its resume button, or the
centre play glyph on hover, resumes it. Continue Watching lines read
"S2 · E5 · 24 min left" for episodes in progress. There is no Refresh
button on the banner: Home reloads when you come back to it, and F5 or
Ctrl+R reloads it by hand (the empty and error states keep a button).

With a tracking service connected, "Airing this week" comes after Next Up: a
plain poster row of the library's shows that you watch or plan to on any of them
and that air in the next seven days, soonest first. A show on several is there
once. The card line gives the episode and when: "Ep 8 · In 40 min",
"Ep 3 · Today 23:30", "S2 · E11 · Tomorrow 17:00" (Simkl's shows have seasons),
"Ep 5 · Wed 18:30", and without a known hour "Ep 5 · Wed". Clicking opens the
show. When that episode ends the season, the poster says "Finale" with a
small flag, bottom left (`Card.finale`), in the pill the Calendar gives its
times.

"Favourites" follows: a poster row of the films, shows and collections in
Jellyfin's favourites, by name, at most 50 (the library filter has them
all). It isn't there while there are none, and it has no placeholder.

That is the usual order; Settings > Home and Discover > Rows on Home turns rows off
and reorders them, Seerr's among the library's too (`src/home_rows.rs`).
The first row of stills, wherever it is, gets the three big cards, and the
placeholders follow the first two rows. With every row off or empty, Home
says "Nothing on Home" with a primary "Choose rows on Home".

With Seerr connected, three poster rows follow the library's, after a hairline (only while
they close the page) and one `caption` line in `text-secondary` ("From Seerr. Request
anything that isn't on your server yet."): Trending, Popular (movies and shows taking
turns) and Coming Soon (soonest first, "Tomorrow · Series" or "24 Dec · Movie"). Their
posters are not dimmed, since most of them are missing: each carries the same quiet
Request button as collection films. It opens the request sheet: a show's seasons and
quality, or a movie's quality (see [The request sheet](requests.md#the-request-sheet)).
With the arrow keys, the focused one reads "Request · R": R requests, and Enter opens the
title's page ([Page of a title you don't
have](requests.md#page-of-a-title-you-dont-have)), as a click on the cover does, so
looking around never sends a request. Requested titles carry the accent "Requested" pill.
Titles this server has (checked against Jellyfin, not just Seerr's word) carry a "In
library" pill and open as usual. The rows hide while Home shows its empty or error state,
and stay away quietly if Seerr can't be reached.

Screen readers: cards, buttons, chips, rail items, pager bars and row
arrows are buttons with labels, for example "Meridian, S2 · E5 · 24 min
left, 62% watched".

Keyboard: the first arrow key shows an accent focus ring (2 px, 4 px
outside the artwork or button). In a library it starts on the first whole
row in view, or where it was if that is still in view. Arrows move it over the banner's two
buttons and the cards, rows scroll to keep it in view, Enter opens (or
resumes, on Resume), Space or P plays, Esc hides the ring. On the banner,
Left past Resume and Right past Details change the slide. The first time
the ring shows, the key hint pill (`KeyHint`) names the keys for 6 s, as on
every other screen, or what Tab does if Tab came first; R is named only
when Seerr's rows are there. Tab also reaches every card (Enter or Space opens it, as a
click does, R requests a Seerr card); the two never show at once: Tab
hides the arrow ring, and an arrow key takes focus back from the Tab stop,
showing the ring on the card Tab had reached.

If Home can't load and there is nothing from before to show, it says
"Couldn't load Home" with the reason (for example "Living Room can't be
reached. Check that the server is running and this computer is online.")
and a primary "Try again", instead of the empty-library message. If a
reload fails while rows are on screen, they stay, and nothing says so but
[the one notice](messages.md#the-one-notice-that-something-is-away) if the server is away. If a row couldn't be read,
that row keeps what it had. A row that has nothing left folds away over
240 ms. The rows of a library have "See all ›", which opens the library.

Next Up leaves out shows already in Continue Watching (the next episode is
a click away from the one in progress). Empty Home says what fills it
("Add media to a library on Living Room, or start watching something, and
it shows up here.") with Refresh and a ghost "Open <first library>".
"Couldn't load Home" draws its icon in `danger`. Offline with nothing
downloaded says so ("Living Room can't be reached, and nothing is
downloaded to watch offline."), with Try again primary and a ghost
"Open downloads", as in a library.

Offline with downloads, Home is built from them, after the wait in
[messages.md](messages.md#errors-and-offline): Continue Watching (started and next
episodes), Downloaded shows and Downloaded movies. A card in Continue Watching
does what Settings say, as with the server; its page is then
[made from the download](downloads.md#a-title-opened-from-its-downloads). Of the
others, a movie plays and a show opens its page on Downloaded.

### Animations

| What | How |
|---|---|
| Home load | The placeholders are laid out like the page. The page fades in over them (400 ms) while they fade out (180 ms); each row rises 12 px into place, 40 ms behind the one above (at most 160 ms), and the banner's text arrives 400 ms later. Rows that turn up later (Airing this week, Seerr) arrive the same way, but first open their room (height from 0 over 240 ms, out quint) so the rows below ease down, and fade in 80 ms after; a reload updates the rows in place: a card that goes (or moves) fades out first (140 ms), then the cards that stay slide to their new places (240 ms, out quint) while new and moved ones fade in where they land (240 ms, 80 ms in), and a card's progress eases to its new spot over 400 ms. The banner goes back to its first slide with its usual cross-fade over the slide that was showing, whose text fades as the new text slides in. The skeleton sits under the page, so the page fades in over it. A reload with rows on screen shows a quiet "Refreshing" pill at the top right after 300 ms. As the app starts, Home arrives as it was last time and refreshes like that |
| Home banner | Changes every 8 s (held while hovered, while its buttons or pager bars have keyboard focus, arrow or Tab, while scrolled out of view, and always with Reduce motion on). The incoming backdrop fades in on top of the outgoing one over 900 ms, so the picture never dips, with a slow push-in; the outgoing keeps its scale until covered. The text slides in 10 px from the right 400 ms later; the outgoing text only fades. The showing pager bar is twice as long and fills over its 8 s, stopping while held; any pick restarts it. Hovering a bar names its title in a tooltip. The first slide gets its push-in too |

## iPhone

- **Home** opens with the titles in progress, as in Apple's TV app: one screen
  wide each, under the status bar and the large title, with the title's own logo
  in the middle, a white Play, a round button to its page and the page dots.
  After the last comes the first again; with VoiceOver or Switch
  Control on, it ends there. The account is the round button at the top right,
  beside Requests and Watch Together. The rows follow, in the order set in
  Settings > Home and Discover, where each
  has a switch and is held and dragged to its place; the first of Seerr's says
  where they come from. "Airing this week" comes in after the page, and its
  cards count down while Home is open; "Finale" is under the poster of a season's
  last episode. With nothing left it says "Nothing on Home" and offers
  "Choose Rows". A wide card opens its title; the white triangle
  in the middle of it plays, without a circle or a ground: a tight and a wide
  shadow set it apart from the picture.
- **Home's banner**: a swipe goes one title on, and the picture moves at two
  thirds of the finger's speed, as if it were further away. Logo, line
  and buttons slide in with their page and don't fade. All its pictures
  are loaded before they are swiped to. After 8 s it goes on by itself, slower
  than a swipe (`Theme.turn`). A finger on it holds it, and so does anything
  over it, and the page while it is scrolled, pulled or loads again, or the
  banner would go two ways at once; each new title gets its full 8 s. It stays put with Reduce Motion,
  VoiceOver and Switch Control.
