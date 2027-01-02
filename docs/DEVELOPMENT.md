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
  Renovate opens a pull request with new addresses (`.github/renovate.json5`), and
  `packaging/linux/update-sources.py` then fills in the checksums. Renovate doesn't look
  for security holes, so search for them before a release, above all in FFmpeg and
  OpenSSL. Lua, uchardet and libxcb-xkb come from Ubuntu and stay as they were when
  Docker first built the image: `docker build --pull --no-cache -t kuragari-linux-build
  packaging/linux` gets their updates.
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
  `/repos/.../releases/latest` does. `KURAGARI_UPDATES_KEY` is then the public key that
  the release has to be signed with.
- On software OpenGL (llvmpipe, e.g. in a VM) Kuragari applies mpv's `fast`
  profile automatically.

## Development

```
cargo test --workspace                 # unit + mock-server tests
scripts/dev-jellyfin.sh                # local Jellyfin in Docker with test media (demo / demo)
JELLYFIN_TEST_URL=http://localhost:8096 cargo test -p jellyfin --test live
cargo run --bin ui-preview -- home     # every screen with mock data, no server or mpv
```

Turn on the check for links to Claude chats once in each copy of the repository, if you
work with Claude: `git config core.hooksPath .githooks`. It stops a commit or a push that
has one. Claude Code turns it on by itself (`.claude/settings.json`).

### See a change to a screen without building

Building after a change in `ui/` takes over a minute. With Slint's live preview
the screen changes a few seconds after you save the file:

```
SLINT_LIVE_PREVIEW=1 cargo run --bin ui-preview --features slint/live-preview -- home
```

The real app does it too, with your own server and settings:

```
SLINT_LIVE_PREVIEW=1 cargo run --bin kuragari --features slint/live-preview
```

The first build with it takes as long as any other. After that, save a file in `ui/`
and look at the window:

- The page you are on stays open and a video plays on. What only the `.slint` files
  remember starts over: Settings goes back to its first page.
- In the player, keys do nothing after a change until you leave it and start again.
  The mouse works.
- With a mistake in the file, the last look stays and the terminal says what is wrong.
- A property or callback that the Rust code uses still needs a build when it is added,
  renamed or removed.

It is only for trying things out: check the final look without it, and don't add the
feature to `Cargo.toml`.

Slint's extension for VS Code shows one component beside its code, without building
Kuragari. It has no data, so it suits Settings, sign-in and small parts such as buttons.
Home stays empty there: use `ui-preview` for pages that show titles.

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

`cargo run --bin ui-preview -- <screen> [WIDTHxHEIGHT]` shows a screen with made-up data.
Which screens there are, and the `PREVIEW_…` variables that change what they show, stand at
the top of `src/bin/ui-preview.rs`. Describe a new one there.

```
cargo run --bin ui-preview -- library 1280x800
PREVIEW_DOWNLOADS=worst cargo run --bin ui-preview -- downloads
PREVIEW_KEYS=down,right,wait800,enter cargo run --bin ui-preview -- home
```

## Testing

- `cargo test --workspace`: unit tests and wiremock tests for every crate.
  The app crate's own tests need libmpv installed to link.
  Slint turns the screens into more than 80 MB of Rust, so compiling
  `crates/ui` takes about 8.5 GB of memory; everything else stays below 2 GB.
  Don't add `--lib`: it compiles the screens a second time, for tests they
  don't have.
- `cargo test -p kuragari-alike` reads the code of both apps, so it needs neither the
  screens nor a Mac. It fails when something has a second name, icon or place in a
  menu, when a menu entry is missing in the other app or in `docs/ACTIONS.md`, or a
  setting in the other app.
  The top of `crates/alike/src/lib.rs` says which file checks what. A difference that
  is meant to be there goes into the list beside its test, with the reason.
- `crates/core/src/downloads/clash_tests.rs` runs downloads through random
  steps in random order (start, pause, delete, Undo, watch, clean up) and
  checks after each one what must always hold. A normal run tries a few
  hundred orders. After changing how downloads start, stop, are deleted or
  are watched, try more:
  `PROPTEST_CASES=200000 cargo test --release -p kuragari-core clash`.
- `scripts/ios-test.sh`, on a Mac: the iOS app's own tests (`ios/KuragariTests`),
  in a simulator it makes for them. They are about what only Swift does
  (`PlayerModel`, `DownloadsModel`, `BackgroundTransfers`, `AppModel`); what is
  in `crates/ffi` or below is tested in Rust. They run inside the app, which then
  shows an empty window instead of signing in (`Start` in `KuragariApp.swift`).
  `FakeServer` is the demo with the answers a test is about, so a test that calls
  something new of `Kuragari` or `Playback` has to answer it there: without an
  answer it would reach Rust, which isn't there, and crash. The player's tests play
  `minute.mkv` with the real mpv. Staying signed in over an update of the app
  isn't tested: install the old build in a simulator, sign in, and install the
  new one over it.
- `scripts/ios-tour.py`, on a Mac: goes through the app in a simulator, by steps such as
  `tap Library` and `shot library`, and keeps pictures and recordings for you to look at. It
  only fails when a step can't be done, not when something looks wrong. `ios/KuragariTour` is its side in the app.
- `scripts/dev-jellyfin.sh` starts a local Jellyfin with test media;
  `JELLYFIN_TEST_URL=http://localhost:8096 cargo test -p jellyfin --test live`
  (and `--test syncplay_live`, and `changes_live` and `offline_live` of
  `kuragari-core`) run against it. Without the variable these tests skip
  themselves.

## GitHub checks and builds

These run by themselves. Each file in `.github/workflows` says at its top what it does.

| Workflow | When | What |
|---|---|---|
| `checks` | Every pull request, and `main` | All Rust tests, Clippy, and gitleaks, which looks for keys in every commit |
| `codeql` | The same, and once a week | Looks for security holes in our own code |
| `iphone` | The same, if the iPhone app or its Rust code changed | `scripts/ios-test.sh` on a Mac of GitHub's |
| `screens` | A pull request that changes the desktop app | Pictures of its screens from before and after, on one page under "Artifacts" of the run. `scripts/screens.py` does the same here |
| `libraries` | Every day, and when `Cargo.lock` changes | Looks for known security holes in the Rust libraries |
| `links` | Once a week | Looks for dead links in the README and these documents |

- `cargo clippy --workspace --exclude kuragari-ui --all-targets -- -D warnings` says before
  a push what `checks` would. Without the `--exclude` it also reads what Slint wrote, twice
  at once, and runs out of memory. Hints that Kuragari doesn't follow are turned off in `Cargo.toml`, each for all
  code; for one place, use `#[allow(clippy::…)]`.
- A stranger's pull request runs its own version of these files. So none of them gets a
  secret or may change anything here, and they must use `pull_request`, never
  `pull_request_target`.
- GitHub often has no free Mac. `iphone-again` then starts `iphone` again, for an hour and a
  half, so "The job was not acquired by Runner" needs nothing from you until then.
- On those Macs the simulator itself sometimes crashes. `scripts/ios-test.sh` then runs what
  failed once more and says so in the log, so a red `iphone` is about the tests.
- A known hole that doesn't touch Kuragari goes into `deny.toml`, with the reason.

Every night `nightly` builds app files of `main` to try, if it has changed. They are under
Actions, in the newest run of `build` and `iphone`, for a week, and have the version of the
last release. To build them from another branch, use Actions > Run workflow:

- **Linux:** `build`. Pick a `v*` tag there to also draft a release, which is then signed
  and published by hand ([RELEASING.md](RELEASING.md)).
- **iPhone:** `iphone`, with "file" ticked. It is unsigned and only for trying a change.

To look at a change in the iPhone app without a Mac, start `iphone-tour` on its branch. It taps
and swipes through the demo in a simulator and keeps pictures and recordings for a week. The
steps are one line or a file on the branch, and stand in `scripts/ios-tour.py`. Anyone can see
what a run shows, so never point it at a real server.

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

How a release is made is in [RELEASING.md](RELEASING.md).
