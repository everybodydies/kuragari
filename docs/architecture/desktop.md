# The desktop app

Code: `src/`, `ui/`, `crates/ui/`

What is particular to `src/` and `ui/`. What each file does stands at its top.

## Threading model

- **UI thread.** The Slint event loop runs on the main thread. mpv is also
  only touched there (except for `glide_to` in `player.rs`, which changes the
  speed little by little), and so is all group state in `syncplay.rs` and all
  player state in `player.rs`. Slint types (`Image`, models) are only
  created on this thread.
- **One tokio runtime.** `main` builds a multi-thread runtime with two
  worker threads. All network work runs there. Library code never starts its
  own runtime and there is no `block_on` anywhere.
- **Crossing over.** UI handlers call `App::spawn(future, completion)`: the
  future runs on tokio and returns plain `Send` data; the completion runs
  on the UI thread (through `slint::invoke_from_event_loop`) with the
  window, and builds the Slint values there. Images are decoded on a
  blocking thread into a `SharedPixelBuffer` (which is `Send`) and become a
  `slint::Image` on the UI thread.
- **Blocking calls.** Keychain access always goes through
  `spawn_blocking` (it can show an unlock prompt). SQLite calls are short
  and run where they are needed, including on the UI thread.
- **Locks.** Only `std::sync::Mutex` is used. Its guard is `!Send`, so the
  compiler stops a guard from being held across `.await` in a spawned task.
- **Shutdown.** When the window closes, `main` gives the runtime two seconds
  (`shutdown_timeout`) to finish in-flight work, such as the final
  "stopped" report.

## Stale results: generation counters

Every screen that loads data asynchronously keeps a generation counter (`GEN` and the
like in its file). A new request bumps the counter and captures the value; the
completion drops its result if the counter has moved on. This is how a
slow answer for a page the user already left, an older search, or a
previous connect / disconnect never overwrites newer state. New async UI
code should follow the same pattern.

## Long grids

Slint draws, lays out and hit-tests every element that exists, on screen or
not. `PosterGrid`, `CardRow` and `EpisodeGrid` therefore keep one empty cell
per item and build the card in it only near the screen (`RowsInView` in
`ui/components.slint`). Elsewhere the cell holds an `OffscreenItem`, a bare
label and action, so screen readers still find every item. Cards the keyboard can reach from elsewhere stay
built too. State that must outlast scrolling away belongs on the cell, not
the card.

Even empty cells take too long with thousands of them, as Slint goes over each for
every frame and every move of the mouse. So in a `PosterGrid` of more than 480 titles
only the blocks of 48 near the screen have cells (`src/card_blocks.rs`), and screen
readers find the titles in those. To measure: `PREVIEW_ITEMS=2000 PREVIEW_BENCH=8000 ui-preview library`
in a release build.

`opacity` between 0 and 1 draws the whole element into one texture first, and
graphics cards refuse one taller than about 16,384 pixels (8,192 points at
2x). It fails without an error: letters go missing for good, or the grid is
black. So anything that can grow long fades with `LongFade`
(`ui/components.slint`), which draws only what is on screen, or on the
`SmoothScroll` around it, never with its own `opacity`. To check: run
`ui-preview` with `PREVIEW_ITEMS` and `MESA_DEBUG=context` on Linux and look
for `glTexImage2D(invalid`.

`opacity: 0` costs that texture too, for an element with others in it: also off
screen, and each new one makes the graphics card stop. What is hidden most of the
time, such as a button that shows on hover, therefore also gets
`visible: self.opacity > 0.01`. That hides it from screen readers and the mouse as
well, so it goes on the drawn part only, with the label and the touch area outside
(the download button of `EpisodeCard`). To measure: `PREVIEW_BENCH_OPEN` in
`src/bin/ui-preview.rs`.

Slint doesn't work out what isn't drawn, so an animated size or place on a hidden part
stands still: shown again, it jumps or doesn't move at all. Its `visible` therefore reads
that value too (`|| self.x < 0px`, which is never true; the slides of `HeroBanner`).
Don't use an empty `changed` handler for it: that keeps the whole window drawing while
another page is open.

What is read while drawing is drawn again when it is set, also to the same value. Each card of
a grid compares its place with `focus-index`, so every arrow key would draw all of them anew.
A card copies the answer into a property of its own in a `changed` handler and draws with
that, as it is only set when the answer changes (`ringed` in `MediaCard`).

The pictures of the library, of My list and of a season are only held near the view and are
loaded again before it gets back there (`src/library/near.rs`, with `posters.rs` and
`stills.rs` beside it), so memory doesn't grow with them. Another grid that can get
long should do the same: loading all of its pictures at once also stops the window
while they arrive. So does reading many saved pictures or making many blurred copies on
the UI thread: `images::load_saved` and `images::blurred_later` do it beside it.

There is one grid for all libraries. When another library opens, the one that
was open is set aside with its cards and its place, without posters (`LEFT` in
`src/library/grid.rs`). It is asked for again when it shows next if it was read
more than 5 minutes ago or something changed since (`LibraryState::behind`).

## Notifications

- What is new and its wording are in `crates/core/src/news.rs`, for both apps.
  The points below on when to ask are the desktop app's; the iPhone app asks when
  iOS wakes it (see [iphone.md](iphone.md#the-app-ios)).
- One task in `notify.rs` asks Jellyfin for its newest episodes and Seerr
  for the API key user's requests, every 5 minutes. Neither Simkl nor AniList
  is asked. The first check after a start (or a switch turned on, or another
  account) only looks, at every episode there is, so what came while Kuragari
  was closed isn't announced.
- An episode counts as new by show, season and number, so a better copy of
  one that was there is not. It is announced when any episode of its show is
  watched or started.
- A request has arrived when Seerr marks it completed or its movie available.
  Seerr also completes one whose movie or season was deleted before it came; that
  isn't announced.
  Seerr versions that don't mark requests as completed are asked for the
  requested seasons, at most every 30 minutes.
- `downloads.rs` announces a movie when it finishes and a show when none of its
  episodes are waiting or running any more. Episodes held back (by the space
  limit or cellular, or for another account) don't count as waiting. `notify.rs`
  leaves it out while Kuragari's window has the focus, also during a video, and it
  doesn't come later. The other notifications come either way.
- `updates.rs` asks GitHub's API for the newest release at most once a day (and
  again after an hour while there is no answer), only with "New versions" on.
  "Check now" beside that switch asks at any time, also with it off, and what it finds
  counts as announced.
  Each version is announced once; Settings > General shows it until it
  is installed. Drafts and releases marked as pre-release aren't offered, nor a
  version such as 0.5.0-beta.1 to who runs a finished one. Versions compare as in
  Semantic Versioning, so a release tag has to be `v` and the version in
  `Cargo.toml`, which `scripts/changelog.py` checks before the build. Settings key `updates`.
- On Linux only a release with a file ending in `-linux-x86_64.AppImage` counts.
  GitHub's "latest" release has to be one: publish a release for the iPhone alone
  with `--latest=false`, or it hides the newest one for Linux. A tag such as
  `v0.5.0-beta.1` becomes a pre-release (`release.yml`), so nobody hears of it, and
  who runs a beta hears of the finished version.
- A click only raises the window while a sheet is open, and opens Downloads
  instead of a downloaded title when offline.

## Updating Kuragari

- `updates::Copy` says how the running Kuragari was installed. An AppImage in a
  folder of the user's updates itself. Anything under `/usr`, `/opt` and the
  like (not `/usr/local`, nor an AppImage in `/opt` that is a user's file)
  belongs to a package manager: it isn't told of new versions at all, so the app
  never gets in the way of a package. Every other copy gets a link to the
  download page.
- Update asks GitHub again, downloads the AppImage into the folder of the old one
  (`.kuragari-update.part`), and checks its size and the SHA-256 that GitHub's API
  gives for it. A release without one is only offered as a download.
- The checksum comes from GitHub too: it catches damage, not a stolen GitHub account. For
  that, each release has a minisign signature (`updates/signature.rs`), made with a key
  that GitHub never has ([RELEASING.md](../RELEASING.md#the-key-that-signs-releases)). It
  covers the file's name with the version, so an old version can't pass for a new one. A
  release without a signature isn't offered at all, not even as a link.
- The new file is renamed over the old one, so its path, and with it the menu
  entry, stays. The running version keeps the old file open and goes on.
- Restart closes Kuragari in the usual way, then `main` becomes the new version
  (`exec`). The files that the AppImage hands to the program inside are closed
  first, or the old version would stay mounted.
- `scripts/install-linux.sh` installs the newest release to
  `~/.local/bin/kuragari`, with a menu entry, and stops when a package has
  installed Kuragari.
