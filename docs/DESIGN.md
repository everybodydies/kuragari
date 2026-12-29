---
# Impeccable reads this block for its summary of the design. The values are
# the defaults in ui/theme.slint and ui/components.slint: change them there
# first, then here. The sections below say how to use them.
name: "Kuragari"
description: "Desktop Jellyfin client: an almost-black canvas, full-bleed artwork, lavender and indigo accents, unhurried motion"
colors:
  # Impeccable's summary only has room for the first dozen or so, so the most
  # used come first.
  # Accent and brand are the lavender default: Settings > Appearance offers
  # five other accents, which change both and the colours made from them.
  bg: "#070707"
  surface: "#101010"
  surface-raised: "#141414"
  text: "#e6e6e6"
  text-secondary: "#8f8f8f"
  accent: "#c7c2ff"
  brand: "#6152df"
  accent-soft: "#6152df33"
  danger: "#fca5a5"
  success: "#86efac"
  warning: "#fcd34d"
  paper: "#0b0b0b"
  surface-hover: "#1c1c1c"
  surface-pressed: "#282828"
  tooltip: "#1e1e1e"
  text-tertiary: "#5a5a5a"
  on-brand: "#ffffff"
  accent-pressed: "#9f92ff"
  on-accent: "#1a144f"
  hairline: "#ffffff14"
  fill-1: "#ffffff08"
  danger-fill: "#fca5a51a"
typography:
  display:
    fontFamily: "Inter Display"
    fontSize: "40px"
    fontWeight: 700
  title:
    fontFamily: "Inter Display"
    fontSize: "24px"
    fontWeight: 700
  body:
    fontFamily: "Inter"
    fontSize: "14px"
    fontWeight: 400
  caption:
    fontFamily: "Inter"
    fontSize: "13px"
  small:
    fontFamily: "Inter"
    fontSize: "12px"
rounded:
  small: "6px"
  control: "8px"
  card: "8px"
  panel: "12px"
spacing:
  sp-1: "4px"
  sp-2: "8px"
  sp-3: "12px"
  sp-4: "16px"
  sp-5: "24px"
  sp-6: "32px"
components:
  button-primary:
    backgroundColor: "{colors.brand}"
    textColor: "{colors.on-brand}"
    rounded: "{rounded.control}"
    height: "40px"
  button-secondary:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.text}"
    rounded: "{rounded.control}"
    height: "40px"
  button-danger:
    backgroundColor: "{colors.danger-fill}"
    textColor: "{colors.danger}"
    rounded: "{rounded.control}"
    height: "40px"
  chip:
    backgroundColor: "{colors.surface-raised}"
    rounded: "{rounded.control}"
    height: "32px"
  chip-selected:
    backgroundColor: "{colors.accent-soft}"
    rounded: "{rounded.control}"
    height: "32px"
  text-field:
    backgroundColor: "{colors.fill-1}"
    rounded: "{rounded.control}"
    height: "38px"
  played-badge:
    backgroundColor: "{colors.accent}"
    textColor: "{colors.on-accent}"
    size: "22px"
---

# Kuragari design

The look follows the media-library style of apps like Seanime: an
almost-black canvas, full-bleed artwork, a slim see-through icon rail,
a soft lavender and indigo brand colour and unhurried motion.
Only the look is rebuilt. Nothing is copied from other apps: no code,
icons or assets.

## Layout

```
+----+---------------------------------------------------------+
| H  |   banner artwork, full width                            |
| S  |  Title                                                  |
| -  |  S2 · E5 · 24 min left  ====---                         |
| M  |  [ Resume ] [ Details ]                        - = - -  |
| S  |  Continue Watching                                      |
| A  |  +-------------+ +-------------+ +-------------+        |
| C  |  |  2:1 still  | |  2:1 still  | |  2:1 still  |        |
|    |  +-------------+ +-------------+ +-------------+        |
|    |  Title           Title           Title                  |
| ⚙  |  Next Up: four smaller stills, then poster rows         |
+----+---------------------------------------------------------+
 72 px see-through icon rail; names show as tooltips
```

- Rail: Home, Search, Calendar, Lists (while a tracking service is connected), the libraries, then Settings and the account
  at the bottom. It is a fixed 72 px strip of icons over a soft dark
  fade that ends where the content starts, so it stays see-through over
  banners and never expands. Rows that scroll sideways fade out over the
  page's margin and are gone before the rail (`RailFade`), so only a banner
  is ever behind the icons; their left arrow starts beside it. Hovering
  an icon shows its name and key in a tooltip to its right. Library icons:
  film for movies, TV for shows, a spark for libraries whose name starts
  with "Anime", stacked frames for collections, a folder for the rest.
- Pages are full window. Content starts at `rail-width + 40 px`
  (`+ 20 px` below 760 px). On Home the trailing margin is the same
  40 px (20 px), without the rail's width. A back button on a square of glass floats at the top left
  of the content when there is somewhere to go back to.
- Player: video edge to edge. Controls float over a bottom gradient
  with no bar behind them: elapsed time, a full-width seek bar and the
  time remaining, then one row with previous, chapter back, jump back,
  play/pause, jump forward, chapter forward and next on the left, and
  volume, speed, up next, audio & subtitles, playback settings and
  fullscreen on the right.

## Colour

| Token | Value | Use |
|---|---|---|
| `bg` | `#070707` | Window and pages |
| `paper` | `#0b0b0b` | Hover popups, sheets |
| `surface` / `surface-raised` | `#101010` / `#141414` | Cards, secondary buttons, chips |
| `tooltip` | `#1e1e1e` | Tooltips |
| `text` | `#e6e6e6` | Primary text and icons |
| `text-secondary` | `#8f8f8f` | Metadata, descriptions |
| `text-tertiary` | `#5a5a5a` | Disabled, placeholders |
| `accent` | `#c7c2ff` | Selected chips, watched badge, links |
| `accent-pressed` | `#9f92ff` | Progress bars |
| `brand` / `brand-hover` | `#6152df` / `#5243cb` | Primary buttons (white text) |
| `accent-soft` | `#6152df33` | Selected chip fill, Watched pill |
| hairlines | white at 5 to 8 % | Card and panel edges |
| `danger` / `success` | `#fca5a5` / `#86efac` | Errors / success toasts |
| `warning` | `#fcd34d` | Offline and waiting: the rail's offline item, the offline strip on Home, a Watch Together group that waits |

## Typography

Inter, bundled in `ui/fonts/` (SIL Open Font License), so every OS looks
the same. Inter Display (the 32 pt optical size) for big titles.

| Style | Size / weight | Use |
|---|---|---|
| banner | Inter Display 46 / 700, then 16 / 500 | Title and episode / time-left line on the home banner |
| `display` | Inter Display 40 / 700 | Details title: 34 in a narrow window; over 60 characters a step down (34, narrow 28), up to 5 lines |
| `title` | Inter Display 24 / 700 | Section heads, library name |
| body | 14 / 400 to 600 | Card titles, descriptions, buttons |
| `caption` / `small` | 13 / 12 | Metadata |

Descriptions are muted (`text-secondary`), capped at 3 lines, and turn
to `text` while the pointer is over them.

## Shape

- Radius 8 px for posters, stills, buttons, chips and fields; 12 px for
  episode cards on details.
- Posters (2:3) and stills (16:9) both carry a 4 px progress bar along
  their bottom edge. In-progress stills also keep a play icon at their
  bottom left that resumes: 24 px and white, without a circle or backdrop, as on
  the iPhone; `accent` under the pointer.
- Corner badges are round, 22 px tall, top right: an accent check for
  watched, a dark pill with the count for unwatched episodes.
- Score bubble: a service's average for a title as the service writes it (out
  of 100 on AniList, "★ 84"; out of 10 on Simkl, "★ 8.4"; the star drawn), in
  the "In library" pill's shape and colours, bottom left on posters. When a Request or Watch button shows along the bottom the bubble
  glides above it (240 ms, out quint; at once with Reduce motion). No score
  yet, no bubble. AniList's titles carry it, and so do Simkl's, whose lists
  come without it: there the bubbles fill in within seconds the first time. On
  the lists, Discover, Browse and an anime's related titles the user's own
  score has a second bubble right of it, on the same scale, star and
  number in `accent`; a title they didn't rate has only the average. The same accent star and number stand in the tracker pill.
- Primary button: `brand` fill, white text. Secondary: `surface-raised`
  with a faint border.
- Rows that light up (menus, lists, search results, settings, the rail,
  queue): `Theme.row-fill(pressed, lit)`, clear at rest, `fill-2` under the
  pointer or keyboard, `fill-3` pressed. A row never sets its own fills.
- Buttons on a picture (row arrows, an episode's marks, Skip): glass at
  rest, `glass-hover`, then `glass-pressed`, one step lighter each, so they
  stay readable on any picture.
- Shadows: `shadow-float` under what floats on a page (menus, tooltips,
  toasts, the key hint), `shadow-sheet` under a sheet over a scrim.
- Close is always the 32 px `IconButton` with a 16 px X, at a panel's top right.

## Tooltips

One tooltip for the whole app (`ui/tooltip.slint`): a control holds a
`HoverTip` (`IconButton`, `Button`, `Chip` and `MenuButton` have one built in)
and the window draws it over everything, so no list or panel clips it.

- Look: `tooltip` fill (`#1e1e1e`), hairline, 8 px corners, soft shadow, no
  arrow. What the control does in 12 / 500, then its shortcut as small
  keycaps, one per key: never in brackets or after a dot. An optional second
  line in `text-secondary` says more ("Choose seasons"). At most 360 px wide,
  then it wraps.
- Side: above the control, or below it when its middle is within 84 px of the
  window's top. Everything in a row shares a middle, so it shares a side; don't
  set one per button. The exceptions: `beside` for things stacked in a column
  (the rail, the Calendar's month lines), where above and below are the next to
  click, and `below` for a button whose menu opens there (Sort and
  filter) and for the last row of Details' buttons when they wrap.
  Without room there, those flip to the other side.
- Always 8 px or more inside the window. In the player's bottom row they sit
  above the seek bar.
- A press puts it away. Only the name in Delete from server keeps its own, as it says "Copied" then.
- None on steppers and Home's row arrows: names there would cover the row you
  are changing.

## Motion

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
| Into the player | Lights down, then up on the video: the page, rail and back button fade out (110 ms), the dark ground lifts off the video over 420 ms, and the controls fade up 260 ms after the click |
| Out of the player | The controls fade out in 160 ms while the dark ground comes back over the video (200 ms); the page then rises in as usual |
| Library grid | Cards fade in and rise 12 px as they arrive, in a diagonal wave across the rows (24 ms a step, at most 190 ms behind the first). Cards added by scrolling arrive the same way |
| Home load | The placeholders are laid out like the page. The page fades in over them (400 ms) while they fade out (180 ms); each row rises 12 px into place, 40 ms behind the one above (at most 160 ms), and the banner's text arrives 400 ms later. Rows that turn up later (Airing this week, Seerr) arrive the same way, but first open their room (height from 0 over 240 ms, out quint) so the rows below ease down, and fade in 80 ms after; a reload updates the rows in place: a card that goes (or moves) fades out first (140 ms), then the cards that stay slide to their new places (240 ms, out quint) while new and moved ones fade in where they land (240 ms, 80 ms in), and a card's progress eases to its new spot over 400 ms. The banner goes back to its first slide with its usual cross-fade over the slide that was showing, whose text fades as the new text slides in. The skeleton sits under the page, so the page fades in over it. A reload with rows on screen shows a quiet "Refreshing" pill at the top right after 300 ms. As the app starts, Home arrives as it was last time and refreshes like that |
| Poster handoff | Opening a poster (Home's poster rows, a library grid, any poster row) flies its artwork from the card to the Details poster, 420 ms out quint, while the page changes under it: its hover zoom eases out and the poster's shadow comes up as it lands. There is only ever one cover: its place on the page stays empty until the flight lands, the first time a title opens and every time after. It holds there until the page's own poster is up beneath (then fades off over 220 ms, so the change can't be seen), or 1.2 s if that is slow. If a scroll cuts it short, the page's poster takes over at once. Only with the artwork loaded and a poster column on Details; it stops at once if you go elsewhere or scroll, and a second open starts from the new card. Stills (Continue Watching, Next Up, an episode's own picture in a poster row) don't fly, blurred or not: they would change shape and picture. None with Reduce motion |
| Details arrival | Once the page loads, the banner fades up while settling from 105 % (1.1 s, out quint) and the title, the facts, the actions and the description fade in 40 ms apart as the column rises 8 px (about 600 ms in all); the sections below (cast, collection, similar, facts) follow 240 ms behind, fading in and rising 8 px, and any that load later fade in on their own (240 ms). The placeholders are laid out like the loaded head, and the poster frame stays put while its pulse fades off the artwork (180 ms). Poster and backdrop images fade in over their placeholders when they arrive. When a row of the head comes or goes (Watched, time left) the block eases to its new height (240 ms) so the title glides. A series' episodes start their wave with the section (200 ms in) instead of spending it unseen. It plays every time a title is opened: one the page still holds starts from the top and arrives at once, without placeholders, and so does one opened from Home's banner once it was loaded ahead. A reload in place (after playback) and Back don't replay it |
| Cast face | Hover or Tab zooms the photo to 105 % inside its circle (400 ms in, 240 ms out, out quint) and it presses like a card; a photo that loads late fades in over the initials (240 ms), as every late picture does; its page comes in with the usual page change. Reduce motion: no zoom |
| Opened at an episode | The head arrives first, so the show is clear; 450 ms later the page glides to the episode (640 ms, out quint) and, as it lands, a light ring fades in round the still (240 ms) and closes in from 10 px to 3 px (400 ms). It stays on the episode while late rows push the grid down, until you scroll or 3 s pass. An episode that already shows in full isn't scrolled to. Reduce motion: it jumps there at once and the ring only fades |
| Library sort and filter | The posters on screen stay and dim to 45 % (110 ms) while the new order loads, then the new page arrives in a shorter wave: 6 px, 240 ms, 16 ms a step, at most 96 ms. Placeholders only show for a library's first page |
| Library to a letter, or to the end | Glides there like the wheel (260 ms); past two and a half windows it fades in over 180 ms where it lands instead, sliding 12 px from the side it came from (240 ms), as the Calendar's far jumps do, with the ring already in place. If the titles take more than 180 ms to load, the posters dim to 45 % until then |
| Library to library | Same screen, so the grid and title replay the page entrance: fade in and rise 20 px, 400 ms out quint |
| Grid focus ring | One ring glides from poster to poster in every poster grid, Downloads and Search too (`GridRing`), 180 ms out quint; it fades (110 ms) when Esc hides it |
| Library refresh | A sort or filter change dims the posters to 45 %; when the new set lands, posters that were already shown stay where they are and un-dim (180 ms) while only new ones arrive in the short wave. A new filter token opens its slot (240 ms, out quint) and fades in from 90 %; a token taken off fades (140 ms, ease-in) while its slot closes (240 ms, out quint), and only then leaves, so the ones after it slide over. A change that leaves nothing fades the dimmed posters out (140 ms, ease-in) before the no-match state arrives; Browse does so too before a season or filter that keeps none of them. After 400 ms of loading, a 14 px spinner fades in (180 ms) in place of the menu button's chevron. On a library switch the new library opens at its top, or where it was left (what is new then comes in without dimming the posters), and the name and count rise 20 px with the grid |
| Library states | Error, empty and no-match blocks fade in (180 ms) and rise 8 px (240 ms); a block that appears above or under posters (the stale strip, "Couldn't load more") opens its slot over 240 ms before fading in, so the grid never drops in one frame; the load-more row keeps its 40 px while there is more, so its spinner fades in without pushing |
| Season change | The old episodes stay, dimmed to 45 % as the library's posters are, at their height until the new season lands; the grid then eases to its new height (240 ms) and the episodes arrive in a diagonal wave, fading in and rising 8 px (24 ms a step, at most 144 ms behind the first). The dimmed episodes take no clicks or keys; reloading the same season (after playback) leaves the cards still |
| Settings search jump | Enter or a click on a result clears the search, opens the setting's section (its usual fade and rise) and scrolls the setting to a third of the way down; the row, group or service card gets an `accent-soft` tint (110 ms fade in), holds 0.4 s and fades out over 1.2 s. Reduce motion keeps the tint (it is a fade) and drops the section's rise |
| Settings sections | The selected pill slides to the picked section (240 ms, out quint), as the one of a `SegmentRow` does to its choice, while the label's colour follows in 180 ms; the section before fades out (110 ms, ease-in) before the new one's settings fade in and rise 8 px. Choice lists move as every pop-up menu. Rows that appear because of a choice (Delete after, the Simkl code, own-app fields) fade in over 180 ms; a row a switch disables dims to 45 % over 180 ms (its link stays full strength); choice buttons and options fade their hover fill in 110 ms |
| Downloaded / All episodes | The switch's pill slides (240 ms, out quint) and the episodes under it change at once, their cards in the library's wave without the page's 200 ms wait, while their room eases to its new height (240 ms, as for a season), so what is below glides instead of jumping. The seasons and the switch stay where they are; Downloaded adds its own line under them |
| Downloads | On another tab the old contents fade out (110 ms, ease-in) while the chip lights at once; the new ones slide in 12 px from the side of its chip (240 ms, out quint) as it fades in (180 ms), as the AniList lists do; cards arrive in the library's wave. When one is deleted or added, or the order or a filter changes, the cards that stay glide to their new places (240 ms, out quint) and only new ones arrive (`edit_model`; the AniList and Simkl lists keep theirs too, without the glide). Download bars glide to each new value in 400 ms; when one finishes its pill shows a green check, then fades out after 500 ms |
| Inline confirms (delete, reset, import settings, sign out, disconnect, cleanup; Details' mark watched) | Settings and Downloads use `ConfirmButtons`: the button that asked is replaced by [Cancel] [danger action], fading in over 180 ms; no movement. The danger button ignores clicks for its first 400 ms, so a double-click never confirms. The danger label says what goes ("Delete 6 episodes (8.1 GB)"). Details' confirms use the same `ConfirmButtons` in place of the page's tools: mark watched drops progress, so it is danger; the buttons fade back in |
| Filter menu | Moves as every pop-up menu. Chips change colour in 110 ms; a check pops in from 60 % (240 ms) as its label makes room; the count badge pops the same way, and when the last filter comes off it fades and shrinks with its slot as the button's width eases (240 ms) as its label changes. "Show all" opens the chip block over 240 ms and the extra chips fade in a row at a time |
| Sheets (request seasons, Watch Together, Rate, Fix match, keyboard shortcuts) | The scrim fades; the panel fades in, rises 12 px and settles from 98 % (240 ms in, out quint), and drops back out in 140 ms (ease-in). When its content changes (seasons or groups arrive, joining or leaving a group, an error, going offline) the panel eases to its new height (240 ms, out quint) while the new content fades in (180 ms); a field above it stays put |
| Rating offer | 400 ms after the page it lands on: fades in (400 ms) and rises 12 px (400 ms, out quint); leaves in 140 ms (ease-in). Reduce motion: the fade only |
| Next season card | As the rating offer, which waits for it |
| Finished card | "Finished with Meridian?", in the rating offer's place, only without a tracking service: fades in and rises 12 px (400 ms, out quint), out in 140 ms. Not a sheet: it takes no focus, stays until answered and waits while the player is open. Delete ignores clicks for its first 400 ms |
| Offline strip | Fades in and rises 8 px (180 / 240 ms) when it appears; when the server is back it fades (140 ms, ease-in) while its height folds away (240 ms, out quint), so the page closes up instead of jumping. The title swaps to "Trying your server…" with a 110 ms cross-fade |
| Pop-up menus (`MenuPanel`: card actions, Downloads, choice lists, Auto-download, Sort and filter, the date picker) | Fade in and rise 8 px, 180 ms out quint (`Theme.menu-in`); fade out over 140 ms, ease-in (`Theme.sheet-out`), however they are closed: Esc, a pick or a click outside. Rows that give way to others in the same menu (Open in and the parts to skip in a title's options, Auto-download and Quality, Custom…, a delete's confirm) come in from 40 % while rising 4 px, 180 ms out quint, as the panel eases to their height (240 ms, out quint), and the same on the way back. Reduce motion: the fades only. A menu on its way out takes no more picks. Rows fade their fill in 110 ms |
| Downloads menu and select mode | The menu moves as every pop-up menu; a delete swaps its rows for the confirm, as every menu changes its rows. Check boxes fade in on the cards (180 ms) and the wash over a picked one in 110 ms. The selection bar fades in (180 ms) and rises 12 px (240 ms, out quint), and sinks out in 140 ms (ease-in) |
| Calendar | Posters arrive in the library grid's wave (fade and 12 px rise over 400 ms, 24 ms a step, at most 190 ms; menu picks use the short wave); a week scrolled back to has its posters there already, and so has a day whose titles a reload didn't change. A past day dims its pictures to 55 %, not its words. Weeks that load while scrolling take the placeholders' place without moving what is on screen, and none that is already there arrives again. The arrows and Today glide there like the wheel (260 ms); a jump of more than two and a half windows, and Week / Month, fade the content in over 180 ms where it lands, a jump sliding 12 px from the side it came from (no slide with Reduce motion). The focus ring glides 180 ms out quint within a day band or month cell and fades between them. Notices open the bar over 240 ms out quint and fade in 180 ms; month cells and their "Show week" hint fade on hover in 110 ms |
| Notice lines in a bar (Calendar, AniList) | The bar's height eases 240 ms out quint and the content follows; the line fades in over 180 ms. When it goes, it fades out (140 ms, ease-in) and keeps what it said while its room closes with the bar (`NoticeSlot`) |
| States (every page) | Error and empty blocks use one treatment (`ui/arrive.slint`): fade in 180 ms, rise 8 px over 240 ms out quint. Search keeps the fade alone, as its states change with every search |
| Placeholders to page | On every page the placeholders fade out (180 ms) under what arrives instead of vanishing (`Placeholders` in `ui/arrive.slint`; Home, Library and Details keep their own, laid out like the page). Discover's rows then arrive one after another, as Home's do (`Arrival`). A library that was loaded ahead has no placeholders: its posters wave in as the page fades in |
| Key hint pill | On a screen's first arrow press, a glass pill rises 8 px (240 ms, out quint) as it fades in (180 ms); it stays 6 s, longer while the pointer is on it, then fades over 400 ms, or as soon as the ring is hidden. While toasts are up it stands 12 px above them, gliding there and back (240 ms) (`ui/key-hint.slint`) |
| Toast | Fades in and rises 12 px over 400 ms; leaves in 140 ms (ease-in). The ones behind move to their place over 400 ms (out quint) while their size eases (240 ms) and their words fade (180 ms), also when the stack spreads out or closes. New words in a shown one rise 4 px and brighten from 40 %. Pulled, it follows the pointer and glides back. An Undo toast's hairline drains in 100 ms linear steps (it steps without the glide under Reduce motion, and nothing travels) |
| Rail status | The offline slot opens over 240 ms while the marker fades in; badges pop in from 60 % (240 ms) and change colour in a 180 ms fade; the offline icon breathes while the server is tried |
| Watch Together pill | Widens over 240 ms with its content clipped; the label fades in 120 ms after it starts |
| Check boxes | The check pops in from 60 % (240 ms) as the box fills (110 ms). Every check that turns on and off does the same (`CheckMark`: check boxes, filter choices, language chips, the player's tracks), and so does the watched badge (`PlayedBadge`) |
| Home rows list | A row moved with its arrows or keys slides to its place (240 ms, out quint) as the others make room; while one is dragged it lifts onto a raised panel (110 ms fade) and follows the pointer with no lag, then glides into its slot when let go. Reduce motion: rows jump |
| Control colours | Fill, border, icon and label change together in 110 ms, ease-out, for hover, press and on / off alike (`Pressable`, `Icon`, `ControlText`) |
| Switch | The knob slides 140 ms, out quint, as the track changes colour (110 ms). There is one `Switch`; the list it's in must be updated in place (`sync_model`), or the switch is built again and jumps |
| Home banner | Changes every 8 s (held while hovered, while its buttons or pager bars have keyboard focus, arrow or Tab, while scrolled out of view, and always with Reduce motion on). The incoming backdrop fades in on top of the outgoing one over 900 ms, so the picture never dips, with a slow push-in; the outgoing keeps its scale until covered. The text slides in 10 px from the right 400 ms later; the outgoing text only fades. The showing pager bar is twice as long and fills over its 8 s, stopping while held; any pick restarts it. Hovering a bar names its title in a tooltip. The first slide gets its push-in too |
| Poster hover | Artwork zooms to 105 % in 400 ms and settles back in 240 ms (stills 102 %) while its frame, edges and labels stay still (`ZoomClip` between the two); for things that play, a shade rises from the bottom with a Play (or "Resume · 62%") button, 180 ms |
| Card artwork | Fades up over its placeholder in 240 ms when it arrives |
| Card press | As Press, the artwork's version: 97 % in 90 ms, back in 260 ms |
| Card rows | The arrow-key ring glides from card to card (180 ms, out quint) and fades in where it lands in a new row. Paging arrows fade (180 ms) as a row reaches an end |
| Episode hover | Still zooms to 102 % (not with Reduce motion) and dims behind a play glyph, 180 ms; a press gives the frame to 97 % like a poster |
| Details banner | Its left shade reaches further while the pointer is over the header, 500 ms |
| Press | Shrinks to 0.96 in 90 ms, springs back in 300 ms. Every button, chip, choice, token and icon button, in every screen (`Pressable` in `ui/components.slint`). Artwork (posters, stills, Calendar cards) gives to 0.97 and settles in 260 ms without the spring (`frame: true`). A `PressArea` keeps the full click area while the control is shrunk. Rows in a list and switches don't shrink |
| Scrolling | Wheel steps glide to their target in 260 ms, out quint. The scroll bar shows while scrolling and fades about 1.5 s after |
| Player controls | Come up fast and leave gently: in, a 200 ms fade (out quint) while the top bar drops 8 px and the bottom row rises 12 px (also on every opening, 260 ms in, with the lights-up); an idle hide fades over 320 ms (ease-in) as both ease back out. The Skip and Up next cards rise with them (240 ms out quint) and drop a beat after (60 ms delay, 320 ms ease-in-out), so they never dive into the fading row. Keyboard jumps glide the seek thumb like a click (140 ms out quint); volume steps glide 120 ms. They go 3 seconds after the last movement, key or press, and the pointer with them, also when it rests on them; a held seek bar or volume slider, a pause and an open menu keep them. Hidden, they leave clicks and the wheel to the video. A control with keyboard focus hands it back to the video as they hide |
| Player status (loading, buffering) | Waits 350 ms, so short seeks don't flash it, then fades up over 160 ms settling from 96 %; leaves in 100 ms |
| Seek bar | Grows on hover in 110 ms (ease-out). After a click the fill and thumb glide to the spot in 140 ms; the thumb stays there while the video catches up. A drag follows the pointer, and so do the times at both ends. The hover readout fades up and rises 4 px (120 ms), out in 80 ms |
| Play / pause | The two glyphs cross-fade and scale (0.6 to 1) in 220 ms |
| Player menus, sheets, error panel | The whole frame fades in 160 to 200 ms while rising 8 to 10 px (out quint), and sinks back out in 140 ms (ease-in). The bottom controls fade out in 140 ms as the error panel arrives, and a dim fades over the picture (200 ms in, 140 ms out). Menu rows change fill in 110 ms; the selection check pops from 60 % (220 ms out quint) |
| Playback settings pages | The frame's height eases to the new page (200 ms, out quint); the rows change at once. The switch and the checks move as everywhere |
| Ambient light | Fades in over 400 ms |
| Skip intro | Fades up in 200 ms while rising 12 px (300 ms); after 5 s with the controls hidden it steps back to a quieter ghost (70 %) over 400 ms. A new label cross-fades in place; it leaves in 140 ms. Unused for "Hide skip button after" (5 s at first) it leaves in 240 ms, and from then on comes and goes with the controls. "Cancel" beside a countdown arrives with it and fades out where it is (140 ms) as the button narrows |
| Up next | Fades in and rises 16 px over 420 ms; the still pushes in to 106 % over the countdown (not with Reduce motion) while an accent bar drains along its bottom edge. It fades out in 140 ms with its last words |
| Episode to episode | Lights down, then up, inside the player: the last frame dips to black over 180 ms (ease-in) and the new episode comes up over 260 ms (ease-out) once it has loaded, the title and episode line fading out (140 ms) and back in with it. Next, previous and Up next all use it. Reduce motion: a 120 ms fade each way |
| Player HUD | Fades in while dropping 8 px (jumps, above the seek bar, rise 8 px), out after 1.4 s (4 s for an undo offer), leaving faster (140 ms ease-in). The 2× badge stays for the whole hold. A new value while it's up swells it to 104 % and back (180 ms). The jump pill glides (240 ms, out quint) when it has to make room for something below it |
| Sign-in | The page change; on the window's first open the sheet fades in and settles 8 px (240 ms out quint). An error opens downward under the fields (240 ms) and fades in, so nothing above it moves; the same error again dips to 35 % and fades back (180 ms). A Quick Connect code takes the fields' place: they fade out (110 ms) as it fades in (180 ms), and the sheet eases to its height (240 ms, out quint), and back on Cancel; "Get a new code" opens from the left (240 ms) as Cancel makes room |
| Search states | Results sections, skeletons and the empty, no-results and error states fade in (180 ms, no rise) when they swap; the spinner in the field gives way to the clear button with a 110 ms fade |
| Spinner | Turns once every 900 ms; with Reduce motion three dots light in turn instead (an instant step, no movement) |

Reduce motion (Settings > Appearance) keeps what says something changed
and drops movement: fades and colour changes stay, capped at 120 ms;
slides, rises, zooms, push-ins, press springs and the loading pulse stop,
and the Home banner stops changing by itself (its pager still works).
Spinners keep saying "busy" without turning (see Spinner above).

Tokens: `Theme.fade()` for fades, `Theme.ms()` for movement and
`Theme.travel()` for the distance something moves. A test keeps screens from
adding times, curves, colours, spacing and corner sizes of their own
(`src/own_values.rs`).

## Screens

### Home
A resume banner about 38 % of the window tall (300 to 420 px) that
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
Clicking the artwork opens the item. Under it, the "Continue Watching"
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

That is the usual order; Settings > Home and Discover > Home rows turns rows off
and reorders them, Seerr's among the library's too (`src/home_rows.rs`).
The first row of stills, wherever it is, gets the three big cards, and the
placeholders follow the first two rows. With every row off or empty, Home
says "Nothing on Home" with a primary "Choose Home rows".

With Seerr connected, three poster rows follow the library's, after a hairline
(only while they close the page) and one `caption` line in `text-secondary` ("From Seerr. Request
anything that isn't on your server yet."): Trending, Popular (movies and
shows taking turns) and Coming Soon (soonest first, "Tomorrow · Series"
or "24 Dec · Movie"). Their posters are not dimmed, since most of them
are missing: each carries the same quiet Request button as collection
films. It opens the request sheet: a show's seasons and quality, or a
movie's quality (see The request sheet, under Details).
With the arrow keys, the focused one reads "Request · R": R
requests, and Enter opens the title's page ("Page of a title you don't have"
below), as a click on the cover does, so looking around never sends a
request. Requested titles carry the accent "Requested" pill. Titles this
server has (checked against Jellyfin, not just Seerr's word) carry a
"In library" pill and open as usual. The rows hide while Home
shows its empty or error state, and stay away quietly if Seerr can't be
reached.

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
reload fails while rows are on screen, they stay, under an amber
"Couldn't refresh Home" strip with the reason, the time they were loaded
("Showing what was loaded at 21:04.") and Try again: the same
`OfflineStrip` with an alert icon and its own title. It fades in, rises
8 px and opens its height, so the rows below ease down. The same strip
names a row that couldn't be read ("Couldn't refresh Continue Watching"):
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

Offline with downloads, Home is built from them: a thin amber "You're
offline" strip with Try again, then Continue Watching (started and next
episodes), Downloaded shows and Downloaded movies. Clicking a download
plays it; a show opens its page on Downloaded.

### Keyboard everywhere
Every button, chip, switch and choice menu is a Tab stop with the same
accent ring (2 px, 3 px outside the control); a click never shows it.
Enter or Space presses. A Tab stop that is scrolled away scrolls into
view; PageUp, PageDown, Home and End scroll the screen. Library,
Search and the Downloads cards take the arrow keys like Home (Down or
Enter in the search field moves onto the results; typing goes back to
the field). Settings' section list is one Tab stop, like a tab bar: Up,
Down, Home and End move between sections. Ctrl+PageDown and
Ctrl+PageUp step through Settings' sections and Downloads' tabs, and so do
[ and ]. Text
links ("Send now", "Edit as codes") are Tab stops too, with a 2 px ring. Rail: Ctrl+1
Home, Ctrl+2 to 9 the libraries, `/` Search, Ctrl+K Calendar, Ctrl+L Lists, Ctrl+D Downloads, Ctrl+,
Settings, Ctrl+G Watch Together (G in the player); tooltips show them as keycaps.
Sheets keep every key to themselves and give focus back when they close;
Tab goes round inside them (`SheetEnd`), never to the page behind.
Ctrl+Z presses Undo on the toast showing (outside text fields).

Every shortcut needs a way without Fn, for keyboards without F keys,
PageUp and the like: Alt+U and Alt+O are PageUp and PageDown everywhere, with
Shift Home and End; Backspace is Delete; Shift+Enter is the Menu key. The arrows
are the exception. Letters follow what the key types. [ ] and / also go by
place (Ü, + and - on QWERTZ), and `KeyCap` writes what the layout has there:
give it the US key, and take the pressed one from `KeyLayout.read`.

`?` (outside text fields) opens the keyboard shortcuts
sheet (`ui/shortcuts-sheet.slint`), also reachable from Settings >
General > Keyboard shortcuts: a `surface-raised` panel
(760 px) with the current screen's keys first (its name in accent, "On
this screen"), then "Everywhere", then "In the player", two columns of
key caps and actions from 640 px. The player's keys are in four groups
(Playback, Seeking, Sound and subtitles, Episodes and window), and over a
video the sheet has only those. Esc or `?` closes it; Up, Down,
PageUp and PageDown scroll it. While it is open the player's keys rest. The
key lists mirror app.slint and the screens' `handle-key`; change them together.

Home rows (Settings > Home and Discover, `ReorderList` in `ui/reorder-list.slint`): one 48 px line
per row that can show now, named as on Home, with a grip, Move up / Move
down and a switch; rows from AniList or Seerr say so in `caption`. A row turned off keeps its place and its title turns
`text-secondary`. Drag by the grip, or use the arrows. The list is one Tab
stop: Up and Down pick a row, Space or Enter turns it on or off, Alt (or
Ctrl) with Up or Down moves it; the note above the list names those keys
while it has focus. Rows that need AniList or Seerr are listed under it
with a Connect link until then. "Reset Home rows" (with Undo) shows once
anything differs from the usual list.

Discover rows (under them on the same page, while a service is connected; a
line with a Connect link until then) is the same list for Discover in Lists:
the rows there are with the services in use, by the names they have there, with AniList or Simkl in `caption` while both are.
"Reset Discover rows" is the way back. On the lists screen a sliders button
("Choose rows"), where the filter menu is on a list, leads here.

Search results (last on that page) is the same list with `switches: false`:
the sections of Search that can show, by the names they have there. It only
sets their order. "Reset the order" is the way back. Above it, with both
services in Search, is the switch "Separate AniList and Simkl": there, and not
under the list, it stays in place as the list gets a row more or less.

Settings sections (`SettingsSections` in `ui/settings-widgets.slint`): 13 in a
216 px list on the left, 36 px high on a 38 px pitch, in five families 14 px
apart: General; Playback, Player controls, Languages and subtitles, Subtitle
style, Audio and video; Appearance, Home and Discover, Downloads,
Auto-download; Tracking, Seerr; Advanced. A page has the same name in
both apps. In a low window the list scrolls and keeps the picked one
in sight. Under 1000 px it is one menu button under the search (`MenuButton`
with `picker`), as tall as the window allows. A setting goes where someone would
look for it by its result, not by the part of the app that does it; a list as
long as the library comes last on its page. Links to a setting use
`SettingsSearch.open`, which lands on the row.

Settings search: a field at the top of the section list (under the
title on narrow windows); Ctrl+F or `/` in Settings focuses it. Typing
lists the matching settings from every section (title, description and
a few extra words, from `src/settings_index.rs`) in one card, each with
its section name; Up and Down pick, Enter or a click jumps, Esc clears
and then leaves the field. No match says so with the search empty
state. Tests keep the index in step with `ui/settings*.slint`, both
ways. A setting that isn't on screen now lights the row or card that brings it.

Languages per library (Settings > Languages and subtitles):
one row per library with what it plays in ("Japanese audio · English
subtitles", or "Same as everywhere"). A click opens the row in place:
Audio and Subtitles each say where their languages come from in a choice
list, with the language chips under it, then when subtitles show. The
first chip picked starts the library's own list; "Same as everywhere"
drops it.

What gets updated (Settings > Tracking): a table with "Update automatically"
on top, then one row per library, and a switch for each service in columns as
wide as a switch, headed Simkl, AniList and MyAnimeList (the order of their cards). The
switches are separate, so the row itself isn't clickable. A service's library
switches dim while its "Update automatically" is off. With one service
connected there is one column without headings; with none, all columns show so
it can be set before connecting, without the "Update automatically" row.

Three short choices (`SegmentRow`, the four "Skip ..." settings): side by side
on a `fill-1` track (34 px, 100 px each) with an `accent-soft` pill on the
picked one, so a column of them reads as a table. One Tab stop: Left and Right
pick, Enter goes to the next. Under 700 px it is a choice list. The same track
(`Segments`) takes words of its own width, as in "Parts to skip".

Subtitle style: the preview (150 px) stays at the top while the settings
scroll under it, in windows at least 500 px high. A setting reached with Tab or
the search lands below it.

Custom values: choice lists for a number (countdowns, skip lengths,
percentages, bitrates, subtitle size, outline and position, days and
downloads to keep) end in "Custom…". It swaps the list for a field with
its unit and Set, focused, in the same popup, with the allowed range on a line
below; a number that doesn't fit turns the border and line `danger` and
Set stays off. Enter sets, Esc closes without a change. The button then
reads the number ("45 seconds") and the list's last row is checked as
"Custom (45 seconds)". Where a number can be in two units (hours or days),
`Segments` take the unit's place; the number stays when the unit changes, and
whole days always read as days. `ChoiceRow` and `MenuButton` share `CustomEntry`.

Credits (Settings > General, `CreditRow`): a setting row per service with what
it does, an accent link and its logo at the right, white and without a
background, centred in a 40 px column. Slint's is its own white version; the
others are one-colour versions. Sizes differ (26 to 40 px) so they look equally
big. A new version puts a row on top of Help and about with a primary button;
nothing else in the app marks it. The one button goes through the steps: Update,
Cancel (secondary, with "Downloading · 43%" under the title), Restart, or Try
again under a `danger` line. A copy that can't replace itself has Download, with
the external icon. Away from Settings, a toast with Restart or Try again says how
it ended.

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
right now", with the dot in `warning` instead of `success`. When Seerr's rows
are missing on Home, the amber strip says so under the others. Offline, rail items that need the server
(not Search, which covers the downloads then)
fade to 40 % and their tooltip says "Needs a connection"; an amber
offline icon opens in the rail above Watch Together (its slot grows over
240 ms while it fades, and closes the same way when the server is back).
It is a rail item like the others (press, tooltip with a second line).
Clicking it, or Try again on the strip, tries the server: the icon
breathes and the strip's button spins, then a toast says "Back online"
or "Still can't reach Living Room" with its own Try again.

One offline strip (`OfflineStrip`) is used everywhere it's needed (Home,
Downloads, Search): amber icon, `warning` at 8 % with a 30 % border, "You're
offline", one sentence, optional Try again. Its `title`, `busy-title` and
`icon` (and the button's `action`) can be set for another amber notice of the same kind ("Couldn't
refresh Home", "Download limit reached" with Change limit), and `open-room` makes it open its height as it appears; Try again checks the server in place. The promise is worded the
same everywhere: "What you watch syncs when your server is back." The
Library's offline state is its empty state with the icon in amber.

Rail badges (downloads running, the Watch Together group's state) are one
style: an 8 px dot ringed with 2 px of the ground at the icon's top right.
Seerr requests that wait for this account's answer put their number there
instead (`RailCount`): 12 / 700 on a `warning` pill with the same ring, "99+"
at most, and in words in the tooltip. The Requests tab then says "Requests · 3
waiting" instead of how many there are.

### Toasts
Bottom centre, glass, stacked (`ui/toasts.slint`). Three kinds: success (green
check), a neutral notice (grey info icon: "You left the group"), error (red
alert, red border). Each has a close button, and one action may sit before it as
a compact ghost button ("Try again"). Text wraps to four lines, at most 560 px
wide. Screen readers read a toast as text, announced politely when it appears.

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
  items to your trackers"), and the newest word on how something stands ("Back
  online" ends "Still can't reach your server"). It has its whole time again,
  and comes to the front.
- **Closing**: the button, Delete on the keyboard, or pulling it down by 45 px or
  with a flick.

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
turns it on again), Reset settings,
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
A request that couldn't reach Seerr before Kuragari quit goes out at the next
start.

### Card actions menu
Right-click a card, or press the Menu key, Shift+F10 or Shift+Enter on the focused
one (Home, Library, Details, the Calendar's week and month, Search's library results, everything on AniList's
tabs, Discover and Browse), for a short menu (`ui/card-menu.slint`, one per screen; server
side in `src/card_menu.rs`). It is the shared panel and rows of every
pop-up menu (`MenuPanel` and `MenuRow` in `ui/menu.slint`):
288 px on `glass-strong`, 12 px corners, hairline, soft shadow, 4 px inside
it, 36 px rows with a 16 px icon and the action in 14 / 500 `text`. A menu
that picks a value ticks the one that is set. The card's
title heads it in 12 / 600 secondary, since the keyboard opens it away
from the pointer (over the artwork's top left; the pointer opens it where
it is; it always stays inside the window).

Only what applies is listed, in this order: Play (or "Resume from 62%"), Play from start
(what was started; not a show),
Mark watched / Mark unwatched, Add to favourites / Remove from favourites
(films, shows and collections; not offline), Download (films and episodes; "Show in Downloads" once one is there; "Download all episodes" for a show, which adds what is left and offers Undo), Remove from Continue Watching (that row
only), Open details (not on an extra; an episode's opens its show, at that episode;
"Open" for folders and collections), Request (Home's Seerr cards that can be requested), Edit AniList entry or Edit Simkl entry (cards of that service). A card
with nothing to offer opens no menu.

Changes are optimistic: the card changes at once and goes back, with an
error toast, if the server says no. Mark watched on something that plays
offers Undo ("Marked Dune as watched"; a series offers it for both marks), which puts back the resume point
it had (on the details page only when there was one); Remove from Continue Watching offers Undo the same way, and so do
both favourites actions ("Added Dune to your favourites"). Cards carry no
heart: the menu and Home's row say it. Jellyfin
has no "hide from resume" call: removing sets the resume point to 0.

Keys: Up and Down move the ring (the shared `FocusRing`, inside the row),
Home and End jump, Enter or Space picks, Esc or Tab closes, and focus goes
back where it was (the card, or the screen's arrow ring). The pointer
lights the row it is on.

### Downloads: menu and select mode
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

### Downloads: where a download is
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

### Downloads: Requests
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

Only what the account may do is there: Approve and Decline while it waits,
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

### Library
Poster grid under a sticky glass bar: the library name with its count in
secondary ("Movies  312", "48 of 312" while filtered), the filter tags, and the
sort-and-filter menu on the right, labelled with the order and its
direction ("Date added · Newest"). Under 760 px of panel (the same
breakpoint as the page edge) the tokens drop to a second line and the bar
grows from 72 to 84 px. The title lines up with the grid edge. The grid's
right padding has no rail in it.

Card second lines follow the order: the year for Title, "Added 3 days
ago", "12 Mar 2021", "2021 · Rated 7.8", "Watched 2 weeks ago".

After the last row a quiet caption gives the count ("312 movies", "48 of
312 movies"). While there is more, the row keeps its room and shows
"Loading more…" with the spinner as a page loads.

Filters that leave nothing say "Nothing here matches" and name them
("No match for Unwatched · 1990s together"), with "Remove 1990s" (the
last pick that is alone in its group) beside "Clear filters". Clearing
several filters at once offers them back in a toast ("Filters cleared",
Undo). A sort or filter change that fails is taken back: the bar returns
to the picks the posters still show, and an amber strip (Home's stale
look, at most 720 px wide) says "Couldn't apply that change" over "These
are the earlier results." and the reason, with Try again, which applies
the change again. Over a full-page error the menu button dims to 40 % and
doesn't open. The button's badge counts picks, one per token.

Keys: as on Home, plus F opens the menu, Up from the first row (or Tab)
reaches its button and Down comes back. Home, End, PageUp and PageDown
move the ring with the page. The focused poster shows its Watch shade
("Watch · Space"). The ringed poster holds real keyboard focus, so a
screen reader reads it as the ring moves, and it is the grid's one Tab
stop. While sorted by title (either way round), a letter key goes to the first
title with it, as Jellyfin sorts it: "The Matrix" is under M. That title's row
lands under the bar with the ring on it, and everything before it is there to
scroll up to. F stays the menu's key, so Shift+F goes to F, and P is a letter
here, so only Space plays. A letter nothing starts with leaves the grid where
it is and says so in a toast ("Nothing here starts with X"). End goes to the
very last title in the same way, whatever the order, and shows no ring that
wasn't there. Scrolling, an
arrow, Esc or opening a menu calls off a jump still loading. Hovered or focused, a title cut short shows in full on two lines
over the subtitle. The first arrow press shows the keys once in a glass
pill at the bottom of the window ("Enter opens · Space plays · A to Z jumps · F sorts and filters ·
Esc hides · ? shows this"), which fades after 6 s (held while the pointer
is on it); ? brings it back. Calendar and the AniList lists show the same
pill with their own keys. The filter tokens' close mark is
`text-secondary` at rest (3:1 on `fill-1`) and `text` lit. "Couldn't load
Movies" draws its alert in `danger`, as Home's does.

### Top bar of a list
Library, the Calendar, Lists, Browse and Downloads have
the same bar: the title on the left, the filters that are on as removable
tags, and the Sort and filter button at the far right. The tags
(`FilterTags`, `ui/filter-tags.slint`) are 24 px pills on `fill-1` with a
close mark that brightens on hover. Clicking one takes that filter off, and
the keys go back to the screen; past what fits, a "+3" tag opens the menu.
They say why a list is short, so no notice line repeats it. Where the bar has
no room beside its title or tabs (less than 190 px) they get a line of their
own, 24 px with 8 px over it, and the bar grows by it (200 ms, out quint).
Search keeps the button beside its field, which is what it narrows.

### Sort and filter menu
One button opens a panel (`ui/filter-menu.slint`, state in
`src/filters.rs`), used by Library, Search and Downloads and meant for any
list that needs narrowing.

- Button: a 32 px chip with the filter icon, the current order ("Date
  added", or "Filter" where nothing sorts; Library adds the direction,
  "Date added · Newest") and a chevron. Beside Search's large field it is
  as tall as the field, 48 px (`large`). While a filter is on it turns
  `accent-soft` with an accent count badge. It is a Tab stop, with
  its tooltip under it, where the panel opens.
- Panel: 340 to 380 px on `glass-strong`, 12 px corners, right edge on the
  button's (left edge beside the search field). Groups stack with their
  title in 13 / 600 secondary; chips fill an even grid (2 to 4 across).
  "Sort by" carries a two-way switch for the direction in words ("Newest
  first", "A to Z"). Long groups (genres) show 9 and "Show all 17".
  A footer says "Showing everything" or "2 filters on" beside "Clear
  filters", which keeps the order.
- Colour: the accent only marks picks that hide something. The order and
  the "All" / "Any" defaults light in grey (`fill-3`). Multi-choice picks
  carry a check, and the group title gets "2 selected" (or "Must have
  both" for Quality, where both must match).
- Library's "Show" (Everything / Favourites) comes after "Watched".
- Picks apply at once, and are remembered per screen (per library for
  Library). Keys: arrows or Tab move a focus ring, Enter or Space picks,
  Esc closes.

### Details
A banner up to 480 px tall, fading left and down into the plain page
background (`bg`); no artwork sits behind the sections below it. The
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
score turn white on hover, and a click or Enter opens its page on AniList; the
tooltip doesn't say so. Under 540 px of info column it is
left to the Details panel. An original story is named in that panel alone, where
every title has the line "Based on", with the kind of work and its name.

An airing anime (AniList) adds one more pill of the same kind: a clock,
"Episode 8 airs" in 500 secondary, the countdown ("in 3 days", "tomorrow",
"in 5 h") in 600, then "· Sat 18:30" in 500 secondary. Within a day the
countdown and clock turn `accent`. It sits with the tracker pills when the
row has room, otherwise on its own line right under them.

Below the head (after Episodes on a series), each hidden while empty:
- **Cast & crew:** "Directed by · Written by" line, then 96 px round
  headshots (initials without one) with name and role, scrolling sideways
  with the poster rows' paging arrows. A face opens that person's page
  (below): it zooms and presses like a poster and is a Tab stop with a round
  ring. Offline, or without a person on the server, it's only a face.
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
- **Collection** (movies): the collection name and "2 of 4 in your
  library", then its films in release order. The open film has a 2 px
  light ring (not the accent: that is keyboard focus) and "This movie".
  Films the library lacks are dimmed to 42 % with a quiet Request button
  (only the button requests; the cover opens the film's page, "Page of a
  title you don't have"), or an accent "Requested" pill.
- **More like this:** a standard poster row. Both rows' posters have the
  card actions menu.
- **Details:** label over value in 3 / 2 / 1 columns, each cell under a
  hairline.

Actions wrap group by group as the column narrows, never cutting a
label: Play / Resume ("Resume from 55:20"), Version (several files, below), From start (a started movie) or
Rewatch (a finished title, below), Rate, then the
tools: Download ("Downloading 38%" while it runs, "Download again" with the Try again
arrow when the server has a newer file, which its tooltip says; a series has its own,
below), Mark watched (a check in
a circle), Trailer (the film), the heart, and what is set once (the sliders). When they all fit on one row they are named
secondary buttons; otherwise they become 50 px outlined icon buttons
whose tooltips name them and their key. Download has a 2 px progress
line along its bottom while it runs, named or not (`DownloadBar`, also under the mark on an
episode's picture). A series' Download keeps its name
(in the narrowest windows it is an icon too). Mark watched on a started movie
asks first, in place of the tools ("This
forgets where you stopped."). Keys on the page: P or Space plays, R rates, M opens Fix
match, V opens the versions, W marks watched, F adds to or takes out of favourites, D downloads, [ and ] step seasons, N goes to the episode the
page was opened at, or the next one to watch (its card takes focus and scrolls into view). Closing the Rate sheet gives
focus back to Rate; a saved rating pops the star in and a toast says
it's on its way to the trackers. Episode cards, the cast's faces and arrows, "More" and the collection and
similar cards are Tab stops; on an episode W and D work on it, and Shift+W
marks it and all before it watched.

Trailer is only there when the title has one. A file on the server plays in
Kuragari; a link opens the browser, which its tooltip says. It is dimmed offline, and
loses its name before the other tools do.

The heart (films and shows) is always the 50 px icon, also among named
buttons: an outline, or filled in the accent with the active fill once the
title is in Jellyfin's favourites, popping in from 60 % (240 ms) like a
rating's star. It changes at once, without a toast, and goes back with an
error toast if the server says no. Offline it is dimmed. Episodes and
seasons have none.

**Hide spoilers** (Settings > Appearance): an episode you haven't started
shows a heavily blurred copy of its still, "Episode 3" for its title and no
summary, with no notice in their place, on its card (also in Downloads). Its
own page, and on the iPhone the sheet from "Episode Details", show all of it
at once: who opens them wants to read them. Where a line names it after its
number ("S2 · E5 · Low Water"), the name is left out: the Home banner and
cards, search, the Calendar, a series' "Up next" line and Next episode, and
the player's Up next card and list. A poster card of an episode takes the
show's name. Artwork that belongs to the show stays sharp. The number,
length and hover are as usual. Once it's started or marked watched the sharp
still fades up over the blur (240 ms); marked unwatched, it goes at once
(`Spoilers`, `SpoilerImage`, `images::blurred`). The `safe-` fields in
`ui/state.slint` hold what to show instead.

What is set once, if ever, is behind the 50 px sliders icon at the end, also
among named buttons: "More for this show" or "More for this movie". For a show,
its menu starts with "What to skip in this show." and a row each for intros,
recaps, credits and previews with the choice on the right; a row opens "As in
Settings" (with what that is), "Never skip", "Show a skip button" and "Skip
automatically", and a pick goes back to the list. Any choice of its own lights
the icon in the accent and adds "Use Settings for all". Parts set in the player
follow under "Set by you while watching", one row each with "Remove" (and Undo).
Last, under a line, are Fix match and Manage on Seerr, with "1 waiting" on the
right while a request there waits for this account's answer, and Open in. That
leads to the title's web pages on AniList, MyAnimeList, Simkl and Seerr, each
with its logo (Seerr with its list), as far as they are connected and have it. A
single one is named instead: "Open in Simkl". Delete from server
stands by itself at the very end, in `danger`, for an account that Jellyfin lets
delete the title. A movie has only what is under the line, so without any of it it
has no sliders. Every row has its icon: a note, a clock going back, rolling lines
and an eye for the four parts, the sliders for "Use Settings for all", a part
between two ends for what was set in the player, the magnifier for Fix match, a
list for Manage on Seerr, the arrow out of a box for Open in and the bin for Delete.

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

**Version** shows only when the server has more than one file for the title:
"Version · 2160p", with the layers icon. Its menu is the choice menu at 420 px, largest
picture first: the version's name, and on the right what tells it apart ("4K ·
HDR10 · 62.0 GB", the resolution left out when the name is just that, "Downloaded"
last). When a name is too long for that, the details go under the names. The button changes at once; badges, file facts and the resume point
follow. On a series it is about the episode Play starts, which its tooltip names, and the
pick holds for the show's other episodes. The button cuts a name at 24
characters; the menu has more room.

**Mark watched** on a series marks its one season at once; with more it opens
the same menu as Download: "All seasons" (Specials aside), each season, then
Specials, with what is left on the right ("4 left", "10 episodes"). A finished
season is quiet and says "Watched". Once every season is watched the button
reads "Mark unwatched", its icon in the accent, and the menu does that. An
episode's card has the card actions menu (right-click, Menu key or Shift+F10):
Play, Mark watched, Mark watched up to here (only while one before it is
left; Specials aside) and Mark Season 2 watched (or unwatched). The cards and
season checks change at once. The toast ("Marked 14 episodes as watched, up to
S2 · E4") offers Undo for 8 s instead of asking first: it puts every episode
back as it was, resume points too.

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

An episode opened from anywhere (Continue Watching, Next Up, Recently
Added, search, the calendar, the player) opens its series: its season is
picked, the page scrolls its card to the middle of the window, and the
card gets a 2 px light ring 3 px outside the still (`text`, not the
accent: that is keyboard focus). The ring stays until something plays or
the series is opened again. Only Settings' "Clicking an episode: Opens details"
shows an episode on a page of its own, from the series page.

A page that can't load says why in its place ("Couldn't load this
title", the reason naming the server) with Try again; a season
that can't load says so in place of its episodes, with Try again.
While a series loads, its season chips and a row of episodes show as
placeholders.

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

The request sheet (`ui/request-sheet.slint`), "Dune on Seerr", is the one window for
a title there, whether the library has it or not. It has a show's seasons, then
"Video quality": a `ChoiceRow` with "Seerr's default" first ("Usually
HD-1080p.") and then the profiles of the Radarr or Sonarr that gets the
request. It never holds up a request: until the profiles load, or if they
can't, the row is only a line saying so and the default goes out. For a
show Seerr has seen in Sonarr the line says that it keeps its quality
there, since a request can't change it. While a sheet is open, another
title's sheet waits for it to close. A movie's sheet is only the quality, and Enter requests. With
"Ask for the quality of movies" off (Settings > Seerr), or only
one profile in Radarr, a movie is requested at once. "Seasons ticked at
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
seasons. Opening the picker again before a request is in sends it straight
away, and the seasons load when it's done.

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

"Show missing titles in the library" (Settings > Seerr)
takes away what Seerr adds to these pages: the button above, the
films a collection row lacks and "Not in your library" on a person's page. The row then counts only what you have ("2
films"), and goes when that is one film.

Watch Together's sheet: groups to join first; Create is primary only when
there are none. The spinner sits on the button pressed (Create or that
group's Join). In the player, Enter on a group asks first ("Join and
switch"); a second Enter joins. In a group, the title is the group's name
beside the two-people mark; members list you first, "(you)", each with
their initial; a big group scrolls so Leave and Done stay in view. L
leaves. Errors are one plain sentence naming the server, with Try again
(or Sign in when the session has ended); a failed list shows only that,
in the list's place, and Refresh steps aside. With groups listed, Enter
in the empty name field moves to the first group rather than creating
one.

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

When a tracking service knows the title, a secondary "Rate" button (outline
star) joins the actions; once rated it reads "Rated 8/10" with a filled
star. It opens
the Rate sheet: a centred `surface-raised` panel (500 px) with ten equal
44 px score steps. Steps up to the score (or the pointer) tint
`accent-soft` with accent numbers; the score itself is solid `brand`.
Under them "8/10" and its word in accent ("Very good"; 1 Appalling to 10
Masterpiece). Then one ticked row per tracker: the service, its scope
("Whole show" on Simkl, "Season 2 · <AniList title>" on AniList and
MyAnimeList, which score each season) and the score there now ("7/10" on Simkl, "73/100" on
AniList whatever the sheet's scale, "Not rated", or "73/100 · waiting to sync"
while it's queued). "Clear rating" sits bottom
left when something is rated; it asks first in place of the buttons
("Remove the rating from Simkl and AniList?", Keep it / Remove rating).
Cancel and "Save 8/10" bottom right; with no service ticked a line says
"Tick at least one service to save", and a save that can't go out says
why in red there, keeping the sheet open. Keys: 1 to 9, 0 for 10, arrows
step, Enter saves, Esc closes; Tab moves over the service rows (Space
ticks) and the buttons. It moves like the other sheets, and a picked
score pulses once (1.08 to 1, 240 ms).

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

When nobody answered that on the Up next card, it is asked once more on the page
the player closes onto, in the rating offer's place and before it
(`ui/next-season-card.slint`): the poster, "Request season 3 of Meridian?", "2
episodes left in season 2", "Request" (primary) and "No thanks" (ghost). Either
answer is for good. Playing something else is no answer: it asks once more with
the next episode, or on the page again after the last one, and then no more.
"Automatic" asks nothing: the
Undo toast of a request comes up instead. The cards in that corner share one
frame (`ui/corner-card.slint`) and show one at a time.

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

### Person
Opened from a face in Cast & crew (`ui/person.slint`). The clicked photo
(144 px round, 96 px under 760 px) and the name show at once; the birth and
death line and a biography clamped like a title's follow. Then two poster
grids with their counts, laid out like the AniList lists:
- **In your library:** every movie and series with them, newest first, also
  shows they only guest in. "2021 · Elena Marsh" names the part once Seerr
  has answered.
- **Not in your library:** what Seerr can request, best known first, 60 at
  most ("The 60 best known"). Posters are dimmed as in a collection; talk
  shows, news and appearances as themselves are left out. Hidden without
  Seerr and while "Show missing titles in the library" is off.

One arrow-key ring covers both grids: Enter opens, Space or P plays, the Menu key
opens the card menu, R requests (Enter never does: it opens a missing
title's own page). While Seerr looks, a small spinner
says so under the library; if it fails, one line and Try again, and the
library stays. Scrolled past the photo, the name moves into a solid bar
beside Back.

### Lists
The user's lists on every service in one: reached from the rail's list icon
(Ctrl+L) while one is connected; the icon stays lit in Browse and in the
search. With one service connected it has that one's titles. Statuses have
AniList's names. An anime on both is one card, as AniList has it; no mark says
that the two differ. When one service doesn't answer, its notice line stands
above the other's titles, and only when neither did is there an error panel. The
first load waits for both, so titles don't push each other around. Discover
joins both: anime rows from AniList, movies and shows from Simkl, in the order
set in Settings > Home and Discover > Discover rows. With every row off, the links stay
over "No rows to show" and a "Choose rows" button.

Search (Ctrl+F) opens the app's Search, which goes through the user's lists and
both services too.

A sticky glass bar as in Library and Calendar: "Lists" in the title style with
the line "mia on AniList and Simkl · 8 of 11 in your library" beside it in
secondary, and on the right a compact "Search" (Ctrl+F), which opens Browse with its search field ready, and a
compact Refresh (F5 / Ctrl+R). Under it,
one chip per status with its count (Watching, Planning, Completed,
Paused, Dropped; empty lists get no chip, Watching always does; the
counts drop whenever the whole row wouldn't fit), the filter tags, and at the
far right the shared filter menu (src/filters.rs `lists_menu`): "Sort by"
(Last updated / Title / Your score / Average score / Progress, with a
direction) and "Show"
(Everything / In your library / Not in your library), with Simkl "Type" (All /
Movies / Shows / Anime) and with both services "From" (Both / AniList /
Simkl), remembered between visits. Notice lines in the bar: a matching problem or a refresh that
failed ("Couldn't refresh your AniList titles. They are from 21:04.") with
Try again.
Keys: arrows walk one gliding focus ring over both grids, Enter opens a
title (a missing one on its own page; it never requests), Space or P
plays, R requests, Esc hides the ring, PageUp / PageDown and Home / End
carry the ring with the page; [ and ] switch lists, F opens the menu.
Nothing in this bar has a hover hint: they opened over the chips beside
them. The keys are in the ? sheet and the first-arrow pill. The menu
button says the order and its direction ("Last updated · Newest"). The
first arrow press shows the keys once in Library's key pill ("Enter opens
· Space plays · R requests · [ ] switches lists · F filters · Esc hides").
Switching lists lights the chip at once, fades the old list out (110 ms) and the new one in over 180 ms as it slides 12 px from
its chip's side; "Not in your library" waves in two steps after the half
above it, and menu picks use Library's short wave.

Each list is two poster grids at library card size: "In your library"
(the posters open and play like anywhere else; the line under the title
is "S2 · Ep 5 of 12", "Rewatching · Ep 2 of 12", "2025 · Airing" or
"2019", with your score in its bubble on the cover; sorting by your score
starts the lines of titles without one with "Not rated"; sorting by the average needs no
extra line, the bubble has it) and
"Not in your library" (progress reads "Watched 4 of 12"): covers as bright as the
others and without a Request button, since the page is about your lists. The
section head says they are missing, and one that was asked for has the accent
"Requested" pill. R, "Request" in the card's menu and the title's own page ask
Seerr. With Seerr off the section head says "Connect Seerr to request these.
Set up Seerr" and the menu has no Request. A
failed load shows "Couldn't load your lists" with the reason, "Try
again", and "Settings" when a sign-in there puts it right; an empty list
offers Discover.

A card the library lacks opens its own page on click or Enter ("Anime
page" below); that never asks Seerr by itself.

While a list mixes kinds each card's line names its own ("Show ·
Watched 23 of 62", "2026 · Movie"); a show counts all its seasons, so its
progress reads "Watched", never "Ep".

The last chip, "Discover" with a compass, sits after a hairline divider and
stays in view when the status chips scroll. It swaps the grids for Home's
card rows (posters running to the window edge, paging arrows, not dimmed):
"This season · Fall 2026" (AniList's most popular of the season; seasons
go by quarter, January to March is Winter), "Trending on AniList", "For
you" (recommendations for the user's highest-scored titles, or their
latest Completed and Watching ones when few are scored; anything on a
list, voted down or adult is left out), "Coming next season · Winter
2027", "Top rated" and "Popular movies". Over them a wrapping strip of
link chips (36 px, a chevron, never selected) goes straight to a season
or list in Browse: the last, this and the next season by name, Top rated,
Popular movies, All anime. Every row but For you has "See all ›" in the
accent after its title, which opens the same list there. The summary
line becomes "Fall 2026 season", Refresh spins for Discover's load, and the
filter menu hides (its room stays, so the chips don't shift). It slides in
from the right like the next list; ] from the last list reaches it and [
leaves it. The arrow-key ring walks only the list grids: on Discover Tab
walks the links and the cards (Enter opens, R requests) and the paging
arrows scroll the rows. Every title,
here, on the lists, in Browse and in an anime page's rows, has AniList's
average in the score bubble (see Shape). Titles in
the library carry the "In library" pill; the rest have no button here
either, and are requested as on the lists.
Subtitles end with the list a title is on ("On Planning", "Watching",
"Completed"); For you cards read "Like Frieren · 2023". A title on no list
gets a round 30 px glass button top right on hover, a bookmark that turns
brand on hover with the tooltip "Add to Planning"; it spins while saving,
then goes, and the subtitle gains "On Planning". Loading shows two rows of
poster skeletons with title bars; when For you can't be picked its place
holds the "For you" head and a line saying to score or finish a few
titles; a row AniList didn't answer is left out with a note in the bar's notice
line (Try again).

Simkl's rows are ones that fit it: "Trending movies /
shows / anime on Simkl" (its rules ask for its name there), "For you" (what the pages of the user's best
rated titles suggest; the same exclusions), "Coming soon" (the seven of
each kind most people wait for, soonest first: "24 Dec · Movie", "3 Jan ·
Season 2") and "Top rated", which takes turns between the three so none
has the start to itself. The links are Trending, Top rated, Popular movies,
Popular shows and Popular anime. Coming soon has no "See all": Simkl can't
list it. The bookmark says "Add to Plan to watch".

### Browse
Opened from Search in Lists, Discover's links, a row's "See all" or a genre on
a title's page; Back returns there, and the rail keeps Lists lit. A sticky glass
bar like the lists': the season as the title ("Fall 2026", "2026", "Top
rated", "Trending", "All anime") with "From AniList" beside it in
secondary, and on the right "This season" ‹ › as in Calendar (hidden
while it is the one showing; the arrows dim at 1960 and next year). Under it the chips
Movies, Shows and Anime (while Simkl is connected) and past a hairline Any season, Winter, Spring, Summer, Fall, the filter tags, and at the far
right the filter menu (`browse_menu`): Sort by (Popularity, Trending, Score, Release date,
Title), Show (Everything / Not on my lists), Format, Genre and Year. A
season always has a year: picking one from All anime takes this year, and
clearing the year clears it. The menu button names the
order, and its direction only when turned around. The year is part of the
title, so the menu's badge doesn't count it and "Clear filters" leaves it. Sorting by
score needs no extra line: the bubble has it. Nothing here is remembered between
visits: each link opens what it says.
The grid is Library's: cards as in Discover, not dimmed (most are
missing), the next 40 read on within 900 px of the end with "Loading
more…". Another season or filter keeps the old posters at 45 %, taking no
clicks, until the new ones wave in. States: skeletons; "Couldn't load
Fall 2026" or "Couldn't load more" with Try again; "Nothing here
matches" naming the filters, with Clear filters; "Nothing announced yet".
The search field (`ui/search-field.slint`, 280 px, "Search AniList") sits
between "From AniList" and the season stepper and is the app's one search over
all of AniList. "From AniList" gives way before it does. Under 820 px of panel
it is a search icon that opens the field over the whole head row; its x
clears it, then closes it. Typing leaves the season (a search covers every year), orders by "Best
match", which is in the menu only while searching, and keeps the other
filters; a season, year or order picked after that narrows the search.
Emptying the field goes back to the season and order before it. AniList is
asked 500 ms after the last letter; until the answer comes the old posters
dim as for a new season and the field spins. States: "No anime found" with
what to try; "Nothing here matches" naming the search, the filters and the
season, with Search all years and Clear filters; "Couldn't search AniList".
Keys as on the lists, with [ and ] for the season (or year) and T for
this season. Ctrl+F goes to the search field; there Down or Enter moves onto
the posters, Up from their first row returns, and Esc clears it, then leaves
it. The bar's buttons have tooltips, with their keys.

Simkl has no seasons to step through, so there the chips are Movies, Shows
and Anime, always one of them, and the stepper is gone ([ and ] change the
type). The title says order and type ("Trending movies on Simkl", which then
leaves out "From Simkl", "Popular anime", "Top rated shows"). The menu has Trending, Popularity, Score and Release
date, each one way only, the genres Simkl has for that type, and Format for
anime. Changing type keeps the order, and the genre and year where the new
type has them. Simkl searches one type at a time, so the field says which
("Search movies on Simkl") and stays open while the type changes, with the
same text. With AniList connected too, anime is AniList's: the Anime chip opens
its Browse in this one's place, Movies and Shows lead back, the search text
goes along and each keeps its filters. Search opens the kind picked last. Simkl takes no filters with a search, so the menu then offers
only Show.

### Anime page
An anime the library lacks opens on the Details screen (from the lists,
Discover, Browse, the Calendar, or another anime's page), filled from
AniList: same head, poster handoff and arrival. Meta "2026 · TV · Airing
· 24 episodes · ★ 8.4", the AniList pill and the airing pill. Actions:
Request (primary, R; the accent-soft "Requested" once sent; none with
Seerr off, and "Open in library" if the library has it by now), Add to
Planning until it is on a list, Trailer, AniList, Seerr (while connected) and
Simkl (these four open the browser). Too narrow, Add to Planning and Trailer
become outlined icon buttons, and last the websites, which would look the same,
become one, whose menu names them.
The Seerr button opens the title's page on the user's own Seerr. Seerr is asked
for it first, by its TMDB id or else by name, and the button is busy for at most
4 seconds. If Seerr doesn't have it, its search opens with the title filled in.
Nothing opens once the page was left.
It is an anime's one page: a title of Simkl's opens it too, so Simkl's own page
is only for movies and shows, for anime while AniList doesn't answer, and with
Anime set to Only Simkl. Where it stands on Simkl is a pill beside AniList's,
unless anime is only on AniList. The Simkl button comes last because it can fade
in a moment after the page, while Simkl is asked. When the services cut a show up
differently, a title of Simkl's opens at the part the user is at, and one caption
line under the buttons says so. Simkl's pill is then about the whole entry and
opens it on Simkl. An anime Simkl has no entry for has a Simkl button that goes to the
closest one, which its tooltip says. Under the description the genres as chips, each
opening Browse. Then "Where to watch" (streaming sites, open the
browser), "Characters & voices" (the cast row: character over voice
actor), "People you follow" (as on Details), "Related" (the franchise: "Prequel · 2023 · Completed", prequels
and sequels first), "More like this" and Details (studio, season, aired,
length, source, score, other titles, tags without spoilers). Cards in
both rows open, play, request and plan as in Discover. The last eight
pages are kept for half an hour, so Back is instant.

### Page of a title you don't have
What a Seerr cover opens (Home's rows, Search, a person's page, a
collection): the page Lists has for the title, so there is no setting for it.
"Anime" (Settings > Tracking) decides whether AniList or Simkl has anime, everything else
is Simkl's, and the other service fills in for one that lacks the title or
doesn't answer. AniList opens the Anime page, a show at its first season.
Otherwise the same page is filled from Simkl: meta
"2026 · Series · Airing · TV-14 · 24 episodes · ★ 8.4", Simkl's pill (it
opens the list editor), Request, Add to Plan to watch until it is on a list,
Trailer, Simkl, Seerr as on the Anime page, and AniList for anime,
"Related" for anime, "More like this" and Details. The genres are
chips that open Simkl's Browse, or a line in Details when Simkl can't filter by
one of them. With neither service
it holds what Seerr knows: no pill, trailer or rows, and the last button is
Seerr. Cards open, play and request as on the Anime page.

### Search
One search field at the top with the filter menu beside it (Show: all,
in library, to request; Type: movies or shows); results split into "In
your library" (Jellyfin), "On your lists", "Request" (Seerr), "On AniList"
and "On Simkl", the first and third with their count, small and grey after the heading
(`SectionHead`, as on Lists and a person's page). Results keep the order they match in, so Search
has no sort. With "Show Seerr results in search" off (Settings >
Requests) Search is as if Seerr weren't connected: no
Request section, no Show filter, and "Search your library" in the field.

- Library results say what they are ("Movie · 2023", "Series · 2016").
- Request uses the same request cards as Home (quiet glass Request on the
  art, and status pills: "Partly in library", "Requested", "On its way");
  the cover opens the title's page. Titles already on the server are left out of
  it when "In your library" lists them; a show with some seasons on the
  server can still be requested. "No matches" waits until Seerr has
  answered too (not offline, where the downloads are the answer).
- "Request" leaves out the titles that "In your library" shows and that have
  nothing to request, compared by ID. Under its heading one line in
  `text-secondary` says how many ("1 title hidden because it's in your library"),
  with a compact ghost "Show" after it (at the end of the row on the iPhone). Show
  puts their covers first in the grid and turns into "Hide", and the line into
  "1 title from your library". The section shows
  with only that line too. Another search hides them again. When only the show's
  name found something, a line under the heading says so, above that one.
- "On your lists" stands between them: one row, to the window's edge and with posters as wide as in the grids, of at
  most 20 matches on the user's lists that the library lacks. It
  comes from the lists as they are loaded and changes with the library's
  results, never before them. Its covers have no Request button, as on the
  lists; R, the card's menu and the title's own page ask Seerr. Its titles
  aren't under "Request" again. The
  "Show" filter's "In library" hides it.
- "On AniList" and "On Simkl" come last: their catalogues, as Browse's cards
  (the line starts with the kind, "Show · 2019"). With "Separate AniList and
  Simkl" off they are one section, "On AniList and Simkl", with each title once.
  They are asked 500 ms after the last letter; the titles before dim to 45 %
  meanwhile, and with none yet a row of placeholders stands there. In
  one section, a service that takes 1.5 s longer than the other has its titles
  added at the end. One that failed has a notice line under the heading with
  Try again; offline both stay quiet. Titles that the library has are in them
  too, with the "In library" pill: a wrong match must not hide a title. Those
  on the lists or under "Request" aren't in them again.
- The order of the sections is the user's (Settings > Home and Discover >
  Search results). A grid with sections under it shows two rows and a button
  for the rest ("Show all 24", "Show more"); the last one reads on as it is
  scrolled. Whatever stands higher keeps a title that two sections have.
- Offline, Search covers the finished downloads: the offline strip says so
  above the results, the section is "In your downloads" and the field
  says "Search your downloads". A show ("Series · 6 episodes") opens its
  page on Downloaded; a movie or episode plays. The strip pushes the
  results down as it opens and they follow it as it folds. The server is
  still asked on each search, and its results take over once it answers.
- Keys: `/` or Ctrl+F from anywhere; Down or Enter moves into the
  results, arrows move across the sections, E edits a title's list entry, Enter opens, Space or P plays,
  R requests (Enter never does: it opens the page, as a click on the cover
  does), Esc goes back to the field and, in the
  field, clears it. Tab reaches the clear button.
- With the field empty: up to five recent searches (searches you went on
  with) that run again on click, each with a forget button, then a line
  on the keys. The empty, no-results and error states are centred under
  the field, as in every other screen.

### Calendar
Reached from the rail (after Search). One schedule of what airs or
arrives: AniList episodes of followed anime, Jellyfin episodes and films
premiering in the library, and Seerr requests on their release dates.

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
  changes), and a source that failed with Try again. The arrows, Today, Week, Month and the menu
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
  on `brand` within the hour, "Aired", "New episode" (a library show's date
  without a time) or "Time TBA". The time steps up over the Play button.
  A season's last episode adds "Finale" with a small flag beside the time, or
  above it where the poster is too narrow for both. AniList says which that is
  for anime and Simkl for other shows. Without them there is no mark: what
  Jellyfin and Seerr have of a season can be just what is known so far.
  Days gone by are dimmed to 62 %. Empty days say "Nothing scheduled"
  in `text-secondary` ("Nothing matches the filters" while filters are on);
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
  offers Clear filters.
- Keys: arrows move one gliding focus ring as on the other poster
  screens, starting at today (or at the top of the view when today isn't in
  it): in the week Left / Right walk the posters
  and Up / Down go a row, then to the next or previous day; in the month
  Up / Down walk a cell's lines, then a week, and Left / Right go day to
  day. Tab / Shift+Tab walk the entries of the week (month) in order,
  then the page's buttons. Enter opens, Space or P
  plays a library episode (opens anything else), Esc clears. [ and ] go to
  the previous or next week (month),
  T today, W / M switch view, F opens the menu. The first arrow press
  shows these once in Library's key pill ("Enter opens · Space plays ·
  [ ] changes week · T today · F filters · Esc hides").
- Clicking an entry opens its title (the page of a title you don't have when
  the library lacks it).

### Player
- Video fills the window on `#000`.
- Top bar: the same back button as on the pages (`FloatingBack`), then the title (18 px) over the episode line.
  Watch Together sits top right: a quiet icon when you're alone, an
  accent-bordered button ("Friday movie night · 3 watching") in a group.
- Transport: solid glyphs in `text` with softly rounded corners and no
  discs behind them (`TransportIcon`), evenly spaced, so they carry over
  any picture. Play/pause leads by size alone: a 34 px glyph in a 52 px
  target, the others 26 px in 44 px. The jump buttons show their length
  inside a circular arrow (back uses the short jump, forward the long one,
  both from Settings). The double arrows step chapters and only show for a
  file that has them. Hover is a `fill-3` square, as on every icon button. The buttons on the right
  keep the app's line icons: they open things, the solid ones move the
  video.
- Narrow windows drop what another place offers too: under 780 px the
  volume slider and speed (in the settings menu), under 620 px the chapter
  buttons (PgUp / PgDn), under 520 px mute (M).
- Playback settings (O): one 380 px menu, 40 px rows of icon, name, and
  either the value with a chevron or a switch, under small headings
  (Playback, Picture, Sound and subtitles, More). The last row opens the
  key list. A row opens its choices in
  the same frame, with a back arrow in the header; picking returns to the
  list so the new value shows. Shaders add up, so that page stays. Sync
  pages step 50 ms, with the value in `accent` while it isn't 0; Enter
  keeps it and goes back, 0 sets it back to 0. A switch
  that is on tints its icon `accent`. The button carries the 2 px accent
  mark while the sleep timer runs. Speed, zoom, sleep timer, sync, audio
  output, shaders and the overlay live only here; autoplay, loudness and
  channels are the same settings as in Settings.
- Up next list (Q, episodes only): a 400 px list with the episode playing on
  top ("Now playing" in `accent`), then those after it: 96 px still, title,
  length, "Watched", progress. A click plays one from where it was left.
  The header says whether they play automatically. Hide spoilers blurs the
  stills of episodes not started.
- Performance overlay: a `glass` panel under the title, level with the HUD
  and drawn, like it, over the top scrim so its lines stay clear; updated once a
  second; it stays when the controls go.
- Ambient light: a 16×8 average of the picture, stretched over the window
  at 45 % behind the video, so its colours fall into the black bars. Only
  drawn while there are bars. Off by default.
- Every control (the speed chip included: a 44 px player button with the
  rate as its face; the seek bar, volume slider and Skip card too) is a
  Tab stop with the app's 2 px ring, a tooltip naming its action and key,
  shown on hover or focus, and an accessible label. Focused, the volume
  slider takes ←/→ (±5); the seek bar leaves the arrows to the player
  keys. Menu rows under the keyboard cursor take the same ring, inset 2 px.
- The audio and subtitles button carries a 2 px accent mark while
  subtitles show, and its tooltip names the tracks ("Japanese · English
  subtitles") on its second line; under 640 px that adds "Press ? for all
  keys".
- The audio and subtitle lists are each as wide as their longest row (160 to
  300 px; a longer name wraps to a second line, then is cut). Rows are
  measured at the picked weight, so a pick never changes the width. Where the
  two don't fit side by side they stack, or in a low window (under 520 px)
  share the width.
- A forced track carries a "Forced" badge at the right of its row, the same
  outline as the file-quality badges, so it stays put when a long name is cut.
  It is left out when the track's own title says "forced" along with something
  else; a title that says only that gives way to the badge.
- Seek-bar hover: the server's trickplay frame or one made from the video (192 px
  wide) over the chapter name and time; until the one for the pointer's place is
  there, the last one stays at 35 %. A lighter wash marks the track up to the
  pointer.
- Volume runs to the "Maximum volume" setting; past 100 % the fill turns
  accent with a tick at 100 %. Stepping up (wheel, ↑) stops at 100 %
  ("Volume 100% · up again to boost") until input pauses for 600 ms.
- Menus open above their button with right edges lined up, and take the
  arrow keys, Tab and Enter while open. The Skip and Up next cards step
  aside for any open menu and their countdowns wait; the Up next list says
  so. A list taller than the window has room for scrolls. Under 680 px the
  audio and subtitle lists stack, or, in windows under 520 px high, sit side
  by side, narrower.
- One HUD pill at a time for transient changes. Volume, speed and the
  audio and subtitle track show at the top centre; jumps show at the
  bottom centre, 20 px over the controls: keyboard jumps as
  "−10 s · 27:15", chapters by name, and after a jump of more than 30 s
  "Back to 27:25 · U" for 4 s. `,` and `.` step one frame while paused and
  need no words; while it plays the pill says "Pause to step by frame".
  The jump pill keeps that height with the
  controls hidden, and moves up over the seek bar's hover preview, a toast,
  and any menu, Skip or Up next card or centre status it would touch.
  Toasts are for things outside the player.
- Holding Space or the left mouse button for 400 ms plays at 2× until it's
  let go, then returns to the chosen speed (the speed chip keeps showing
  that one). The controls leave and the HUD keeps a badge up for the whole
  hold: the fast-forward icon and "2×". Other HUD messages take its place
  for their 1.4 s. A shorter press is still a click or tap, so Space pauses
  when it's let go; resuming acts on the press. Refused in a Watch
  Together group, with the usual notice.
- Loading, buffering and Watch Together waits show a spinner beside the
  text, once the wait has lasted 350 ms (a shorter one brings up neither
  the pill nor the controls). A failed or broken-off stream dims the
  picture (`#00000080`) and shows a centred panel with the reason in plain
  words naming the server, "Back" (Esc) and "Try again" (Enter; after a
  break-off "Try again from 27:25"); no other
  playback key acts while it shows. Buttons in the player carry no key
  caps; the `?` sheet lists the keys. The panel
  holds one lead action (primary, Enter) and one second choice (secondary)
  on the right, and at most one more way out apart on the left (ghost).
  When mpv couldn't open a server stream that wasn't already a transcode:
  "Open details" (other versions) | "Back" and "Try with transcoding",
  which asks the server again with direct play and direct stream off (Try
  again after it keeps transcoding). Not for downloads, offline or in a
  Watch Together group. When that isn't on offer retrying fails the same
  way, so Back leads: "Try again" | "Open details" and "Back". Offline or
  signed out: "Try again" | "Back". The audio / subtitle menu scrolls to
  keep the keyboard cursor in view.
- Up next: still with the countdown bar and "Play now" (Enter). It comes up
  over the last seconds of the episode, as many as "Up next countdown" says,
  and counts down to its end, where the next one starts with nothing in
  between. Pausing or buffering holds it with the video. "Stop after this"
  (Esc) puts the card away, says "Stops when this ends" and leaves the player
  at the end; seeking back out of the last seconds undoes that.
- Up next after the end, only when the episode ended through an automatic
  skip (the way back to the credits), or under an open menu, which hid the
  card: the second button is "Stop watching" (Esc, leaves the player), and
  under a hairline comes the trackers' confirmation for the episode that just
  ended, with the services' logos (`ServiceNotes`)
  in place of their names.
  With "No countdown after the end" on, neither brings it up: the next one
  starts at once, and there is no way back to skipped credits.
- "Request season 3?" stands on the Up next card under a hairline, above the
  trackers' line, when a season that isn't on the server is worth asking for
  (Settings > Seerr > While you watch): "No thanks" (ghost) and "Request"
  (secondary, as "Play now" stays the card's one primary). The countdown runs
  on. It comes up over one episode of a season only.
- Up next at the credits: when the server marks the credits and "Skip
  credits" is "Show a skip button", the card comes up as they start, in
  the skip button's place (never both), with its countdown; Play now or
  the countdown ends the episode as watched. Its second button reads
  "Watch credits" (Esc): the card goes and the credits play on with no
  skip button, and the usual card follows over the last seconds. Seeking back
  out of the credits takes the card away, and it returns when they start
  again. If the file would end before the countdown, the card for the last
  seconds takes over. "Skip automatically" skips the credits
  and shows the card once the episode has ended; with "Off" it only shows
  over the last seconds. No countdown ("Don't show it"), autoplay off, no
  next episode or a Watch Together group: no card.
- Intros, recaps, credits and previews each have their own Off / Show a skip
  button / Skip automatically. A show can have its own choice for each,
  set on its page.
- Automatic skips can wait first (Settings > Playback > Wait before
  skipping): the skip
  button comes up as "Skip intro in 3 s" and counts down, held while
  buffering, with "Cancel" (Esc or U) beside it. When
  another part was skipped just before (a recap), "Go back" stands left of that
  and has U. Pressing it (Enter) skips at
  once. Pausing cancels too, and so does any jump (timeline, skip buttons, keys,
  chapters), without words of its own: the part it lands in plays. A part that
  is only left counts down again the next time, and nothing counts down during
  a drag. In a Watch Together group only a pause or a jump reaches the
  others' countdowns, so there "Cancel" pauses for everyone and says so. The HUD says "Skip
  cancelled" and the plain button stays; that part isn't skipped by itself
  again in this playback.
- Automatic parts that follow straight on each other, with under 2 seconds in
  between, go together: one countdown ("Skip preview and intro in 3 s"), one
  jump, one "Go back" to before the first. A part with only a button, or one
  that was called off, ends the run. "Cancel" and "Go back" count for all of
  them, and then each has its own button, so that one can still be skipped
  alone. "Skip connected parts together" (Settings > Playback, on at first)
  turns it off.
- Parts to skip (Playback settings): a row each for recap, intro, credits and
  preview says what was found or set. Its page picks the chapter (the one
  playing says "Playing now"), "Always the first chapter" (recap, intro) or
  "Always the last chapter" (credits, preview), or "Mark start and end", with the show's own
  Off / Button / Automatic under it. Marking closes the menu for a panel in the
  middle over the controls, which stay up; the seek bar outlines the range.
  Enter saves, Esc cancels. Near the end playback pauses, so the next episode
  doesn't start over it.
- "Add a part" under the four opens the same page for one of the user's own: a
  name first, which can stay empty, and nothing to do or remove until it has a
  place.
- A part that moves around has a button with its length, "Skip intro · 1:30
  ahead", all through the half of the episode it was marked in, until used. One
  of the user's own can be around the middle, so it has it all through.
- A long name of a part is cut on the skip button, never the seconds or "Go
  back" after it, and what stands beside the button stays in the window.
- "Go back" from a part marked by time asks once, in the button's place: "Is
  the intro somewhere else?" with "Mark it again" and "It moves around".
- After an automatic skip the button's place says "Skipped intro · Go back"
  (U) for 6 s, longer while paused or under the pointer. Skips in a row that
  weren't joined (a recap, then the intro) are taken back one by one with the same button: it
  names the last one, and once that plays, the one before, with a new 6 s. It
  comes before the next part's button; during its countdown it stands beside
  it instead. A question about where a part is waits until the last one is
  taken back or the offer ends. Right after a countdown Esc
  goes back too, and a click meant for "Skip" does nothing (700 ms). When skipped credits
  end the episode, the Up next card offers "Watch credits" (U) beside "Stop
  watching", which gives way in windows under 640 px. Without an Up next
  countdown there is nothing to offer it on.
- Pausing stops the Up next countdown over the credits or after the end as well: the HUD says "Countdown
  stopped", the bar and seconds go, and the card waits. After the end of an
  episode the next press of play starts the next one. Stopped over the
  credits, a fresh card comes over the last seconds.
- Keys: see `docs/KEYS.md`; `?` shows them in a sheet over the video.

### Sign-in and trackers
A centred sheet on `paper`: the horizontal logo (52 px tall, 24 px above
the title), "Sign in to Jellyfin" in the
title style, then the three fields with a help line under address and
username. Sign in stays enabled; an empty field gets its own message. An
error names the field it is about: that field takes a red border, the
error as its description and focus (a wrong password is selected for
retyping); an address or username error replaces that field's help line
(red, alert icon), a password or field-less one opens the box under
Password. Editing any field puts the error away. While it works the
fields dim to 55 % (180 ms fade), Cancel eases in beside "Signing in…"
(the slot widens over 240 ms, Cancel fades in 60 ms later), Esc cancels,
and after 600 ms a caption under the buttons says "Contacting
<address>…". The password field has a show / hide button.

"Use Quick Connect", a full-width secondary button under Sign in, needs only
the address. Once the server gives a code, the fields make room for it under
the same title: where to enter it, the code in a `fill-1` box with its
countdown (`ApprovalCode`, shared with Simkl's card), what happens next, and
Cancel. Esc cancels too. An expired code dims, "Code expired" turns red, and
"Get a new code" opens beside Cancel. "Approved. Signing in…" is green. If the
server has Quick Connect turned off, the box under Password says so and the
username (or password) gets the focus.

Both open the system browser. Simkl also shows its code in large letters
with a countdown, for approving on another device. A Simkl sign-in from
before AUTH V2 keeps working and says on its card when Simkl ends it.

Without a built-in app (always so for MyAnimeList), the cards in Settings > Tracking
show two numbered steps (`SetupStep`: a 24 px `fill-3` circle with the
number, a 600-weight title, a `text-secondary` help line, then the
controls). Step 1 has the button that opens the page where the app is
created; on AniList and MyAnimeList it copies the redirect URL first, and Copy reads
"Copied" with a check for 2 s. Step 2 takes the client ID, with Connect
beside it. The step 1 button is primary until there is an ID, then
secondary, so the card has one next action. An AniList ID that isn't a
number gets a red line under the field; Connect still works.

### Start-up error
A 440 px window on `paper` when the app can't start: "Kuragari couldn't
start" in the headline style, the reason in `text-secondary` and Close,
which has the focus. Enter or Esc closes it.

## iPhone app

An iPhone app first: every screen is built from iOS's own parts, and looks to
Infuse, Apple's TV app, Music and Settings for how they are put together. Its
layout, controls and materials follow Apple's guidelines, also where the desktop
app does something else. Kuragari's own are the black ground, the accent and
the pictures (`ios/Kuragari/Shared/Theme.swift`); every other colour, text size
and corner is iOS's. A part of its own is built only for what iOS has nothing
for: the letters beside a library, the week in the Calendar, the timeline.

- **Liquid Glass** comes with the system's bars, sheets and menus. By hand
  (`Shared/Glass.swift`) it is only behind what floats over a picture or a page: the
  player's controls, the round button on Home's banner, the card over the tab bar
  and messages. Never behind cards or rows, and never on other glass. Before iOS 26
  the same parts have a blurred ground.
- **Buttons** are the system's: `PlayButtonStyle` (white, only for Play),
  `PrimaryButtonStyle` (the accent, one on a screen), `SecondaryButtonStyle`
  (grey), and rows of a list for everything in a form. Buttons, headings and
  menus are in Title Case, as in iOS; words that come from the shared code are
  made so by `titleCased`. The symbols in the bars are white, and only what saves
  is in the accent.
- **A notice on a page** (`StaleStrip`), such as "This iPhone is offline" or
  "Couldn't refresh", is one low strip: a yellow sign, what is wrong and a
  smaller line that says why, and at the right its buttons as symbols, Open
  Downloads (the tab's symbol) and Try Again, always last. At the accessibility text
  sizes the buttons go under the text and have their names.
- **Where controls are**: the main one of a page is in the page (Play), the bar
  at the top has the page's name, its filter and "…", and the tab bar is under
  the thumb. The search field is at the bottom from iOS 26. A sheet is a list or
  a form with the system's bar: Close or Cancel at the left, Save as a tick at
  the right (`Shared/SheetBar.swift`).
- **Signing in** is a form: server, username and password as rows with their
  names at the left, the reason under them in red when it fails, then Sign In
  and, under it, the way without a password. Quick Connect's code takes the place
  of the fields, big enough to read from another screen, with how long it lasts
  and Cancel. The codes of Simkl and AniList look the same (`ApprovalCode`).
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
  "Choose Home rows". A wide card opens its title; the white triangle
  in the middle of it plays, without a circle or a ground: a tight and a wide
  shadow set it apart from the picture.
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
  It grows out of the card that was tapped and shows its picture until
  the server has answered, and so does the page of a title from Seerr, AniList or Simkl. Home does so as the app starts, as it was last time.
  From Home's banner it opens whole on Wi-Fi, and the
  banner's picture and logo stay: neither changes into another on the way.
  From Downloads it opens with what was kept, in the layout it has with the
  server: what only the server knows (quality, the buttons under Play) has its
  place until then, and closes up when there is no server. The bar's title fades in once the big one is gone.
- **Cards** have their words under the picture, in text: where a title stands and
  "Finale". On the picture are the watched tick, the progress and Play, and in
  Search, Lists and Discover a white row of books, top left in a darkened corner,
  for what is in the library, and the scores, bottom left: the average in white and the user's own
  in the accent, over a dark fade. With accessibility text sizes the scores are
  under the picture instead, as large as the rest.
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
  of the description, with a button that pauses it. A picture only fades while the episode
  can't play: without the server, all that isn't here. A download that the server no longer has stays where
  its number puts it, and a season that only downloads are left of is among the others.
- **The filter of a season's list** stands left of the "…" and has the order, Show (All,
  Unwatched, Watched, In Progress) and Only Downloaded, which has those on their way
  too. It stays on in another season and is off again once the list is left. The page of the
  show doesn't follow it. Select All only takes what shows.
- **Rewatch** is in the "…" once a title
  is finished: one season starts at a tap, more open a
  menu with "All seasons" and each season with its episode count. The
  message at the bottom offers Undo. While it lasts, "Rewatching · 3 of 28"
  with the loop icon stands under Play.
- **"Start a rewatch?"** is an alert over the dark player, before the video:
  "Start rewatch", or "All seasons" and "Only this season", then "Just play".
  Like the desktop's it only comes at the first episode of a finished show.
- **Cast & crew** comes after the episodes: who directed and wrote it, then a
  row of square photos with round corners (initials without one), name and part in the middle under them. A
  face grows into that person's page: photo, name, birth and place, the
  description, then "In your library" and "Not in your library" as on the
  desktop. The photo and name stay when the rest can't be loaded.
- **People you follow** on AniList is a row like the cast's, right under it,
  with the score they gave under the name. A tap opens their page.
- **The file and the time**: the quality is a line of grey text under a
  title's facts, with "Ends at 23:07" for a film on the same line, or under it
  where both don't fit; once it is started, that joins the time left. An anime's next episode is one line with
  a clock under the episodes, its countdown in accent within a day. The
  page ends with the file's facts as plain grey text, without a card. A line
  that says "and 4 more" opens to name them all.
- **An open collection** has the filter menu of a library, starts with all of it,
  oldest first, and doesn't remember what was picked.
- **Extras** are a row of wide pictures under More Like This, once that
  is in, so neither moves the other from under a finger. They have the same
  triangle as in Continue Watching. A tap anywhere on one plays it.
- **A film's collection** and **More like this** come before them: the
  open film has the light ring and "This movie", and one the library lacks
  opens its page on Seerr.
- **Player**: landscape only, and laid out like Apple's. At the top left are
  Close and a capsule with how the picture fills the screen and Watch Together,
  at the top right the iPhone's own volume, whose speaker has as many waves as it
  is loud. Play and the 10-second skips are three circles in the middle. At the
  bottom left stands the episode small over the show's name. The timeline is a plain white bar without glass, the
  times beside it, that grows under the
  finger, with a gap where each chapter starts. It moves half as far once the
  finger is 50 points away from it, and a quarter from 100. Under it are capsules with
  words: Up Next, Chapters, Skip Parts, and at the right end one with speed,
  audio and subtitles, and "…" (previous episode, sleep timer, sync, file
  info). They say what is on: the
  speed stands there as "1.5×", the subtitles' symbol is filled in, and a small
  moon is on the "…" while the sleep timer runs. All of it is there from the
  start, dimmed until the video is, so no button comes in late.
- **The player's glass**: every control is Liquid Glass, each piece coming and
  going by itself (`controlGlass`), since fading a parent flattens it. Panels
  and cards float inside the safe area on darker glass (`cardGlass`), with flat
  buttons on them. The player's own notes, which nobody taps, have a plain blurred ground.
- **The player's motion**: one tap shows or hides the controls at once; a
  second on the same half skips as far as the skip buttons do (Skip Length in
  Settings) and leaves the picture clear, and each further one adds as much.
  The skip buttons' arrow goes round with every tap,
  play and pause change in 110 ms. Subtitles stay where they are when the
  controls come up, which may cover them for that long. The ring that says it
  loads only comes after 350 ms. The controls fade after 3 seconds, but not
  while a menu is open or a finger holds the timeline or the volume. Two
  fingers pulled apart fill the screen, and a tap with both pauses or plays
  and leaves the controls as they are; a light tap is felt. A menu grows out of its buttons' glass
  and goes back into it, unless a panel opens in its place.
- **What the player offers** (skip, go back, the Up next card) sits at the right
  over the timeline's place, across from the title, and goes down to the edge
  without the controls (220 ms, with them). A skip button nobody taps fades
  after 5 seconds, or as Settings say, and then comes and goes with the
  controls. A countdown never does, nor anything with VoiceOver or Switch
  Control on. The card counts down as
  set in Settings, and waits while the controls show, the video is paused, or
  VoiceOver is on. It comes over the credits, or once the episode is over. With
  "No Countdown After the End" on, it comes over the last seconds instead, with
  "Stop After This", and counts what is left of the video; at the end the next
  one starts at once, but for VoiceOver and Switch Control, where the card
  waits. What is skipped by itself and can be taken back goes by the
  same rules as on the desktop: pausing or jumping elsewhere calls off a skip that counts down, and
  its button stays. The Up next list and the file info slide in from the right, and sync sits at
  the top, clear of the subtitles; both take the controls' place.
- **The way back after a long pull**: a minute or more on the timeline brings
  "Back to 27:15" there for 6 seconds, left of a skip button if there is one,
  or over the Up next card. A second pull meanwhile keeps the first place, and
  one that ends near it takes the button away. It goes before "Go back" from a
  part skipped where the pull ended, and a long pull stops 5 seconds short of
  the end, so that the video isn't over before it can be taken back. The skip
  buttons, double tap and chapters don't bring it.
- **Parts to skip** under the timeline ("Skip Parts") slides in from the right like
  Up next: the four parts, the user's own and "Add a Part", then a page for each
  with its chapters, and marking by hand. While a part is marked the picture moves beside the panel, with the
  timeline and the play buttons under and over it, a tap beside the panel does
  nothing, and nothing is skipped. A part that moves around gets the skip
  button with how far it jumps, "Skip recap · 1:30 ahead".
- **Watch Together** is the two people at the top right of Home and in the
  player's bar, filled in while in a group and in the player with how many
  watch. Its sheet has the groups first (a tap joins), then a new one with an
  optional name. In a group it shows what it does and is on, who is there, and
  Leave group; "Watch" is there once the player was closed. In the player
  everything a finger does is asked of the group, so nothing moves before it
  does for everyone; the timeline stays where it was let go. "Waiting for the
  group…" stands under the button in the middle, and "The group goes on. Press
  Play to catch up." after a call or the sleep timer. There is no Up next card,
  and the speed stays normal. Outside a group the video pauses while the sheet
  covers it, and goes on after.
- **The next season to request** is a message at the top of the player as the
  next episode is announced, "2 episodes left in Season 2" with "Request Season
  3", for as long as an Undo. The next episode's card stays as it is. Left alone,
  a card over the tab bar asks once more after closing the player, in the
  rating's place and before it, with "No Thanks" and "Request". Playing something
  else is no answer, as on the desktop.
- **Settings** is a sheet with the system's grouped lists on black. Its search
  lists each setting with the page it is on, which a tap opens at that setting. Each
  service has a page of its own: what it does, one way to connect, and only
  then the way with an own app. Signing in happens on the service's page,
  which opens inside the app.
- **Averages on a title**: after the server's star, the facts line has AniList's
  average ("84") and Simkl's ("8.2"), each behind the service's icon in the grey
  of the text, never in its own colour. Without a match only the star is there.
  When the line is too long it gets a little smaller, then the averages take a
  second line. The facts wait up to 0.8 s for them, so all of it fades in as one line,
  and nothing slides. Scores that come later take the line's place with a short fade. They dim while they are still about another season. Last comes what
  it was made from: an icon for the kind of work with its score, or alone without
  one. They are the desktop's, as system symbols, with a closed book for the
  quill. A tap opens a small popover, where the desktop has its tooltip: "Based
  on the manga Frieren". If the work is known, it ends with "Open on AniList ↗"
  in the accent, and a tap anywhere on it opens the work's page in the app. The details at the end of the page say it too.
- **Motion** is the system's springs, without a bounce: 0.25 s for what comes and
  goes, 0.4 s for what moves, 0.2 s for a press. With Reduce Motion things only
  fade. A page is laid out from its first frame, with what the card knew and
  places as high as what is still loading, so nothing jumps when it comes. What
  is loaded again keeps the old in sight and dims it only after 0.4 s. Another
  library or list fades over the old one and starts at its top; its name in the
  bar keeps its place.
- **An episode** opened from Home, Search or the Calendar is the show's page with
  that episode at the top: its picture, its line under the title, its description,
  and Play plays it, already before the page has loaded. The page doesn't scroll
  to it and doesn't highlight it in the list.
- **Tapping a tab again** goes back from a page. On the first page it scrolls to
  the top, in the Calendar to today, and in Search it opens the keyboard.
- **The menu of a season**: a tap on the season's name on a show's page has the
  seasons, then "Request 4 Missing Seasons" if Seerr can get some. None of these has a row or
  button on the page, and what doesn't apply isn't in the menu; with one season
  and nothing else the name is only a heading. Only a show without any season
  has the request as a button.
- **A menu with ticks** has an icon on every row or on none. iOS keeps a column for
  the ticks and puts icons in another one after it, so the words of a single row
  with an icon start further right than all others. That is why Clear Filters and
  the request in the menu of a season have none.
- **The tracking services on a title**: a bookmark among the capsules under Play, filled
  and in the accent when the title is on a list. With one service a tap opens the
  list editor, with several a menu of them, each behind its service's icon with
  where the title stands there ("Watching", and under it "14 of 36 · ★ 8"), and then
  the editor. For a title Simkl doesn't know, or one set to "Don't track", it opens Fix Match, which is
  otherwise in the "…". It keeps its place while it loads. A title the library
  lacks, from Seerr or from Lists, has the same bookmark, first among its capsules. The pencil
  is there only for a service that doesn't answer. Rate is one of the capsules and
  opens a sheet with a slider of ten steps; nothing is sent before Save.
- **List editor**: a form as in Calendar and Reminders, with what the desktop's has:
  the list as a menu, the episodes, a slider for the score
  (on AniList with minus and plus for the points between), the dates and the
  notes. A number is typed or counted with the
  system's stepper. A date's row opens a calendar under it, one at a time,
  with Clear and Today. Saving is the tick at the top right; an error comes as an
  alert, as the form may be scrolled anywhere. Remove from List comes last and asks
  first; so does Cancel once something was changed, and the sheet can't be
  swiped away then. It opens from the bookmark on a title's page and from the menu of
  every card on Lists, always as "Edit list entry" with a pencil.
- **Sorting and filtering** a page is one button at the top right, the same three
  lines everywhere, filled once something is left out; the line under the page's
  name says "Filtered". Its menu stays open
  while picking. Each group (Sort By, Show, Genre) is a menu of its own with the
  picks under its name ("All" without any, so no row moves), and Clear Filters is always last. So the menu always fits:
  in one that scrolls, iOS moves the list with every pick. For the same reason
  Clear Filters never turns grey, which would send the open menu back to its top.
  Each library remembers its own.
  With a filter on or off, posters whose new place is right beside, over or under the old one glide there
  (`Theme.move`) while all others fade (`PosterPlaces`), so none crosses the screen. Another order, or a page of posters scrolled further down (not Downloads and Lists, which stay where they are), fades
  in as a whole at its top, and with Reduce Motion they always do. The button's picture fades
  between its two states. "Nothing Here Matches" stays, dimmed, until there are titles again.
- **Library** opens on posters: those of the library picked last, from the bar at
  the top on. Its name is in the bar, with how many
  titles there are under it. Over the tabs, in the thumb's reach, the tab bar holds the
  system's segmented control: Library, Lists, Discover, without its grey ground, as the glass
  of the bar is its background. On the way down a page the tabs
  shrink to one button and all of it is one row, as in Apple Music; at the top they come
  back. In that row only the part that shows has its name, the others are a symbol: the books
  of "In library", a list and a compass. On a title's page the control is gone, and the tabs still
  shrink on the way down. As the page closes, the control is back from the start, and the
  tabs stay as they are: a row stays a row. Only Library does that, and before iOS 26.1 the
  control floats over the tab bar and stays. The part that shows has a small arrow: a tap on it opens a menu of all libraries, or
  of all lists with their counts, over the thumb. The control is only there with a tracking
  service connected; without it the library's name in the bar opens the menu. Each part keeps what it has loaded and its place, and when the server can't be
  reached, the lists are still there.
- **Lists** is a wall of posters, "In your library" and "Not in
  your library". The scores are on the posters; the books aren't, as the headings say
  it. What the library lacks opens one page in the app, from AniList or
  Simkl: laid out like a title's in the library, with Request in Play's place ("Add to
  Planning" without Seerr or once it is requested, "Edit List Entry" once it is on a
  list), then
  where it streams, its website, where it stands, characters, the people you follow,
  what is related and what is like it. Holding a cover offers Request, the list editor
  and the website. Where
  anime goes is in Settings under Tracking.
- **Discover** has a row of posters for each of AniList's and
  Simkl's, and at its end the seasons and
  lists people look for. A row's title with a chevron opens all of it. That page is a wall of
  posters with the season as a menu in the bar (on Simkl a switch between Films, Shows
  and Anime) beside the filter; while other titles load, the old ones
  stay, dimmed. What a card opens is what it opens on Lists. Holding one that
  is on no list offers "Add to Planning" ("Plan to watch" on Simkl), and
  "Add to another list" for the rest. The rows are ordered in Settings under
  Home and Discover, with the same list as Home's.
- **Search** goes through the library, what the library lacks of the user's
  lists ("On your lists"), Seerr and the rest of AniList and Simkl, which are
  asked once the typing pauses. Each has a section, in the order set in
  Settings > Home and Discover. All but the last show two rows and "Show More",
  so the next one is never far. A section that is still loading holds its place
  with a skeleton, and a title shows only in the first section that has it.
  Recent searches are a list, where a swipe removes one.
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
- **Sort and filter** in Downloads is the same menu as in the Calendar. It stays
  open for several picks, and its icon fills in while a filter is on.
- **"Finished with Meridian?"** is a card above the bar of tabs, like the
  desktop's in the corner: it can come during something else, so it is neither
  a sheet nor an alert. It waits for Keep or Delete, takes no tap in its first
  half second, and gives way to the player and to Selecting several.
- **Selecting several**: Select at the top, or two fingers down the list. The
  bar of tabs gives way to the system's bar with Pause, Resume and Delete, and the title counts. For
  episodes it also has Download, and Mark with watched and unwatched. A watched one says "Watched" on its picture then, as a tick
  would look like the one of a picked row. What
  another season hides is never picked.
- **Seerr**: its rows are the last ones on Home, and in Search its titles come
  under the library's. A poster with a plus can be requested, also from the menu it has when held; the line under it says
  where any other stands. A tap opens a page
  laid out like one of the library's (`TitlePage`): picture, title, facts,
  description, seasons as posters, and who is in it. Under the facts one line says
  where it streams in the user's country. Request is in Play's place, as wide as Play, with
  the row of capsules under it: the bookmark for your lists, the trailer and, with a compass,
  the title on AniList or Simkl; for a film that
  is all, with the quality as a line under it, and for a show it opens a sheet with
  the seasons and the quality. A season's poster opens the same sheet with that
  one ticked. While there is more to ask for, the button says "Request More"
  with where the title stands in small words under that (`StandLine`), in the brand colour once
  it was requested, and the plus beside both lines. A page from Lists, whose main button is about
  the list by then, has it as a line under the title instead: as large as the facts, semibold,
  in the accent. Once nothing is left to ask for, where it stands takes the button's
  place, or "Open in Library", which stands under Request while there is more to ask for. A note, such as "Every season is
  requested or in the library.", comes after all the buttons. Until the answer is there, the
  facts' place stays empty. The
  list of requests is behind the tray at the top of Home. Approve and Decline
  are buttons there, and Approve a swipe too; deleting is a swipe or a long press, and asks first.
- **Messages** show over the tab bar, over the keyboard
  while it is open, and in a sheet or the player at the top, for 3 seconds,
  errors for 6. One with a button (Undo, Try Again) stays for 6, or 20 with
  VoiceOver or Switch Control on. They stack as on the desktop: up to three,
  those with a button in front, then the newest; the others show their edge
  behind it, 6 % smaller per step. A tap spreads them out for 6 seconds, another
  closes them. A swipe towards their edge sends one away. The time of one without
  a button runs only while it is in front and not spread out; that of a button
  always, since its change is carried out then. With VoiceOver or Switch Control
  they are always spread out. With Reduce Motion the closed and the spread stack
  fade into each other and nothing travels. Only the readable ones are glass, as glass is never
  on other glass. With a sheet open they show on the sheet alone.
- **Touch**: 44 points at least, the whole button and not just its words.
- **Increase Contrast** makes grey text and edges lighter (`Theme.swift`).
- **A choice in a settings list** is a `ChoiceRow`: the whole row opens its
  menu, and it has no icon. Where the desktop takes any number, the menu ends
  with "Custom…", which asks for one and says what is possible. The value is in the
  accent, also on a sheet's glass, and goes under the name, in line with it, when
  both don't fit beside each other. Only the first
  page of Settings has symbols, in accent, and Sign out is its last row.
- **Large text**: rows of buttons stack, and titles get more lines. A choice's
  value goes under its name instead of being cut off. In the
  player text stops growing at the first accessibility size, or it would cover
  the picture.
- **Home's banner**: a swipe goes one title on, and the picture moves at two
  thirds of the finger's speed, as if it were further away. Logo, line
  and buttons slide in with their page and don't fade. All its pictures
  are loaded before they are swiped to. After 8 s it goes on by itself, slower
  than a swipe (`Theme.turn`). A finger on it holds it, and so does anything
  over it, and the page while it is scrolled, pulled or loads again, or the
  banner would go two ways at once; each new title gets its full 8 s. It stays put with Reduce Motion,
  VoiceOver and Switch Control.
- **What a tap does**: a card opens its page and an episode plays, unless
  Appearance says otherwise. What a tap doesn't do is in the card's menu.
- **Genres** on the page of a title the library lacks are one line that opens a
  menu, as the file and the quality are, not a row of chips. With commas, as on
  the other titles' pages. On two lines they stay centred: the arrows follow the
  last word.
- **Pull to refresh** (`pullsToRefresh`): iOS's own spinner. Only once the page
  is let go and rests under it does the page load, and only once what came in
  has settled does it go back up, so nothing jerks. What didn't change isn't
  drawn again. On Home the spinner stands over the banner, below the clock, with
  a soft shadow for bright pictures, and the banner reaches the top of the
  screen all the while. A page that grew out of a cover or photo (a title, a
  person) has none: pulling it down puts it back there, as iOS does.
- **Library to a letter**: a spinner over the posters until those it lands on
  are there (at most a second), so it never cuts to a screen of empty ones.
  Scrolling by hand meanwhile calls it off.
- **Search in a page** (`searchInBar`): the title bar stays while the field is
  used. If it hid, the page would drop and jump back as the search closes.
- **Reduce Motion**: fades instead of slides, and nothing scales.
- What can't be undone (a whole show or season, a lost resume point) asks first.

## One name, one icon, one part

The same action looks and reads the same on every screen. Use the shared
part instead of building another.

| Action | Name | Icon |
|---|---|---|
| Start a title | Play, or Resume once it is started | `play` |
| Go to a title's page | Open details ("Details" only where that doesn't fit). An anime page, which is one already, says "Open in library" | `info` |
| Load again | Try again after a failure, Refresh otherwise | `reload`, never for anything else |
| Watched | Mark watched / Mark unwatched | `check-circle` for both |
| Watch a trailer | Trailer | `film`; on the iPhone a clapperboard |
| Keep episodes downloaded | Auto-download | `auto-download` |
| Pick everything / nothing in a list | Select all / Select none | `check-circle` / `minus` |
| Fill the screen | Fullscreen, Exit fullscreen: one word | `fullscreen` / `fullscreen-exit` |
| Filters hide everything | "Nothing here matches", with Clear filters | `filter` |

A title stands in the same words everywhere, as a pill over its poster's top
left: "In library", "Partly in library", "Requested", "On its way" (Seerr has
sent it on), "Requesting…" while it is sent. What Seerr has been asked for is
accent with a check; what is here is plain text. Never "Available" or "On
your server".

On the iPhone, "In library" is a small row of books, white on a card's picture
and green in the Calendar, with the words for VoiceOver. The other three keep
their words, and so do the page to request a title and Requests.

| Part | For |
|---|---|
| `ErrorState` | "Couldn't load …": centred, the alert in `danger` (quiet under a list that stays), the reason, Try again, and at most one other way on. No Back: the floating button is there |
| `EmptyState` | Nothing to show, nothing matches |
| `MediaCard` | Every poster and still, on every screen: status pill top left, watched tick (22 px) or count top right, time or score bottom left, progress (4 px, `accent-pressed`) along the bottom. A quiet Request button is always there on what can be requested and takes the brand fill on hover, but not on the AniList and Simkl pages or on their titles in Search (R and the menu there); Play comes on hover |
| `CardMenu` | Right-click, the Menu key or Shift+F10 on any of them |
| `ConfirmButtons` | A question before something is lost |
| `MenuPanel`, `MenuRow` | Every pop-up menu and choice list: 12 px corners, `glass-strong`, 36 px rows in `text` (54 px when a long detail goes under the text), a tick on the choice that is set. The player's menus are the exception: 40 px rows, since they are read over moving video from further away |
| `FilterTags` | The filters that are on, in the bar of every list with a Sort and filter button |

## Icons

Simple outline icons drawn as Slint `Path` elements (2 px stroke,
rounded caps), so no icon font or image assets are needed.

## Logo

The files and rules are in `assets/logo/` (`USAGE.md`). In the app it
appears on the sign-in sheet (`kuragari-horizontal-on-dark`) and as the
window icon (`kuragari-app-icon`). It keeps its own violet whatever accent
is picked in Settings, and it doesn't move. At 48 px or less, use
`kuragari-favicon` (straight tentacles) instead.
