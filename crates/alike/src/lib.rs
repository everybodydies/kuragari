//! Tests that read the code of both apps and fail when the same thing is called,
//! ordered or marked differently in two places. There is nothing here to build on:
//! `cargo test -p kuragari-alike` takes a second, and needs neither the screens nor
//! a Mac. Colours and spacing of the desktop's screens are checked by
//! `src/own_values.rs`.
//!
//! | File | What it keeps alike |
//! |---|---|
//! | `words.rs` | One word for one thing, and one way to write it |
//! | `names.rs` | One icon for one name, and the names of the settings in both apps |
//! | `menus.rs` | The order of the menus, that both apps have the same entries, and that `docs/ACTIONS.md` knows them |
//! | `buttons.rs` | Which button of a pair is left, the key hints, the reload keys |
//! | `parts.rs` | The iPhone's shared parts, and its animations, colours, corners and text sizes |
//!
//! A difference that is meant to be there stands in the list beside its test, with the
//! reason. An entry that fits nothing any more fails too, so the lists stay short.
//! They read code as text: what they can't be sure about they leave alone.

#[cfg(test)]
mod buttons;
#[cfg(test)]
mod menus;
#[cfg(test)]
mod names;
#[cfg(test)]
mod parts;
#[cfg(test)]
mod source;
#[cfg(test)]
mod words;
