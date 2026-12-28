//! What was watched without Kuragari's player, in the desktop app. The work is
//! [`kuragari_core::elsewhere`], which both apps share.

use std::sync::Arc;

use jellyfin::Item;

pub use kuragari_core::elsewhere::*;

use crate::app::App;

impl Looks for App {
    fn looks_elsewhere(&self) -> bool {
        crate::prefs::get().track_elsewhere
    }

    fn undo_offered(&self) -> bool {
        App::undo_offered(self)
    }

    async fn is_playing(&self) -> bool {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.on_ui(move |_| {
            let _ = tx.send(crate::player::current_item_id().is_some());
        });
        rx.await.unwrap_or(false)
    }

    fn finished_elsewhere(self: &Arc<Self>, item: &Item) {
        crate::rewatch::finished(self, item);
    }
}
