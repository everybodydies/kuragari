---
version: 1
slug: "ui-calendar-slint"
primary_target: "ui/calendar.slint"
related_targets: ["src/calendar.rs", "src/calendar/timeline.rs", "src/calendar/show.rs"]
---

# Calendar surface brief

Scope: new Calendar screen (ui/calendar.slint, src/calendar.rs), reachable from the rail. Mode: Operate.
Audience: the rfin owner, who follows airing anime on AniList, watches shows from their Jellyfin library and requests titles through Seerr.
Job: see what airs or arrives this week (and this month), open the title, spot requests that are still waiting.
Constraints: established rfin world (DESIGN.md tokens, Inter, 72 px rail, sticky glass bar like Library). Reduce motion respected. Filters must be easy to swap for the shared filter menu ("Add filter and sort menus" thread).

## Direction contract

THESIS: A schedule read at a glance, led by artwork like the rest of rfin. Refuses the office-calendar grid of coloured event pills and a legend you have to learn.

OWN-WORLD: Near-black ground, the Library's sticky glass bar, 8 px corners, hairline day columns. Status is said with one small glyph and one word (Airs, In library, Requested) in the same pill language as the details tracker pills; accent only for today and for things airing within a day.

STORY: The viewer opens Calendar, sees this week with posters under each day, today ringed, sees "Ep 8 · 18:30" lines, opens a show with one click, switches to Month for the overview, and narrows with Filter (source, type, status) and Sort.

FIRST VIEWPORT: Bar: "Calendar" title, period ("21 to 27 Dec 2026") in secondary, prev / Today / next, Week|Month chips, the sort-and-filter button with its count badge at the right; notices (connect a source, a source failed, filters hiding titles) join the bar as lines. Below: the week opens scrolled to today; each day is a band with its date at the left and 2:3 posters wrapping across, each with a time or state pill, the title and the episode. Under 760 px the date sits above its posters.

ENDLESS SCROLL (23 Dec 2026): both views run on through all weeks, loading four at a time near an end; nothing on screen moves for them; weeks run on without headings (each day has its date, the bar names the week in view); the ends say how far the dates go.

FORM: Week as one band per day with its posters wrapping across it; month as a grid of text lines, each line a status glyph plus the time or a state word. seed: none (pinned) "a month or week view" and "add a filter option" (the owner's words fix the two views and the menu; this extends Library's bar and Home's poster language, so no structure roll was dealt)

FINISH: "unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance"
