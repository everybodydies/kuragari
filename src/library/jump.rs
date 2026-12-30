//! Going to a letter in a library sorted by title, or to the end of any. The
//! grid only grows at its end, so the titles before that are loaded too, and
//! scrolling up from there works as always.

use kuragari_core::browse::{first_with, sifts};

use super::grid::{library_listing, load_library_page};
use super::*;

/// Where a library is going.
pub(super) struct Jump {
    to: To,
    /// How many titles the server counts before it: how much there is to load.
    /// Only `to` says where it is.
    pub(super) before: u32,
}

enum To {
    Letter {
        /// As it is said to the user: "S".
        said: String,
        /// The first title with the letter.
        id: String,
    },
    End,
}

impl Jump {
    /// Where to land in the grid, once it is there. The end, which is after
    /// the last title, is only known when there is no `more` to load.
    fn place(&self, items: &ModelRc<Card>, more: bool) -> Option<usize> {
        match &self.to {
            To::Letter { id, .. } => items.iter().position(|c| c.id == id.as_str()),
            To::End if more => None,
            To::End => Some(items.row_count()).filter(|n| *n > 0),
        }
    }
}

/// The letter a pressed key stands for, as the server is asked for it.
/// Digits aren't letters: Jellyfin sorts "10 Things" as "0000000010 things".
fn letter_of(key: &str) -> Option<String> {
    let mut chars = key.chars();
    let c = chars.next().filter(|c| c.is_alphabetic())?;
    chars.next().is_none().then(|| c.to_lowercase().collect())
}

/// A key was pressed over the grid. True if it is a letter to go to; a held
/// one goes there once.
pub(super) fn pressed(app: &AppRef, w: &AppWindow, key: &str, repeat: bool) -> bool {
    let Some(letter) = letter_of(key) else { return false };
    let Some(client) = app.jf() else { return false };
    let (listing, descending, total) = {
        let Ok(guard) = LIBRARY.lock() else { return false };
        let Some(lib) = guard.as_ref() else { return false };
        let (sort, descending) = lib.menu.sort("sort");
        if sort != "title" {
            return false;
        }
        (library_listing(lib), descending, lib.total)
    };
    if repeat {
        return true;
    }
    cancel(w);
    let generation = GEN.jump.load(Ordering::SeqCst);
    w.global::<AppState>().set_library_jumping(true);
    let said = letter.to_uppercase();
    let app2 = app.clone();
    app.spawn(async move { first_with(&client, listing, &letter, descending, total).await }, move |w, found| {
        if !is_current(&GEN.jump, generation) {
            return;
        }
        match found {
            Ok(Some((id, before))) => {
                if let Ok(mut guard) = LIBRARY.lock()
                    && let Some(lib) = guard.as_mut()
                {
                    lib.jump = Some(Jump { to: To::Letter { said, id }, before });
                }
                go_on(&app2, w, true);
            }
            Ok(None) => {
                cancel(w);
                app2.toast_latest("letter", format!("Nothing here starts with {said}"), crate::app::ToastKind::Info);
            }
            Err(e) => {
                cancel(w);
                report(&app2, w, &format!("Couldn't go to {said}"), &e);
            }
        }
    });
    true
}

/// Goes to the last title, which isn't loaded yet.
pub(super) fn to_end(app: &AppRef, w: &AppWindow) {
    // A held key asks again and again.
    let on_the_way = |l: &LibraryState| l.jump.as_ref().is_some_and(|j| matches!(j.to, To::End));
    if app.jf().is_none() || LIBRARY.lock().is_ok_and(|l| l.as_ref().is_some_and(on_the_way)) {
        return;
    }
    cancel(w);
    {
        let Ok(mut guard) = LIBRARY.lock() else { return };
        let Some(lib) = guard.as_mut() else { return };
        lib.jump = Some(Jump { to: To::End, before: lib.total });
    }
    w.global::<AppState>().set_library_jumping(true);
    go_on(app, w, true);
}

/// Lands on the title if it is in the grid with enough after it to fill the
/// window, else loads on. Called again after each page; `more`: that page
/// brought something.
pub(super) fn go_on(app: &AppRef, w: &AppWindow, more: bool) {
    let st = w.global::<AppState>();
    let items = st.get_library_items();
    {
        let Ok(guard) = LIBRARY.lock() else { return };
        let Some(lib) = guard.as_ref() else { return };
        let Some(jump) = lib.jump.as_ref() else { return };
        // The page on its way comes back here.
        if lib.loading {
            return;
        }
        let more = more && lib.next_index < lib.total;
        let at = jump.place(&items, more);
        // A page of only HDR or 4K can take a while to fill: don't wait for one more.
        let room = sifts(&library_listing(lib)) || at.is_some_and(|i| i + posters::in_view(posters::Grid::Library) <= items.row_count());
        match at {
            Some(i) if room || !more => st.set_library_jump_to(i as i32),
            _ if more => {
                drop(guard);
                return load_library_page(app, w, false);
            }
            // Gone from the library since it was found.
            _ => {
                if let To::Letter { said, .. } = &jump.to {
                    app.toast_latest("letter", format!("Nothing here starts with {said}"), crate::app::ToastKind::Info);
                }
            }
        }
    }
    cancel(w);
}

/// Stays where the grid is.
pub(super) fn cancel(w: &AppWindow) {
    next_gen(&GEN.jump);
    if let Ok(mut guard) = LIBRARY.lock()
        && let Some(lib) = guard.as_mut()
    {
        lib.jump = None;
    }
    w.global::<AppState>().set_library_jumping(false);
}

/// A page on the way there didn't load. The grid says why under its last
/// row, which may be far from what is on screen.
pub(super) fn failed(app: &AppRef, w: &AppWindow, jump: &Jump, e: &jellyfin::Error) {
    cancel(w);
    let st = w.global::<AppState>();
    let place = jump.place(&st.get_library_items(), false);
    if let Some(i) = place {
        st.set_library_jump_to(i as i32);
    }
    match &jump.to {
        // As far as it got isn't the end.
        To::End => app.toast(format!("Couldn't load the rest: {}", friendly(e)), true),
        To::Letter { said, .. } if place.is_none() => app.toast(format!("Couldn't go to {said}: {}", friendly(e)), true),
        To::Letter { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_is_the_last_title_once_all_are_loaded() {
        let titles = |ids: &[&str]| model(ids.iter().map(|id| Card { id: (*id).into(), ..Default::default() }).collect::<Vec<_>>());
        let end = Jump { to: To::End, before: 3 };
        assert_eq!(end.place(&titles(&["a", "b"]), true), None);
        assert_eq!(end.place(&titles(&["a", "b", "c"]), false), Some(3));
        assert_eq!(end.place(&titles(&[]), false), None);
        let letter = Jump { to: To::Letter { said: "B".into(), id: "b".into() }, before: 1 };
        assert_eq!(letter.place(&titles(&["a", "b"]), true), Some(1));
        assert_eq!(letter.place(&titles(&["a"]), false), None);
    }

    #[test]
    fn letters_and_other_keys() {
        assert_eq!(letter_of("s").as_deref(), Some("s"));
        assert_eq!(letter_of("S").as_deref(), Some("s"));
        assert_eq!(letter_of("Ж").as_deref(), Some("ж"));
        let arrow: SharedString = slint::platform::Key::LeftArrow.into();
        let shift: SharedString = slint::platform::Key::Shift.into();
        for other in ["", " ", "1", "?", "[", "\u{1b}", "\n", "ab", arrow.as_str(), shift.as_str()] {
            assert_eq!(letter_of(other), None, "{other:?}");
        }
    }
}
