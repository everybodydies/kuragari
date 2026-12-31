# Lists, Discover and Browse

Code: `ui/lists.slint`, `ui/browse.slint`, `src/lists/`, `ios/Kuragari/Lists/`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

The user's lists on every service in one: reached from the rail's list icon
(Ctrl+L) while one is connected; the icon stays lit in Browse and in the
search. With one service connected it has that one's titles. Statuses have
AniList's names. An anime on both is one card, as AniList has it; no mark says
that the two differ. When one service doesn't answer, its notice line stands
above the other's titles, and only when neither did is there an error panel. The
first load waits for both, so titles don't push each other around. Discover
joins both: anime rows from AniList, movies and shows from Simkl, in the order
set in Settings > Home and Discover > Rows on Discover. With every row off, the links stay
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
Movies / Series / Anime) and with both services "From" (Both / AniList /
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
· Space plays · R requests · [ ] switches lists · F sorts and filters · Esc hides · ? all keys").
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

A card the library lacks opens its own page on click or Enter ([Anime page](#anime-page));
that never asks Seerr by itself.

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
average in the score bubble (see "Shape" in [DESIGN.md](../DESIGN.md#shape)). Titles in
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
list it. The bookmark says "Add to Planning", as for AniList: Simkl's own name
for the list, Plan to watch, is not used in the apps.

### Browse

Opened from Search in Lists, Discover's links, a row's "See all" or a genre on
a title's page; Back returns there, and the rail keeps Lists lit. A sticky glass
bar like the lists': the season as the title ("Fall 2026", "2026", "Top
rated", "Trending", "All anime") with "From AniList" beside it in
secondary, and on the right "This season" ‹ › as in Calendar (hidden
while it is the one showing; the arrows dim at 1960 and next year). Under it the chips
Movies, Series and Anime (while Simkl is connected) and past a hairline Any season, Winter, Spring, Summer, Fall, the filter tags, and at the far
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

Simkl has no seasons to step through, so there the chips are Movies, Series
and Anime, always one of them, and the stepper is gone ([ and ] change the
type). The title says order and type ("Trending movies on Simkl", which then
leaves out "From Simkl", "Popular anime", "Top rated series"). The menu has Trending, Popularity, Score and Release
date, each one way only, the genres Simkl has for that type, and Format for
anime. Changing type keeps the order, and the genre and year where the new
type has them. Simkl searches one type at a time, so the field says which
("Search movies on Simkl") and stays open while the type changes, with the
same text. With AniList connected too, anime is AniList's: the Anime chip opens
its Browse in this one's place, Movies and Series lead back, the search text
goes along and each keeps its filters. Search opens the kind picked last. Simkl takes no filters with a search, so the menu then offers
only Show.

### Anime page

An anime the library lacks opens on the Details screen (from the lists,
Discover, Browse, the Calendar, or another anime's page), filled from
AniList: same head, poster handoff and arrival. Meta "2026 · TV · Airing
· 24 episodes · ★ 8.4", the AniList pill and the airing pill. Actions:
the main one (primary), Add to Planning until it is on a list, Rate, Trailer, and
the sliders, whose menu has Open in, as a title in the library has it
([title.md](title.md#the-sliders-menu)): AniList first, then MyAnimeList, Simkl and Seerr while
connected; and Open in library for a series that is partly there. Too narrow, Add to Planning and Trailer
become outlined icon buttons.
With Seerr the main button is only about getting the title: "Request" (also R),
"Request more" while some of a series is there or asked for, and "Requested" or "On its
way" (with the clock) all open the request sheet. "Open in library" takes its place once
all of it is there. An account that can't request has a grey "Can't be requested",
with why under the buttons. For an anime only the season whose page it is counts. Without Seerr it is only about your list:
"Add to Planning", then "Edit list entry".
Seerr under Open in opens the title's page on the user's own Seerr. Seerr is asked
for it first, by its TMDB id or else by name, and the sliders rest for at most
4 seconds. If Seerr doesn't have it, its search opens with the title filled in.
Nothing opens once the page was left.
It is an anime's one page: a title of Simkl's opens it too, so Simkl's own page
is only for movies and shows, for anime while AniList doesn't answer, and with
Anime set to Only Simkl. Where it stands on MyAnimeList and on Simkl is a pill each beside
AniList's, for those that anime goes to; MyAnimeList's is missing when that doesn't have it. When the services cut a show up
differently, a title of Simkl's opens at the part the user is at, and one caption
line under the buttons says so. Simkl's pill is then about the whole entry and
opens it on Simkl. For an anime Simkl has no entry for, Simkl under Open in goes to the
closest one, which a note under it says. Under the description the genres as chips, each
opening Browse. Then "Where to watch" (streaming sites, open the
browser), "Characters & voices" (the cast row: character over voice
actor), "People you follow" (as on Details), "Related" (the franchise: "Prequel · 2023 · Completed", prequels
and sequels first), "More like this" and Details (studio, season, aired,
length, source, score, other titles, tags without spoilers). Cards in
both rows open, play, request and plan as in Discover. The last eight
pages are kept for half an hour, so Back is instant.

## iPhone

- **Lists** is a wall of posters, "In Your Library" and "Not in Your Library". The scores
  are on the posters; the books aren't, as the headings say it. What the library lacks
  opens its own page (see "A title you don't have" in
  [requests.md](requests.md)).
  Holding a cover offers Request, the list editor and the website. Where anime goes is in
  Settings under Tracking.
- **Discover** has a row of posters for each of AniList's and
  Simkl's, and at its end the seasons and
  lists people look for. A row's title with a chevron opens all of it. That page is a wall of
  posters with the season as a menu in the bar (on Simkl a switch between Movies, Series
  and Anime) beside the filter; while other titles load, the old ones
  stay, dimmed. What a card opens is what it opens on Lists. Holding one that
  is on no list offers "Add to Planning", and
  "Add to Another List" for the rest. The rows are ordered in Settings under
  Home and Discover, with the same list as Home's.
