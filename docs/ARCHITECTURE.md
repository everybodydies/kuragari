# Kuragari architecture

How the app is put together. What a Rust file does stands at its top. For how it looks see
[DESIGN.md](DESIGN.md), for what the app is for [PRODUCT.md](PRODUCT.md), for building and
testing [DEVELOPMENT.md](DEVELOPMENT.md).

## The parts

```
 ui/ (Slint)          ios/ (SwiftUI)
     |                     |
    src/               crates/ffi
     |                     |
     +---- crates/core ----+        what both apps do alike
               |
  jellyfin  seerr  trackers  animemap  store  netcost
```

| Crate | What | More |
|---|---|---|
| `src/`, `ui/`, `crates/ui` | The desktop app: Rust, and its screens in Slint. `crates/ui` compiles the screens once for the app, its tests and `ui-preview` | [desktop.md](architecture/desktop.md) |
| `ios/`, `crates/ffi` | The iPhone app in SwiftUI, and the Rust it calls (`kuragari-ffi`) | [iphone.md](architecture/iphone.md) |
| `crates/core` | What both apps show or decide alike (`kuragari-core`) | the file of its subject |
| `crates/jellyfin` | Jellyfin's HTTP API, websocket, SyncPlay, downloads | [servers.md](architecture/servers.md) |
| `crates/reach` | Whether a service answers, as its client's requests tell | [servers.md](architecture/servers.md) |
| `crates/trust` | Certificates that only the user trusts, each for one server | [servers.md](architecture/servers.md#a-server-with-its-own-certificate) |
| `crates/prose` | Descriptions as plain text: each client reads its service's through it, so neither app sees HTML | the top of `crates/prose/src/lib.rs` |
| `crates/seerr` | Seerr's (Overseerr's, Jellyseerr's) API | [seerr.md](architecture/seerr.md) |
| `crates/trackers` | Clients and sign-in for Simkl, AniList and MyAnimeList, and a client for AnimeThemes | [tracking.md](architecture/tracking.md) |
| `crates/animemap` | TVDB, TMDB and IMDb ids to AniList's ids and episodes | [tracking.md](architecture/tracking.md) |
| `crates/store` | The SQLite database and the OS keychain | [data.md](architecture/data.md) |
| `crates/netcost` | Whether the connection is cellular, a hotspot or metered | [downloads.md](architecture/downloads.md) |
| `crates/stills` | Pictures of a video for the timeline, made with libmpv | [playback.md](architecture/playback.md) |
| `crates/alike` | Only tests: they read the code of both apps and fail when the same thing has two names, icons or places (`kuragari-alike`) | [DEVELOPMENT.md](DEVELOPMENT.md#testing) |

The crates know nothing about Slint or, except `stills`, about mpv. The service crates don't know
each other either: the app passes data between them. Only `core` (on
`jellyfin`, `netcost` and `seerr`) and `ffi` (on `jellyfin`, `store` and `core`) build on others.
All service crates but `store` and `netcost`, which block, are async libraries that need a tokio
runtime supplied by the caller, take `&self`, are `Clone + Send + Sync`
(each wraps one `reqwest::Client`), and accept a base URL so tests can
point them at a wiremock server. No client ids or keys are built into them: they
are constructor arguments.

`crates/core` has no window, settings or storage of its own: an app passes in what it has,
often by implementing a `Host`. What fits both apps goes in there, so a fix reaches both.

## One file for each subject

| File | What |
|---|---|
| [playback.md](architecture/playback.md) | From Play to watched, the timeline's pictures, Watch Together |
| [tracking.md](architecture/tracking.md) | What reaches Simkl, AniList and MyAnimeList, how few requests that takes, which episode is which |
| [lists.md](architecture/lists.md) | The user's lists as one, Discover, Browse |
| [seerr.md](architecture/seerr.md) | Requests, the next season, Delete from server |
| [downloads.md](architecture/downloads.md) | Offline downloads, auto-download, progress made offline |
| [servers.md](architecture/servers.md) | The Jellyfin client, services that are away, asking again, changes from other devices |
| [data.md](architecture/data.md) | What is saved where, and damaged data |
| [desktop.md](architecture/desktop.md) | Threads, stale results, long grids, notifications, updates |
| [iphone.md](architecture/iphone.md) | The Swift API, pages, background downloads |

## Main decisions

- **Rust for all that both apps do, one screen layer for each.** Only what a system has of
  its own (Slint, SwiftUI) is written twice.
- **mpv plays the video in both apps.** On the desktop it is only touched on the UI thread
  ([Threading model](architecture/desktop.md#threading-model)).
- **AniList's ids are the common key for anime**, also for MyAnimeList, since that is what
  the community lists map to ([tracking.md](architecture/tracking.md#which-entry-an-episode-is)).
- **Updates for the tracking services wait in a queue on disk**, so none is lost offline.
- **A failed load is asked again by itself** while its page is open
  ([servers.md](architecture/servers.md#asking-again-what-a-page-couldnt-load)).
- **Sign-ins are only in the system's keychain**, never in a file
  ([data.md](architecture/data.md)).

## Licence rule

Kuragari is licensed under the GNU GPL, version 3 or later (`LICENSE`). Its
libraries and font keep their own licenses, listed in
`THIRD-PARTY-LICENSES.txt`. Run `scripts/licenses.sh` to write that list again
after `Cargo.lock` or the iPhone app's player changes and before a release. It
stops at a license that isn't approved in `scripts/licenses.toml`. The part on
the iPhone app's video player, `scripts/licenses-iphone-video.txt`, is written
by hand; the script stops when it is about another version of kuragari-player.

Slint is used under GPL version 3. An app that isn't GPL, or one with extra
terms such as the App Store's, would have to use Slint under its royalty-free
license instead, which requires showing that the app uses Slint.

plezy (github.com/edde746/plezy) is GPL-3.0. **Do not read or translate its
code**, even though Kuragari is GPL too: the owner can only offer Kuragari
under other terms, such as on Apple's App Store, while all of its own code is
theirs. Build everything from public API documentation (Jellyfin OpenAPI,
Seerr/Overseerr API docs, Simkl API docs, AniList GraphQL docs, MyAnimeList API docs, the
community anime-list projects' READMEs).

## Conventions

- Dates and times go through `core`'s `dates`: what the clock says here, the
  days between two dates, and reading the servers' texts. It uses jiff, because
  chrono is no longer maintained (RUSTSEC-2026-0543). Slint still brings chrono
  along for the desktop app. Air dates are days of the calendar, so no time zone
  applies to them.
- Edition 2024. No `unwrap()` / `expect()` on network or user data.
- One `thiserror` `Error` enum per crate. The app uses `anyhow` where it only
  passes an error on, and turns errors into short toasts and logs the
  details. A function whose `Err` is the finished sentence for the user
  returns `Result<_, String>`.
- A module too big for one file is a folder of submodules by topic. Its own
  file keeps the shared types and `init` and re-exports the rest, so callers
  write `downloads::sanitize`, not `downloads::files::sanitize`. Items start
  private and get `pub(super)` only when a sibling needs them.
- Don't drop a `Result` with `let _ =` when its failure could explain a bug
  report: `app::log_failure`, or `player::try_set` / `try_command` for mpv.
- Never log tokens, or URLs that carry `ApiKey` or a login. A server address
  can have one for a proxy (`https://user:password@host`), and so does every URL
  built from it.
- UI state and callbacks live in globals in `ui/state.slint` (`AppState`,
  `Prefs`, `SyncPlay`, ...), so screens don't need prop drilling. Every
  callback declared there has a Rust handler.
- New UI follows [DESIGN.md](DESIGN.md) and uses the tokens in `ui/theme.slint`;
  durations come from the theme so Reduce motion applies everywhere.
- A short message gets a `MessageGroup` (`crates/core/src/messages.rs`), which people can
  turn off in Settings, only when it says that something went as it should.
