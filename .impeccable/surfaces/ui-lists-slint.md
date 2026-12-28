---
version: 1
slug: "ui-lists-slint"
primary_target: "ui/lists.slint"
related_targets: []
---

# AniList lists screen

Scope: new screen `ui/lists.slint` inside rfin's established world (DESIGN.md). Mode: Operate.
Audience: the author and future public users who track anime on AniList and own a Jellyfin server.
Job: see what is on each AniList list, jump into the titles the library already has, request the rest through Seerr.
Constraints: Slint, no new tokens; reuse MediaCard / PosterGrid / Chip / EmptyState; screen reachable from the rail only while AniList is connected; Home untouched (other work owns it).
Structure chosen without a layout round (concept-seed asked a telemetry question first; unattended run): Downloads-style page head, status chips, then two sections per list.

## Direction contract

THESIS: A list is a to-do for your library, not a mirror of AniList. Every list splits into what you can press play on now and what you still need, so the page refuses the category default of one flat grid of covers with status badges.

OWN-WORLD: rfin's near-black ground, Inter Display heads, lavender accent-soft chips, 2:3 posters with 8 px corners and the bottom progress bar. Titles you lack are the collection-row "absent" card in its quiet form: dimmed to 42 %, no "Not in library" pill (the section head says it), a glass Request button kept in view that takes the brand fill on hover, and the accent "Requested" pill once asked.

STORY: The user opens AniList from the rail, sees "Watching · 6" selected and a line saying how many are in the library, hovers a poster to Watch or opens it, switches to Planning, and requests the missing titles in place; each card turns "Requested".

FIRST VIEWPORT: Title "AniList" (32/700) at content edge with the summary line under it and a compact Refresh button right; one row of status chips with counts; then "In your library" section head with its count and the poster grid at library card size, so posters are above the fold at 1280x800.

FORM: seed: none (pinned) "Your AniList lists in rfin: Watching, Planning and so on, matched to your library, with request buttons for anything missing." Structure follows the Downloads page head and the details collection row.

FINISH: "unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance"

## Discover tab (added)

THESIS: Discover answers "what should go on my list next", so every card carries the two next steps in place: watch it if the library has it, request it if not, and put it on Planning. It is not a second Home: rows are AniList's anime knowledge (the season, trending, titles like the ones you scored highly), not Seerr's general charts.

PLACE: a "Discover" chip with a compass icon at the end of the status chips, after a hairline divider, so the lists stay the first thing and Discover reads as a different kind of tab. Selecting it hides the filter-and-sort button (the rows are already ordered by AniList) and the summary line becomes "From AniList · Fall 2026 season".

ROWS: Home's CardRow (horizontal, paging arrows, poster size) without dimming: "This season · Fall 2026", "Trending on AniList", "For you" (recommendations from the titles you scored highest, each card saying "Like <title>"). Titles already on a list show it in the subtitle ("On Planning", "Watching"); For you leaves them out.

CARD: in the library, the normal poster with an "In library" pill (Home's Seerr rows), Watch on hover; missing, the request card with Request on hover. Titles on no list get a round glass "Add to Planning" button top right, shown on hover (bookmark glyph, 30 px, label as tooltip and accessible name; the Lists screen has no card-level keyboard focus yet, so the button is reached through the accessibility tree); while it saves it spins; once on Planning the subtitle says "On Planning" and the button goes. Errors toast.

STATES: skeleton rows while loading; a row AniList didn't answer is left out; all three failing shows the error panel with Try again; "For you" uses the highest-scored titles (60 and up), filling in with the latest Completed and Watching ones when few are scored; when there are none its place holds the "For you" head and a line saying to score or finish a few titles. A title the library lacks opens its own page in the app; only Request asks Seerr.

## Browse and anime pages (added)

ASK: "items that are not in the library open in the app and that i am able to see other season than the current one. Like in general more discover features that are integrated in the app."

THESIS: Discover is the front window, Browse the shop. Discover stays a handful of rows that each lead on ("See all", and links to the seasons around this one); Browse is one grid whose title is where you are ("Fall 2026"), stepped like the Calendar, narrowed by the shared menu. An anime you don't have deserves the same page as one you do, so it uses the Details screen, with Request where Play would be.

HOVER: no hover hints in either bar (the user found them ugly over the chips); keys live in the ? sheet and the first-arrow pill.

REFUSED: a second page design for missing titles; dimmed cards in Browse (nearly all would be); filters remembered between visits (each link opens what it says).
