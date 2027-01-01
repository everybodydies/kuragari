# Lists, Discover and Browse

Code: `crates/core/src/my_list.rs`, `crates/core/src/lists/`, `src/lists/`, `crates/ffi/src/lists.rs`

How the lists of all services become one, matched to the library.

## One list out of several

`my_list` tells which entries of Simkl's and AniList's are the same anime (a
correction first, then the ids Simkl gives, one to one). Simkl often has a new
anime under its MyAnimeList id only, so AniList is asked for the other one:
for a single title when it is needed (`on_simkl`, `on_anilist`), and for the
lists once per anime (`name_all`, kept with the lists). It also holds the setting
that says where anime goes (`AnimeOn`: a switch per service, and whether a change
made by hand goes to all of them). `Rules::updating` and the lookups in `tracking` (`anime_on`)
apply it, on top of the libraries that are switched off per service: neither
brings a service back that the other leaves out. When every service that is on
was signed out since, `AnimeOn::among` takes the connected ones. A title is anime when AniList
has it or Jellyfin's genres say so.

## Matching to the library

`lists` is the screen Lists (the code still says `my_list` in places). `fetch` loads one
service's lists and matches them to the library (`library`, `matching`: an anime season
only where the show has files of it). The seasons a show has files of tell that in one
request for the whole library. They don't where AniList's entries share a season (two
parts of one, or all seasons as one long one on TMDB) or where the server puts a show
together from several folders: `tell_episodes` reads the episodes of just those shows, and
`animemap`'s `Mapper::held` says which entries they are of. What neither tells counts as
there. `one_list` joins what both services loaded (`merged`), and `words` has the sorting
and what a card says. Simkl's lists come without average scores: `scores` keeps them for
30 days and says which to ask for next. Each app keeps what it loaded and draws from that,
so either service can fail or refresh alone.

A title the library lacks has the cover of the service its card is from, also when that
service has none: Simkl's titles don't borrow AniList's. The page it opens can therefore
show another one, as an anime of Simkl's opens AniList's page.

The library is kept in two forms, here and in `anime_match` (the airing row, the
Calendar, downloads). That one only knows the show: whoever has to know whether a season is
there asks the one here, as the Calendar does (`LibraryIndex::show_with`). It asks by
AniList entry, which the anime lists know for an episode that Jellyfin or Seerr brings. After ten minutes, or once something is known to have come or gone
(`library_mark::moved`), the next one who needs it asks the server
whether anything changed (`library_mark`, `Client::library_changed`), and it is only read
again if so, if the server can't tell (Jellyfin 10.10) or takes long, and once a day.
Favourites are read each time. Watched marks aren't noticed, so a screen that shows them
asks for them itself, as the airing row does.

## Discover's rows

`discover_rows` names the rows of Discover, says which there are with
the services in use, and puts them in the user's order: each app keeps the
`Arrangement` in its settings.

## Who does what

- The screens keep what each service loaded and draw from that; `src/lists/service.rs`
  has it on the desktop, `crates/ffi/src/lists.rs` for the iPhone.
- MyAnimeList is not a third column beside AniList: `Service::AniList` in `src/lists`
  means the anime lists, whoever has them.
- What Discover's rows are and how they are read is in `lists::discover`, what a
  catalogue can be asked in `lists::catalogue`, and putting a title on Planning in
  `lists::planning`.
- The list editor reads one entry fresh and sends only the fields that changed. What a
  form means on each service is in `list_entry`; `list_entry::both` says what of a
  change goes to the other services, whose parts are sent after the form's own is
  through or waits.
- Search leaves out what is on the user's lists or, above it, to request, but not what
  the library has, since a wrong match would hide it.
- What becomes known of a title (requested, on another list, another score) goes to
  every place that shows it: `src/everywhere.rs` on the desktop, `Finds` in
  `crates/ffi/src/discover.rs` for the iPhone. A new place that keeps titles is added there.
