//! The menu behind the sliders on a title's page (`TitleOptionsButton`): its
//! rows under the line, and the web pages behind "Open in".

use crate::{AppState, AppWindow, MenuAction, Opt, TrackerLine};
use slint::{ComponentHandle, Model, ModelExt, ModelRc, SharedString, VecModel};

pub const SEERR: &str = "Seerr";

/// By the value of their row, which stays theirs while others come or go.
const SERVICES: [&str; 4] = ["AniList", "MyAnimeList", "Simkl", SEERR];

/// From here on a row under the line opens the page of the service that far on.
const OPENS: i32 = 10;

/// The service of the row with this value.
pub fn service(value: i32) -> Option<&'static str> {
    SERVICES.get(usize::try_from(value).ok()?).copied()
}

/// Registers what the menu asks for its rows.
pub fn init(w: &AppWindow) {
    let st = w.global::<AppState>();
    st.on_title_sites(|lines, on_seerr| model(sites(&lines, on_seerr)));
    st.on_title_actions(|can_match, on_seerr, waiting, has_songs, sites, can_delete| model(actions(can_match, on_seerr, waiting, has_songs, &sites, can_delete)));
}

fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}

/// The connected services that have a page of the title.
fn sites(lines: &ModelRc<TrackerLine>, on_seerr: bool) -> Vec<Opt> {
    // Asked for from a binding: it is asked again when a line changes.
    lines.model_tracker().track_row_count_changes();
    let lines: Vec<_> = (0..lines.row_count()).filter_map(|i| lines.row_data_tracked(i)).collect();
    let has = |service: &str| if service == SEERR { on_seerr } else { lines.iter().any(|l| l.service == service && !l.url.is_empty()) };
    (0..)
        .zip(SERVICES)
        .filter(|(_, service)| has(service))
        .map(|(value, service)| Opt { label: service.into(), value, service: service.into(), ..Default::default() })
        .collect()
}

/// With a single page, "Open in" names it and opens it at once.
fn actions(can_match: bool, on_seerr: bool, waiting: SharedString, has_songs: bool, sites: &ModelRc<Opt>, can_delete: bool) -> Vec<MenuAction> {
    let open = match sites.row_count() {
        0 => None,
        1 => sites.row_data(0).map(|s| MenuAction { label: format!("Open in {}", s.label).into(), value: OPENS + s.value, icon: "external".into(), ..Default::default() }),
        _ => Some(MenuAction { label: "Open in".into(), value: 4, icon: "external".into(), leads: true, ..Default::default() }),
    };
    [
        can_match.then(|| MenuAction { label: "Fix match".into(), value: 0, icon: "search".into(), ..Default::default() }),
        on_seerr.then(|| MenuAction { label: "Manage on Seerr".into(), value: 1, icon: "list".into(), detail: waiting, ..Default::default() }),
        has_songs.then(|| MenuAction { label: "Songs".into(), value: 3, icon: "songs".into(), ..Default::default() }),
        open,
        can_delete.then(|| MenuAction { label: "Delete from server".into(), value: 2, icon: "server-delete".into(), danger: true, ..Default::default() }),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(service: &str, url: &str) -> TrackerLine {
        TrackerLine { service: service.into(), url: url.into(), ..Default::default() }
    }

    #[test]
    fn only_services_with_a_page_are_offered() {
        let lines = model(vec![line("Simkl", "https://simkl.com/tv/1"), line("AniList", "")]);
        let named = |on_seerr| sites(&lines, on_seerr).into_iter().map(|s| (s.label.to_string(), s.value)).collect::<Vec<_>>();
        assert_eq!(named(false), [("Simkl".to_owned(), 2)]);
        assert_eq!(named(true), [("Simkl".to_owned(), 2), ("Seerr".to_owned(), 3)]);
        assert_eq!((service(2), service(3), service(4), service(-1)), (Some("Simkl"), Some(SEERR), None, None));
    }

    #[test]
    fn a_single_page_needs_no_list() {
        let rows = |lines: Vec<TrackerLine>, on_seerr, songs| {
            let sites = model(sites(&model(lines), on_seerr));
            actions(true, on_seerr, "".into(), songs, &sites, true).into_iter().map(|a| (a.label.to_string(), a.leads)).collect::<Vec<_>>()
        };
        let row = |label: &str, leads| (label.to_owned(), leads);
        let simkl = || line("Simkl", "https://simkl.com/tv/1");
        assert_eq!(rows(Vec::new(), false, false), [row("Fix match", false), row("Delete from server", false)]);
        assert_eq!(rows(vec![simkl()], false, true), [row("Fix match", false), row("Songs", false), row("Open in Simkl", false), row("Delete from server", false)]);
        assert_eq!(rows(vec![simkl()], true, false), [row("Fix match", false), row("Manage on Seerr", false), row("Open in", true), row("Delete from server", false)]);
    }
}
