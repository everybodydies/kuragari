//! The windows, globals and structs of `ui/*.slint`, as Rust code.
//!
//! A crate of its own because Slint turns the screens into more than 80 MB of
//! Rust. Inside the app that was compiled again for every change to the app,
//! for its tests and for ui-preview, with about 10 GB of memory each time.

slint::include_modules!();
