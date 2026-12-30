//! What the window for one title on Seerr lists: the seasons that can be
//! asked for, and the requests there are, with what this account may do with
//! them.
//!
//! The seasons come from [`crate::requests::season_rows_for`]. A request takes
//! the place of the seasons it is for: Seerr only answers or deletes it as a
//! whole, so they share a row then.

use seerr::{MediaRequest, MediaStatus, MediaType, RequestStatus, SeasonInfo, User};

use crate::cards::join;
use crate::request_list::{Title, delete_note, seasons_text, status_of, title_of};
use crate::requests::SeasonRow;

/// A row of the window: a season, or a request and the seasons it is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowRow {
    /// The season it can request. 0 for a row that can't be ticked.
    pub number: i32,
    /// "Season 1", "Seasons 2 and 3", of a movie "Requested by you".
    pub name: String,
    /// "3 episodes · requested by you"
    pub detail: String,
    /// "by you", of a request's row that has a season's name.
    pub by: String,
    /// `none` when it can be requested, else as `request_list::Row::status`.
    pub status: &'static str,
    /// Empty when it can be requested, waits for an answer from here, or failed
    /// and can be sent again: then `detail` says so.
    pub status_label: String,
    pub requestable: bool,
    pub selected: bool,
    pub request: Option<Request>,
}

/// The request a row is about, if this account can do something with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: u64,
    pub can_answer: bool,
    pub can_retry: bool,
    pub can_delete: bool,
    /// What the confirm says before deleting it.
    pub delete_note: String,
}

/// The rows of a show. `seasons`: those of `infos`, as they can be ticked.
/// `user`: who the API key acts as, if that is known.
pub fn show_rows(seasons: Vec<SeasonRow>, infos: &[SeasonInfo], requests: &[MediaRequest], user: Option<&User>) -> Vec<WindowRow> {
    let title = title_of(String::new(), None, None, infos);
    let requests = shown(requests, Some(&title));
    let info = |n: i32| infos.iter().find(|i| i32::try_from(i.season_number) == Ok(n));
    // Which request each season belongs to.
    let holder = |s: &SeasonRow| {
        let n = u32::try_from(s.number).ok()?;
        requests.iter().copied().find(|r| !r.is_4k && r.seasons.contains(&n) && (!s.requestable || is_open(r)))
    };
    let mut rows: Vec<WindowRow> = Vec::new();
    let mut placed: Vec<u64> = Vec::new();
    let held: Vec<(SeasonRow, Option<&MediaRequest>)> = seasons.into_iter().map(|s| (holder(&s), s)).map(|(r, s)| (s, r)).collect();
    for (s, request) in &held {
        let Some(r) = *request else {
            rows.push(WindowRow {
                number: s.number,
                name: s.name.clone(),
                detail: s.detail.clone(),
                by: String::new(),
                status: season_status(s),
                status_label: s.status_label.into(),
                requestable: s.requestable,
                selected: s.selected,
                request: None,
            });
            continue;
        };
        let about = request_of(r, status_of(r, Some(&title)).0, user);
        // Without buttons nothing speaks against a row for each season.
        let together: Vec<&SeasonRow> = match about {
            Some(_) if placed.contains(&r.id) => continue,
            Some(_) => held.iter().filter(|(_, other)| other.is_some_and(|o| o.id == r.id)).map(|(s, _)| s).collect(),
            None => vec![s],
        };
        placed.push(r.id);
        let mut numbers: Vec<u32> = together.iter().filter_map(|s| u32::try_from(s.number).ok()).collect();
        let name = match together.as_slice() {
            [one] if !r.seasons.contains(&0) || about.is_none() => one.name.clone(),
            _ => {
                numbers.extend(r.seasons.contains(&0).then_some(0));
                seasons_text(&numbers)
            }
        };
        let episodes = together.iter().filter_map(|s| info(s.number)).map(|i| i.episode_count).sum();
        let alike = together.iter().all(|t| t.status_label == s.status_label).then(|| (season_status(s), s.status_label));
        let (status, status_label) = standing(r, status_of(r, Some(&title)), alike, about.as_ref());
        rows.push(WindowRow {
            number: 0,
            name,
            detail: join(&[if resends(about.as_ref()) { FAILED.into() } else { crate::requests::episodes_text(episodes) }, join_words(&["requested", &by(r, user)])]),
            by: by(r, user),
            status,
            status_label,
            requestable: false,
            selected: false,
            request: about,
        });
    }
    // Those for 4K, and for nothing but the specials.
    for r in requests.iter().copied().filter(|r| r.is_4k || r.seasons == [0]) {
        let what = seasons_text(&r.seasons);
        let name = match (what.is_empty(), r.is_4k) {
            (true, _) => "4K".into(),
            (false, true) => format!("{what} in 4K"),
            (false, false) => what,
        };
        rows.push(whole(r, name, status_of(r, Some(&title)), user));
    }
    rows
}

/// The rows of a movie: its requests.
pub fn movie_rows(requests: &[MediaRequest], user: Option<&User>) -> Vec<WindowRow> {
    shown(requests, None)
        .into_iter()
        .map(|r| {
            let name = join_words(&["Requested", &by(r, user), if r.is_4k { "in 4K" } else { "" }]);
            let row = whole(r, name, status_of(r, None), user);
            let detail = if resends(row.request.as_ref()) { FAILED.into() } else { String::new() };
            WindowRow { detail, by: String::new(), ..row }
        })
        .collect()
}

/// What the window says of a movie without requests.
pub fn movie_note(status: MediaStatus, in_library: bool) -> &'static str {
    match status {
        _ if !in_library => "There are no requests for it on Seerr.",
        MediaStatus::Available | MediaStatus::PartiallyAvailable => "It's in your library, and there are no requests for it.",
        _ => "There are no requests for it, and Seerr doesn't know yet that it's in your library.",
    }
}

/// How many of the rows wait for an answer from this account.
pub fn waiting(requests: &[MediaRequest], user: Option<&User>) -> usize {
    if !user.is_some_and(User::can_manage_requests) {
        return 0;
    }
    requests.iter().filter(|r| r.status == RequestStatus::PendingApproval).count()
}

/// "1 waiting", empty for none.
pub fn waiting_label(n: usize) -> String {
    if n == 0 { String::new() } else { format!("{n} waiting") }
}

/// The requests the window lists, those that wait first and then the newest:
/// a season that was asked for twice belongs to the first of them. Declined
/// ones and those for what is no longer there are over, and only the list of
/// requests still has them.
fn shown<'a>(requests: &'a [MediaRequest], title: Option<&Title>) -> Vec<&'a MediaRequest> {
    let is_over = |r: &&MediaRequest| r.status == RequestStatus::Declined || status_of(r, title).0 == "gone";
    let mut all: Vec<&MediaRequest> = requests.iter().filter(|r| !is_over(r)).collect();
    all.sort_by_key(|r| (r.status != RequestStatus::PendingApproval, std::cmp::Reverse(r.id)));
    all
}

/// Seerr takes no other request for the same while there is this one, also
/// where the season itself looks as if it could be requested.
fn is_open(r: &MediaRequest) -> bool {
    matches!(r.status, RequestStatus::PendingApproval | RequestStatus::Failed)
}

fn season_status(s: &SeasonRow) -> &'static str {
    match s.status_label {
        "" => "none",
        "In library" => "available",
        "Partly in library" => "partial",
        _ => "approved",
    }
}

/// A row for a request on its own.
fn whole(r: &MediaRequest, name: String, status: (&'static str, String), user: Option<&User>) -> WindowRow {
    let request = request_of(r, status.0, user);
    let (status, status_label) = standing(r, status, None, request.as_ref());
    let by = by(r, user);
    let failed = if resends(request.as_ref()) { FAILED.into() } else { String::new() };
    let detail = join(&[failed, join_words(&["requested", &by])]);
    WindowRow { number: 0, name, detail, by, status, status_label, requestable: false, selected: false, request }
}

/// `told`: what the list of requests says of it. `alike`: what all of its
/// seasons say.
fn standing(
    r: &MediaRequest,
    told: (&'static str, String),
    alike: Option<(&'static str, &str)>,
    request: Option<&Request>,
) -> (&'static str, String) {
    let label = match told.0 {
        // The buttons say it.
        "waiting" if request.is_some_and(|r| r.can_answer) => String::new(),
        "waiting" => "Waiting".into(),
        // Beside two buttons it is in `detail`.
        "failed" if request.is_some_and(|r| r.can_retry) => String::new(),
        "failed" => "Failed".into(),
        "approved" if r.media_type == MediaType::Movie => "On its way".into(),
        "approved" | "available" | "partial" => match alike.filter(|(_, label)| !label.is_empty()) {
            Some((status, label)) => return (status, label.into()),
            None if told.0 == "approved" => "On its way".into(),
            None if told.0 == "partial" => "Partly in library".into(),
            None => told.1,
        },
        _ => told.1,
    };
    (told.0, label)
}

/// "by Sam", empty when Seerr doesn't say.
fn by(r: &MediaRequest, user: Option<&User>) -> String {
    match &r.requested_by {
        Some(by) if user.is_some_and(|u| u.id == by.id) => "by you".into(),
        Some(by) => format!("by {}", by.name),
        None => String::new(),
    }
}

const FAILED: &str = "Failed";

/// Whether there is a button to send a request that failed again.
fn resends(request: Option<&Request>) -> bool {
    request.is_some_and(|r| r.can_retry)
}

fn join_words(words: &[&str]) -> String {
    words.iter().filter(|w| !w.is_empty()).copied().collect::<Vec<_>>().join(" ")
}

/// `None` when this account can do nothing with it.
fn request_of(r: &MediaRequest, code: &str, user: Option<&User>) -> Option<Request> {
    let user = user?;
    let mine = r.requested_by.as_ref().is_some_and(|by| by.id == user.id);
    let may = crate::request_list::Allowed::of(r, mine, user.can_manage_requests());
    (may.answer || may.retry || may.delete).then(|| Request {
        id: r.id,
        can_answer: may.answer,
        can_retry: may.retry,
        can_delete: may.delete,
        delete_note: delete_note(code, r.media_type),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::requests::season_rows;
    use seerr::Requester;

    const ME: u64 = 7;

    fn user(manages: bool) -> User {
        User { id: ME, display_name: "Mia".into(), email: None, permissions: if manages { 2 } else { 32 } }
    }

    fn season(n: u32, status: MediaStatus, requested: bool) -> SeasonInfo {
        SeasonInfo {
            season_number: n,
            name: format!("Season {n}"),
            episode_count: 8,
            air_date: Some("2026-01-02".into()),
            poster_path: None,
            status,
            status_4k: MediaStatus::Unknown,
            requested,
            failed: false,
        }
    }

    fn request(id: u64, by: u64, status: RequestStatus, seasons: &[u32]) -> MediaRequest {
        MediaRequest {
            id,
            status,
            media_type: if seasons.is_empty() { MediaType::Movie } else { MediaType::Tv },
            tmdb_id: 20,
            is_4k: false,
            media_status: MediaStatus::PartiallyAvailable,
            media_status_4k: MediaStatus::Unknown,
            seasons: seasons.to_vec(),
            seasons_done: 0,
            created_at: None,
            requested_by: Some(Requester { id: by, name: if by == ME { "Mia" } else { "Sam" }.into() }),
            jellyfin_id: None,
            download: None,
        }
    }

    fn rows(infos: &[SeasonInfo], requests: &[MediaRequest], user: &User) -> Vec<WindowRow> {
        show_rows(season_rows(infos, 1, "2026-12-28"), infos, requests, Some(user))
    }

    /// Name, detail, label and the buttons: Answer, Retry, Delete.
    fn told(rows: &[WindowRow]) -> Vec<(String, String, String, String)> {
        let buttons = |r: &WindowRow| {
            r.request.as_ref().map_or(String::new(), |q| {
                [(q.can_answer, 'A'), (q.can_retry, 'R'), (q.can_delete, 'D')].iter().filter(|b| b.0).map(|b| b.1).collect()
            })
        };
        rows.iter().map(|r| (r.name.clone(), r.detail.clone(), r.status_label.clone(), buttons(r))).collect()
    }

    fn row(name: &str, detail: &str, label: &str, buttons: &str) -> (String, String, String, String) {
        (name.into(), detail.into(), label.into(), buttons.into())
    }

    use {MediaStatus as M, RequestStatus as R};

    #[test]
    fn without_requests_it_lists_the_seasons() {
        let infos = [season(1, M::Unknown, false), season(2, M::Unknown, false)];
        let got = rows(&infos, &[], &user(true));
        assert_eq!(told(&got), [row("Season 1", "8 episodes · 2026", "", ""), row("Season 2", "8 episodes · 2026", "", "")]);
        assert_eq!(got.iter().map(|r| (r.number, r.requestable, r.selected)).collect::<Vec<_>>(), [(1, true, true), (2, true, false)]);
    }

    #[test]
    fn requests_take_the_place_of_their_seasons() {
        let infos = [season(1, M::Available, false), season(2, M::Unknown, true), season(3, M::Unknown, false), season(4, M::Available, false)];
        let requests = [request(1, ME, R::Completed, &[1]), request(2, 3, R::PendingApproval, &[2])];
        let got = rows(&infos, &requests, &user(true));
        assert_eq!(
            told(&got),
            [
                row("Season 1", "8 episodes · requested by you", "In library", "D"),
                row("Season 2", "8 episodes · requested by Sam", "", "AD"),
                row("Season 3", "8 episodes · 2026", "", ""),
                row("Season 4", "8 episodes · 2026", "In library", ""),
            ]
        );
        assert_eq!(got.iter().map(|r| r.requestable).collect::<Vec<_>>(), [false, false, true, false]);
        assert_eq!(waiting(&requests, Some(&user(true))), 1);
        assert_eq!(waiting(&requests, Some(&user(false))), 0);
    }

    #[test]
    fn a_request_for_several_seasons_is_one_row_only_where_it_has_buttons() {
        let infos = [season(1, M::Available, false), season(2, M::Processing, true), season(3, M::Processing, true)];
        let requests = [request(4, 3, R::Approved, &[2, 3])];
        assert_eq!(
            told(&rows(&infos, &requests, &user(true))),
            [row("Season 1", "8 episodes · 2026", "In library", ""), row("Seasons 2 and 3", "16 episodes · requested by Sam", "On its way", "D")]
        );
        assert_eq!(
            told(&rows(&infos, &requests, &user(false))),
            [
                row("Season 1", "8 episodes · 2026", "In library", ""),
                row("Season 2", "8 episodes · requested by Sam", "On its way", ""),
                row("Season 3", "8 episodes · requested by Sam", "On its way", ""),
            ]
        );
        // Some of it has arrived.
        let infos = [season(2, M::Available, false), season(3, M::Processing, true)];
        assert_eq!(told(&rows(&infos, &requests, &user(true))), [row("Seasons 2 and 3", "16 episodes · requested by Sam", "Partly in library", "D")]);
    }

    #[test]
    fn ones_own_can_be_taken_back_while_it_waits() {
        let infos = [season(1, M::Unknown, true), season(2, M::Processing, true)];
        let requests = [request(1, ME, R::PendingApproval, &[1]), request(2, ME, R::Approved, &[2])];
        assert_eq!(
            told(&rows(&infos, &requests, &user(false))),
            [row("Season 1", "8 episodes · requested by you", "Waiting", "D"), row("Season 2", "8 episodes · requested by you", "On its way", "")]
        );
    }

    #[test]
    fn a_failed_request_is_sent_again_and_an_old_one_is_in_nobodys_way() {
        // Seerr has no record of the season of a failed request, but refuses another one.
        let infos = [season(1, M::Unknown, false), season(2, M::Deleted, false), season(3, M::Unknown, false)];
        let mut gone = request(2, ME, R::Completed, &[2]);
        gone.media_status = M::Available;
        let requests = [request(1, ME, R::Failed, &[1]), gone, request(3, ME, R::Declined, &[3])];
        let got = rows(&infos, &requests, &user(true));
        assert_eq!(
            told(&got),
            [row("Season 1", "Failed · requested by you", "", "RD"), row("Season 2", "8 episodes · 2026", "", ""), row("Season 3", "8 episodes · 2026", "", "")]
        );
        assert!(!got[0].requestable && got[1].requestable && got[2].requestable);
    }

    #[test]
    fn a_deleted_season_that_is_asked_for_again_has_the_new_request() {
        let infos = [season(1, M::Available, false), season(2, M::Deleted, true)];
        let requests = [request(1, ME, R::Completed, &[1, 2]), request(2, 3, R::Approved, &[2])];
        assert_eq!(
            told(&rows(&infos, &requests, &user(true))),
            [row("Season 1", "8 episodes · requested by you", "In library", "D"), row("Season 2", "8 episodes · requested by Sam", "Requested", "D")]
        );
    }

    #[test]
    fn a_request_whose_seasons_were_all_deleted_is_over() {
        let mut infos = [season(1, M::Available, false)];
        infos[0].status_4k = M::Deleted;
        let mut r = request(1, ME, R::Completed, &[1]);
        (r.is_4k, r.media_status_4k) = (true, M::PartiallyAvailable);
        assert_eq!(rows(&infos, &[r.clone()], &user(true)).len(), 1, "only the season itself");
        infos[0].status_4k = M::Available;
        assert_eq!(rows(&infos, &[r], &user(true)).len(), 2);
    }

    #[test]
    fn the_newest_request_has_a_season_unless_one_waits() {
        let infos = [season(1, M::Processing, true)];
        let of = |a, b| rows(&infos, &[request(1, ME, a, &[1]), request(2, 3, b, &[1])], &user(true))[0].request.as_ref().map(|r| r.id);
        assert_eq!(of(R::Completed, R::Approved), Some(2));
        assert_eq!(of(R::PendingApproval, R::Approved), Some(1));
    }

    #[test]
    fn requests_for_4k_and_specials_have_their_own_rows() {
        let infos = [season(1, M::Unknown, false)];
        let mut uhd = request(1, 3, R::PendingApproval, &[1]);
        uhd.is_4k = true;
        let got = rows(&infos, &[uhd, request(2, 3, R::PendingApproval, &[0])], &user(true));
        assert_eq!(
            told(&got),
            [
                row("Season 1", "8 episodes · 2026", "", ""),
                row("Specials", "requested by Sam", "", "AD"),
                row("Season 1 in 4K", "requested by Sam", "", "AD"),
            ]
        );
        assert!(got[0].requestable);
        // With a season of the show, they are named beside it.
        let infos = [season(1, M::Processing, true)];
        assert_eq!(rows(&infos, &[request(2, 3, R::Approved, &[0, 1])], &user(true))[0].name, "Season 1 and specials");
    }

    #[test]
    fn a_movie_lists_its_requests() {
        let mut there = request(1, ME, R::Completed, &[]);
        there.media_status = M::Available;
        let mut uhd = request(2, 3, R::PendingApproval, &[]);
        uhd.is_4k = true;
        assert_eq!(
            told(&movie_rows(&[there, uhd], Some(&user(true)))),
            [row("Requested by Sam in 4K", "", "", "AD"), row("Requested by you", "", "In library", "D")]
        );
        assert!(movie_rows(&[request(3, 3, R::Declined, &[])], Some(&user(true))).is_empty());
    }
}
