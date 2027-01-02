# Stored data

Code: `crates/store/`, `crates/core/src/saved.rs`

What is saved, where, and what happens when it is damaged.

## Where data lives

Paths come from `directories::ProjectDirs` for `kuragari`
(`~/.local/share/kuragari` and `~/.cache/kuragari` on Linux; the platform
equivalents elsewhere). If there is no database there yet, `old_name.rs`
copies the one from when the app was called rfin.

| What | Where |
|---|---|
| Settings, caches, tracker queue | `<data dir>/kuragari.sqlite3` |
| The database's daily copy, and the last damaged one | `kuragari.sqlite3.copy` and `kuragari.sqlite3.damaged` beside it |
| Log, with crashes | `<data dir>/logs/kuragari.log`, and `kuragari.old.log` for the part before (2 MB each) |
| Preferences | settings key `prefs` (one JSON value) |
| Download list | settings key `downloads` (one JSON value; each entry keeps its Jellyfin item) |
| Series of downloaded episodes | settings key `downloads.shows` (Jellyfin series items by id; fetched again if lost, and once a day), and in `downloads.shows.checked` when each was last read from the server |
| Library shows on the AniList Watching list | settings key `downloads.watching` (while that auto-downloads) |
| The same for MyAnimeList's and Simkl's | settings keys `downloads.watching_mal`, `downloads.watching_simkl` |
| Episodes set back to unwatched, for auto-download | settings keys `set_back.<user id>.<series id>` (also what was watched at the last check), `set_back.marks.<user id>` |
| Their seasons on the lists, to go on after one that is finished | settings key `downloads.watching_seasons` |
| Jellyfin server and account | settings keys `jellyfin.last_server`, `jellyfin.account` |
| Seerr address, tracker client ids | settings keys `seerr.url`, `simkl.client_id`, `anilist.client_id`, `mal.client_id` |
| Certificates that the user trusts, each with its server | settings key `trusted.certificates` |
| Corrected tracker matches | settings key `tracker.matches` (one JSON value, by Jellyfin item id and season) |
| What was watched at the last look, and what was played here since | settings keys `elsewhere.known`, `elsewhere.here`, `elsewhere.looked` |
| Simkl lists as last read | settings key `simkl_library` (one JSON value, with whose they are) |
| Average scores of Simkl's titles | settings key `simkl_titles` (one JSON value, by title, with the day read) |
| A library's filters on the iPhone | settings key `library.filters.<id>`; what they ask the server for is `kuragari_core::browse::Picks`, which the desktop's grid uses too |
| AniList's answers | the store's cache, keys `anilist:...`, by account |
| Home as last loaded, shown at the next start (up to 14 days old) | the store's cache, key `home.last.<server id>:<user id>`; gone after signing out |
| The filters of Lists on the iPhone | settings key `my_list.filters` |
| Volume, track choices per show | settings keys `player.volume`, `tracks.<series id>` |
| Version picked for a movie or show | settings keys `version.<series or movie id>` (a movie: under the id of each version) |
| Library of a show or movie | settings keys `library.<series or movie id>` |
| Install id sent to Jellyfin | settings key `device_id` |
| Tokens and keys | OS keychain, service `kuragari` (iOS: `kuragari.after-unlock`): `jellyfin.token`, `simkl.token`, `anilist.token`, `mal.token`, `seerr.api_key` |
| Image cache | `<cache dir>/images` (files named by SHA-256 of the URL, written to a temp file and renamed). The iPhone app has a `URLCache` instead. Neither keeps a picture over 150 days: TMDB allows six months at most |
| Anime lists | `<cache dir>/anime-lists` |
| Downloaded media | `Kuragari` in the videos folder (`rfin` if that is already there), or the folder set in Settings |

## The store

One SQLite database in WAL mode. The API is synchronous and each call is one
short transaction; clones share one connection behind a mutex. Migrations
run in `IMMEDIATE` transactions keyed on `user_version`, and a database from
a newer build is refused with a clear error.

Both apps open it through `kuragari_core::saved`, which goes on when the file
is damaged (`rescue`):

- Every start checks the file (`PRAGMA quick_check`). Once a day `copy_daily`
  copies a sound one to `<file>.copy`, without the cache. A sign-in makes a
  new copy at once: the token in the keychain is of the last account.
- A damaged one is kept as `<file>.damaged`, and a new file takes its place in
  one step. What can still be read whole is taken from the damaged file, table
  by table. Most of the file is cache, so usually nothing else is lost and the
  user isn't told.
- Settings that can't be read come from the copy, or are gone without one. The
  user is told either way (`saved::notice`), also when the app stops before it
  can say so. What was only true when the copy was made is taken out
  (`saved::without_the_outdated`), or it would be done twice: updates for the
  trackers and offline progress that waited, what was watched at
  the last look, episodes to ask Seerr for a next season about, and deletes waiting on an Undo. A new list of things to send or
  delete later belongs there too. Nor may anything on it go out for the next account: on
  signing out, or when the sign-in expires, it ends or waits for its own account
  (`leave_account` on the desktop, `sign_out` and `expired` in `crates/ffi/src/account.rs`).
- Files of downloads that the older list doesn't have stay on the disk.
- When it can't be repaired, on a full disk for example, the app still starts if
  its settings can be read.
- Only damage counts. A database from a newer build or a file that can't be
  opened (an iPhone that is still locked) is left as it is.

- `settings`: JSON values by key (`get` / `set` / `delete`). The parts to skip
  that someone set for a show are under `show-marks.<series id>`, by season
  (`crates/core/src/marks.rs`). They come before the server's marks, which come
  before chapter names; another source would go between those two. Parts of
  the user's own are `SegmentKind::Own` with a number, kept with their name and
  what to do in `SeasonMarks::own`, so ask `SeasonMarks` and not `Skips` what
  happens at a part and what it's called.
- `cache`: small response cache with expiry.
- `queue`: pending tracker updates. `enqueue(service, dedupe_key, payload)`
  checks the dedupe key against recent history (24 h) in the same
  transaction; `due(now, limit)`, `mark_done` (moves the row to history),
  `mark_failed` (exponential backoff, at most 6 h).
- `secrets`: tokens and keys in the OS keychain (Windows Credential
  Manager, macOS Keychain, Secret Service on Linux), service name `kuragari`
  (entries from the old name `rfin` are still read, and deleted on sign-out).
  On iOS it is `kuragari.after-unlock`: those can be read while the iPhone is
  locked, once it was unlocked after a restart. Entries under `kuragari` move
  there when they are read.
  When no keychain can be reached the app may choose an in-memory store
  and tells the user. Secrets are never written to a file.
