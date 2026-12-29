# Building and developing Kuragari

How to build the app, run its tests and preview its screens. For how the code
fits together, see [ARCHITECTURE.md](ARCHITECTURE.md); for the visual design,
[DESIGN.md](DESIGN.md).

## Build and run

Linux is the system Kuragari is tested on. The macOS and Windows steps are
here for anyone who wants to try, but there is no release for them yet.

Needs Rust 1.89+ and the libmpv **development** files (mpv 0.35+).

```
cargo run --release
```

### Install libmpv

**Linux**
- Debian / Ubuntu: `sudo apt install libmpv-dev`
- Fedora: `sudo dnf install mpv-devel`
- Arch: `sudo pacman -S mpv`

Sign-ins are stored with the Secret Service (GNOME Keyring, KWallet or
KeePassXC). Without one, Kuragari still works but asks you to sign in again
after every restart.

**macOS**
- `brew install mpv`. `build.rs` adds Homebrew's lib folder to the linker
  path automatically. Sign-ins go to the macOS Keychain.

**Windows (MSVC toolchain)**
1. Download a `mpv-dev-x86_64-*.7z` build from
   https://github.com/shinchiro/mpv-winbuild-cmake/releases and unpack it,
   for example to `C:\libs\mpv`.
2. In a "Developer PowerShell for VS", make an import library from the DLL:
   ```
   cd C:\libs\mpv
   "EXPORTS" | Out-File mpv.def -Encoding ascii
   dumpbin /exports libmpv-2.dll |
     Select-String '^\s+\d+\s+[0-9A-F]+\s+[0-9A-F]+\s+(mpv_\S+)' |
     ForEach-Object { $_.Matches[0].Groups[1].Value } |
     Out-File mpv.def -Append -Encoding ascii
   lib /def:mpv.def /name:libmpv-2.dll /machine:x64 /out:mpv.lib
   ```
3. Build with `$env:MPV_LIB_DIR = "C:\libs\mpv"; cargo run --release`
4. Copy `libmpv-2.dll` next to `target\release\kuragari.exe` (or add the
   folder to `PATH`).

With the GNU toolchain (`x86_64-pc-windows-gnu`) step 2 is not needed:
point `MPV_LIB_DIR` at the folder with `libmpv.dll.a`. Sign-ins go to the
Windows Credential Manager.

**Windows, built on Linux.** Good for checking that it compiles, and Wine runs
the tests and most of the app. Needs `mingw-w64`, `wine64`, the unpacked
`mpv-dev-x86_64-*.7z` and `rustup target add x86_64-pc-windows-gnu`.

```
export MPV_LIB_DIR=/path/to/mpv CARGO_BUILD_PIPELINING=false
export WINEPATH="Z:$MPV_LIB_DIR"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine
cargo test --workspace --exclude kuragari-ffi --target x86_64-pc-windows-gnu
```

Wine has no media controls and no notifications, and doesn't show how the graphics
card decodes: those need a real Windows.

## The Linux download

`packaging/linux/build.sh` makes the AppImage on any computer with Docker, and
puts it in `target/appimage/dist`. The first run also compiles FFmpeg and mpv,
which takes a while; later runs reuse them.

- It is built on Ubuntu 22.04, so it runs with glibc 2.35 or newer. Graphics
  drivers, fontconfig and ALSA come from the system it runs on, the rest is
  inside. `package.sh` stops when something in it is too new or missing.
- FFmpeg, mpv and what they need are pinned in `packaging/linux/sources.txt`.
  Update them there; nothing else does it for you, so look for security fixes
  before a release, above all in FFmpeg and OpenSSL. Lua, uchardet and
  libxcb-xkb come from Ubuntu and stay as they were when Docker first built the
  image: `docker build --pull --no-cache -t kuragari-linux-build packaging/linux`
  gets their updates.
- The GPL asks for the source of what is bundled. The build puts it in
  `kuragari-<version>-bundled-sources.tar`: publish that next to the AppImage.

## Debug switches

- `RUST_LOG=kuragari=debug` for more logging. It goes to the terminal and to
  `logs/kuragari.log` in the data folder, with a stack trace for each crash.
- `KURAGARI_MPV_OPTS="name=value name=value"` passes extra mpv options, for
  example `hwdec=no` or `profile=fast`.
- mpv checks https certificates (`tls-verify`), against the system's list
  where that is a file. On Windows it isn't, so a libmpv whose FFmpeg uses
  OpenSSL may refuse every https stream until `tls-ca-file` points to one.
  mpv-winbuild's build of 8 November 2026 (mpv 0.42) doesn't need it: under Wine
  it went by the system's list.
- `KURAGARI_SIMKL_API`, `KURAGARI_ANILIST_API` and `KURAGARI_MAL_API` point the
  trackers at a test server. MyAnimeList's API is then under `/v2` there and its
  sign-in under `/v1/oauth2`.
- `KURAGARI_UPDATES_API` is asked for the newest release instead of GitHub, by a
  debug build and by `scripts/install-linux.sh`. It answers as GitHub's
  `/repos/.../releases/latest` does.
- On software OpenGL (llvmpipe, e.g. in a VM) Kuragari applies mpv's `fast`
  profile automatically.

## Development

```
cargo test --workspace                 # unit + mock-server tests
scripts/dev-jellyfin.sh                # local Jellyfin in Docker with test media (demo / demo)
JELLYFIN_TEST_URL=http://localhost:8096 cargo test -p jellyfin --test live
cargo run --bin ui-preview -- home     # every screen with mock data, no server or mpv
```

### See a change to a screen without building

Building after a change in `ui/` takes over a minute. With Slint's live preview
the screen changes a few seconds after you save the file:

```
SLINT_LIVE_PREVIEW=1 cargo run --bin ui-preview --features slint/live-preview -- home
```

The first build with it takes as long as any other. It reads the `.slint` files
while it runs, so it is only for trying things out: a property or callback that
the Rust code uses still needs a build when it is added, renamed or removed, and
the final look is checked without it. Don't add the feature to `Cargo.toml`.

### See one iPhone screen as a picture

Xcode can turn one screen of the iPhone app into a picture, with the app's real
controls and the demo's data. That is enough to compare two designs. For
movement, swiping and scrolling use the simulator.

The previews are in `ios/Kuragari/Demo/PagePreviews.swift`: "Page" opens a page as
if its card had been tapped, without the tab bar, and "Tab" shows the app on one
of its tabs, with the demo's question about a finished season over it.

1. Run `scripts/ios-rust.sh`, again after each change in Rust.
2. Change the screen, and point "Page" or "Tab" at it. For the hardest names and
   numbers, change `.usual` for previews in `Demo.asked` to `.worst`. Neither
   change to the demo is for a commit.
3. Open the file in Xcode, which shows the previews beside it. The demo answers
   after a moment, so wait until the page is filled.

An agent does the third step with the tools of Xcode's MCP server (Xcode 27.3),
also while Xcode is closed:

1. `XcodeOpenWorkspace` with `ios/Kuragari.xcodeproj`. The first time, the owner
   has to allow the agent and the folder in the menu bar. Each folder is asked
   for, so keep one copy of the repository for previews, and use it for one design
   at a time.
2. `XcodeSwitchRunDestination` to a simulator that nothing else is using.
3. `RenderPreview` with `Kuragari/Demo/PagePreviews.swift`, `displayMode`
   `interactive` and `snapshotDelay` 4, or the picture is taken before the data is
   there. `previewDefinitionIndexInFile` is 0 for "Page" and 1 for "Tab". The
   first picture takes minutes, so give it a `timeout` of 400. Later ones took 30 to
   70 seconds after a change, and 5 without one.
4. `XcodeCloseWorkspace`, and undo what was only for the picture.

### The screens of ui-preview

`ui-preview` screens: signin, home, library, details, details-series,
signin-quick-connect (`-asking`, `-expired`, `-off`), search, person, settings, settings-pin, lists, lists-planning, lists-discover, browse, anime, title, player, player-skip,
player-upnext, plus loading / empty variants. `library-filtered`, `search-filtered` and
`downloads-filtered` start with filters on; `library-nomatch` shows the
"Nothing here matches" state. `search-offline` (`-empty`, `-none`, `-worst`
with awkward titles) shows Search without the server. `search-lists`
(`-only`, `-late`, `-worst`) shows it with titles of the user's lists.
Set `PREVIEW_FIND=loading`, `refreshing`, `error`, `note`, `many`, `worst` or
`more` there for how AniList and Simkl answer, `PREVIEW_MERGED=1` for the two
in one section, and `PREVIEW_ORDER=simkl,library` for the order of the sections.
`browse-search` (`-loading`, `-error`, `-none`, `-nomatch`, `-worst` with
awkward titles) shows Browse's search. `browse-simkl` (`-filtered`, `-error`,
`-nomatch`, `-empty`, `-search`, `-search-none`, `-search-error`, `-search-worst`)
shows Browse for Simkl. My list is `mylist` with both services connected (`-planned`, `-down`,
`-loading`, `-error`, `-empty`, `-discover`), `lists` with only AniList and
`lists-simkl` with only Simkl.
Set `PREVIEW_FAVOURITE=1` for a filled heart on a details screen and
`PREVIEW_FAVOURITES=one`, `many` or `worst` for Home's Favourites row.
Set `PREVIEW_HOME_ROWS=<order>[/<hidden>]` for a Home rows arrangement,
`PREVIEW_DISCOVER_ROWS=<order>[/<hidden>]` for My list's Discover
(`simkl:trending-shows/anilist:season`, or `/all` to hide every row),
`PREVIEW_NO_SEERR=1` / `PREVIEW_NO_ANILIST=1` for those not connected,
`PREVIEW_LIBRARIES=one|worst` for one library or 25 with awkward names, and
`PREVIEW_DRAG=<x>,<y>,<x2>,<y2>,<ms>[,<hold>]` to drag.
`person-empty`, `person-seerr-error`, `person-noseerr` and `person-worst`
show a cast member's page in its other states.
`title-film`, `title-seerr`, `title-requested`, `title-owned` and `title-worst`
show the page of a title from Simkl or Seerr in its other states.
`calendar`, `calendar-month`, `calendar-filtered`, `calendar-empty`,
`calendar-loading` and `calendar-note` show the Calendar (today is Wednesday
23 Dec 2026, with weeks from 2024 to April 2027 to scroll through).
Set `PREVIEW_CALENDAR=slow`, `failed`, `one` or `worst` for weeks that take
3 seconds, don't load at first, a single entry, or awkward names and 26 in a day.
`lists-simkl`, `lists-simkl-planned`, `lists-simkl-anime`, `lists-simkl-none`,
`lists-simkl-loading`, `lists-simkl-error`, `lists-simkl-empty` and
`lists-simkl-discover` show the lists screen for Simkl; `PREVIEW_LISTS=worst` fills it with the hardest titles.
Set `PREVIEW_HOP_NOTE=1` on anime for the line when a title of Simkl's opened one of its parts,
and `PREVIEW_ANIME_LISTS=one` or `none` for AniList alone, or an anime on neither list.
Set `PREVIEW_AWAY=1` for Simkl, AniList and Seerr that can't be reached.
Set `PREVIEW_SHORTCUTS=1` to open the keyboard shortcuts sheet over any screen,
`PREVIEW_SETTINGS_SEARCH=<text>` to type into Settings' search and
`PREVIEW_SETTINGS_JUMP=<section>:<title>` (e.g. `Subtitle style:Outline`) to jump to a
setting.
Set `PREVIEW_RATE=rated`, `sheet`, `sheet-rated` or `none` on a details
screen or downloads-show for the Rate button and sheet, `offer`,
`offer-100` or `offer-movie` on any screen for the card after finishing,
`PREVIEW_SEASON=1` (or `long`) for the one that asks for the next season (on
player-upnext the question on that card), and
`PREVIEW_SHOW_INFO=none` for a downloaded show whose details aren't known.
`downloads-show` (`-offline`) is the series page on its Downloaded side; `details-series`
starts on All episodes (`PREVIEW_DOWNLOADS=none` for a show without downloads).
`anime-listed` shows an anime page on the Planning list, `anime-worst` one with a
long title and both trackers' longest lines.
Set `PREVIEW_FRIENDS=none`, `one` or `worst` on `anime` and `details-series` for the
people you follow on AniList.
Set `PREVIEW_EXTRAS=none`, `one` or `worst` on `details` and `details-series` for the
trailer and the extras.
Set `PREVIEW_ENTRY=listed`, `new`, `loading`, `error`, `failed`, `busy`,
`down` (AniList isn't answering), `waiting` (a change wasn't sent yet),
`baddate` or `long` on any screen for the AniList list editor.
`simkl`, `simkl-done`, `simkl-movie`, `simkl-long` and `simkl-down` show it for Simkl,
`both` (`-differs`, `-new`, `-none`, `-asking`) for an anime on AniList and Simkl, and
`three` (the same endings) with MyAnimeList too.
Set `PREVIEW_TRACKERS=simkl,anilist,mal` (some of them, or `none`) on
settings-connected for the services that are connected.
Set `PREVIEW_SERVER_DELETE=show`, `movie`, `loading`, `error` or `worst` to open Delete
from server on a details screen, and `menu` to only have it in the options menu.

Set `PREVIEW_MATCH=open`, `picked`, `fixed`, `skip`, `searching`, `none` or
`error` on a details screen for the Fix match sheet.
Set `PREVIEW_ENDING=1` on player-upnext for the card over the last seconds.
Set `PREVIEW_SYNCPLAY=list`, `group`, `group-sheet` or `group-watch-sheet` to show Watch Together
(the group sheet, and the group pill in the player).
Set `PREVIEW_SKIP_IN=3` on player-skip for the countdown to an automatic skip,
and `PREVIEW_SKIPPED=1` on player-skip or player-upnext for just after one.
Set `PREVIEW_REWATCH_ASK=seasons`, `one` or `worst` on player for "Start a rewatch?"
(with `,<ms>` after it from then on).
Set `PREVIEW_STOPPED=1` on player-upnext for a countdown stopped by pausing.
Set `PREVIEW_KEYS=s,wait800,b` to press keys, with pauses, and `PREVIEW_LETTER_LOAD=<ms>` on library for a slow jump to a letter or the end.
Set `PREVIEW_TRACKS=few`, `one` or `worst` with `PREVIEW_KEYS=t` on the player
screens for short, single or awkward tracks in the audio and subtitle menu.
Set `PREVIEW_SKIP=0..2` for every skip setting at once, and
`PREVIEW_SHOW_SKIPS=0..2` on details-series for a show with its own intro and
credits choices.
Set `PREVIEW_PARTS=1`, `own`, `long` or `none` on the player for "Parts to skip"
with chapters, parts of the user's own, awkward names or no chapters,
`PREVIEW_MARKING=recap`, `intro`, `credits` or `preview` (then `,moves` or
`,empty`) for marking one, `PREVIEW_ASK=1` for the question after
going back, `PREVIEW_AHEAD=1` on player-skip for the button of a part that moves
around, and `PREVIEW_PARTS_SET=3` on details-series for that many parts set.
Set `PREVIEW_LIBRARIES=worst` on settings for long, short and non-Latin library
names in "Languages per library", and `one` or `worst` on settings-connected
for "What gets updated". `PREVIEW_TRACKERS=simkl`, `anilist` or `none` there
connects only that service.
Set `PREVIEW_IMPORT=one`, `many`, `worst` or `error` on settings (with
`PREVIEW_SETTINGS_TAB=Advanced`) for a settings file that was picked to import.
Set `PREVIEW_NEW_VERSION=0.4.0` on settings for a newer version that is out, with
`PREVIEW_UPDATE=offer`, `fetching`, `failed` or `installed` for one that Kuragari can
install, and `PREVIEW_PACKAGED=1` for a copy from a package manager.
Set `PREVIEW_TOAST="Saved;!Couldn't save;^Deleted 3 downloads"` for a stack of messages
whose time stands still (`!` an error, `!!` one with a button, `?` a notice, `^` Undo,
`@Meridian S2E5|Simkl:Marked watched|AniList:Ep 17` what the services were told), or
`PREVIEW_TOASTS="1000:Saved;1500:^Deleted 3 downloads"` to have them come after so many ms.
Set `PREVIEW_OWN_APP=1` on settings for the steps that register your own
Simkl and AniList apps. MyAnimeList's always show.
Set `PREVIEW_SIMKL_V1=1` on settings-connected for a sign-in from before
Simkl's AUTH V2.
Set `PREVIEW_SYNC=on` or `off` for synced shows (details-series,
downloads-show, settings), `PREVIEW_SETTINGS_TAB=Downloads` to open Settings on
a section (its name or number), `PREVIEW_OUTPUT_MISSING=1` for an audio output
that is unplugged, `PREVIEW_CELLULAR=1` (settings, downloads) for downloads held
back on cellular, `PREVIEW_DELETE=0..3` for its "After watching" choice and
`PREVIEW_CONFIRM=settings` (or `s0` on downloads-show) for the delete
confirmation.
Set `PREVIEW_DOWNLOADS=worst` on the downloads screens for awkward titles, missing
posters, big numbers and many shows. Set `PREVIEW_NEWER=1` there and on details
for newer files on the server.
`PREVIEW_WAITING=<n>` puts a number of requests to answer on the rail.
Set `PREVIEW_REQUESTS=member`, `worst`, `empty`, `one`, `loading`, `error`,
`stale` or `more-failed` on `downloads-requests` for Seerr's requests.
Set `PREVIEW_RESTART=1` on downloads for ones waiting to start again.
Set `PREVIEW_WATCHING=on`, `worst`, `failed`, `none` or `signed-out` on settings,
details-series and downloads for auto-download of the AniList Watching list.
Set `PREVIEW_LIMIT=held`, `long`, `disk` or `over` on downloads and settings for the space
limit, and `PREVIEW_QUALITY=6` for a show's own download quality.
Set `PREVIEW_FINISHED=show`, `season` or `long` for the question after
finishing a show without a tracking service.
Set `PREVIEW_SEERR_SHEET=open`, `requests`, `movie` or `worst` (more in the comment at the
top of `ui-preview.rs`) for the Seerr request sheet.
Set `PREVIEW_REWATCH=one`, `seasons` or `active` on details-series, or `film`
on details, for the Rewatch button and its label.
Set `PREVIEW_VERSIONS=two`, `downloaded` or `worst` on details, or `show` on
details-series, for the Version button and its menu.
Set `PREVIEW_MARKS=one`, `done` or `many` on details-series for its Mark
watched button and menu.
Set `PREVIEW_SEASONS=one`, `many` or `worst` (one with a long name) on details-series or
downloads-show for other seasons, and `one`, `two`, `many`, `done`, `loading` or `failed` on details-series for its
download button and menu.

## Layout

```
Cargo.toml          workspace + app crate
build.rs            sets the Windows icon, adds libmpv search paths
AGENTS.md           rules for coding agents
docs/               architecture notes, design spec (DESIGN.md), what the app is
                    for (PRODUCT.md), screenshots
assets/             the logo (rules in logo/USAGE.md), Linux menu entry
packaging/linux/    builds the Linux download, an AppImage with mpv inside
ui/                 Slint screens (state.slint is the Rust <-> UI contract)
src/main.rs         start-up
src/app.rs          shared context: runtime, store, navigation, toasts
src/library/        Jellyfin screens: sign-in, home, library, details, search
src/download_search.rs  Search offline: finds what's downloaded
src/play_options.rs the player's settings menu and Up next list
src/player/         mpv playback, tracks, progress reporting, next episode,
                    intro / credits skipping, remembered track choices
src/prefs.rs        Settings: stored preferences and the mpv options they set
src/old_name.rs     settings and downloads from when the app was called rfin
src/video.rs        mpv render context -> OpenGL texture -> Slint image
src/images.rs       async image loading with disk + memory cache
src/tracking.rs     the tracking services in this app; the rest is in crates/core
src/elsewhere.rs    what was marked watched or watched in other Jellyfin apps
src/lists.rs        the user's lists, one screen,, matched to the library
src/lists/          Discover's rows and Browse for both services, anime
                    pages, the Simkl lists
src/title_menu.rs   the sliders menu's rows and its Open in
src/titles.rs       the page of a title from Seerr, filled by Simkl or Seerr
src/ratings.rs      the Rate button and sheet (details, downloaded shows), the offer after finishing
src/matches.rs      the details page's Fix match sheet
src/next_season.rs  the offer to request the next season while watching
src/match_fixes.rs  tracker matches corrected by hand
src/requests.rs     Seerr sign-in, search and requests
src/calendar.rs     Calendar: AniList airing, Jellyfin upcoming and Seerr
                    requests merged into endless week and month views
src/home_rows.rs    which rows Home shows, and their order
src/discover_choices.rs  which rows My list's Discover shows, and their order
src/discover.rs     Home's Seerr rows (Trending, Popular, Coming Soon)
src/bin/ui-preview.rs  UI preview with mock data
crates/jellyfin     Jellyfin API client
crates/seerr        Seerr API client
crates/trackers     Simkl, AniList and MyAnimeList clients
crates/animemap     TVDB/TMDB -> AniList mapping
crates/store        SQLite store + OS keychain
crates/netcost      whether the connection is cellular or metered
crates/stills       pictures of a video for the timeline (needs libmpv)
crates/ui           the Slint screens as Rust code, compiled once for app, tests and preview
```

## GitHub builds

Builds run only when started by hand: Actions > build > Run workflow.
Pick a `v*` tag there to also publish a release.

## Versions and change notes

Both apps have one version number and one [CHANGELOG.md](../CHANGELOG.md).

- New features raise the middle number (0.9.0 to 0.10.0). A release with fixes
  only raises the last one (0.9.0 to 0.9.1). 1.0.0 comes when the owner would
  recommend Kuragari to anyone.
- The owner decides when there is a release: about every week or two when enough
  has piled up, and an extra one for a bad bug.

Every finished change that people notice adds its own line to `CHANGELOG.md`, in
the same pull request, under `## Not released yet`:

- Under `### New`, `### Better` or `### Fixed`, in this order. Add the heading if
  it isn't there yet.
- In plain words for people who use Kuragari: what they can do now, or what no
  longer goes wrong. No names from the code and no pull request numbers.
- If it is only in one app, say so at the end: "(Linux)" or "(iPhone)".
- For example: `- The mouse now hides in fullscreen on Hyprland. (Linux)`
- Something that was never released and is fixed or changed again needs no line
  of its own. Correct the line it has.
- Changes to the code, tests or these documents alone need no line.

The first release, 0.9.0, has a short text on what Kuragari can do instead. Until
it is out, add no lines, and only change that text if it is no longer right.

## Make a release

Only when the owner asks for one.

1. Pick the number as above. Write it into `Cargo.toml` (`[workspace.package]`)
   and `ios/Config/Kuragari.xcconfig` (`MARKETING_VERSION`), and run
   `cargo check` once, which updates `Cargo.lock`.
2. In `CHANGELOG.md`, turn `## Not released yet` into the number and the day,
   such as `## 0.10.0 (2027-01-19)`. The next change adds a new
   `## Not released yet` above it.
3. Run `scripts/changelog.py v0.10.0`. It prints the text for the release, or
   says what is missing. Update the licenses with `scripts/licenses.sh`, and look
   for security fixes in what the Linux download bundles (see above).
4. Once that is merged, tag the commit `v0.10.0`, push the tag, and start the
   build on it (see [GitHub builds](#github-builds)). The text goes onto the
   Releases page by itself.
5. Add the iPhone app, as below. Not for 0.9.0: the iPhone app follows later.

A beta has a tag such as `v0.10.0-beta.1`, with the same number in `Cargo.toml`,
and only `0.10.0` in the xcconfig, as iOS takes no more. Its heading in
`CHANGELOG.md` stays `## Not released yet`, which is then its text.

## Release the iPhone app

Feather and other signing apps read `ios/source.json` from `main` and download
the app file from the GitHub release, both without signing in. So this only
works while the repository is public. The app contains a GPL build of mpv:
whoever gets the file must be able to get Kuragari's source code too.

1. Publish the `v*` release as above. The iPhone app goes into the same one:
   the desktop app looks for updates in the newest release, so one with only
   the iPhone app would hide the Linux version from it.
2. On a Mac, check out the tag and run `scripts/ios-ipa.sh`. It takes the
   version from `Cargo.toml` and stops if the app contains paths of your Mac.
3. `gh release upload v0.9.0 target/ios-ipa/*`. That is the app file, and the
   source code of mpv, FFmpeg and their libraries in it, which the GPL asks
   for. After an update of MPVUI, `scripts/ios-mpv-sources.py` may ask you to
   look up new versions of the libraries first.
4. On `main`, run
   `scripts/ios-source.py target/ios-ipa/Kuragari-0.9.0.ipa` and commit
   `ios/source.json`. Feather shows the text from `CHANGELOG.md`. Only do this
   after the upload, or Feather offers a file that isn't there.
