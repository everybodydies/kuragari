# Settings and signing in

Code: `ui/settings.slint`, `ui/settings-widgets.slint`, `ui/signin.slint`, `ui/reorder-list.slint`, `ui/trust-sheet.slint`, `ios/Kuragari/Settings/`, `ios/Kuragari/Shared/TrustSheet.swift`, `ios/Kuragari/SignInView.swift`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

### Rows on Home, Rows on Discover and search order

Rows on Home (Settings > Home and Discover, `ReorderList` in `ui/reorder-list.slint`): one 48 px line
per row that can show now, named as on Home, with a grip, Move up / Move
down and a switch; rows from AniList or Seerr say so in `caption`. A row turned off keeps its place and its title turns
`text-secondary`. Drag by the grip, or use the arrows. The list is one Tab
stop: Up and Down pick a row, Space or Enter turns it on or off, Alt (or
Ctrl) with Up or Down moves it; the note above the list names those keys
while it has focus. Rows that need AniList or Seerr are listed under it
with a Connect link until then. "Reset rows on Home" (with Undo) shows once
anything differs from the usual list.

Rows on Discover (under them on the same page, while a service is connected; a
line with a Connect link until then) is the same list for Discover in Lists:
the rows there are with the services in use, by the names they have there, with AniList or Simkl in `caption` while both are.
"Reset rows on Discover" is the way back. On the lists screen a sliders button
("Choose rows"), where the filter menu is on a list, leads here.

Search results (last on that page) is the same list with `switches: false`:
the sections of Search that can show, by the names they have there. It only
sets their order. "Reset the order" is the way back. Above it, with both
services in Search, is the switch "Separate AniList and Simkl": there, and not
under the list, it stays in place as the list gets a row more or less.

### Sections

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

### Search in Settings

Settings search: a field at the top of the section list (under the
title on narrow windows); Ctrl+F or `/` in Settings focuses it. Typing
lists the matching settings from every section (title, description and
a few extra words, from `src/settings_index.rs`) in one card, each with
its section name; Up and Down pick, Enter or a click jumps, Esc clears
and then leaves the field. No match says so with the search empty
state. Tests keep the index in step with `ui/settings*.slint`, both
ways. A setting that isn't on screen now lights the row or card that brings it.

### Languages per library

Languages per library (Settings > Languages and subtitles):
one row per library with what it plays in ("Japanese audio · English
subtitles", or "Use general setting"). A click opens the row in place:
Audio and Subtitles each say where their languages come from in a choice
list, with the language chips under it, then when subtitles show. The
first chip picked starts the library's own list; "Use general setting"
drops it.

### What gets updated

What gets updated (Settings > Tracking): a table with "Update automatically"
on top, then one row per library, and a switch for each service in columns as
wide as a switch, headed Simkl, AniList and MyAnimeList (the order of their cards). The
switches are separate, so the row itself isn't clickable. A service's library
switches dim while its "Update automatically" is off. With one service
connected there is one column without headings; with none, all columns show so
it can be set before connecting, without the "Update automatically" row.

### Kinds of settings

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

### Credits and updates

Credits (Settings > General, `CreditRow`): a setting row per service with what
it does, an accent link and its logo at the right, white and without a
background, centred in a 40 px column. Slint's is its own white version; the
others are one-colour versions. Sizes differ (26 to 40 px) so they look equally
big. A new version puts a row on top of Help and about with a primary button;
nothing else in the app marks it. "Check now" (compact, secondary) stands left of the
"New versions" switch and reads "Checking…" at the same width. A new version is
scrolled to and lit, as after a search; otherwise the row's description says that there
is nothing newer, or in `danger` why GitHub didn't answer. The update row's
one button goes through the steps: Update, Cancel (secondary, with "Downloading · 43%" under the title), Restart, or Try
again under a `danger` line. A copy that can't replace itself has Download, with
the external icon. A version that Kuragari's maker hasn't signed says so in the
`danger` line and has no link to GitHub, as nobody should install it by hand. Away from Settings, a toast with Restart or Try again says how
it ended.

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

Until a service is connected, its card links to the privacy policy at the top right, where
Disconnect is afterwards.

Without a built-in app (always so for MyAnimeList), the cards in Settings > Tracking
show two numbered steps (`SetupStep`: a 24 px `fill-3` circle with the
number, a 600-weight title, a `text-secondary` help line, then the
controls). Step 1 has the button that opens the page where the app is
created; on AniList and MyAnimeList it copies the redirect URL first, and Copy reads
"Copied" with a check for 2 s. Step 2 takes the client ID, with Connect
beside it. The step 1 button is primary until there is an ID, then
secondary, so the card has one next action. An AniList ID that isn't a
number gets a red line under the field; Connect still works.

### Trust this server?

`ui/trust-sheet.slint` over any screen but the player, which it waits for: the reason in a
sentence, then a card with the server, issuer, last day and fingerprint, then what wasn't
sent yet. The focus starts on Cancel, and Esc means the same. In a low window the middle scrolls. When a
trusted certificate has changed it has a red warning sign and a red "Trust new certificate", and
shows both fingerprints, the old one dimmed. "Not now" lasts until the server shows yet another
one. `TrustRow` under the account and on Seerr's card says since when a certificate is
trusted, with "Stop trusting", which asks in place. While the one it has isn't trusted it is
red and has "Review" instead.

### Animations

| What | How |
|---|---|
| Settings search jump | Enter or a click on a result clears the search, opens the setting's section (its usual fade and rise) and scrolls the setting to a third of the way down; the row, group or service card gets an `accent-soft` tint (110 ms fade in), holds 0.4 s and fades out over 1.2 s. Reduce motion keeps the tint (it is a fade) and drops the section's rise |
| Settings sections | The selected pill slides to the picked section (240 ms, out quint), as the one of a `SegmentRow` does to its choice, while the label's colour follows in 180 ms; the section before fades out (110 ms, ease-in) before the new one's settings fade in and rise 8 px. Choice lists move as every pop-up menu. Rows that appear because of a choice (Delete after, the Simkl code, own-app fields) fade in over 180 ms; a row a switch disables dims to 45 % over 180 ms (its link stays full strength); choice buttons and options fade their hover fill in 110 ms |
| Rows on Home list | A row moved with its arrows or keys slides to its place (240 ms, out quint) as the others make room; while one is dragged it lifts onto a raised panel (110 ms fade) and follows the pointer with no lag, then glides into its slot when let go. Reduce motion: rows jump |
| Sign-in | The page change; on the window's first open the sheet fades in and settles 8 px (240 ms out quint). An error opens downward under the fields (240 ms) and fades in, so nothing above it moves; the same error again dips to 35 % and fades back (180 ms). A Quick Connect code takes the fields' place: they fade out (110 ms) as it fades in (180 ms), and the sheet eases to its height (240 ms, out quint), and back on Cancel; "Get a new code" opens from the left (240 ms) as Cancel makes room |

## iPhone

- **Signing in** is a form: server, username and password as rows with their
  names at the left, the reason under them in red when it fails, then Sign In
  and, under it, the way without a password. Quick Connect's code takes the place
  of the fields, big enough to read from another screen, with how long it lasts
  and Cancel. The codes of Simkl and AniList look the same (`ApprovalCode`).
- **Settings** is a sheet with the system's grouped lists on black. Its search
  lists each setting with the page it is on, which a tap opens at that setting. Each
  service has a page of its own: what it does, one way to connect, and only
  then the way with an own app. Signing in happens on the service's page,
  which opens inside the app. The last row until then, also for Seerr, opens the
  privacy policy.
- **A choice in a settings list** is a `ChoiceRow`: the whole row opens its
  menu, and it has no icon. Where the desktop takes any number, the menu ends
  with "Custom…", which asks for one and says what is possible. The value is in the
  accent, also on a sheet's glass, and goes under the name, in line with it, when
  both don't fit beside each other. Only the first
  page of Settings has symbols, in accent, and Sign out is its last row.

Trust this server? (`TrustSheet`) is a sheet with the words centred, a list of facts and the
answer at the bottom. A fingerprint has four lines of eight pairs. When the certificate has
changed, only the server and both fingerprints show, and the answer is red; that question
waits until no sheet or player is open. The account at the top of
Settings opens the page Jellyfin, with the server, its address and the certificate that is
trusted (`TrustSection`, also on Seerr's page).
