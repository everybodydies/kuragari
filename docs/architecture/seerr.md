# Seerr

Code: `crates/seerr/`, `crates/core/src/requests.rs`, `crates/core/src/next_season.rs`, `crates/core/src/seerr_link.rs`, `crates/core/src/seerr_address.rs`, `src/requests.rs`

How titles are requested, and what is asked for by itself.

## The client

`Client::new(base_url, api_key)`; `me()` validates the key. `search` (results
decoded one by one, so a person result can't break a page), movie and TV
details with per-season status, `request_movie` and `request_tv(Seasons)`,
each with an optional `Quality`, `quality_choices` (the profiles of the
Radarr or Sonarr that gets requests),
collections, `requests` (newest first, declined dropped; the Calendar),
`request_list` (every request, page by page, with who asked and how far its
download is), `approve`, `decline`, `retry` and `delete_request`,
and `poster_url` for the TMDB image CDN. The key is sent as an
`X-Api-Key` header marked sensitive, never in a URL. 403s for quota and
missing permission are told apart.

`seerr_address::find` finds the server from what was typed: without `http://`, without the
port, or with the address of one of Seerr's pages. It asks each place what it is without the
API key, and only Seerr gets that.

## Which seasons are missing

Seerr only finds a season in the library when it next scans it, and until then calls it
missing. So whatever offers a show's seasons reads them with `requests::tv_with_library`,
which marks those the library has files of as there, also in part. It goes by the season's number, as
Seerr's own scan does.

## Offering the next season

`next_season` offers to request a show's next season near the end of the one
being watched. An app calls `look` once an episode is half over, so the answer
is there by its end, and `finished` when it was watched. `over_the_end` and
`on_the_page` are the two places that ask, each once; `answer` takes the answer.
The library may number seasons otherwise than Seerr, so the episode is found
there by the day it aired, and where that isn't certain nothing is asked. A
finished episode is kept in the store until its next season is settled: there is
none to request, it was answered with no, or Seerr has the request (the app says
so with `sent` or `not_sent`). So a question or request that is cut short by
closing the app, or by the server or Seerr being away, comes back with
`look_at_waiting`. A season that was declined, sent or undone is saved for the
account and never comes up again. One whose question was left without an answer
(`left_open`) comes once more, and the second time that is a no. Automatic still asks during a
rewatch and for a season that was deleted.

## Which season an entry is

`season_of` says which season of a show on Seerr an entry is (`Of` in its
`Target`), for the ticks in the request sheet and for "Requested", which is only
for the seasons that were asked for. The anime lists come first
(`Mapper::tmdb_place`). For an entry they lack, the day it starts on AniList is
looked up among Seerr's episode dates, then the name is read ("Cour 2", "Season
2"). What isn't certain is `Unclear` and ticks nothing. `lists::seerr` finds the
show by the entry's own name, then without its season or part.

## A request that fails

A request that Seerr doesn't take, or that can't reach it, is given up: the cards go back,
and a message says so with Try again. Nothing is kept to be sent later. Quitting while
the Undo is offered sends it first.

## Delete from server

`server_delete` words the question before something is deleted from the server, and does
it: through Seerr for a whole title that Radarr or Sonarr has, else in Jellyfin, whose
permission counts either way.
