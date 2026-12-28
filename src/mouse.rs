//! The mouse's back and forward buttons: a page back, and to the page last
//! left that way, like in a browser.
//!
//! Slint hands every mouse button to the control under the pointer, and all
//! of them swallow it, so these two are caught before Slint sees them. The
//! same hook (a window has only one) tells when the window gets focus.
//!
//! It also remembers where the pointer is. Slint only looks at the shape a
//! control wants (`mouse-cursor`) when the mouse does something, so a pointer
//! that has to go while nobody moves it, as in the player, needs [`refresh`].
//! And it tells the player when the mouse really moves: desktops also repeat
//! its place, and controls sliding under a resting mouse move past it.

use std::cell::Cell;
use std::time::Duration;

use slint::platform::{Key, WindowEvent};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, SharedString};
use winit::event::{ElementState, MouseButton, WindowEvent as WinitEvent};

use crate::{AppState, AppWindow};

thread_local! {
    /// Where the pointer is; `None` while it is outside the window.
    static POINTER: Cell<Option<slint::LogicalPosition>> = const { Cell::new(None) };
}

/// Shows the pointer that belongs to what is under it now.
fn refresh(w: &slint::Weak<AppWindow>) {
    let (Some(w), Some(position)) = (w.upgrade(), POINTER.get()) else { return };
    let st = w.global::<AppState>();
    st.set_pointer_refreshing(true);
    w.window().dispatch_event(WindowEvent::PointerMoved { position });
    st.set_pointer_refreshing(false);
}

/// `focused` runs whenever the window comes to the front.
pub fn init(w: &AppWindow, focused: impl Fn() + 'static) {
    let weak = w.as_weak();
    w.global::<AppState>().on_refresh_pointer(move || {
        let weak = weak.clone();
        // Not from inside the change that asks for it.
        slint::Timer::single_shot(Duration::ZERO, move || refresh(&weak));
    });
    let weak = w.as_weak();
    w.window().on_winit_window_event(move |window, event| {
        if matches!(event, WinitEvent::Focused(true)) {
            focused();
        }
        // A window has only one hook, so the keys share this one.
        if weak.upgrade().is_some_and(|w| crate::keys::before_slint(&w, event)) {
            return EventResult::PreventDefault;
        }
        match event {
            WinitEvent::CursorMoved { position, .. } => {
                let position = position.to_logical::<f32>(f64::from(window.scale_factor()));
                let position = Some(slint::LogicalPosition::new(position.x, position.y));
                if POINTER.replace(position) != position
                    && let Some(w) = weak.upgrade()
                {
                    w.invoke_pointer_moved();
                }
            }
            WinitEvent::CursorLeft { .. } => POINTER.set(None),
            _ => {}
        }
        let WinitEvent::MouseInput { state, button: button @ (MouseButton::Back | MouseButton::Forward), .. } = event else {
            return EventResult::Propagate;
        };
        if *state != ElementState::Pressed {
            return EventResult::PreventDefault;
        }
        let Some(w) = weak.upgrade() else {
            return EventResult::PreventDefault;
        };
        if *button == MouseButton::Forward {
            w.invoke_mouse_forward();
        } else if w.invoke_mouse_back() {
            // An open sheet or menu has the keyboard: Esc closes it, or
            // steps back from its "are you sure".
            let text = SharedString::from(Key::Escape);
            for event in [
                WindowEvent::KeyPressed { text: text.clone() },
                WindowEvent::KeyReleased { text },
            ] {
                window.dispatch_event(event);
            }
            // Closing a popup doesn't always repaint what was under it.
            window.request_redraw();
        }
        EventResult::PreventDefault
    });
}
