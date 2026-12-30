# Product

<!-- impeccable:product-schema 1 -->

## Platform

ios

This file is for the iPhone app in `ios/` only, so that Impeccable follows
Apple's guidelines there. The desktop app has its own, `docs/PRODUCT.md`;
users, purpose, terms and brand are the same and are described there. The
design is in `docs/DESIGN.md`, "On the iPhone", and under "iPhone" in each file of `docs/design/`.

## Stack

SwiftUI, on the Rust code both apps share (`crates/`). Video by mpv.

## What differs from the desktop app

- Touch, one hand, short visits: going on with something is the main job.
- iPhone only for now. iPad comes later.
- Dark only, like the desktop app: the pictures carry the colour.
- Pages stay upright, however the iPhone is held. Videos play in
  landscape only, a trailer on the web both ways.
- Rendered checks use the Simulator. `-demo` as a launch argument shows
  made-up titles, `-demo worst` the hardest ones (`Demo/Demo.swift`).
- `impeccable detect`, `live` and the browser overlay read web pages only.
  Use `critique` and the native `audit`.
