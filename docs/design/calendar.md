# Calendar

Code: `ui/calendar.slint`, `src/calendar/`, `ios/Kuragari/Calendar/`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

Reached from the rail (after Search). One schedule of what airs or
arrives: AniList episodes of followed anime, Jellyfin episodes and films
premiering in the library, and Seerr requests on their release dates. A requested
show's next episode is there too, as "Requested" only if its season was requested.

- One endless scroll in both views: later weeks below, earlier ones above.
  It opens at today. Coming back from another page keeps the place, and
  choosing Calendar in the rail (or Ctrl+K) while it is open goes to today.
  Left at today, it is at the new today on a later day. Four more weeks load
  as the view comes within a screen of an end, with placeholders in their place; what is on screen
  never moves for them. Where nothing has a date any more it says so:
  "That's everything with a date so far" and how far AniList, Jellyfin and
  Seerr each go, or "This is where your calendar starts". Weeks that don't
  load say why, with Try again.
- Sticky glass bar: "Calendar" in the title style with the week or month in
  view beside it in secondary ("21 to 27 Dec 2026", "December 2026"); under
  1040 px it takes the title's place. Then the filter tags (on their own line
  under 1180 px), Today / previous / next, a
  Week / Month switch and the sort-and-filter menu (sort each day by air
  time or title; From: AniList, Jellyfin, Seerr; Type; Status: Airing, In
  library, Requested). Today is quiet while today is in view. Notices sit
  inside the bar so they never scroll
  away: a missing connection ("Connect Seerr in Settings > Seerr...")
  with Settings and Not now (it stays away until what's missing
  changes), and a source that failed with Try again and Not now (it stays
  away until all have answered, or another one fails). The arrows, Today, Week, Month and the menu
  have tooltips with their keys. The menu's slot keeps its widest width,
  so a count badge never pushes the arrows.
- Week: one band per day under a hairline, with nothing between the weeks:
  Sunday runs into Monday, and the bar names the week in view. A 96 px date
  column (the first of a month reads "1 Jan"; today in `accent`, its
  hairline too) beside wrapping 2:3 poster cards. Each card is the
  poster card of every other screen (Play on hover for an episode or film
  that is here, watched tick, progress, card actions menu without Mark
  watched on an episode that isn't here, since it would mark the show), with its
  status pill top left and when it airs bottom left: the time, "In 40 min"
  on `brand` within the hour, "Aired", "New episode" (a show's date
  without a time) or "Time TBA". It moves on while the page is open, as today
  does at midnight. The time steps up over the Play button.
  A season's last episode adds "Finale" with a small flag beside the time, or
  above it where the poster is too narrow for both. AniList says which that is
  for anime and Simkl for other shows. Without them there is no mark: what
  Jellyfin and Seerr have of a season can be just what is known so far.
  Days gone by are dimmed to 62 %. Empty days say "Nothing scheduled"
  in `text-secondary` ("Nothing here matches" while filters are on);
  an empty week is one line, its dates and then that. The page opens at
  today, with the last lines of
  the day before showing under the bar; today's date column reads
  "Today · Wed".
- Month: a 7-column grid of cells, five rows to a window, that runs on from
  month to month: the first of a month carries its name ("1 Jan") and Mon to
  Sun stay in the bar. Each line is a status glyph (dot
  airing, check in library, open ring requested), the time
  in a 36 px column when there is one, and the title (the glyph alone
  carries the state, so titles keep the room; resting on a line shows
  "Requested · Ironwood · Season 2 premiere" above it). A season's last
  episode ends its line with the flag. Cells show what fits and
  "+N more"; narrow cells drop the time, and phone widths show a count
  badge. A hovered cell lights to `fill-2` with "Show week" at its top
  right; clicking it goes to that week in the week view. Loading draws the
  cells' skeletons at their real size.
- With nothing in any week, one empty state says what fills the calendar, or
  offers Clear filters. While a service didn't answer it says "Nothing to show right now" and
  "Some titles couldn't be loaded.", on the iPhone too.
- Keys: arrows move one gliding focus ring as on the other poster
  screens, starting at today (or at the top of the view when today isn't in
  it): in the week Left / Right walk the posters
  and Up / Down go a row, then to the next or previous day; in the month
  Up / Down walk a cell's lines, then a week, and Left / Right go day to
  day. Tab / Shift+Tab walk the entries of the week (month) in order,
  then the page's buttons. Enter opens, Space or P
  plays a library episode (opens anything else), R requests a title you don't
  have, E edits its entry on your list, Esc clears. [ and ] go to
  the previous or next week (month),
  T today, W / M switch view, F opens the menu. The first arrow press
  shows these once in Library's key pill.
- Clicking an entry opens its title (the page of a title you don't have when
  the library lacks it). The menu of one you don't have offers Request, with Seerr.

### Animations

| What | How |
|---|---|
| Calendar | Posters arrive in the library grid's wave (fade and 12 px rise over 400 ms, 24 ms a step, at most 190 ms; menu picks use the short wave); a week scrolled back to has its posters there already, and so has a day whose titles a reload didn't change. A past day dims its pictures to 55 %, not its words. Weeks that load while scrolling take the placeholders' place without moving what is on screen, and none that is already there arrives again. The arrows and Today glide there like the wheel (260 ms); a jump of more than two and a half windows glides only the last one, as on every page. Week / Month, and a jump with Reduce motion, fade the content in over 180 ms where it lands. The focus ring glides 180 ms out quint within a day band or month cell and fades between them. Notices open the bar over 240 ms out quint and fade in 180 ms; month cells and their "Show week" hint fade on hover in 110 ms |

## iPhone

- **Calendar** is a tab, laid out like Apple's: a list of days, of which only those with something
  and today show. An empty week is one line. The week across the top jumps to a
  day or, swiped, to another week, and follows the list; the title is the month of the
  day the list is at; a dot says that a day
  has something. A tick is what the library has, a dot what airs, a ring what
  was requested. A season's last episode has a flag and "Finale" beside that.
  Holding one offers what its cover does: for an anime the library lacks Request, Edit List
  Entry and its website, for one of Seerr's Request.
  The list starts at today, and stays right there until it is scrolled, also when
  something changes above it, little comes after it or the app is opened again on a later day. It goes on by itself; earlier weeks
  come with a button above it. A jump scrolls there, at most a screen far: the
  days there push the ones that show away, in the direction they lie. Today and the filter are at the top right. There is no month grid: its cells would be too
  small to read or tap.
  What couldn't be loaded is said by a strip with today, so it scrolls away with the
  list. Close puts it away until all is there again or something else fails. It comes and goes only
  while today is at the top or below it, so the days never move under the finger.
  Asked for again by itself, a list keeps its place and length while there is nothing new.
