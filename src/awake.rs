//! Keeps the screen on while a video plays: mpv only does that for a window
//! of its own, and here it draws into Slint's.
//!
//! `player` calls [`keep`] after every poll. Linux and the BSDs have no one
//! way that every desktop follows, so there it asks in each that applies:
//! the desktop's screen saver service over D-Bus, and the display server
//! itself. The system takes the request back by itself when Kuragari quits.

use std::cell::Cell;

use crate::AppWindow;

#[cfg(target_os = "macos")]
use mac as platform;
#[cfg(windows)]
use win as platform;
#[cfg(all(unix, not(target_os = "macos")))]
use xdg as platform;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
}

/// Keeps the screen on, or lets it turn off again. UI thread only.
pub fn keep(rt: &tokio::runtime::Handle, w: &AppWindow, on: bool) {
    if ON.replace(on) != on {
        log::debug!("keep the screen on: {on}");
        platform::keep(rt, w, on);
    }
}

/// Linux and the BSDs.
#[cfg(all(unix, not(target_os = "macos")))]
mod xdg {
    use slint::ComponentHandle;
    use slint::winit_030::{WinitWindowAccessor, winit};
    use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};

    use crate::AppWindow;

    pub fn keep(rt: &tokio::runtime::Handle, w: &AppWindow, on: bool) {
        screen_saver::keep(rt, on);
        let handles = w.window().with_winit_window(|window| {
            Some((window.display_handle().ok()?.as_raw(), window.window_handle().ok()?.as_raw()))
        });
        match handles.flatten() {
            Some((RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(window))) => {
                // SAFETY: both come from the window, which is open, and winit
                // keeps its connection for as long as the event loop runs.
                unsafe { wayland::keep(display.display, window.surface, on) };
            }
            Some(_) => x11::keep(on),
            None => {}
        }
    }

    /// The desktop's screen saver service: GNOME, KDE, Cinnamon, hypridle
    /// and others.
    /// <https://specifications.freedesktop.org/idle-inhibit-spec/latest/>
    mod screen_saver {
        use std::cell::OnceCell;

        use mpris_server::zbus;
        use tokio::sync::watch;

        const SERVICE: &str = "org.freedesktop.ScreenSaver";
        const PATH: &str = "/org/freedesktop/ScreenSaver";

        thread_local! {
            static WANTED: OnceCell<watch::Sender<bool>> = const { OnceCell::new() };
        }

        pub fn keep(rt: &tokio::runtime::Handle, on: bool) {
            WANTED.with(|w| {
                w.get_or_init(|| {
                    let (tx, rx) = watch::channel(false);
                    rt.spawn(run(rx));
                    tx
                })
                .send_replace(on);
            });
        }

        async fn run(mut wanted: watch::Receiver<bool>) {
            while wanted.wait_for(|on| *on).await.is_ok() {
                if let Err(e) = hold(&mut wanted).await {
                    // Common where the display server is asked instead.
                    log::debug!("no screen saver service: {e}");
                    // Not again until the next time it's wanted.
                    if wanted.wait_for(|on| !*on).await.is_err() {
                        return;
                    }
                }
            }
        }

        /// Asks, and takes it back once it isn't wanted any more.
        async fn hold(wanted: &mut watch::Receiver<bool>) -> zbus::Result<()> {
            // The request lasts no longer than this connection.
            let bus = zbus::Connection::session().await?;
            let service = zbus::Proxy::new(&bus, SERVICE, PATH, SERVICE).await?;
            let cookie: u32 = service.call("Inhibit", &("Kuragari", "Playing a video")).await?;
            let _ = wanted.wait_for(|on| !*on).await;
            // Closing the connection takes it back too.
            if let Err(e) = service.call::<_, _, ()>("UnInhibit", &(cookie,)).await {
                log::debug!("letting the screen turn off again: {e}");
            }
            Ok(())
        }
    }

    /// Wayland: Hyprland, Sway, KDE, COSMIC and others. Holds while the
    /// window can be seen.
    /// <https://wayland.app/protocols/idle-inhibit-unstable-v1>
    mod wayland {
        use std::cell::RefCell;
        use std::ffi::c_void;
        use std::ptr::NonNull;

        use wayland_client::backend::{Backend, ObjectId};
        use wayland_client::globals::{GlobalListContents, registry_queue_init};
        use wayland_client::protocol::{wl_registry::WlRegistry, wl_surface::WlSurface};
        use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
        use wayland_protocols::wp::idle_inhibit::zv1::client::{
            zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1 as Manager,
            zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1 as Inhibitor,
        };

        type Error = Box<dyn std::error::Error>;

        /// Winit's connection, with a queue of our own on it.
        struct Inhibit {
            connection: Connection,
            queue: EventQueue<Events>,
            manager: Manager,
            held: Option<Inhibitor>,
        }

        struct Events;

        thread_local! {
            /// `Some(None)`: this compositor can't. Leaked, because winit's
            /// connection may be closed before thread locals are dropped.
            static INHIBIT: RefCell<Option<Option<&'static mut Inhibit>>> = const { RefCell::new(None) };
        }

        /// # Safety
        /// `display` is the window's open `wl_display` and `surface` its live
        /// `wl_surface`, both the same ones on every call.
        pub unsafe fn keep(display: NonNull<c_void>, surface: NonNull<c_void>, on: bool) {
            INHIBIT.with_borrow_mut(|inhibit| {
                let inhibit = inhibit.get_or_insert_with(|| {
                    // SAFETY: passed on to the caller.
                    match unsafe { connect(display) } {
                        Ok(inhibit) => Some(Box::leak(Box::new(inhibit))),
                        Err(e) => {
                            log::info!("the compositor can't be asked to keep the screen on: {e}");
                            None
                        }
                    }
                });
                let Some(inhibit) = inhibit else { return };
                // SAFETY: as above.
                if let Err(e) = unsafe { set(inhibit, surface, on) } {
                    log::warn!("asking the compositor to keep the screen on: {e}");
                }
            });
        }

        /// # Safety
        /// See [`keep`].
        unsafe fn connect(display: NonNull<c_void>) -> Result<Inhibit, Error> {
            // SAFETY: an open display, which this doesn't close.
            let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
            let connection = Connection::from_backend(backend);
            let (globals, queue) = registry_queue_init::<Events>(&connection)?;
            let manager = globals.bind(&queue.handle(), 1..=1, ())?;
            Ok(Inhibit { connection, queue, manager, held: None })
        }

        /// # Safety
        /// See [`keep`].
        unsafe fn set(inhibit: &mut Inhibit, surface: NonNull<c_void>, on: bool) -> Result<(), Error> {
            // Only news of globals, but it would pile up.
            inhibit.queue.dispatch_pending(&mut Events)?;
            if let Some(held) = inhibit.held.take() {
                held.destroy();
            }
            if on {
                // SAFETY: a live `wl_surface`.
                let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.as_ptr().cast()) }?;
                let surface = WlSurface::from_id(&inhibit.connection, id)?;
                inhibit.held = Some(inhibit.manager.create_inhibitor(&surface, &inhibit.queue.handle(), ()));
            }
            inhibit.connection.flush()?;
            Ok(())
        }

        impl Dispatch<WlRegistry, GlobalListContents> for Events {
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
        // Neither has events.
        delegate_noop!(Events: Manager);
        delegate_noop!(Events: Inhibitor);
    }

    /// X11: the server's own screen saver and display power saving, which a
    /// window manager without a desktop around it leaves in charge.
    mod x11 {
        use std::cell::RefCell;

        use x11rb::connection::Connection;
        use x11rb::protocol::screensaver::ConnectionExt;
        use x11rb::rust_connection::RustConnection;

        thread_local! {
            /// They stay suspended for as long as this connection is open.
            static HELD: RefCell<Option<RustConnection>> = const { RefCell::new(None) };
        }

        pub fn keep(on: bool) {
            let held = if on { suspend().inspect_err(|e| log::info!("X11's screen saver: {e}")).ok() } else { None };
            HELD.set(held);
        }

        fn suspend() -> Result<RustConnection, Box<dyn std::error::Error>> {
            let (connection, _) = x11rb::connect(None)?;
            // The version that can suspend; the server wants to be told.
            connection.screensaver_query_version(1, 1)?.reply()?;
            connection.screensaver_suspend(1)?.check()?;
            connection.flush()?;
            Ok(connection)
        }
    }
}

#[cfg(windows)]
mod win {
    use windows::Win32::System::Power::{
        ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };

    use crate::AppWindow;

    pub fn keep(_: &tokio::runtime::Handle, _: &AppWindow, on: bool) {
        let state = if on { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
        // It belongs to this thread, the UI's, which lasts as long as the app.
        // SAFETY: takes flags only.
        if unsafe { SetThreadExecutionState(state) }.0 == 0 {
            log::warn!("Windows refused to keep the screen on");
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;

    use objc2::rc::Retained;
    use objc2::runtime::{NSObjectProtocol, ProtocolObject};
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};

    use crate::AppWindow;

    thread_local! {
        static ACTIVITY: RefCell<Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>> = const { RefCell::new(None) };
    }

    pub fn keep(_: &tokio::runtime::Handle, _: &AppWindow, on: bool) {
        let info = NSProcessInfo::processInfo();
        let activity = on.then(|| {
            let options = NSActivityOptions::UserInitiated | NSActivityOptions::IdleDisplaySleepDisabled;
            info.beginActivityWithOptions_reason(options, &NSString::from_str("Playing a video"))
        });
        if let Some(old) = ACTIVITY.replace(activity) {
            // SAFETY: what `beginActivityWithOptions` returned, ended once.
            unsafe { info.endActivity(&old) };
        }
    }
}
