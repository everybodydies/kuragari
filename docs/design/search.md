# Search

Code: `ui/search.slint`, `src/library/search.rs`, `src/lists/search.rs`, `ios/Kuragari/Browse/SearchView.swift`

Rules for every screen are in [DESIGN.md](../DESIGN.md), animations that every screen has
in [motion.md](motion.md).

## Desktop

One search field at the top with the filter menu beside it (Show: all,
in library, to request; Type: movies or shows); results split into "In
your library" (Jellyfin), "On your lists", "Request" (Seerr), "On AniList"
and "On Simkl", the first and third with their count, small and grey after the heading
(`SectionHead`, as on Lists and a person's page). Results keep the order they match in, so Search
has no sort. With "Show Seerr results in search" off (Settings >
Seerr) Search is as if Seerr weren't connected: no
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
  (the line starts with the kind, "Series · 2019"). With "Separate AniList and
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

### Animations

| What | How |
|---|---|
| Search states | Results sections, skeletons and the empty, no-results and error states fade in (180 ms, no rise) when they swap; the spinner in the field gives way to the clear button with a 110 ms fade |

## iPhone

- **Search** goes through the library, what the library lacks of the user's
  lists ("On your lists"), Seerr and the rest of AniList and Simkl, which are
  asked once the typing pauses. Each has a section, in the order set in
  Settings > Home and Discover. All but the last show two rows and "Show More",
  so the next one is never far. A section that is still loading holds its place
  with a skeleton, unless results stood under it when the wait began: the skeleton would push
  them down and let them back up with every letter. Then it comes in with its answer. A title
  shows only in the first section that has it.
  Recent searches are a list, where a swipe removes one.
- **Search in a page** (`searchInBar`): the title bar stays while the field is
  used. If it hid, the page would drop and jump back as the search closes.
