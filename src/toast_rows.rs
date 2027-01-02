//! The window's side of the toasts: brings the rows of the stack
//! (`AppState.toasts`) in line with what is up. A row keeps its element, so
//! it moves to its new place, and one that goes fades or flies out first. Shared with
//! ui-preview (included by path).

use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use kuragari_core::tracking::Told;

use crate::toasts::{Shown, ToastKind};
use crate::{AppState, AppWindow, ServiceNote, Theme, ToastRow};

/// Shows `up`, the front one first.
pub fn show(w: &AppWindow, up: &[Shown]) {
    let st = w.global::<AppState>();
    let held = st.get_toasts();
    let rows = held.as_any().downcast_ref::<VecModel<ToastRow>>();
    let Some(rows) = rows else {
        if !up.is_empty() {
            st.set_toasts(Rc::new(VecModel::<ToastRow>::default()).into());
            show(w, up);
        }
        return;
    };
    // The front one is drawn last, over the others.
    let mut at = 0;
    for (depth, toast) in up.iter().enumerate().rev() {
        let mut new = row(toast, depth);
        let there = (0..rows.row_count()).find(|i| rows.row_data(*i).is_some_and(|r| r.number == new.number));
        match there {
            // The order only changes when one is new, so it is in its place.
            Some(i) => {
                let old = rows.row_data(i);
                if let Some(old) = &old
                    && old.message == new.message
                    && old.notes.row_count() == new.notes.row_count()
                {
                    // Two models are never equal, and new ones would draw its
                    // logos anew.
                    new.notes = old.notes.clone();
                }
                if old.as_ref() != Some(&new) {
                    rows.set_row_data(i, new);
                }
                at = i + 1;
            }
            None => {
                rows.insert(at, new);
                at += 1;
            }
        }
    }
    let (mut leaving, mut flying) = (Vec::new(), Vec::new());
    for i in 0..rows.row_count() {
        if let Some(mut r) = rows.row_data(i)
            && !r.leaving
            && !up.iter().any(|t| t.number as i32 == r.number)
        {
            r.leaving = true;
            if r.flying { &mut flying } else { &mut leaving }.push(r.number);
            rows.set_row_data(i, r);
        }
    }
    st.set_toasts_count(up.len() as i32);
    st.set_toast_undo(up.first().is_some_and(|t| t.undo));
    // Well after the fade.
    sweep_after(w, leaving, false, w.global::<Theme>().get_arrive() as u64);
    // One that is thrown straight up falls back down through the whole window.
    sweep_after(w, flying, true, 3000);
}

fn sweep_after(w: &AppWindow, gone: Vec<i32>, flying: bool, millis: u64) {
    if gone.is_empty() {
        return;
    }
    let weak = w.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(millis), move || {
        if let Some(w) = weak.upgrade() {
            sweep(&w, &gone, flying);
        }
    });
}

/// Takes out the rows that have gone, unless they came back meanwhile. One that
/// came back and was thrown then is left to its own, later call.
fn sweep(w: &AppWindow, gone: &[i32], flying: bool) {
    let held = w.global::<AppState>().get_toasts();
    if let Some(rows) = held.as_any().downcast_ref::<VecModel<ToastRow>>() {
        for i in (0..rows.row_count()).rev() {
            if rows.row_data(i).is_some_and(|r| r.leaving && r.flying == flying && gone.contains(&r.number)) {
                rows.remove(i);
            }
        }
    }
}

/// The rows of a `ServiceNotes`.
pub fn notes(told: &[Told]) -> ModelRc<ServiceNote> {
    let rows: Vec<ServiceNote> = told
        .iter()
        .map(|t| {
            let services: Vec<SharedString> = t.services.iter().map(|s| s.name().into()).collect();
            ServiceNote { services: ModelRc::from(Rc::new(VecModel::from(services))), text: t.short.as_str().into() }
        })
        .collect();
    ModelRc::from(Rc::new(VecModel::from(rows)))
}

fn row(toast: &Shown, depth: usize) -> ToastRow {
    ToastRow {
        number: toast.number as i32,
        message: toast.message.as_str().into(),
        title: toast.told.as_ref().map(|t| t.title.as_str()).unwrap_or_default().into(),
        notes: toast.told.as_ref().map(|t| notes(&t.told)).unwrap_or_default(),
        error: toast.kind == ToastKind::Error,
        info: toast.kind == ToastKind::Info,
        action: toast.label.as_str().into(),
        undo: toast.undo,
        // Only an offer shows it.
        left: if toast.undo { toast.left } else { 1.0 },
        depth: depth as i32,
        leaving: false,
        flying: false,
    }
}
