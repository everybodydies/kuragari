//! A save or removal that is for several services: their parts go one after
//! the other, the form's own first, and one message says what came of them
//! ([`Parts`]). The sheet closes with the first part that is in, or waits for
//! its service. While none is, it stays open and says why.

use kuragari_core::messages::MessageGroup;

use super::both::Rest;
use super::*;

pub(super) struct Part {
    /// The editor this answers to: none once a part closed it.
    generation: Option<u64>,
    /// This is the part of the form's own service. Nothing goes after it if
    /// it is refused.
    own: bool,
    parts: Parts,
    rest: Rest,
}

impl Part {
    /// The first one. `rest` goes after it.
    pub fn own(st: &AppState, rest: Rest) -> Part {
        Part { generation: Some(GEN.load(Ordering::SeqCst)), own: true, parts: Parts::of(&st.get_entry_title()), rest }
    }

    pub fn title(&self) -> &str {
        &self.parts.title
    }

    pub fn generation(&self) -> Option<u64> {
        self.generation
    }

    /// The sheet is still open for this.
    fn is_here(&self) -> bool {
        self.generation == Some(GEN.load(Ordering::SeqCst))
    }

    pub fn begins(&self, w: &AppWindow) {
        if self.is_here() {
            let st = w.global::<AppState>();
            st.set_entry_error(SharedString::new());
            st.set_entry_busy(true);
        }
    }

    fn close(&mut self, w: &AppWindow) {
        if self.is_here() {
            close(w);
        }
        self.generation = None;
    }

    pub fn went(mut self, app: &AppRef, w: &AppWindow, service: Tracked, did: Did) {
        self.close(w);
        self.parts.add(service, Ok(did));
        self.next(app, w);
    }

    /// Its service was signed out meanwhile.
    pub fn gone(mut self, app: &AppRef, w: &AppWindow) {
        self.close(w);
        self.next(app, w);
    }

    pub fn refused(mut self, app: &AppRef, w: &AppWindow, service: Tracked, why: String) {
        self.parts.add(service, Err(why));
        if self.own {
            self.rest = Rest::default();
        }
        self.next(app, w);
    }

    /// Goes on with what is left, also when nothing had to change so far.
    pub fn next(mut self, app: &AppRef, w: &AppWindow) {
        self.own = false;
        if let Some((on, now)) = self.rest.mal.take() {
            both::send_mal(app, w, on, now, self);
        } else if let Some(save) = self.rest.simkl.take() {
            save.send(app, w, self);
        } else {
            self.end(app, w);
        }
    }

    fn end(mut self, app: &AppRef, w: &AppWindow) {
        if let Some(why) = self.parts.refused().filter(|_| self.is_here()) {
            let st = w.global::<AppState>();
            st.set_entry_busy(false);
            st.set_entry_error(why.into());
            return;
        }
        self.close(w);
        let message = self.parts.message();
        if message.is_empty() {
            return;
        }
        if self.parts.is_plain() {
            app.toast_about(MessageGroup::Lists, message);
        } else {
            app.toast(message, self.parts.has_error());
        }
    }
}
