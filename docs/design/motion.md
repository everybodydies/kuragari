# Motion

Code: `ui/theme.slint`, `ui/arrive.slint`, `ui/components.slint`, `ios/Kuragari/Shared/Theme.swift`, `ios/Kuragari/Shared/PullToRefresh.swift`

These are for every screen. Animations of one screen are in its own file.

## Desktop

"Out quint" below is `cubic-bezier(0.22, 1, 0.36, 1)`; in Slint, write
`ease-out-quint`.

Five speeds, picked by what happens (`ui/theme.slint`):

| Speed | For |
|---|---|
| `Theme.fast`, 110 ms | Colours on hover, press and on / off |
| `Theme.leave`, 140 ms | Something goes away |
| `Theme.appear`, 180 ms | Something shows up in place: a menu, a message, a control |
| `Theme.move`, 240 ms | Something slides, grows or opens, and a picture that loads late |
| `Theme.arrive`, 400 ms | A page, its posters and rows, and the slow zoom of a cover |

The player, Home's banner, the flying poster and the first look at a Details
page keep times of their own: each is one moment, not a habit.

| What | How |
|---|---|
| Tooltips | Wait until the pointer or keyboard focus has rested 450 ms (the delay stays with Reduce motion), then fade in over 110 ms while sliding 4 px out from the control (180 ms); leave in 110 ms. No wait on the rail, on a Home pager bar reached with Tab, or within 300 ms of another tooltip. A press or a scroll puts them away |
| Page change | Fades in and rises 20 px, 400 ms out quint, on every page; the old page leaves with a 110 ms fade. One title opened from another stays on the same screen, and its page leaves the same way (`library::after_leaving`) before the next one's placeholders come |
| Poster handoff | Opening a poster (Home's poster rows, a library grid, any poster row) flies its artwork from the card to the Details poster, 420 ms out quint, while the page changes under it: its hover zoom eases out and the poster's shadow comes up as it lands. Where the page has another poster than the card (the Calendar shows AniList's or Seerr's cover, the page the library's), the one turns into the other on the way, 180 ms ease in-out from the first frame, so it is done before the landing. The page's is asked for as soon as the pointer or the focus ring rests on the card for 80 ms; one that comes later turns when it is there. There is only ever one cover: its place on the page stays empty until the flight lands, the first time a title opens and every time after. It holds there until the page's own poster is up beneath (then fades off over 220 ms, so the change can't be seen), or 1.2 s if that is slow. If a scroll cuts it short, the page's poster takes over at once. Only with the artwork loaded and a poster column on Details; it stops at once if you go elsewhere or scroll, and a second open starts from the new card. Stills (Continue Watching, Next Up, an episode's own picture in a poster row) don't fly, blurred or not: they would change shape and picture. None with Reduce motion |
| Grid focus ring | One ring glides from poster to poster in every poster grid, Downloads and Search too (`GridRing`), 180 ms out quint; it fades (110 ms) when Esc hides it |
| Inline confirms (delete, reset, import settings, sign out, disconnect, cleanup; Details' mark watched) | Settings and Downloads use `ConfirmButtons`: the button that asked is replaced by [Cancel] [danger action], fading in over 180 ms; no movement. The danger button ignores clicks for its first 400 ms, so a double-click never confirms. The danger label says what goes ("Delete 6 episodes (8.1 GB)"). Details' confirms use the same `ConfirmButtons` in place of the page's tools: mark watched drops progress, so it is danger; the buttons fade back in |
| Filter menu | Moves as every pop-up menu. Chips change colour in 110 ms; a check pops in from 60 % (240 ms) as its label makes room; the count badge pops the same way, and when the last filter comes off it fades and shrinks with its slot as the button's width eases (240 ms) as its label changes. "Show all" opens the chip block over 240 ms and the extra chips fade in a row at a time |
| Sheets (request seasons, Watch Together, Rate, Fix match, keyboard shortcuts) | The scrim fades; the panel fades in, rises 12 px and settles from 98 % (240 ms in, out quint), and drops back out in 140 ms (ease-in). When its content changes (seasons or groups arrive, joining or leaving a group, an error, going offline) the panel eases to its new height (240 ms, out quint) while the new content fades in (180 ms); a field above it stays put |
| Pop-up menus (`MenuPanel`: card actions, Downloads, choice lists, Auto-download, Sort and filter, the date picker) | Fade in and rise 8 px, 180 ms out quint (`Theme.menu-in`); fade out over 140 ms, ease-in (`Theme.sheet-out`), however they are closed: Esc, a pick or a click outside. Rows that give way to others in the same menu (Open in and the parts to skip in a title's options, Auto-download and Quality, Custom…, a delete's confirm) come in from 40 % while rising 4 px, 180 ms out quint, as the panel eases to their height (240 ms, out quint), and the same on the way back. Reduce motion: the fades only. A menu on its way out takes no more picks. Rows fade their fill in 110 ms |
| Notice lines in a bar (Calendar, AniList) | The bar's height eases 240 ms out quint and the content follows; the line fades in over 180 ms. When it goes, it fades out (140 ms, ease-in) and keeps what it said while its room closes with the bar (`NoticeSlot`) |
| States (every page) | Error and empty blocks use one treatment (`ui/arrive.slint`): fade in 180 ms, rise 8 px over 240 ms out quint. Search keeps the fade alone, as its states change with every search |
| Placeholders to page | On every page the placeholders fade out (180 ms) under what arrives instead of vanishing (`Placeholders` in `ui/arrive.slint`; Home, Library and Details keep their own, laid out like the page). Discover's rows then arrive one after another, as Home's do (`Arrival`). A library that was loaded ahead has no placeholders: its posters wave in as the page fades in |
| Key hint pill | On a screen's first arrow press, a glass pill rises 8 px (240 ms, out quint) as it fades in (180 ms); it stays 6 s, longer while the pointer is on it, then fades over 400 ms, or as soon as the ring is hidden. While toasts are up it stands 12 px above them, gliding there and back (240 ms) (`ui/key-hint.slint`) |
| Rail status | [The offline notice](messages.md#animations); badges pop in from 60 % (240 ms) and change colour in a 180 ms fade |
| Check boxes | The check pops in from 60 % (240 ms) as the box fills (110 ms). Every check that turns on and off does the same (`CheckMark`: check boxes, filter choices, language chips, the player's tracks), and so does the watched badge (`PlayedBadge`), whose tick draws itself meanwhile |
| Icons that move | Once, when you switch something on, and not when a page opens with it on already (`Once` in `ui/components.slint`). Switched off halfway, the icon is whole at once. Marked watched, the tick draws itself (400 ms, ease-out). Auto-download's two arrows come in with half a turn (400 ms, out quint). Copied's check and Requested's clock pop in from 60 % (240 ms, out quint). A Download icon's arrow falls out at the bottom as the next falls in from the top (450 ms), once as the download starts and once as it is there, when the line grows into the tray (`Falls`); at an episode only as it is there, since a clock stands there first. While a request is sent, the arrows of "Requesting…" turn as fast as the spinner. Icons in the rail, in menus and on toasts stay still. The movement belongs to the action, not to the icon: the two arrows of Audio sync don't turn. None with Reduce motion |
| Control colours | Fill, border, icon and label change together in 110 ms, ease-out, for hover, press and on / off alike (`Pressable`, `Icon`, `ControlText`). "Newer file" under a download fades into "Download again" the same way, in place (`DownloadLine`), and its arrows turn once: half a turn for two arrows, a whole one for one, 400 ms out quint, back in 240 ms. No turn with Reduce motion |
| Switch | The knob slides 140 ms, out quint, as the track changes colour (110 ms). There is one `Switch`; the list it's in must be updated in place (`sync_model`), or the switch is built again and jumps |
| Poster hover | Artwork zooms to 105 % in 400 ms and settles back in 240 ms (stills 102 %) while its frame, edges and labels stay still (`ZoomClip` between the two); for things that play, a shade rises from the bottom with a Play (or "Resume · 62%") button, 180 ms |
| Card artwork | Fades up over its placeholder in 240 ms when it arrives |
| Card press | As Press, the artwork's version: 97 % in 90 ms, back in 260 ms |
| Card rows | The arrow-key ring glides from card to card (180 ms, out quint) and fades in where it lands in a new row. Paging arrows fade (180 ms) as a row reaches an end |
| Press | Shrinks to 0.96 in 90 ms, springs back in 300 ms. Every button, chip, choice, token and icon button, in every screen (`Pressable` in `ui/components.slint`). Artwork (posters, stills, Calendar cards) gives to 0.97 and settles in 260 ms without the spring (`frame: true`). A `PressArea` keeps the full click area while the control is shrunk. Rows in a list and switches don't shrink |
| Scrolling | Wheel steps glide to their target in 260 ms, out quint. So do Home, End and choosing the open page again. From more than two and a half windows away (`go-to` in `SmoothScroll`) the page is one window short of the place at once and glides only that, in the direction it moves; with Reduce motion it is there at once. The scroll bar shows while scrolling and fades about 1.5 s after |
| Spinner | Turns once every 900 ms; with Reduce motion three dots light in turn instead (an instant step, no movement) |

Reduce motion (Settings > Appearance) keeps what says something changed
and drops movement: fades and colour changes stay, capped at 120 ms;
slides, rises, zooms, push-ins, press springs and the loading pulse stop,
and the Home banner stops changing by itself (its pager still works).
Spinners keep saying "busy" without turning (see Spinner in the table).

Tokens: `Theme.fade()` for fades, `Theme.ms()` for movement and
`Theme.travel()` for the distance something moves. A test keeps screens from
adding times, curves, colours, spacing and corner sizes of their own
(`src/own_values.rs`).

## iPhone

- **Motion** is the system's springs, without a bounce: 0.25 s for what comes and
  goes, 0.4 s for what moves, 0.2 s for a press. With Reduce Motion things only
  fade, and nothing scales. A page is laid out from its first frame, with what the card knew and
  places as high as what is still loading, so nothing jumps when it comes. What
  is loaded again keeps the old in sight and dims it only after 0.4 s. Another
  library or list fades over the old one and starts at its top; its name in the
  bar keeps its place.
  The springs have names in `Theme.swift`, the player's in `PlayerGlass.swift`. A test
  keeps views from adding their own (`crates/alike/src/parts.rs`, with the exceptions).
- **Icons that move** once, when something is switched on (`IconMotion.swift`): the
  tick of Watched draws itself (0.4 s), on a title's page and on pictures.
  Auto-download's arrows come in with half a turn. A download's arrow falls out of its
  circle as the next falls in (0.45 s), and falls into the full circle once it is there.
  Both Copy buttons turn into a tick that grows in from 60 %.
- **Pull to refresh** (`pullsToRefresh`): iOS's own spinner. Only once the page
  is let go and rests under it does the page load, and only once what came in
  has settled does it go back up, so nothing jerks. What didn't change isn't
  drawn again. On Home the spinner stands over the banner, below the clock, with
  a soft shadow for bright pictures, and the banner reaches the top of the
  screen all the while. A page that grew out of a cover or photo (a title, a
  person) has none: pulling it down puts it back there, as iOS does.
