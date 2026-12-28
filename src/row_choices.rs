//! The rows of a list in Settings that the user puts in order and switches on
//! and off (`ReorderList` in ui/reorder-list.slint): Home's rows and
//! Discover's.

use slint::{Model, ModelRc, SharedString, VecModel};

use crate::ReorderRow;

/// Brings `current` up to `rows`, which are in order. The rows' `pos` says
/// where each is drawn, so one that moves slides there. A new model comes back
/// when other rows are listed than before, or with `rebuild`, which also puts
/// the list itself in order (when its page opens).
pub fn update(current: &ModelRc<ReorderRow>, rows: Vec<ReorderRow>, rebuild: bool) -> Option<ModelRc<ReorderRow>> {
    let new = |key: &SharedString| rows.iter().find(|r| r.key == *key);
    let same = current.row_count() == rows.len() && current.iter().all(|r| new(&r.key).is_some());
    if !same || rebuild {
        return Some(ModelRc::new(VecModel::from(rows)));
    }
    for (i, old) in current.iter().enumerate() {
        if let Some(new) = new(&old.key).filter(|new| **new != old) {
            current.set_row_data(i, new.clone());
        }
    }
    None
}

/// The row at `pos` of the list as it is on screen (what can be listed may
/// have changed since it was filled).
pub fn key_at(rows: &ModelRc<ReorderRow>, pos: i32) -> Option<String> {
    rows.iter().find(|r| r.pos == pos).map(|r| r.key.to_string())
}
