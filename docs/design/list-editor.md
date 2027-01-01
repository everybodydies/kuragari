# Rating, list editor and Fix match

Code: `ui/entry-sheet.slint`, `ui/rate-sheet.slint`, `ui/rate-offer.slint`, `ui/match-sheet.slint`, `ios/Kuragari/Lists/EntrySheet.swift`, `ios/Kuragari/Tracking/`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

### Rating

When a tracking service knows the title, a secondary "Rate" button (outline
star) joins the actions; once rated it reads "Rated 8/10" with a filled
star. It opens
the Rate sheet: a centred `surface-raised` panel (500 px) with ten equal
44 px score steps. Steps up to the score (or the pointer) tint
`accent-soft` with accent numbers; the score itself is solid `brand`.
Under them "8/10" and its word in accent ("Very good"; 1 Appalling to 10
Masterpiece). Then one ticked row per tracker: the service, its scope
("Whole series" on Simkl, "Season 2 · <AniList title>" on AniList and
MyAnimeList, which score each season) and the score there now ("7/10" on Simkl, "73/100" on
AniList whatever the sheet's scale, "Not rated", or "73/100 · waiting to sync"
while it's queued). "Remove rating" sits bottom
left when something is rated; it asks first in place of the buttons
("Remove the rating from Simkl and AniList?", Keep it / Remove rating).
Cancel and "Save 8/10" bottom right; with no service ticked a line says
"Tick at least one service to save", and a save that can't go out says
why in red there, keeping the sheet open. Keys: 1 to 9, 0 for 10, arrows
step, Enter saves, Esc closes; Tab moves over the service rows (Space
ticks) and the buttons. It moves like the other sheets, and a picked
score pulses once (1.08 to 1, 240 ms).

### List editor

The list editor (`ui/entry-sheet.slint`) is everything a service
keeps about one title, on the same kind of panel (620 px). Its title is the service's own,
up to two lines, because the end says which season it is; "Your AniList ·
TV · 12 episodes" under it, and an external arrow at the top right that
opens the title there. Then the six statuses as chips, the Rate
sheet's score steps (with a clear button), Episodes watched and Times
rewatched as − field + ("of 12"), Started and Finished as dates, and
Notes. A date is typed (2026-10-03, or only 2026-10 or 2026) or picked from
the calendar its button, or Down, opens: a 268 px menu panel with one
month, weeks from Monday, the picked day solid `brand` and today in accent;
single chevrons turn the month and double ones the year, Clear and Today
sit under it. Arrows move by day and week, Page Up and Page Down by month,
Enter picks, Esc closes only the calendar. In a panel under 480 px the fields stack; the form scrolls between a
fixed title and fixed buttons when the window is short. Picking Completed
fills in the last episode and today, Watching a first day, Rewatching goes
back to episode 0; picking another status takes that back, unless you
changed it. "Remove from list" sits bottom left and asks first, saying what
goes with it. Save is off until something changed; on a title that is on no
list it reads "Add to list" with Planning picked. It opens at once and
reads the entry fresh ("Reading your list…"); a failed read shows only that
with Try again, a failed save says why in red and keeps what was typed. While
the service is down it opens with what Kuragari last knew instead: a clock in
`warning` and a grey line above the statuses say so and that the change goes
there later, and the fields it can't know (dates, rewatches, notes) are left
out. A change that still waits is in the fields when the editor opens again,
with the same line; putting everything back and saving takes it back. A
click beside the panel closes it only when nothing would be lost. Keys: as
the Rate sheet; Enter in Notes is a line break.
Esc with unsaved changes says so first; Esc again drops them.

For Simkl the same sheet leaves out what Simkl doesn't keep. It has Simkl's
five lists by Simkl's names, whole scores only, and no rewatches or start
date. Finished shows only while Completed is picked and takes a whole day;
Episodes watched is missing for films. Notes hold 140 characters: "12 left"
beside the label from 39 on, "3 too many" in red after that. Taking a title
off a list also deletes its watch history there, and the question says so.

An anime on several services has one sheet, while "Change them together" is on
in Settings > Tracking > Anime. The form is AniList's, or MyAnimeList's without
it ("Your AniList, MyAnimeList and Simkl · TV · 12 episodes"), with "Not on Simkl" beside
Times rewatched and Started. The others
are a grey line each above the buttons, so they are seen without scrolling:
"Asking Simkl…" with a spinner while it is read (Save waits for it), nothing
when both agree, "Simkl has it as Dropped · 4 of 12 · scored 6." when they
don't, and "When you save, Simkl changes from … to …" as the form changes. Under
them one accent link makes all that differ the same or takes that back; nobody is
asked to pick a side. Removing asks once for all lists.

One button opens it, the same on every page: the service's tracker pill, on
the anime page and a library title. It carries a small
pencil, takes clicks 3 px above and below itself, fills `fill-3` on hover
and `fill-4` pressed, and its tooltip is "Edit AniList entry" with `E` (with several services on a page, E is AniList's, or MyAnimeList's without it). On no list it reads "Not on your list" and opens the same
editor. The action rows never repeat it: Add to Planning stays there
because it saves at once. A card's menu and E open the editor too. Opened
with a key, it gives focus back to the pill. When all services say the same,
one pill with all their icons stands for them, with AniList's score; when they
differ there is one for each, which open the same sheet. After the state it shows the
score you gave the title there, as on covers: a filled star and "85" (AniList)
or "8.5" (Simkl) in `accent`, and nothing when you gave none.

Settings > Tracking can switch the sheet to 1 to 100 (still one
score for both: AniList keeps it exactly, Simkl gets it rounded to 1 to
10). The steps then read 10 to 100 and set whole tens; the step a score
falls in fills part way (83 fills three tenths of the "90" step), and
− / + buttons beside "83/100" (and the arrow keys) move it by one. Typing
two digits sets it. Each tracker row keeps its own terms: Simkl "8/10",
AniList "83/100".

### Fix match

Fix match is the last row of the sliders' menu on a movie's or show's page (or
M), there whenever a tracker is connected. It opens
the Fix match sheet: a centred `surface-raised` panel (540 px) with the
services as chips at the top right when both are signed in. First what the
title goes by now, on a `fill-1` block: its name, then "Matched
automatically" or "Matched by you" (with "Match automatically" to undo
it), "Not tracked on Simkl" or "No match on AniList". Then a search field,
already filled in and searched, and rows of 64 px (poster, title, "TV ·
2023 · 28 episodes"); the picked row is `accent-soft` with an accent check.
The list keeps one height, so the panel holds still while results change;
picking an entry for one season opens "Season 2, episode 1 is episode [1]
of this entry" under it. A line says what the choice covers. "Don't
track" sits bottom left, Cancel and "Use this title" bottom right. Keys:
typing searches after 600 ms, Up / Down pick, Enter saves, Esc closes. A
title that is turned off keeps its tracker pill, reading "Not tracked".

### Asking for a rating

Finishing a movie or a season that a connected tracker has no score for
brings up an offer card (`ui/rate-offer.slint`) on the page the player
closes onto: bottom right, 400 px, `surface-raised`, with the poster
(56 px), "Rate Meridian", "You finished season 2", the ten steps at 36 px
and an X ("Not now"). It is not a sheet: the page stays usable. The score
under the pointer replaces the second line ("8/10 · Very good"). A score
opens the Rate sheet with it picked and only the unrated services ticked,
so nothing is sent without Save. R opens the sheet too where the page has
no R of its own; the steps are one Tab stop (1 to 9, 0 for 10, Enter). The
card stays until it is answered, closed, or something else plays. Below
1440 px wide it sits 104 px up, clear of the toast. It never shows over
the player: with autoplay it waits until you leave. A season counts when
all its episodes on the server are watched and no more are due (a later
season is there, or AniList's episode count is reached; other running shows
whose newest episode is under 10 days old, or undated, aren't asked about).
A tracker that can't be reached isn't asked about, as it may have a score. Settings > Tracking > "Ask for a rating
when you finish" turns it off.

### Animations

| What | How |
|---|---|
| Rating offer | 400 ms after the page it lands on: fades in (400 ms) and rises 12 px (400 ms, out quint); leaves in 140 ms (ease-in). Reduce motion: the fade only |

## iPhone

- **The tracking services on a title**: a bookmark among the capsules under Play, filled
  and in the accent when the title is on a list. With one service a tap opens the
  list editor, with several a menu of them, each behind its service's icon with
  where the title stands there ("Watching", and under it "14 of 36 · ★ 8"), and then
  the editor. For a title Simkl doesn't know, or one set to "Don't track", it opens Fix Match, which is
  otherwise in the "…". It keeps its place while it loads. A title the library
  lacks has the same bookmark and the same star. For a service that doesn't answer the
  bookmark's menu says "Edit List Entry". Rate is one of the capsules and
  opens a sheet with a slider of ten steps; nothing is sent before Save.
- **List editor**: a form as in Calendar and Reminders, with what the desktop's has:
  the list as a menu, the episodes, a slider for the score
  (on AniList with minus and plus for the points between), the dates and the
  notes. A number is typed or counted with the
  system's stepper. A date's row opens a calendar under it, one at a time,
  with Clear and Today. Saving is the tick at the top right; an error comes as an
  alert, as the form may be scrolled anywhere. Remove from List comes last and asks
  first; so does Cancel once something was changed, and the sheet can't be
  swiped away then. Cancel and Remove Rating ask in a part of the app's own that looks
  like iOS's question (`asks` in `SheetBar.swift`): after that a sheet closes more than a
  second later. It opens from the bookmark on a title's page and from the menu of
  every card on Lists, always as "Edit List Entry" with a pencil.
