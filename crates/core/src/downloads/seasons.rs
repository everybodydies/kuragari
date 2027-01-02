//! A series' download menu: its seasons, and what a press downloads.

use super::*;

/// How much of a season is downloaded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SeasonStatus {
    /// "5 more episodes", "Downloaded".
    pub note: String,
    /// The same beside a mark for `state`: "5 more", "2 of 8", and nothing once all is there.
    pub short: String,
    /// Episodes not in downloads yet.
    pub left: usize,
    /// Running or about to.
    pub active: usize,
    /// Any of it is in downloads.
    pub started: bool,
    /// "downloading", "no-space", "failed", "done", "paused", or "" while there
    /// is more to download.
    pub state: &'static str,
}

/// A season of the open series: its episodes that have a file.
pub struct SeasonEpisodes {
    id: String,
    name: String,
    special: bool,
    episodes: Vec<Item>,
}

/// A show's episodes by season in the server's order, Specials last.
/// Missing episodes (no file) are left out, as is a season without any.
pub fn by_season(episodes: &[Item]) -> Vec<SeasonEpisodes> {
    let mut out: Vec<SeasonEpisodes> = Vec::new();
    for e in episodes.iter().filter(|e| crate::play::has_file(e)) {
        let number = e.parent_index_number;
        let id = e.season_id.clone().unwrap_or_else(|| format!("{number:?}"));
        if let Some(s) = out.iter_mut().find(|s| s.id == id) {
            s.episodes.push(e.clone());
            continue;
        }
        let name = e.season_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| {
            match number {
                Some(0) => "Specials".to_string(),
                Some(n) => format!("Season {n}"),
                None => "Other episodes".to_string(),
            }
        });
        out.push(SeasonEpisodes { id, name, special: number == Some(0), episodes: vec![e.clone()] });
    }
    out.sort_by_key(|s| s.special);
    out
}

/// One row of the menu.
pub struct SeasonRow<'a> {
    pub name: String,
    /// The "All seasons" row.
    pub all: bool,
    pub episodes: Vec<&'a Item>,
    /// Its episodes not in downloads yet.
    pub left: Vec<&'a Item>,
    pub status: SeasonStatus,
}

fn season_row<'a>(name: &str, episodes: &[&'a Item], states: &HashMap<String, State>, no_room: &HashSet<String>) -> SeasonRow<'a> {
    let total = episodes.len();
    let count = |f: fn(State) -> bool| episodes.iter().filter(|e| states.get(&e.id).is_some_and(|s| f(*s))).count();
    let left: Vec<&Item> = episodes.iter().copied().filter(|e| !states.contains_key(&e.id)).collect();
    let n = left.len();
    let waiting = episodes.iter().filter(|e| no_room.contains(&e.id) && states.get(&e.id) == Some(&State::Queued)).count();
    let active = count(|s| matches!(s, State::Queued | State::Downloading)) - waiting;
    let done = count(|s| s == State::Done);
    let failed = count(|s| s == State::Failed);
    let (state, note, short) = if n == total {
        ("", format!("{total} episode{}", plural(total)), total.to_string())
    } else if n > 0 {
        ("", format!("{n} more episode{}", plural(n)), format!("{n} more"))
    } else if active > 0 {
        ("downloading", format!("Downloading, {done} of {total} done"), format!("{done} of {total}"))
    } else if waiting > 0 {
        ("no-space", format!("Waiting for space, {done} of {total} done"), "Waiting for space".to_string())
    } else if failed > 0 {
        ("failed", format!("{failed} failed"), format!("{failed} failed"))
    } else if done == total {
        ("done", "Downloaded".to_string(), String::new())
    } else {
        ("paused", "Paused".to_string(), "Paused".to_string())
    };
    SeasonRow {
        name: name.to_string(),
        all: false,
        episodes: episodes.to_vec(),
        left,
        status: SeasonStatus {
            note,
            short,
            left: n,
            active,
            started: n < total,
            state,
        },
    }
}

/// The episode that Play names, as a row over the others, by its id: "Next
/// episode" with "S2 · E5" beside it. None for a show of one episode, whose
/// season says the same.
pub fn next_row<'a>(seasons: &'a [SeasonEpisodes], next: &str, states: &HashMap<String, State>, no_room: &HashSet<String>) -> Option<SeasonRow<'a>> {
    let all: Vec<&Item> = seasons.iter().flat_map(|s| &s.episodes).collect();
    let next = all.iter().copied().find(|e| e.id == next).filter(|_| all.len() > 1)?;
    let mut row = season_row("Next episode", &[next], states, no_room);
    let code = crate::cards::episode_code(next);
    let state = match row.status.state {
        "downloading" => "downloading",
        "no-space" => "waiting for space",
        "failed" => "download failed",
        "paused" => "download paused",
        "done" => "downloaded",
        _ => "",
    };
    row.status.note = [code.as_str(), state].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
    row.status.short = code;
    Some(row)
}

/// The menu's rows: "All seasons" (Specials aside) when there are two or
/// more, then each season.
pub fn season_rows<'a>(seasons: &'a [SeasonEpisodes], states: &HashMap<String, State>, no_room: &HashSet<String>) -> Vec<SeasonRow<'a>> {
    let regular: Vec<&SeasonEpisodes> = seasons.iter().filter(|s| !s.special).collect();
    let mut rows = Vec::new();
    if regular.len() > 1 {
        let all: Vec<_> = regular.iter().flat_map(|s| &s.episodes).collect();
        rows.push(SeasonRow { all: true, ..season_row("All seasons", &all, states, no_room) });
    }
    rows.extend(seasons.iter().map(|s| season_row(&s.name, &s.episodes.iter().collect::<Vec<_>>(), states, no_room)));
    rows
}
