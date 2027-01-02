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

## One file for each part

How a screen looks and moves, in both apps, is in its own file in `docs/design/`:

| File | What |
|---|---|
| [home.md](design/home.md) | Home: the banner, the rows and their order |
| [library.md](design/library.md) | The posters of a library, and of a collection on the iPhone |
| [search.md](design/search.md) | Search and its sections |
| [title.md](design/title.md) | The page of a title and of a person, its buttons, the sliders menu, Delete from server |
| [songs.md](design/songs.md) | Openings and endings |
| [episodes.md](design/episodes.md) | Episodes, Hide spoilers, Mark watched, Rewatch |
| [requests.md](design/requests.md) | Seerr: the request sheet, requests, the page of a title you lack |
| [lists.md](design/lists.md) | Lists, Discover, Browse and the page of an anime |
| [list-editor.md](design/list-editor.md) | Rating, the list editor and Fix match |
| [calendar.md](design/calendar.md) | The Calendar |
| [player.md](design/player.md) | The player: controls, menus, messages, errors |
| [up-next.md](design/up-next.md) | The Up next card, skipping, parts to skip |
| [watch-together.md](design/watch-together.md) | Watch Together |
| [downloads.md](design/downloads.md) | Downloads, and what a show's page offers for them |
| [settings.md](design/settings.md) | Settings, signing in, connecting services |
| [messages.md](design/messages.md) | Notifications, toasts, errors, offline |
| [menus.md](design/menus.md) | Pop-up menus, Sort and filter, keyboard, a list's top bar |
| [on-purpose.md](design/on-purpose.md) | What looks inconsistent and is meant to be so |
| [motion.md](design/motion.md) | Speeds, and the animations every screen has |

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
  Choosing the page that already shows glides to its top (`choose` in `src/app.rs`), in the Calendar to today;
  Search's field takes the keyboard too. Coming back from another page keeps the place.
- Pages are full window. Content starts at `rail-width + 40 px`
  (`+ 20 px` below 760 px) and ends the same 40 px (20 px) before the right
  edge on every page, without the rail's width (`end-edge`). A back button on a square of glass floats at the top left
  of the content when there is somewhere to go back to.

## Colour

| Token | Value | Use |
|---|---|---|
| `bg` | `#070707` | Window and pages |
| `paper` | `#0b0b0b` | Pop-up menus, sheets |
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
| `warning` | `#fcd34d` | Offline and waiting: the offline notice, a Watch Together group that waits |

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
  the unwatched count's shape and colours, bottom left on posters. When a Request or Watch button shows along the bottom the bubble
  glides above it (240 ms, out quint; at once with Reduce motion). No score
  yet, no bubble. AniList's titles carry it, and so do Simkl's, whose lists
  come without it: there the bubbles fill in within seconds the first time. On
  the lists, Discover, Browse and an anime's related titles the user's own
  score has a second bubble right of it, on the same scale, star and
  number in `accent`; a title they didn't rate has only the average. The same accent star and number stand in the tracker pill.
- Primary button: `brand` fill, white text. Secondary: `surface-raised`
  with a faint border.
- Rows that light up (lists, search results, settings, the rail,
  queue): `Theme.row-fill(pressed, lit)`, clear at rest, `fill-2` under the
  pointer or keyboard, `fill-3` pressed. In menus `menu-fill`. A row never sets its own fills.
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
  window's top, or a tall tip won't fit. A row shares a middle,
  so it shares a side; don't set one per button. Exceptions:
  `beside` for things stacked in a column (the rail, the Calendar's month
  lines), where above and below are the next to click, and `below` for a button whose menu opens there (Sort and
  filter) and for the last row of Details' buttons when they wrap.
  Without room there, those flip to the other side.
- Always 8 px or more inside the window. In the player's bottom row they sit
  above the seek bar.
- A press puts it away. Only the name in Delete from server keeps its own, as it says "Copied" then.
- None on steppers and Home's row arrows: names there would cover the row you
  are changing.

## On the iPhone

An iPhone app first: every screen is built from iOS's own parts, and looks to
Infuse, Apple's TV app, Music and Settings for how they are put together. Its
layout, controls and materials follow Apple's guidelines, also where the desktop
app does something else. Kuragari's own are the black ground, the accent and
the pictures (`ios/Kuragari/Shared/Theme.swift`); every other colour, text size
and corner is iOS's. A part of its own is built only for what iOS has nothing
for: the letters beside a library, the week in the Calendar, the timeline.

- **Liquid Glass** comes with the system's bars, sheets and menus. By hand
  (`ios/Kuragari/Shared/Glass.swift`) it is only behind what floats over a picture or a page: the
  player's controls, the round button on Home's banner, the card over the tab bar
  and messages. Never behind cards or rows, and never on other glass. Before iOS 26
  the same parts have a blurred ground.
- **Buttons** are the system's: `PlayButtonStyle` (white, only for Play),
  `PrimaryButtonStyle` (the accent, one on a screen), `SecondaryButtonStyle`
  (grey), and rows of a list for everything in a form. Buttons, headings and
  menus are in Title Case, as in iOS; words that come from the shared code are
  made so by `titleCased`. The symbols in the bars are white, and only what saves
  is in the accent.
- **Where controls are**: the main one of a page is in the page (Play), the bar
  at the top has the page's name, its filter and "…", and the tab bar is under
  the thumb. The search field is at the bottom from iOS 26. A sheet is a list or
  a form with the system's bar: Close or Cancel at the left, Save as a tick at
  the right (`ios/Kuragari/Shared/SheetBar.swift`).
- **Cards** have their words under the picture, in text, also "Finale". On the
  picture are the watched tick, the progress and Play, and top left where a title
  stands, as a white symbol in a darkened corner (`PictureMarks`): a clock for "Requested", a
  filled clock for "On its way" (if that changes in view, its hands go on by an hour, once, and not with Reduce Motion), a half-filled circle for "Partly in library", a
  triangle for a request that failed, and in Search, Lists and Discover a row of
  books for what is in the library. There are also the scores, bottom left: the average in white and the user's own
  in the accent, over a dark fade. With accessibility text sizes the scores and the words for the symbol are
  under the picture instead, as large as the rest.
- **Tapping a tab again** goes back from a page. On the first page it scrolls to
  the top, in the Calendar to today, and in Search it opens the keyboard.
- **Touch**: 44 points at least, the whole button and not just its words.
- **Increase Contrast** makes grey text and edges lighter (`ios/Kuragari/Shared/Theme.swift`).
- **Large text**: rows of buttons stack, and titles get more lines. A choice's
  value goes under its name instead of being cut off. In the
  player text stops growing at the first accessibility size, or it would cover
  the picture. With small text, the words in a search field stay at 17 points, as
  iOS keeps them in a toolbar (`inField` in `ios/Kuragari/Shared/SearchInBar.swift`).
- **What a tap does**: a card opens its page. In a row of episodes the first tap picks one
  and the next plays it ([episodes.md](design/episodes.md)), unless Appearance says
  otherwise. What a tap doesn't do is in the card's menu.
- What can't be undone asks first. What offers Undo happens at once.

## One name, one icon, one part

The same action looks and reads the same on every screen. Use the shared
part instead of building another.

| Action | Name | Icon |
|---|---|---|
| Start a title | Play, or Resume once it is started | `play` |
| Go to a title's page | Open details ("Details" only where that doesn't fit). An anime page, which is one already, says "Open in library" | `details` |
| Load again | Try again after a failure, Refresh otherwise. `F5` and `Ctrl`+`R` do it on every page that comes from a server | `reload`, never for anything else |
| Go to a title's page on a service | Open in, which leads to a page with each service and its logo; "Open in Simkl" when it is the only one | `external` |
| Watched | Mark watched / Mark unwatched. At once, with Undo when a place to resume is lost | `check-circle` for both, in the accent once watched |
| Take a score back | Remove rating | |
| Watch a trailer | Trailer | `film`; on the iPhone a clapperboard |
| Download | Download | `download`; on the iPhone an arrow in a circle everywhere, filled once it is here |
| Keep episodes downloaded | Auto-download | `auto-download`: two round arrows in both apps, also for a newer file that comes by itself |
| Pick everything / nothing in a list | Select all / Select none | `check-box` / `minus`; `check-box` also for Select, which on the iPhone is always `checkmark.circle`, in a bar without the word |
| Fill the screen | Fullscreen, Exit fullscreen: one word | `fullscreen` / `fullscreen-exit` |
| Filters hide everything | "Nothing here matches", with Clear filters | `filter` |

What has episodes is a **series** in everything both apps say, never a "show".

The rows of a title's menu are in one order everywhere: Play or Resume, Play from start,
Mark watched, Add to favourites, Open details, the download, then what only this place
has, and what deletes last, under a line.

In a pair of buttons the way out is left and the way on right: "No thanks" before
"Request", Decline before Approve, Cancel before Delete.

The pill with the keys (`KeyHint`) uses the same words on every page: "Enter opens · Space
plays · R requests · F sorts and filters · Esc hides · ? all keys". It leaves out what a
page doesn't have, adds its own before F, and always ends with "? all keys".

A title stands in the same words everywhere: "In library", "Partly in library",
"Requested", "On its way" (Seerr has sent it on), "Requesting…" while it is sent.
Never "Available" or "On your server". On a poster it is a white symbol in the dark
top left corner: books, a half-filled circle, a clock, a filled clock, two arrows. On
the desktop its words come in a tooltip while the pointer is on the symbol or the
card has the keyboard, and a screen reader has them from the card.

On the iPhone, "In library" is the books in the Calendar too, green, with the words
for VoiceOver. The other three are words elsewhere, as in the page to request a title and Requests. "Open in Library" has the
books too, and "Partly in library" a half-filled circle.

| Part | For |
|---|---|
| `ErrorState` | "Couldn't load …": centred, the alert in `danger` (quiet under a list that stays), the reason, Try again, and at most one other way on. No Back: the floating button is there |
| `EmptyState` | Nothing to show, nothing matches |
| `MediaCard` | Every poster and still, on every screen: where it stands top left (`StandMark`), watched tick (22 px) or count top right, time or score bottom left, progress (4 px, `accent-pressed`) along the bottom. A quiet Request button is always there on what can be requested and takes the brand fill on hover, but not on the AniList and Simkl pages or on their titles in Search (R and the menu there); Play comes on hover |
| `CardMenu` | Right-click, the Menu key or Shift+F10 on any of them |
| `ConfirmButtons` | A question before something is lost |
| `MenuPanel`, `MenuRow` | Every pop-up menu and choice list: 12 px corners, solid `paper`, 36 px rows in `text`, `accent` icons (54 px when a long detail goes under the text), a tick on the choice that is set. The player's menus are the exception: 40 px rows in grey, read over video from afar |
| `FilterTags` | The filters that are on, in the bar of every list with a Sort and filter button |

## Icons

Simple outline icons drawn as Slint `Path` elements (2 px stroke,
rounded caps), without an icon font. On a poster, a symbol is an SVG from
`assets/symbols/`: smoother at its edges.

## Logo

The files and rules are in `assets/logo/` (`USAGE.md`). In the app it
appears on the sign-in sheet (`kuragari-horizontal-on-dark`) and as the
window icon (`kuragari-app-icon`). It keeps its own violet whatever accent
is picked in Settings, and it doesn't move. At 48 px or less, use
`kuragari-favicon` (straight tentacles) instead.
