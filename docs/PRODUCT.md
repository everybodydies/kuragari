# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

Impeccable only knows `web`, `ios`, `android` and `adaptive`. `web` is the
closest fit: Kuragari is a desktop, pointer-and-keyboard, resizable-window app,
so desktop design rules apply, while `ios`/`android` would load mobile
platform guidance that does not apply. The web-only tooling (`impeccable
detect`, `live`, `generate`, the browser overlay) reads HTML/CSS and does
not apply to `.slint` source; review Kuragari from code and screenshots.

Kuragari is a native desktop app (Rust + Slint UI, libmpv drawn inside the
window) for Linux, Windows and macOS. The iPhone app (SwiftUI, in `ios/`) has
its own `ios/PRODUCT.md`; what follows is about the desktop app. It is not web: there
is no browser, DOM or CSS. UI lives in `ui/*.slint`; rendered checks use
`cargo run --bin ui-preview -- <screen>` screenshots instead of a browser.

## Users

- Today: one person (the author), who runs their own Jellyfin server and
  watches a lot of anime and TV series.
- Planned: a public release for people in the same situation: Jellyfin
  server owners who want a fast native client instead of the web player,
  and who track what they watch on Simkl, AniList or MyAnimeList and request new titles
  through Seerr.
- Job: pick up where they left off, find something to watch, watch it
  without friction, and have tracking and requests take care of
  themselves.

## Product Purpose

A fast, native Jellyfin client with mpv playback, built-in Simkl, AniList and MyAnimeList
tracking and Seerr requests. Success means it is quicker and smoother than
the web player, plays everything mpv can, and makes it easy to jump back
in after you stopped watching.

## Positioning

Native (Rust + Slint + mpv) rather than a web wrapper, so it is fast and
plays almost any file. Tracking and requests are built in and work in the
background (with an offline queue), so no extra tools or scrobblers are
needed. It should feel polished and premium, with great animations.

## Operating Context

- Desktop window, mouse and keyboard; fullscreen playback. Keyboard
  shortcuts for playback and navigation (see `docs/KEYS.md`).
- Typical sessions: open the app, resume from Continue Watching / Next Up
  on Home, or browse a library, open details, play.
- Talks to the user's own Jellyfin server, plus optional Simkl, AniList, MyAnimeList
  and Seerr accounts of the user.

## Capabilities and Constraints

- Screens: sign-in, Home (banner, Continue Watching, Next Up, Favourites, Recently Added,
  Seerr's Trending / Popular / Coming Soon), Library grid, Details (movies, series with
  seasons/episodes), Person (a cast member's titles), Search (library + Seerr "Request"),
  Player (tracks, skip intro/credits, up-next), Settings (General, Playback, Player
  controls, Languages and subtitles, Subtitle style, Audio and video, Appearance, Home and
  Discover, Downloads, Auto-download, Tracking, Seerr, Advanced).
- Every screen has a mock-data preview: `cargo run --bin ui-preview --
  <screen>` (the screens stand at the top of `src/bin/ui-preview.rs`).
- `ui/state.slint` is the Rust <-> UI contract; `ui/theme.slint` holds
  tokens.
- No secrets are built into the app. The public client IDs of Kuragari's apps on Simkl and
  AniList are; for MyAnimeList users register their own.
- No code, icons or assets copied from other clients. Icons are drawn as
  Slint `Path` elements.
- Undecided: platforms for the first public release beyond Linux x86_64.

## Brand Commitments

- Name: Kuragari in text, lowercase only inside the logo. Japanese
  (暗がり) for a dark place. Called rfin before December 2026.
- Logo: a jellyfish swimming right, which is also a play button. Files and
  rules in `assets/logo/` (`USAGE.md`).
- Visual baseline: the dark, Seanime-style media-library look recorded in
  `DESIGN.md`. It is a baseline, not a ceiling: the direction is clean and
  somewhat minimal.
- Bundled Inter fonts (SIL OFL) in `ui/fonts/`.

## Evidence on Hand

- Screenshots of every screen in `docs/screenshots/`.
- No users, testimonials, reviews or download numbers yet; do not invent
  any.

## Product Principles

1. Fast first: native, instant navigation, nothing that feels like a web
   page.
2. Jump back in: resuming what you were watching is always one click away.
3. Premium feel through polish and motion, not decoration.
4. Clean and somewhat minimal: let the artwork lead, keep chrome quiet.
5. Tracking and requests just work in the background.
