//! "Parts to skip" in the player: where the recap, intro, credits and preview
//! of a season are, for when neither the server nor a chapter name says so.
//! Parts of someone's own can be added to them. What is set here is stored
//! per show and season (see [`kuragari_core::marks`]).

use super::*;
pub use kuragari_core::marks::show_marks;
use crate::{MarkRow, PartPlace, SkipPart, SkipParts};
use kuragari_core::marks::{
    LONGEST_NAME, PARTS, PartsHere, Span, change_marks, season_key, season_phrase, spans,
};

/// While a part is being marked, playback stays this far from the end
/// (seconds at normal speed): the next episode would start over it.
pub(super) const KEEP_FROM_END: f64 = 1.5;

/// The numbers from which the menus have the parts of one's own.
const OWN_PART: i32 = 10;

/// The rows for where a part is; from 0 on they are chapters.
const PLACE_AUTOMATIC: i32 = -1;
const PLACE_FIRST: i32 = -2;
const PLACE_LAST: i32 = -3;
const PLACE_TIME: i32 = -4;

thread_local! {
    /// Whose name the field on a part's page has: series, season and part.
    static NAMED: RefCell<Option<(String, i32, i32)>> = const { RefCell::new(None) };
    /// What was typed for the part being marked. The name field may show
    /// another part by the time it is saved.
    static NAME_TO_BE: RefCell<String> = const { RefCell::new(String::new()) };
}

/// The number the menus have for a part, as in [`ShowSkips::choose`].
pub(super) fn part_id(kind: SegmentKind) -> i32 {
    match kind {
        SegmentKind::Recap => 1,
        SegmentKind::Outro => 2,
        SegmentKind::Preview => 3,
        SegmentKind::Own(id) => OWN_PART + i32::from(id),
        _ => 0,
    }
}

pub(super) fn part_of(id: i32) -> Option<SegmentKind> {
    match u8::try_from(id - OWN_PART) {
        Ok(own) => Some(SegmentKind::Own(own)),
        Err(_) => PARTS.into_iter().find(|&kind| part_id(kind) == id),
    }
}

/// The rows of the show page's menu.
pub fn mark_rows(show: &ShowMarks) -> slint::ModelRc<MarkRow> {
    let row = |r: marks::MarkRow| MarkRow { season: r.season, part: part_id(r.kind), title: r.title.into(), detail: r.detail.into() };
    model(marks::mark_rows(show).into_iter().map(row).collect())
}

/// Changes what is set for a season, and lets the player and the show's page
/// follow. `None` if it couldn't be saved, which the user is told.
/// `kind`: the part that `change` is about.
fn change_season<T>(
    app: &AppRef,
    w: &AppWindow,
    series_id: &str,
    season: i32,
    kind: SegmentKind,
    change: impl FnOnce(&mut SeasonMarks) -> T,
) -> Option<T> {
    let changed = change_marks(&app.store, series_id, season, |marks| {
        let was = marks.get(kind).cloned();
        let done = change(marks);
        (done, marks.clone(), marks.get(kind) != was.as_ref())
    });
    let (done, marks, moved) = match changed {
        Ok(changed) => changed,
        Err(e) => {
            app.toast(format!("Couldn't save that: {e}"), true);
            return None;
        }
    };
    SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let here = s.as_mut().filter(|s| s.item.series_id.as_deref() == Some(series_id) && s.season() == season);
        if let Some(session) = here {
            session.season_marks = marks;
            // Another name or choice doesn't offer a used jump again.
            if moved {
                session.jumped.retain(|(jumped, _)| *jumped != kind);
            }
            session.settle_segments(&prefs::get());
        }
    });
    let st = w.global::<AppState>();
    if st.get_details().id == series_id {
        st.set_details_marks(mark_rows(&show_marks(&app.store, series_id)));
    }
    refresh_parts(w);
    Some(done)
}

/// "Remove" in the menu of the show's page, and for a part of one's own in
/// the player.
fn remove_with_undo(app: &AppRef, w: &AppWindow, series_id: &str, season: i32, kind: SegmentKind) {
    // The next one with its number is another part, and Undo brings the old
    // name back, so the name is read again both times.
    NAMED.take();
    let Some(Some(was)) = change_season(app, w, series_id, season, kind, |marks| marks.set(kind, None)) else { return };
    let series_id = series_id.to_owned();
    app.toast_undo(
        format!("{} removed for {}", was.title, season_phrase(season)),
        crate::app::UNDO_WINDOW,
        move |app, w| {
            NAMED.take();
            change_season(app, w, &series_id, season, was.kind, |marks| marks.put_back(was));
        },
        |_| {},
    );
}

impl Session {
    fn season(&self) -> i32 {
        season_key(self.item.parent_index_number)
    }

    fn spans(&self) -> Vec<Span> {
        spans(self.chapters(), eof_duration(self))
    }

    /// The series and season, to change what is set for them.
    fn place(&self) -> Option<(String, i32)> {
        Some((self.item.series_id.clone().filter(|s| !s.is_empty())?, self.season()))
    }

    /// What happens at `kind` in this show: 0 nothing, 1 a button, 2 skipped
    /// by itself.
    pub(super) fn mode_of(&self, p: &Prefs, kind: SegmentKind) -> u8 {
        self.season_marks.mode(p.clone().with_skips(self.show_skips).skips(), kind)
    }

    /// The rows for where `kind` is. `here`: of this session.
    fn places(&self, here: &PartsHere, kind: SegmentKind) -> Vec<PartPlace> {
        let mark = self.season_marks.get(kind);
        let row = |id, label: String, detail: String, picked| PartPlace { id, label: label.into(), detail: detail.into(), picked };
        let mut rows = Vec::new();
        // Nobody else knows of a part of one's own.
        if !matches!(kind, SegmentKind::Own(_)) {
            let detail = match mark {
                None if here.looking => "",
                None if here.is_found(kind) => "Found",
                None => "Not found",
                Some(_) => "",
            };
            let label = if kind == SegmentKind::Outro { "Find them automatically" } else { "Find it automatically" };
            rows.push(row(PLACE_AUTOMATIC, label.into(), detail.into(), mark.is_none()));
        }
        rows.extend(here.edges(kind).into_iter().map(|edge| {
            let id = if edge.mark == Mark::FirstChapter { PLACE_FIRST } else { PLACE_LAST };
            row(id, edge.label.into(), edge.detail, mark == Some(&edge.mark))
        }));
        let picked = mark.and_then(|m| m.chapter_in(here.spans));
        rows.extend((0..).zip(here.spans).map(|(i, c)| {
            let times = format!("{} to {}", clock(c.start), clock(c.end));
            row(i, marks::chapter_label(&c.name), times, picked == usize::try_from(i).ok())
        }));
        let time = mark.filter(|m| matches!(m, Mark::Time { .. }));
        rows.push(row(PLACE_TIME, "Mark start and end".into(), time.map(Mark::text).unwrap_or_default(), time.is_some()));
        rows
    }

    /// `found` and `spans`: from [`Self::found_segments`] and [`Self::spans`].
    fn parts_here<'a>(&'a self, found: &'a [MediaSegment], spans: &'a [Span]) -> PartsHere<'a> {
        PartsHere {
            own: &self.season_marks,
            season: self.season(),
            marked: self.marked.as_deref().unwrap_or_default(),
            found,
            spans,
            duration: eof_duration(self),
            looking: self.segments_loading,
        }
    }
}

/// Brings the pages in the settings menu up to date.
pub(crate) fn refresh_parts(w: &AppWindow) {
    let ui = w.global::<SkipParts>();
    let p = prefs::get();
    let page = part_of(ui.get_page());
    SESSION.with(|s| {
        let s = s.borrow();
        let Some(session) = s.as_ref().filter(|s| s.place().is_some()) else {
            ui.set_available(false);
            return;
        };
        let found = session.found_segments(p.skip_by_chapters);
        let chapters = session.spans();
        ui.set_available(true);
        let here = session.parts_here(&found, &chapters);
        ui.set_summary(here.summary().into());
        ui.set_scope(season_phrase(session.season()).into());
        let own = &session.season_marks;
        ui.set_parts(model(
            own.listed()
                .map(|kind| SkipPart {
                    id: part_id(kind),
                    title: own.title(kind).into(),
                    note: here.note(kind).into(),
                    own: own.get(kind).is_some(),
                    mode: session.mode_of(&p, kind).into(),
                })
                .collect(),
        ));
        ui.set_next_own(own.next_own().map_or(-1, part_id));
        let Some(kind) = page else { return };
        ui.set_page_row(own.listed().position(|k| k == kind).unwrap_or(own.listed().count()) as i32);
        // Only for another part, also when another video came on: otherwise it
        // would change under someone who types. One without a place keeps what
        // was typed for it, such as after marking was cancelled.
        let named = session.place().map(|(series, season)| (series, season, part_id(kind)));
        if NAMED.with(|n| *n.borrow() != named) {
            ui.set_name(own.own_of(kind).map(|p| p.name.as_str()).unwrap_or_default().into());
            NAMED.set(named);
        }
        ui.set_title(own.title(kind).into());
        ui.set_places(model(session.places(&here, kind)));
        ui.set_help(here.help(kind).into());
        ui.set_added(own.own_of(kind).is_some());
        ui.set_own_mode(match own.own_of(kind) {
            Some(part) => part.mode.into(),
            None => session.show_skips.own_mode(kind),
        });
        ui.set_current(current_chapter(&chapters, session.position));
    });
}

/// The chapter at `position`, -1 before the first.
fn current_chapter(chapters: &[Span], position: f64) -> i32 {
    chapters.iter().rposition(|c| c.start <= position).map_or(-1, |i| i as i32)
}

/// Whether the parts are being looked at or marked, so nothing should move
/// playback by itself.
pub(super) fn setting_parts(w: &AppWindow) -> bool {
    let ui = w.global::<SkipParts>();
    ui.get_marking() >= 0 || (ui.get_open() && w.global::<PlayOpts>().get_menu_open())
}

/// Follows playback on every poll.
pub(super) fn follow_parts(w: &AppWindow, mpv: &Mpv, position: f64, paused: bool) {
    let ui = w.global::<SkipParts>();
    if !setting_parts(w) {
        return;
    }
    let (current, duration) = SESSION.with(|s| {
        s.borrow().as_ref().map_or((-1, 0.0), |s| (current_chapter(&s.spans(), position), eof_duration(s)))
    });
    if ui.get_current() != current {
        ui.set_current(current);
    }
    // A group's playback is everyone's.
    let near_end = duration > 0.0 && position > duration - KEEP_FROM_END * watch::get().speed.max(1.0);
    if ui.get_marking() >= 0 && near_end && !paused && !crate::syncplay::active() {
        try_set(mpv, "pause", true);
        // Paused early at a higher speed: on to where the end counts as
        // marked (see `Mark::time`).
        if position < duration - KEEP_FROM_END {
            jump::by_player(mpv, duration - KEEP_FROM_END);
        }
    }
}

/// `target` for a seek, short of the end while a part is being marked.
pub(super) fn within_reach(w: &AppWindow, target: f64) -> f64 {
    let duration = SESSION.with(|s| s.borrow().as_ref().map_or(0.0, eof_duration));
    let marking = w.global::<SkipParts>().get_marking() >= 0;
    if marking && duration > KEEP_FROM_END { target.min(duration - KEEP_FROM_END) } else { target }
}

/// Another video, or none: nothing is being marked or asked any more.
pub(super) fn close_parts(w: &AppWindow) {
    let ui = w.global::<SkipParts>();
    if ui.get_marking() != -1 {
        ui.set_marking(-1);
    }
    if ui.get_asking() != -1 {
        ui.set_asking(-1);
    }
}

/// After "Go back" from an automatic skip of a part someone marked by its
/// time: it may be elsewhere in this episode.
pub(super) fn ask_where(w: &AppWindow, kind: SegmentKind) {
    let ui = w.global::<SkipParts>();
    SESSION.with(|s| {
        let s = s.borrow();
        let Some(session) = s.as_ref() else { return };
        let Some(&Mark::Time { from, to, from_end, .. }) = session.season_marks.get(kind) else { return };
        ui.set_ask_phrase(session.season_marks.phrase(kind).into());
        ui.set_ask_times(marks::time_text(from, to, from_end).into());
        ui.set_asking(part_id(kind));
    });
}

/// The question was closed: it isn't asked again until the part is marked anew.
/// Where the parts are stays the same, so what is skipped isn't worked out again.
fn close_question(app: &AppRef, kind: SegmentKind) {
    let Some((series, season)) = playing() else { return };
    let changed = change_marks(&app.store, &series, season, |marks| {
        marks.close_question(kind);
        marks.clone()
    });
    match changed {
        Ok(marks) => SESSION.with(|s| {
            if let Some(session) = s.borrow_mut().as_mut() {
                session.season_marks = marks;
            }
        }),
        Err(e) => app.toast(format!("Couldn't save that: {e}"), true),
    }
}

/// The series and season that play.
fn playing() -> Option<(String, i32)> {
    SESSION.with(|s| s.borrow().as_ref().and_then(Session::place))
}

/// "It moves around".
fn answer_moves(app: &AppRef, w: &AppWindow, kind: SegmentKind) {
    let Some((series, season)) = playing() else { return };
    let changed = change_season(app, w, &series, season, kind, |marks| {
        let Some(mut mark) = marks.get(kind).cloned() else { return false };
        if let Mark::Time { moves, .. } = &mut mark {
            *moves = true;
        }
        marks.set(kind, Some(mark));
        true
    });
    if changed == Some(true) {
        show_hud(w, "From now on you get a button instead");
    }
}

/// Sets `kind` for the season that plays. One that was left alone gets a
/// button, or setting it would do nothing. `name`: for one's own, which may
/// have got it before its place.
fn set_here(app: &AppRef, w: &AppWindow, kind: SegmentKind, mark: Option<Mark>, name: &str) -> bool {
    let p = prefs::get();
    let Some((place, off)) = SESSION.with(|s| {
        let s = s.borrow();
        let session = s.as_ref()?;
        Some((session.place()?, session.mode_of(&p, kind) == 0))
    }) else {
        return false;
    };
    let turn_on = off && mark.is_some();
    let change = |marks: &mut SeasonMarks| {
        let added = marks.own_of(kind).is_none();
        marks.set(kind, mark);
        if added {
            marks.rename(kind, name);
        }
    };
    if change_season(app, w, &place.0, place.1, kind, change).is_none() {
        return false;
    }
    if turn_on {
        choose_mode(app, w, kind, 1);
    }
    true
}

/// What to do at `kind` from now on; -1: as in Settings.
fn choose_mode(app: &AppRef, w: &AppWindow, kind: SegmentKind, mode: i32) {
    let Some((series, season)) = playing() else { return };
    match kind {
        SegmentKind::Own(_) => {
            let Ok(mode) = u8::try_from(mode) else { return };
            change_season(app, w, &series, season, kind, |marks| marks.set_mode(kind, mode));
        }
        _ => choose_show_skip(app, w, &series, part_id(kind), mode),
    }
}

pub(super) fn init_parts(app: &AppRef, w: &AppWindow, mpv: &'static Mpv) {
    let ui = w.global::<SkipParts>();
    {
        let weak = w.as_weak();
        ui.on_refresh(move || {
            if let Some(w) = weak.upgrade() {
                refresh_parts(&w);
            }
        });
    }
    {
        let app = app.clone();
        ui.on_choose_place(move |part, place| {
            let (Some(w), Some(kind)) = (app.ui.upgrade(), part_of(part)) else { return };
            let mark = match place {
                PLACE_AUTOMATIC => None,
                PLACE_FIRST => Some(Mark::FirstChapter),
                PLACE_LAST => Some(Mark::LastChapter),
                i => {
                    let spans = SESSION.with(|s| s.borrow().as_ref().map(Session::spans).unwrap_or_default());
                    let Some(mark) = usize::try_from(i).ok().and_then(|i| Mark::chapter(&spans, i)) else { return };
                    Some(mark)
                }
            };
            set_here(&app, &w, kind, mark, &w.global::<SkipParts>().get_name());
        });
    }
    {
        let app = app.clone();
        ui.on_choose_mode(move |part, mode| {
            if let (Some(w), Some(kind)) = (app.ui.upgrade(), part_of(part)) {
                choose_mode(&app, &w, kind, mode);
            }
        });
    }
    {
        let app = app.clone();
        ui.on_rename(move |part, name| {
            let (Some(w), Some(kind), Some((series, season))) = (app.ui.upgrade(), part_of(part), playing()) else { return };
            // What wouldn't be kept can't be typed.
            let kept: slint::SharedString = name.chars().take(LONGEST_NAME).collect::<String>().into();
            if kept != name {
                w.global::<SkipParts>().set_name(kept.clone());
            }
            change_season(&app, &w, &series, season, kind, |marks| marks.rename(kind, &kept));
        });
    }
    {
        let app = app.clone();
        ui.on_remove(move |part| {
            let (Some(w), Some(kind), Some((series, season))) = (app.ui.upgrade(), part_of(part), playing()) else { return };
            remove_with_undo(&app, &w, &series, season, kind);
        });
    }
    {
        let weak = w.as_weak();
        ui.on_mark(move |part| {
            let (Some(w), Some(kind)) = (weak.upgrade(), part_of(part)) else { return };
            // What a part without a place is going to be called.
            let name = w.global::<SkipParts>().get_name();
            let from = SESSION.with(|s| {
                let s = s.borrow();
                let session = s.as_ref().filter(|s| s.started)?;
                let moves = session.season_marks.get(kind).is_some_and(Mark::moves);
                let (found, spans) = (session.found_segments(prefs::get().skip_by_chapters), session.spans());
                let (start, end) = session.parts_here(&found, &spans).mark_from(kind);
                // -1: not known.
                let typed = session.season_marks.own_of(kind).is_none() && matches!(kind, SegmentKind::Own(_)) && !name.trim().is_empty();
                let phrase = if typed { format!("“{}”", name.trim()) } else { session.season_marks.phrase(kind) };
                Some(((start.unwrap_or(-1.0), end.unwrap_or(-1.0)), moves, eof_duration(session), phrase))
            });
            let Some(((start, end), moves, length, phrase)) = from else { return };
            let ui = w.global::<SkipParts>();
            ui.set_asking(-1);
            ui.set_mark_phrase(phrase.into());
            ui.set_length(length as f32);
            ui.set_mark_start(start as f32);
            ui.set_mark_end(end as f32);
            ui.set_mark_place(moves.into());
            ui.set_mark_side(match kind {
                SegmentKind::Outro | SegmentKind::Preview => 1,
                SegmentKind::Own(_) => 0,
                _ => -1,
            });
            NAME_TO_BE.set(name.into());
            ui.set_marking(part);
        });
    }
    {
        let app = app.clone();
        ui.on_nudged(move |to| {
            // In a group the picture is everyone's: only the time changes.
            let Some(w) = app.ui.upgrade().filter(|_| !crate::syncplay::active()) else { return };
            jump::to(mpv, &app.ui, within_reach(&w, to.into()), How::Exact);
        });
    }
    {
        let app = app.clone();
        ui.on_save_mark(move || {
            let Some(w) = app.ui.upgrade() else { return };
            let ui = w.global::<SkipParts>();
            let Some(kind) = part_of(ui.get_marking()) else { return };
            let Some((duration, season)) = SESSION.with(|s| s.borrow().as_ref().map(|s| (eof_duration(s), s.season())))
            else {
                return;
            };
            let (start, end) = (ui.get_mark_start().into(), ui.get_mark_end().into());
            let Some(mark) = Mark::time(kind, start, end, duration, ui.get_mark_place() == 1) else { return };
            if set_here(&app, &w, kind, Some(mark), &NAME_TO_BE.with(|n| n.borrow().clone())) {
                ui.set_marking(-1);
                let title = SESSION.with(|s| s.borrow().as_ref().map(|s| s.season_marks.title(kind))).unwrap_or_default();
                show_hud(&w, &format!("{title} saved for {}", season_phrase(season)));
            }
        });
    }
    {
        let app = app.clone();
        ui.on_close_question(move || {
            let Some(w) = app.ui.upgrade() else { return };
            let ui = w.global::<SkipParts>();
            let kind = part_of(ui.get_asking());
            ui.set_asking(-1);
            if let Some(kind) = kind {
                close_question(&app, kind);
            }
        });
    }
    {
        let app = app.clone();
        ui.on_moves_around(move |part| {
            if let (Some(w), Some(kind)) = (app.ui.upgrade(), part_of(part)) {
                w.global::<SkipParts>().set_asking(-1);
                answer_moves(&app, &w, kind);
            }
        });
    }
    {
        let app = app.clone();
        w.global::<AppState>().on_remove_mark(move |series, season, part| {
            if let (Some(w), Some(kind)) = (app.ui.upgrade(), part_of(part)) {
                remove_with_undo(&app, &w, &series, season, kind);
            }
        });
    }
}
