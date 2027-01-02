# Messages, errors and offline

Code: `crates/core/src/sign.rs`, `ui/shell.slint` (`OfflineSign`), `src/sign.rs`, `src/late.rs`, `ui/toasts.slint`, `src/toasts.rs`, `src/notify.rs`, `ui/startup-error.slint`, `ios/Kuragari/Shared/AwayNotice.swift`, `ios/Kuragari/Shared/Toast.swift`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## The one notice that something is away

Both apps say in one place that something can't be reached, and nowhere else as long as a page
still shows something (`kuragari_core::sign`). It is out of the page's way: no page moves for it.

- It slides out with its text once Jellyfin, Seerr or a tracking service was away for 10 seconds,
  so a short dropout goes unnoticed; after 2 when it was away as the app started. After 6 seconds
  only its sign stays, the amber crossed-out waves, until all are back. Then it fades: nothing says
  "Back online".
- Once for each outage, not on every page. Another service that goes away later slides it out again,
  with both names.
- Nothing shows over a playing video. What went away meanwhile is said on leaving the player, if it
  still is.
- Pressing it tries them all again at once: the sign becomes a turning arrow and the text
  "Trying again…", for 4 seconds or until they answer.
- The title names who: "Jellyfin can't be reached", "Seerr and AniList can't be reached", "This
  computer is offline" without any connection. Under it stands what that means: "Downloads still
  play. What you watch syncs when it's back.", or "What was loaded before still shows." without
  downloads and while Jellyfin is there.
- A page refreshed by hand that gets no answer slides it out at once. If the service is there
  and something else is wrong, a message says what.

A page says something itself only when

- it has nothing to show: then it says why, with Try again;
- titles of several services stand together, and some are missing: one grey line, "AniList's titles are
  missing." or "Titles from Seerr and AniList are missing.", in Search under the results and in the
  Calendar with today. Search adds what went wrong if it isn't that somebody is away, and Try again
  when Kuragari doesn't try again by itself;
- the rest of it waits for the server, or the sort, filter or next part just asked for didn't come.

## Desktop

### System notifications

The title names the show or movie; the body says what happened in one short
line without a full stop: "New episode: S2 · E5 · Low Water", "3 new
episodes", "Your request has arrived: season 2", "Finished downloading 12
episodes". One per title; more than three titles at once share one ("New
episodes of 5 shows", then three names "and 2 more"). Hide spoilers leaves
out the name of an episode that isn't started, and there are never
pictures. A click brings the window forward and opens the title, leaving the
player if something plays. A new version ("Kuragari 0.4.0 is out", "Click to
update") opens its row in Settings; over a video or a sheet, a toast with Update
comes instead. "Download it from GitHub" opens the page in the browser. Where the system shows none, a toast says the same.
Finished downloads say nothing while Kuragari's window is in use, as on the iPhone.

### Errors and offline

A failed load is never shown as an empty result: the Library, each
Search source and sign-in say what went wrong, name the server or
address, and offer Try again. All four services say it in the same words
(`kuragari_core::away`): "Seerr can't be reached. Check that the server is
running and this computer is online.", "AniList can't be reached. Check that
this computer is online." Their cards in Settings say "AniList can't be reached
right now", with the dot in `warning` instead of `success`. Offline, rail items with nothing to show without the server (Watch Together, a library
that wasn't open since the app was started, and the Calendar without AniList, MyAnimeList, Simkl
or Seerr) fade to 40 %. As with a dimmed button, neither a click nor a key opens them, and the
tooltip says "Needs Jellyfin", also with the keyboard focus. The page you are on stays.

The notice's sign has a place in the rail above Watch Together, which opens over 240 ms and
closes the same way. The text slides out to the right of it, over the page; the pointer or the
keyboard focus on the sign brings it back. It never takes the focus itself.

`NoticeStrip` is the amber line for something that holds downloads back ("Download limit reached"
with Change limit): `warning` at 8 % with a 30 % border, one sentence and a button. The
Library's offline state is its empty state with the icon in amber, for a library that
wasn't open since the app was started. What is known already shows instead, with a grey line
where the rest is missing ([title.md](title.md#loading), [library.md](library.md)).

Rail badges (downloads running, the Watch Together group's state) are one
style: an 8 px dot ringed with 2 px of the ground at the icon's top right.
Seerr requests that wait for this account's answer put their number there
instead (`RailCount`): 12 / 700 on a `warning` pill with the same ring, "99+"
at most, and in words in the tooltip. The Requests tab then says "Requests · 3
waiting" instead of how many there are.

Home turns into the downloads only after the server was away for 10 seconds, so a short dropout
changes nothing; as the app starts and after Try again at once.

### Toasts

Bottom centre, glass, stacked (`ui/toasts.slint`). Three kinds: success (green
check), a neutral notice (grey info icon: "You left the group"), error (red
alert, red border). Each has a close button, and one action may sit before it as
a compact ghost button ("Try again"). Text wraps to four lines, at most 560 px
wide. Screen readers read a toast as text, announced politely when it appears.
In the player they stand over the controls, and move up over the Skip button, a
card or the marking panel they would touch, and down again with it as the controls
go. Under the pointer or the keyboard they stay where they are.

What Simkl, AniList and MyAnimeList were told about a title has the title in the
first line. Under it the services' logos stand in place of their names
(`ServiceNotes`, on the iPhone `ToldLines`): 13 px, in `text-secondary` like the
words beside them. Services that say the same share it: both logos, then "Marked
watched". Each logo is there once: where AniList or MyAnimeList counts an episode
differently than the title above, it stands apart with only its number ("Ep 17").
If all of them do, the first says both ("Marked watched · Ep 4"). What differs
stands apart too ("Marked watched", "Completed"), beside each other or, where
that is too wide, below. The logos' tooltips and screen readers say the names.
Errors and the answers to a change made by hand are sentences and keep the names.

- **The stack**: the newest is in front. Up to two more show 8 px of their upper
  edge each behind it, 24 px narrower per step and without their words; further
  ones wait unseen. Undo offers stay in front of everything else, since they are
  there for a moment only.
- **Spreading out**: with the pointer on the stack, or the keyboard (F8), the
  toasts stand above each other, 8 px apart, and all can be read and pressed.
- **Time**: 4 s, with a button 6 s, errors 8 s. It only runs while a toast is in
  front, so none is lost behind another, and not while the stack is held or the
  window is minimized. An Undo offer's runs as long as it is in the stack, also
  behind another one. One with under 1.5 s left when it gets covered was read and
  doesn't come back; an error does.
- **The same thing is one toast** (`About`): the same words again, synced
  episodes and failed downloads, which are counted together ("Synced 5 watched
  items to your trackers"), and the newest word on how something stands
  ("Nothing here starts with X"). It has its whole time again,
  and comes to the front.
- **Closing**: the button, Delete on the keyboard, or throwing it away with the
  mouse, in any direction. Let go slowly within 120 px, it glides back.
- **One press, one toast**: the buttons and Delete of a toast that is new or has
  moved to another place wait 400 ms, so a double click doesn't also close or undo
  the next one. Holding Delete or Ctrl+Z acts once.

Settings > General > "Messages in the app" (on the iPhone Settings > Notifications)
turns off those that only confirm something, in four groups: sync, lists and
ratings, requests, downloads. Errors, anything with a button and anything that
is held up or needs an answer have no group and always show.

Undo toasts (`App::toast_undo`; any `toast_with_action` labelled "Undo"
gets the same) are for changes that are easy to make by accident: a Seerr
request ("Requested Dune": held back until the offer ends, since an
admin's request is approved at once and goes straight to Radarr or Sonarr;
Undo means Seerr never hears of it), deletes in Downloads ("Deleted 6 downloads", 8 s; a whole show that
auto-downloads adds "and turned off auto-download for Meridian", and Undo
turns it on again), Reset all settings,
clearing several filters. The change shows at once; Undo is the ghost
button at the end, and a 2 px hairline along the toast's foot
(`text-secondary` at 70 %, 3:1 on the glass) drains as the offer runs out: 6 s, 8 s for
deletes. The clock stops while the pointer rests on the stack. Ctrl+Z
presses the front Undo while one shows (a text field with focus keeps Ctrl+Z
for its text), and screen readers hear "Control+Z to undo". Downloads'
files are only removed once the offer ends: time up, closed, or Kuragari
quitting; downloading one again first finishes its delete. Deletes, added
downloads and requests stand beside each other, each with its own Undo
(`App::toast_undo_beside`). Of the other changes only the last one can be taken
back: the next one ends the offer before it. If Seerr then refuses
a request, the cards go back and an error toast says why, with Try again.
Quitting while the Undo is offered sends the request first.

After signing in again to a service whose sign-in had expired, one names what was
watched meanwhile and where it goes: "Sending 5 episodes of Frieren and 1 movie to
AniList, watched while you were signed out" (8 s, on the iPhone as long as the other
offers). It is sent when that ends, and no further message says that it arrived.
After Undo: "Nothing was sent to AniList". Quitting first asks again at the next start.

### Start-up error

A 440 px window on `paper` when the app can't start: "Kuragari couldn't
start" in the headline style, the reason in `text-secondary` and Close,
which has the focus. Enter or Esc closes it.

### Animations

| What | How |
|---|---|
| The offline notice | Its place in the rail opens and the panel grows out of the sign over 240 ms (out quint) while the words fade in; going back to the sign, the words fade first. When all are back it fades as it is (140 ms) while its place closes. While it tries, the arrow turns once in 900 ms. With Reduce motion it only fades |
| Toast | Fades in and rises 12 px over 400 ms; leaves in 140 ms (ease-in). The ones behind move to their place over 400 ms (out quint) while their size eases (240 ms) and their words fade (180 ms), also when the stack spreads out or closes. New words in a shown one rise 4 px and brighten from 40 %. Pulled, it follows the pointer and tilts up to 10° towards the side it is on. Then it glides back (400 ms, out quint), or flies on as fast as the pointer was, turning a little and falling, until it is out of the window, without fading. One fast enough to get over the top doesn't fall. With Reduce motion it doesn't tilt, and fades where it is. An Undo toast's hairline drains in 100 ms linear steps (it steps without the glide under Reduce motion, and nothing travels) |

## iPhone

- **The notice** (`AwayNotice`) is a glass panel over the tab bar, 16 pt from the sides, and shrinks to
  a round sign over the search button. In Search it is over the field and the keyboard, and it stays above
  Library's switch and the card of a finished season. Over a page that couldn't load and says why itself,
  only the sign shows. Messages stand above it. A tap tries again
  and brings the text back. It lies over the page, so nothing moves under a finger. With Reduce Motion the
  panel and the sign fade into each other.
- **A part of a page that didn't come** (`StaleStrip`), such as the next titles of a list or the
  sort just picked, is one low strip where it would be: a yellow sign, what is wrong and a smaller line that says
  why, and at the right Try Again as a symbol. At the accessibility text sizes that goes under the text and has its name.
- **Downloads on a title's page or in a season** without the server have one small line instead,
  "Only your downloads show" with Try Again (`OnlyDownloadsLine`), as every one of them has it then.
  On a show's page it is under the episodes, as it can come after them and nothing may move then.
- **A page that couldn't load at all** offers Open Downloads under Try Again while the server
  can't be reached, if something is downloaded (`LoadFailure`).
  A show's page says it once for itself and its episodes, and Try Again is for both.
- **Messages** show over the tab bar, over the keyboard
  while it is open, and in a sheet or the player at the top. In Settings, which has no main
  button at the bottom, they stay at the bottom too, over the search field and the keyboard. They show for 3 seconds,
  errors for 6. One with a button (Undo, Try Again) stays for 6, or 20 with
  VoiceOver or Switch Control on. They stack as on the desktop: up to three,
  those with a button in front, then the newest; the others show their edge
  behind it, 6 % smaller per step. The signs are those of the desktop: a tick in
  the accent for what was done, a grey info sign for what only tells something
  ("Nothing here starts with X"), a red one for what failed. A change that fails
  says so in a message too, never in a window. A tap spreads them out for 6 seconds, another
  closes them. A swipe to either side, also one that starts on the button, sends one away:
  it flies on out of the screen as fast as the finger was, at least 1000 pt a second, and the others
  close up at once. Up or down does nothing. A finger that slips less than 24 pt aside on the button still presses it. One whose time is up fades in place. A button that takes the place of
  another one waits 400 ms, so a double tap on Undo takes back one change. The time of one without
  a button runs only while it is in front and not spread out; that of a button
  always, since its change is carried out then. With VoiceOver or Switch Control
  they are always spread out. With Reduce Motion the closed and the spread stack
  fade into each other, a swiped one fades where it is, and nothing travels. Only the readable ones are glass, as glass is never
  on other glass. With a sheet open they show on the sheet alone.
