//! The user's lists on Simkl, as [`kuragari_core::lists::simkl`] reads and
//! keeps them.

use kuragari_core::lists::simkl as kept_lists;
use trackers::simkl::{Client, ListItem};

use super::*;

/// Everything on the user's lists as it is now.
pub(super) async fn items(app: &AppRef, client: &Client) -> trackers::Result<Vec<ListItem>> {
    kept_lists::items(&app.store, client, crate::tracking::anilist_client().as_ref()).await
}

/// See [`kept_lists::kept`].
pub(super) fn kept(app: &AppRef) -> Option<Vec<ListItem>> {
    kept_lists::kept(&app.store)
}

/// The sign-in ended: another account may come next.
pub(super) fn signed_out() {
    kept_lists::signed_out();
    if let Ok(mut r) = LAST_READ.lock() {
        *r = None;
    }
}

/// Simkl was disconnected.
pub(super) fn forget_account(app: &AppRef) {
    signed_out();
    kept_lists::forget_account(&app.store);
}

/// When the lists were last read, and how often they had changed by then.
static LAST_READ: Mutex<Option<(Instant, u64)>> = Mutex::new(None);

/// What is on which list and the user's scores, for a page opened before the lists were: as they
/// were kept if that was a moment ago, or else read again.
pub(super) async fn listed(app: &AppRef) -> trackers::Result<(HashMap<EntryId, Bucket>, HashMap<EntryId, u32>)> {
    let Some(client) = crate::tracking::simkl_client() else { return Ok(Default::default()) };
    let changes = service::SIMKL.changes.load(Ordering::SeqCst);
    let recent = LAST_READ.lock().is_ok_and(|r| r.is_some_and(|(at, then)| at.elapsed() < LISTS_FRESH_FOR && then == changes));
    let kept = if recent { kept(app) } else { None };
    let items = match kept {
        Some(items) => items,
        None => {
            let items = items(app, &client).await?;
            if let Ok(mut r) = LAST_READ.lock() {
                *r = Some((Instant::now(), changes));
            }
            items
        }
    };
    let entry = |i: &ListItem| EntryId::Simkl(i.catalog, i.id);
    let scores = items.iter().filter_map(|i| Some((entry(i), u32::from(i.rating?) * 10))).collect();
    Ok((items.iter().map(|i| (entry(i), i.list.into())).collect(), scores))
}
