//! Whether this computer has any internet, for what only needs that: the
//! button of a trailer on a website is greyed out without it.
//!
//! Asked when such a button shows and when a service stops answering, and then
//! every few seconds until the internet is back. Nothing is asked while all is
//! well. A system that can't tell leaves the button as it is.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use slint::ComponentHandle;

use crate::app::AppRef;
use crate::{AppState, AppWindow};

const AGAIN: Duration = Duration::from_secs(5);

static LOOKING: AtomicBool = AtomicBool::new(false);

pub fn init(app: &AppRef, w: &AppWindow) {
    let app = app.clone();
    w.global::<AppState>().on_look_for_internet(move || look(&app));
}

/// It may be gone.
pub fn look(app: &AppRef) {
    if LOOKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    app.rt.clone().spawn(async move {
        loop {
            let gone = crate::downloads::link().await == Some(netcost::Link::Offline);
            app.on_ui(move |w| w.global::<AppState>().set_no_internet(gone));
            if !gone {
                break;
            }
            tokio::time::sleep(AGAIN).await;
        }
        LOOKING.store(false, Ordering::SeqCst);
    });
}
