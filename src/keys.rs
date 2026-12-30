//! Keys that stay put whatever the keyboard's layout, and the ones a small
//! keyboard lacks.
//!
//! `[`, `]` and `/` also answer where a US keyboard has them: on QWERTZ those
//! keys type ü, + and -. So do `,` and `.` in the player: on AZERTY those type
//! ; and :. Slint only passes on what a key types, so its place
//! is read here, before Slint sees it, and goes to the screens in `KeyLayout`
//! (`ui/key-cap.slint`). A text field never asks for it, so it types as ever.
//! What to write on their caps comes from the display server
//! ([`xdg`]); other systems show the US ones for now.
//!
//! Alt+U and Alt+O become Page Up and Page Down, with Shift Home and End:
//! there is no Fn to hold for them. Not on macOS, where those type characters.
//!
//! Super belongs to the desktop, so Slint never hears of it, nor of a key
//! pressed with it: the screens take `meta` for Ctrl, as either may be Cmd or
//! Ctrl on macOS. There this leaves both alone.

use std::cell::Cell;

use slint::platform::{Key as SlintKey, WindowEvent};
use slint::winit_030::winit;
use slint::{ComponentHandle, SharedString};
use winit::event::{ElementState, KeyEvent, WindowEvent as WinitEvent};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

use crate::{AppWindow, KeyLayout};

/// The keys that go by their place, as a US keyboard labels them.
const PLACED: [(KeyCode, char); 5] = [
    (KeyCode::BracketLeft, '['),
    (KeyCode::BracketRight, ']'),
    (KeyCode::Slash, '/'),
    (KeyCode::Comma, ','),
    (KeyCode::Period, '.'),
];

thread_local! {
    static HELD: Cell<ModifiersState> = const { Cell::new(ModifiersState::empty()) };
}

/// Looks at an event of the window before Slint does. True when it was dealt
/// with here.
pub fn before_slint(w: &AppWindow, event: &WinitEvent) -> bool {
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(typed) = xdg::typed(w, matches!(event, WinitEvent::Focused(true))) {
        show_caps(w, typed);
    }
    match event {
        WinitEvent::ModifiersChanged(held) => HELD.set(held.state()),
        // Also the made-up press for a Super held while the window gets focus.
        WinitEvent::KeyboardInput { event, .. }
            if !cfg!(target_os = "macos") && for_desktop(&event.logical_key, HELD.get(), event.state) =>
        {
            return true;
        }
        WinitEvent::KeyboardInput { event, is_synthetic: false, .. } => {
            let held = HELD.get();
            let pressed = event.state == ElementState::Pressed;
            let placed = if pressed && held.is_empty() { placed(event) } else { None };
            let layout = w.global::<KeyLayout>();
            let placed = placed.map(SharedString::from).unwrap_or_default();
            if layout.get_placed() != placed {
                layout.set_placed(placed);
            }
            // On macOS, Option with a letter types a character.
            if !cfg!(target_os = "macos")
                && let Some(key) = paging(&event.key_without_modifiers(), held)
            {
                if pressed {
                    press_alone(w.window(), key, held, event.repeat);
                }
                return true;
            }
        }
        _ => {}
    }
    false
}

/// Whether a key is the desktop's: Super, and what is pressed while it is
/// held. Slint still hears of the other modifiers, which may be held longer
/// than Super, and of every key let go, which may have been pressed before it.
fn for_desktop(key: &Key, held: ModifiersState, state: ElementState) -> bool {
    match key {
        Key::Named(NamedKey::Super) => true,
        Key::Named(NamedKey::Control | NamedKey::Shift | NamedKey::Alt | NamedKey::AltGraph) => false,
        _ => state == ElementState::Pressed && held.super_key(),
    }
}

/// One of [`PLACED`] for a key in its place that types something else.
fn placed(event: &KeyEvent) -> Option<char> {
    let PhysicalKey::Code(code) = event.physical_key else { return None };
    let us = PLACED.iter().find(|(c, _)| *c == code)?.1;
    let Key::Character(typed) = &event.key_without_modifiers() else { return None };
    // With AltGr it types another character, which counts as itself.
    if !matches!(&event.logical_key, Key::Character(now) if now.to_lowercase() == typed.to_lowercase()) {
        return None;
    }
    let mut chars = typed.chars();
    let typed = chars.next().filter(|_| chars.next().is_none())?;
    stands_for(us, typed).then_some(us)
}

/// Whether the key where a US keyboard has `us` also counts as `us` when it
/// types `typed`. Not when that is a shortcut of its own (Dvorak has `/` in
/// the place of `[`), nor when `/` would take a letter from the library, where
/// letters go to a title. `,` and `.` keep to each other's characters too.
fn stands_for(us: char, typed: char) -> bool {
    typed != us
        && !typed.is_ascii_alphanumeric()
        && !typed.is_whitespace()
        && !typed.is_control()
        && !matches!(typed, '[' | ']' | '/' | '?')
        && !(us == '/' && typed.is_alphabetic())
        && !(matches!(us, ',' | '.') && matches!(typed, ',' | '.'))
}

/// What to write on the cap of `us`, on a keyboard that types `typed` there.
/// `None` for a dead key or nothing, which only its own character reaches.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn cap(us: char, typed: Option<char>) -> SharedString {
    let Some(typed) = typed.filter(|t| stands_for(us, *t)) else { return us.into() };
    let mut upper = typed.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(c), None) => c.into(),
        _ => typed.into(),
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn show_caps(w: &AppWindow, typed: [Option<char>; PLACED.len()]) {
    let layout = w.global::<KeyLayout>();
    layout.set_bracket_left(cap('[', typed[0]));
    layout.set_bracket_right(cap(']', typed[1]));
    layout.set_slash(cap('/', typed[2]));
    layout.set_comma(cap(',', typed[3]));
    layout.set_period(cap('.', typed[4]));
}

/// The key that Alt+U, Alt+O and the two with Shift stand for.
fn paging(key: &Key, held: ModifiersState) -> Option<SlintKey> {
    let shift = held.contains(ModifiersState::SHIFT);
    if held.difference(ModifiersState::SHIFT) != ModifiersState::ALT {
        return None;
    }
    let Key::Character(c) = key else { return None };
    match (c.as_str(), shift) {
        ("u" | "U", false) => Some(SlintKey::PageUp),
        ("o" | "O", false) => Some(SlintKey::PageDown),
        ("u" | "U", true) => Some(SlintKey::Home),
        ("o" | "O", true) => Some(SlintKey::End),
        _ => None,
    }
}

/// Presses `key` as if Alt and Shift weren't held: with them it would be
/// another shortcut, and Shift+Home selects text.
fn press_alone(window: &slint::Window, key: SlintKey, held: ModifiersState, repeat: bool) {
    let text = SharedString::from(key);
    for text in [SlintKey::Alt, SlintKey::Shift, SlintKey::ShiftR] {
        window.dispatch_event(WindowEvent::KeyReleased { text: text.into() });
    }
    window.dispatch_event(if repeat {
        WindowEvent::KeyPressRepeated { text: text.clone() }
    } else {
        WindowEvent::KeyPressed { text: text.clone() }
    });
    window.dispatch_event(WindowEvent::KeyReleased { text });
    window.dispatch_event(WindowEvent::KeyPressed { text: SlintKey::Alt.into() });
    if held.contains(ModifiersState::SHIFT) {
        window.dispatch_event(WindowEvent::KeyPressed { text: SlintKey::Shift.into() });
    }
}

/// What the placed keys type, from the display server: Wayland tells every
/// change, X11 is asked when the window gets focus.
#[cfg(all(unix, not(target_os = "macos")))]
mod xdg {
    use std::cell::RefCell;

    use slint::ComponentHandle;
    use slint::winit_030::{WinitWindowAccessor, winit};
    use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};

    use crate::AppWindow;

    /// [`PLACED`](super::PLACED) as the kernel numbers them, plus the 8 that
    /// X11 and xkb add.
    const KEYCODES: [u8; 5] = [26 + 8, 27 + 8, 53 + 8, 51 + 8, 52 + 8];

    type Error = Box<dyn std::error::Error>;
    pub(super) type Typed = [Option<char>; 5];

    enum Source {
        /// Leaked, because winit's connection may be closed before thread
        /// locals are dropped.
        Wayland(&'static mut wayland::Keyboard),
        X11(x11rb::rust_connection::RustConnection),
        None,
    }

    thread_local! {
        static SOURCE: RefCell<Option<Source>> = const { RefCell::new(None) };
        static LAST: RefCell<Option<Typed>> = const { RefCell::new(None) };
    }

    /// What the keys type without Shift, when that changed.
    pub fn typed(w: &AppWindow, focused: bool) -> Option<Typed> {
        let typed = SOURCE.with_borrow_mut(|source| {
            let first = source.is_none();
            if first {
                let display =
                    w.window().with_winit_window(|window| Some(window.display_handle().ok()?.as_raw())).flatten()?;
                *source = Some(connect(display).unwrap_or_else(|e| {
                    log::info!("the keyboard's layout isn't known: {e}");
                    Source::None
                }));
            }
            match source.as_mut()? {
                Source::Wayland(keyboard) => keyboard.typed(),
                Source::X11(connection) if first || focused => {
                    x11(connection).inspect_err(|e| log::debug!("asking X11 for the layout: {e}")).ok()
                }
                _ => None,
            }
        })?;
        (LAST.replace(Some(typed)) != Some(typed)).then_some(typed)
    }

    fn connect(display: RawDisplayHandle) -> Result<Source, Error> {
        Ok(match display {
            // SAFETY: it comes from the window, which is open, and winit keeps
            // its connection for as long as the event loop runs.
            RawDisplayHandle::Wayland(display) => Source::Wayland(Box::leak(Box::new(unsafe {
                wayland::Keyboard::connect(display.display)
            }?))),
            _ => Source::X11(x11rb::connect(None)?.0),
        })
    }

    fn x11(connection: &x11rb::rust_connection::RustConnection) -> Result<Typed, Error> {
        use x11rb::protocol::xkb::{ConnectionExt as _, ID};
        use x11rb::protocol::xproto::ConnectionExt as _;

        connection.xkb_use_extension(1, 0)?.reply()?;
        let group = usize::from(u8::from(connection.xkb_get_state(ID::USE_CORE_KBD.into())?.reply()?.group));
        let mut typed = [None; 5];
        for (typed, code) in typed.iter_mut().zip(KEYCODES) {
            let syms = connection.get_keyboard_mapping(code, 1)?.reply()?.keysyms;
            // Two layouts come first, each without and with Shift; a third
            // and fourth aren't told this way.
            *typed = (group < 2).then(|| syms.get(group * 2)).flatten().and_then(|sym| char_of(*sym));
        }
        Ok(typed)
    }

    /// `None` for a dead key.
    fn char_of(sym: u32) -> Option<char> {
        xkeysym::Keysym::new(sym).key_char()
    }

    mod wayland {
        use std::ffi::{CString, c_void};
        use std::os::fd::OwnedFd;
        use std::os::unix::fs::FileExt;
        use std::ptr::{NonNull, null};

        use wayland_client::backend::Backend;
        use wayland_client::globals::{GlobalListContents, registry_queue_init};
        use wayland_client::protocol::wl_keyboard::{self, KeymapFormat, WlKeyboard};
        use wayland_client::protocol::wl_registry::WlRegistry;
        use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
        use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
        use xkbcommon_dl::{
            xkb_context_flags, xkb_keymap_compile_flags, xkb_keymap_format, xkbcommon_option,
        };

        use super::{Error, KEYCODES, Typed, char_of};

        /// A keyboard of our own on winit's connection, only to hear its layout.
        pub struct Keyboard {
            queue: EventQueue<Layout>,
            layout: Layout,
        }

        #[derive(Default)]
        struct Layout {
            keyboard: Option<WlKeyboard>,
            /// For each layout set up, and which of them is on.
            typed: Vec<Typed>,
            group: usize,
        }

        impl Keyboard {
            /// # Safety
            /// `display` is an open `wl_display` that stays open while this
            /// is used.
            pub unsafe fn connect(display: NonNull<c_void>) -> Result<Self, Error> {
                // SAFETY: an open display, which this doesn't close.
                let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
                let connection = Connection::from_backend(backend);
                let (globals, mut queue) = registry_queue_init::<Layout>(&connection)?;
                let _: WlSeat = globals.bind(&queue.handle(), 1..=1, ())?;
                let mut layout = Layout::default();
                // The seat says it has a keyboard, then that says its layout.
                queue.roundtrip(&mut layout)?;
                queue.roundtrip(&mut layout)?;
                Ok(Self { queue, layout })
            }

            /// Winit reads the connection; this takes what came for us.
            pub fn typed(&mut self) -> Option<Typed> {
                if let Err(e) = self.queue.dispatch_pending(&mut self.layout) {
                    log::debug!("the keyboard's layout: {e}");
                }
                self.layout.typed.get(self.layout.group).copied()
            }
        }

        impl Dispatch<WlSeat, ()> for Layout {
            fn event(
                layout: &mut Self,
                seat: &WlSeat,
                event: wl_seat::Event,
                _: &(),
                connection: &Connection,
                queue: &QueueHandle<Self>,
            ) {
                let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event else { return };
                if !has.contains(Capability::Keyboard) {
                    layout.keyboard = None;
                } else if layout.keyboard.is_none() {
                    layout.keyboard = Some(seat.get_keyboard(queue, ()));
                    let _ = connection.flush();
                }
            }
        }

        impl Dispatch<WlKeyboard, ()> for Layout {
            fn event(
                layout: &mut Self,
                _: &WlKeyboard,
                event: wl_keyboard::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    wl_keyboard::Event::Keymap { format: WEnum::Value(KeymapFormat::XkbV1), fd, size } => {
                        match read(fd, size) {
                            Ok(typed) => layout.typed = typed,
                            Err(e) => log::debug!("reading the keyboard's layout: {e}"),
                        }
                    }
                    wl_keyboard::Event::Modifiers { group, .. } => layout.group = group as usize,
                    _ => {}
                }
            }
        }

        impl Dispatch<WlRegistry, GlobalListContents> for Layout {
            fn event(
                _: &mut Self,
                _: &WlRegistry,
                _: <WlRegistry as Proxy>::Event,
                _: &GlobalListContents,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }

        fn read(fd: OwnedFd, size: u32) -> Result<Vec<Typed>, Error> {
            let mut text = vec![0; size as usize];
            // Not from where the shared file was left.
            std::fs::File::from(fd).read_exact_at(&mut text, 0)?;
            text.truncate(text.iter().position(|b| *b == 0).unwrap_or(text.len()));
            layouts(&CString::new(text)?)
        }

        /// What the keys type in each layout of an xkb keymap.
        pub fn layouts(keymap: &CString) -> Result<Vec<Typed>, Error> {
            let xkb = xkbcommon_option().ok_or("no libxkbcommon")?;
            // SAFETY: plain calls into libxkbcommon. What it returns is
            // checked, only used while it lives, and freed once.
            unsafe {
                let context = (xkb.xkb_context_new)(xkb_context_flags::XKB_CONTEXT_NO_FLAGS);
                if context.is_null() {
                    return Err("no xkb context".into());
                }
                let map = (xkb.xkb_keymap_new_from_string)(
                    context,
                    keymap.as_ptr(),
                    xkb_keymap_format::XKB_KEYMAP_FORMAT_TEXT_V1,
                    xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS,
                );
                // The keymap holds on to it.
                (xkb.xkb_context_unref)(context);
                if map.is_null() {
                    return Err("not a keymap".into());
                }
                let typed = (0..(xkb.xkb_keymap_num_layouts)(map))
                    .map(|group| {
                        KEYCODES.map(|code| {
                            let mut syms = null();
                            let n = (xkb.xkb_keymap_key_get_syms_by_level)(map, code.into(), group, 0, &mut syms);
                            if n == 1 && !syms.is_null() { char_of(*syms) } else { None }
                        })
                    })
                    .collect();
                (xkb.xkb_keymap_unref)(map);
                Ok(typed)
            }
        }

        #[cfg(test)]
        mod tests {
            use super::*;

            #[test]
            fn reads_each_layout_of_a_keymap() {
                // As a compositor sends it, cut down to the five keys.
                let keymap = CString::new(
                    r#"xkb_keymap {
                    xkb_keycodes "k" { minimum = 8; maximum = 255; <AD11> = 34; <AD12> = 35; <AB10> = 61; <AB08> = 59; <AB09> = 60; };
                    xkb_types "t" { type "ONE_LEVEL" { modifiers = none; level_name[1] = "Any"; };
                        type "TWO_LEVEL" { modifiers = Shift; map[Shift] = 2; level_name[1] = "Base"; level_name[2] = "Shift"; }; };
                    xkb_compat "c" { };
                    xkb_symbols "s" {
                        key <AD11> { type = "TWO_LEVEL", symbols[1] = [ udiaeresis, Udiaeresis ], symbols[2] = [ dead_circumflex, dead_diaeresis ] };
                        key <AD12> { type = "TWO_LEVEL", symbols[1] = [ plus, asterisk ], symbols[2] = [ dollar, sterling ] };
                        key <AB10> { type = "TWO_LEVEL", symbols[1] = [ minus, underscore ], symbols[2] = [ exclam, section ] };
                        key <AB08> { type = "TWO_LEVEL", symbols[1] = [ comma, semicolon ], symbols[2] = [ semicolon, period ] };
                        key <AB09> { type = "TWO_LEVEL", symbols[1] = [ period, colon ], symbols[2] = [ colon, slash ] };
                    };
                };"#,
                )
                .unwrap();
                // libxkbcommon is loaded at run time, and a bare build machine
                // may lack it.
                if xkbcommon_option().is_none() {
                    return;
                }
                let typed = layouts(&keymap).unwrap();
                assert_eq!(typed, [[Some('ü'), Some('+'), Some('-'), Some(','), Some('.')], [None, Some('$'), Some('!'), Some(';'), Some(':')]]);
                assert!(layouts(&CString::new("nonsense").unwrap()).is_err());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(typed: [Option<char>; 5]) -> String {
        PLACED.iter().zip(typed).map(|((_, us), t)| cap(*us, t).to_string()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn caps_show_what_the_keyboard_has_there() {
        assert_eq!(caps([Some('['), Some(']'), Some('/'), Some(','), Some('.')]), "[ ] / , .");
        assert_eq!(caps([Some('ü'), Some('+'), Some('-'), Some(','), Some('.')]), "Ü + - , .");
        // French: a dead ^ is reached by its own [ only.
        assert_eq!(caps([None, Some('$'), Some('!'), Some(';'), Some(':')]), "[ $ ! ; :");
        // Unknown.
        assert_eq!(caps([None; 5]), "[ ] / , .");
        // No capital of one letter.
        assert_eq!(caps([Some('ß'), Some('+'), Some('-'), Some(','), Some('.')]), "ß + - , .");
    }

    #[test]
    fn super_and_the_keys_with_it_are_the_desktops() {
        use ElementState::{Pressed, Released};
        let (sup, ctrl) = (ModifiersState::SUPER, ModifiersState::CONTROL);
        let g = Key::Character("g".into());
        assert!(for_desktop(&g, sup, Pressed));
        assert!(for_desktop(&g, sup | ctrl, Pressed));
        assert!(for_desktop(&Key::Named(NamedKey::Space), sup, Pressed));
        assert!(!for_desktop(&g, ctrl, Pressed));
        assert!(!for_desktop(&g, ModifiersState::empty(), Pressed));
        // Super itself, before and while it counts as held.
        assert!(for_desktop(&Key::Named(NamedKey::Super), ModifiersState::empty(), Pressed));
        assert!(for_desktop(&Key::Named(NamedKey::Super), sup, Released));
        // Space held for 2× and let go under Super still ends the 2×.
        assert!(!for_desktop(&Key::Named(NamedKey::Space), sup, Released));
        // Super let go first: Shift is still held.
        assert!(!for_desktop(&Key::Named(NamedKey::Shift), sup, Pressed));
    }

    #[test]
    fn a_character_that_is_a_shortcut_stays_itself() {
        // Dvorak: / = z w v in the places of [ ] / , .
        assert!(!stands_for('[', '/'));
        assert!(stands_for(']', '='));
        assert!(!stands_for('/', 'z'));
        assert!(!stands_for(',', 'w'));
        assert!(!stands_for('.', 'v'));
        assert!(!stands_for('.', ','));
        // Turkish: ö ç . in the places of , . /.
        assert!(stands_for(',', 'ö') && stands_for('.', 'ç') && stands_for('/', '.'));
        // Letters go to a title in a library, so / leaves them alone.
        assert!(!stands_for('/', 'é'));
        assert!(stands_for('[', 'х'));
    }

    #[test]
    fn alt_u_and_o_page() {
        let (alt, shift) = (ModifiersState::ALT, ModifiersState::SHIFT);
        let paged = |c: &str, held| paging(&Key::Character(c.into()), held).map(SharedString::from);
        let is = |key: SlintKey| Some(SharedString::from(key));
        assert_eq!(paged("u", alt), is(SlintKey::PageUp));
        assert_eq!(paged("o", alt), is(SlintKey::PageDown));
        assert_eq!(paged("u", alt | shift), is(SlintKey::Home));
        assert_eq!(paged("o", alt | shift), is(SlintKey::End));
        // Plain ones, and other shortcuts, are left alone.
        assert_eq!(paged("u", ModifiersState::empty()), None);
        assert_eq!(paged("o", shift), None);
        assert_eq!(paged("o", alt | ModifiersState::CONTROL), None);
        assert_eq!(paged("i", alt), None);
    }
}
