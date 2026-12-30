//! Deleting a movie, show, season or episode from the server, files and all.
//!
//! [`plan`] reads what there is to delete and words the question, and
//! [`carry_out`] does it once the time for Undo is over. Whether it is allowed
//! is Jellyfin's to say (`Item::can_delete`), also where Seerr does it: its key
//! may belong to somebody who can do more than who is signed in here.
//!
//! A whole title that Radarr or Sonarr has goes through Seerr, which removes it
//! there as well. Only deleted in Jellyfin, it would be downloaded again. Seerr
//! can't do that for a season or an episode.

use std::collections::HashMap;

use jellyfin::{Client, Item, ItemKind, ItemsQuery};
use seerr::Managed;

use crate::cards::episode_code;
use crate::downloads::{format_bytes, plural};
use crate::errors::friendly;
use crate::lists::about::thousands;

/// How long Undo is offered. Nothing is sent before that is over.
pub const UNDO_SECONDS: u32 = 10;

/// What can be deleted from the page or menu it was opened on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// "Delete Caminandes from the server?" of the first.
    pub choices: Vec<Choice>,
}

/// One thing to delete, and the words that ask about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// "Whole show", "Season 2".
    pub label: String,
    /// "Delete Caminandes from the server?"
    pub question: String,
    /// "3 episodes, 412 MB. The files are deleted for everyone who ..."
    pub text: String,
    /// "Delete 3 episodes"
    pub button: String,
    /// The name to type before it can be deleted, or "".
    pub to_type: String,
    pub job: Job,
}

/// What [`carry_out`] is to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub item_id: String,
    /// "Caminandes", "Season 2 of Caminandes".
    pub name: String,
    /// The show it is a part of, for a season or an episode.
    pub series_id: Option<String>,
    /// The question said that Radarr or Sonarr lets go of it too.
    through_seerr: bool,
    tmdb_id: Option<u64>,
    kind: ItemKind,
}

/// How it ended when nothing went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Done {
    Gone,
    /// Radarr or Sonarr removed it, and Jellyfin finds out with its next scan.
    StillListed,
}

/// Seerr, if it is connected with an account that may delete there.
pub type Seerr<'a> = Option<&'a seerr::Client>;

/// What Seerr says about a title.
enum Known {
    /// These versions are the item, in Radarr or Sonarr.
    Managed(Vec<Managed>),
    /// Neither has it.
    Unmanaged,
    /// Seerr isn't connected, didn't answer or names another item.
    Unsure,
}

/// The words for deleting `item_id`: of a show the whole show and each season.
/// `Err` says why not, as a full sentence.
pub async fn plan(client: &Client, seerr: Seerr<'_>, item_id: &str) -> Result<Plan, String> {
    let item = client.item(item_id).await.map_err(|e| format!("Couldn't read what is on the server: {}.", friendly(&e)))?;
    allowed(&item)?;
    let choices = match item.kind {
        ItemKind::Series => {
            let query = ItemsQuery::new()
                .parent(&item.id)
                .types([ItemKind::Season, ItemKind::Episode])
                .recursive(true)
                .fields(["CanDelete", "MediaSources"]);
            let (page, known) = tokio::join!(client.items(&query), known(seerr, &item));
            let parts = page.map_err(|e| format!("Couldn't read which episodes are on the server: {}.", friendly(&e)))?.items;
            show_choices(&item, &parts, &known)
        }
        ItemKind::Movie => vec![movie_choice(&item, &known(seerr, &item).await)],
        ItemKind::Episode => vec![episode_choice(&item)],
        _ => return Err(format!("Kuragari can't delete {} from the server.", item.name)),
    };
    Ok(Plan { choices })
}

fn allowed(item: &Item) -> Result<(), String> {
    if item.can_delete { Ok(()) } else { Err(format!("Your Jellyfin account isn't allowed to delete {}.", item.name)) }
}

/// Whether the name was typed well enough: capitals, spaces and punctuation
/// don't matter, as some of them are on no keyboard.
pub fn is_typed(name: &str, typed: &str) -> bool {
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    match plain(name) {
        n if n.is_empty() => name.trim() == typed.trim(),
        n => n == plain(typed),
    }
}

// ----- The words -----------------------------------------------------------

fn movie_choice(item: &Item, known: &Known) -> Choice {
    let size = size_of([item]);
    let versions = item.media_sources.len();
    let what = if versions > 1 { counted(&format!("{versions} versions"), size) } else { size.map(format_bytes) };
    Choice {
        label: "Movie".into(),
        question: question(&item.name),
        text: text(what, &whole(known, "movie", "Radarr")),
        button: "Delete movie".into(),
        to_type: String::new(),
        job: job(item, item.name.clone(), None, known),
    }
}

fn episode_choice(item: &Item) -> Choice {
    let show = item.series_name.as_deref().unwrap_or_default();
    let name = match (show, episode_code(item)) {
        ("", _) => item.name.clone(),
        (show, code) if code.is_empty() => format!("{show}: {}", item.name),
        (show, code) => format!("{show} {code}"),
    };
    Choice {
        label: "Episode".into(),
        question: question(&name),
        text: text(size_of([item]).map(format_bytes), &again("the series", "Sonarr")),
        button: "Delete episode".into(),
        to_type: String::new(),
        job: job(item, name, item.series_id.clone(), &Known::Unsure),
    }
}

/// The whole show, then its seasons. `parts`: its seasons and episodes, also
/// those that only metadata knows.
fn show_choices(show: &Item, parts: &[Item], known: &Known) -> Vec<Choice> {
    let real = |i: &&Item| i.location_type.as_deref() != Some("Virtual");
    let episodes: Vec<&Item> = parts.iter().filter(|i| i.kind == ItemKind::Episode).filter(real).collect();
    let mut by_season: HashMap<&str, Vec<&Item>> = HashMap::new();
    for e in &episodes {
        by_season.entry(e.season_id.as_deref().unwrap_or_default()).or_default().push(e);
    }
    let mut choices = vec![Choice {
        label: "Whole series".into(),
        question: question(&show.name),
        text: text(episodes_there(&episodes), &whole(known, "series", "Sonarr")),
        button: if episodes.is_empty() { "Delete series".into() } else { delete_episodes(episodes.len()) },
        to_type: show.name.trim().to_owned(),
        job: job(show, show.name.clone(), None, known),
    }];
    let mut seasons: Vec<&Item> = parts.iter().filter(|i| i.kind == ItemKind::Season && i.can_delete).filter(real).collect();
    // Specials last, as on the page.
    seasons.sort_by_key(|s| (s.index_number == Some(0), s.index_number));
    choices.extend(seasons.into_iter().filter_map(|s| {
        let there = by_season.get(s.id.as_str())?;
        let name = format!("{} of {}", s.name, show.name);
        Some(Choice {
            label: s.name.clone(),
            question: question(&name),
            text: text(episodes_there(there), &again("the series", "Sonarr")),
            button: delete_episodes(there.len()),
            to_type: String::new(),
            job: job(s, name, Some(show.id.clone()), &Known::Unsure),
        })
    }));
    choices
}

fn job(item: &Item, name: String, series_id: Option<String>, known: &Known) -> Job {
    Job {
        item_id: item.id.clone(),
        name,
        series_id,
        through_seerr: matches!(known, Known::Managed(_)),
        tmdb_id: tmdb(item),
        kind: item.kind.clone(),
    }
}

fn question(name: &str) -> String {
    format!("Delete {name} from the server?")
}

fn delete_episodes(n: usize) -> String {
    format!("Delete {} episode{}", thousands(n), plural(n))
}

/// "3 episodes, 412 MB"
fn episodes_there(episodes: &[&Item]) -> Option<String> {
    let n = episodes.len();
    counted(&format!("{} episode{}", thousands(n), plural(n)), size_of(episodes.iter().copied()))
}

fn counted(what: &str, size: Option<u64>) -> Option<String> {
    Some(size.map_or_else(|| what.to_owned(), |s| format!("{what}, {}", format_bytes(s))))
}

/// All their files together. Unknown when one of them is: less than what is
/// deleted would mislead.
fn size_of<'a>(items: impl IntoIterator<Item = &'a Item>) -> Option<u64> {
    let sources = |i: &'a Item| (!i.media_sources.is_empty()).then(|| i.media_sources.iter().map(|s| s.size).sum::<Option<u64>>());
    items.into_iter().map(|i| sources(i).flatten()).sum::<Option<u64>>().filter(|n| *n > 0)
}

fn text(what: Option<String>, then: &str) -> String {
    let what = what.map(|w| format!("{w}. ")).unwrap_or_default();
    let then = if then.is_empty() { String::new() } else { format!(" {then}") };
    format!("{what}The files are deleted for everyone who uses this server.{then}")
}

/// What becomes of a whole title in Radarr or Sonarr.
fn whole(known: &Known, kind: &str, service: &str) -> String {
    match known {
        Known::Managed(_) => format!("The {kind} also leaves {service}, so it isn't downloaded again."),
        Known::Unmanaged => String::new(),
        Known::Unsure => again(&format!("the {kind}"), service),
    }
}

fn again(what: &str, service: &str) -> String {
    format!("If {service} looks after {what}, it may download it again.")
}

// ----- What Seerr knows ----------------------------------------------------

fn tmdb(item: &Item) -> Option<u64> {
    item.provider_id("Tmdb").and_then(|t| t.trim().parse().ok())
}

async fn known(seerr: Seerr<'_>, item: &Item) -> Known {
    match (seerr, tmdb(item)) {
        (Some(seerr), Some(tmdb_id)) => match versions(seerr, &item.kind, tmdb_id).await {
            Ok(all) => sort_out(all, &item.id),
            Err(e) => {
                log::info!("seerr: a title to delete: {e}");
                Known::Unsure
            }
        },
        _ => Known::Unsure,
    }
}

async fn versions(seerr: &seerr::Client, kind: &ItemKind, tmdb_id: u64) -> seerr::Result<Vec<Managed>> {
    match kind {
        ItemKind::Movie => Ok(seerr.movie_details(tmdb_id).await?.managed),
        _ => Ok(seerr.tv_details(tmdb_id).await?.managed),
    }
}

/// Only what is this very item. A version in 4K can be another one, and Seerr
/// may look after another Jellyfin.
fn sort_out(all: Vec<Managed>, item_id: &str) -> Known {
    if all.is_empty() {
        return Known::Unmanaged;
    }
    let plain = |id: &str| id.replace('-', "").to_ascii_lowercase();
    let these: Vec<Managed> =
        all.into_iter().filter(|m| m.jellyfin_id.as_deref().is_some_and(|id| plain(id) == plain(item_id))).collect();
    if these.is_empty() { Known::Unsure } else { Known::Managed(these) }
}

// ----- Doing it ------------------------------------------------------------

/// Deletes it. `Err` is what to say. Whether it is allowed is asked again: it
/// may have changed since the question.
pub async fn carry_out(client: &Client, seerr: Seerr<'_>, job: &Job) -> Result<Done, String> {
    let ended = delete(client, seerr, job).await;
    // Lists would still say that it is in the library. Also after an error:
    // some of it may be gone.
    crate::library_mark::moved();
    ended
}

async fn delete(client: &Client, seerr: Seerr<'_>, job: &Job) -> Result<Done, String> {
    let name = &job.name;
    let failed = |why: String| format!("Couldn't delete {name} from the server: {why}");
    let item = match client.item(&job.item_id).await {
        Ok(item) => item,
        // Somebody else was faster.
        Err(jellyfin::Error::NotFound(_)) => return Ok(Done::Gone),
        Err(e) => return Err(failed(friendly(&e))),
    };
    if !item.can_delete {
        return Err(failed("your Jellyfin account isn't allowed to".into()));
    }
    let mut left_service = false;
    if job.through_seerr {
        let service = if job.kind == ItemKind::Movie { "Radarr" } else { "Sonarr" };
        let (Some(seerr), Some(tmdb_id)) = (seerr, job.tmdb_id) else {
            return Err(failed("Seerr is no longer connected".into()));
        };
        let all = versions(seerr, &job.kind, tmdb_id).await.map_err(|e| failed(crate::requests::problem(&e)))?;
        // Unmanaged: it left Radarr or Sonarr meanwhile, and Jellyfin does the rest.
        let these = match sort_out(all, &job.item_id) {
            Known::Managed(these) => these,
            Known::Unmanaged => Vec::new(),
            Known::Unsure => return Err(failed(format!("Seerr no longer says that it is the one in {service}"))),
        };
        for version in &these {
            if let Err(e) = seerr.delete_files(version).await {
                // It may be at it still.
                if matches!(e, seerr::Error::Network(_)) || e.status().is_some_and(gave_up) {
                    return Err(unsure("Seerr", name));
                }
                let why = crate::request_list::refusal(&e);
                return Err(if left_service {
                    format!("Only one version of {name} was deleted from the server: {why}")
                } else {
                    failed(why)
                });
            }
            left_service = true;
        }
    }
    // Also after Seerr: it can say that it is done when Radarr or Sonarr didn't
    // know the title, and otherwise Jellyfin lists it until its next scan.
    match client.delete_item(&job.item_id).await {
        Ok(()) | Err(jellyfin::Error::NotFound(_)) => Ok(Done::Gone),
        Err(e) if left_service => {
            log::info!("deleting what Radarr or Sonarr left: {e}");
            match client.item(&job.item_id).await {
                Err(jellyfin::Error::NotFound(_)) => Ok(Done::Gone),
                _ => Ok(Done::StillListed),
            }
        }
        Err(jellyfin::Error::Http(_)) => Err(unsure("The server", name)),
        Err(jellyfin::Error::Status { status, .. }) if gave_up(status) => Err(unsure("The server", name)),
        Err(jellyfin::Error::Forbidden(_)) => Err(failed("your Jellyfin account isn't allowed to".into())),
        Err(e) => Err(failed(friendly(&e))),
    }
}

/// What a proxy says when what is behind it takes too long.
fn gave_up(status: u16) -> bool {
    matches!(status, 504 | 524)
}

fn unsure(who: &str, name: &str) -> String {
    format!("{who} didn't say whether {name} is deleted. Look again in a few minutes")
}

/// It was signed out before the time for Undo was over.
pub fn kept_text(job: &Job) -> String {
    format!("{} wasn't deleted from the server, because you signed out", job.name)
}

/// Beside Undo: "Deleting Caminandes from the server".
pub fn offer_text(job: &Job) -> String {
    format!("Deleting {} from the server", job.name)
}

pub fn done_text(job: &Job, done: Done) -> String {
    let service = if job.kind == ItemKind::Movie { "Radarr" } else { "Sonarr" };
    match done {
        Done::Gone => format!("Deleted {} from the server", job.name),
        Done::StillListed => format!("{service} deleted {}. Jellyfin lists it until its next scan", job.name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellyfin::MediaSource;

    fn item(id: &str, kind: ItemKind, name: &str) -> Item {
        Item { id: id.into(), kind, name: name.into(), can_delete: true, ..Default::default() }
    }

    fn file(mb: u64) -> MediaSource {
        MediaSource { size: Some(mb * 1024 * 1024), ..Default::default() }
    }

    fn episode(season: &str, mb: u64) -> Item {
        Item { season_id: Some(season.into()), media_sources: vec![file(mb)], ..item("e", ItemKind::Episode, "One") }
    }

    fn season(id: &str, number: i32) -> Item {
        Item { index_number: Some(number), ..item(id, ItemKind::Season, &format!("Season {number}")) }
    }

    fn managed(jellyfin_id: &str) -> Managed {
        Managed { media_id: 1, is_4k: false, jellyfin_id: Some(jellyfin_id.into()) }
    }

    #[test]
    fn a_show_is_deleted_whole_or_by_season() {
        let missing = Item { location_type: Some("Virtual".into()), ..episode("s1", 900) };
        let parts = [season("s0", 0), season("s1", 1), season("s3", 3), episode("s1", 100), episode("s1", 200), episode("s0", 112), missing];
        let show = item("show", ItemKind::Series, "Caminandes");
        let all = show_choices(&show, &parts, &Known::Managed(vec![managed("show")]));
        // Season 3 has no files.
        assert_eq!(all.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Whole series", "Season 1", "Season 0"]);
        assert_eq!(all[0].question, "Delete Caminandes from the server?");
        assert_eq!(
            all[0].text,
            "3 episodes, 412 MB. The files are deleted for everyone who uses this server. \
             The series also leaves Sonarr, so it isn't downloaded again."
        );
        assert_eq!((all[0].button.as_str(), all[0].to_type.as_str()), ("Delete 3 episodes", "Caminandes"));
        assert_eq!(all[1].question, "Delete Season 1 of Caminandes from the server?");
        assert_eq!(
            all[1].text,
            "2 episodes, 300 MB. The files are deleted for everyone who uses this server. \
             If Sonarr looks after the series, it may download it again."
        );
        assert_eq!((all[1].to_type.as_str(), all[1].job.series_id.as_deref()), ("", Some("show")));
        assert!(!all[1].job.through_seerr);
    }

    #[test]
    fn a_season_that_may_not_be_deleted_is_left_out() {
        let kept = Item { can_delete: false, ..season("s1", 1) };
        let all = show_choices(&item("show", ItemKind::Series, "A"), &[kept, episode("s1", 1)], &Known::Unmanaged);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].text, "1 episode, 1 MB. The files are deleted for everyone who uses this server.");
    }

    #[test]
    fn a_size_is_only_said_when_it_is_all_of_it() {
        let two = Item { media_sources: vec![file(1024), file(2048)], ..item("m", ItemKind::Movie, "Big") };
        assert!(movie_choice(&two, &Known::Unmanaged).text.starts_with("2 versions, 3.0 GB. The files"));
        let unknown = Item { media_sources: vec![file(1024), MediaSource::default()], ..two };
        assert!(movie_choice(&unknown, &Known::Unmanaged).text.starts_with("2 versions. The files"));
        assert!(movie_choice(&item("m", ItemKind::Movie, "Big"), &Known::Unmanaged).text.starts_with("The files"));
    }

    #[test]
    fn an_episode_is_named_by_its_number() {
        let e = Item {
            series_name: Some("Caminandes".into()),
            index_number: Some(3),
            parent_index_number: Some(1),
            ..episode("s1", 1)
        };
        // Not by its title, which would spoil it.
        assert_eq!(episode_choice(&e).question, "Delete Caminandes S1 · E3 from the server?");
    }

    #[test]
    fn only_the_version_that_is_this_item_goes() {
        let four_k = Managed { is_4k: true, ..managed("other") };
        let Known::Managed(these) = sort_out(vec![managed("AB-cd"), four_k.clone()], "abCD") else { panic!() };
        assert_eq!(these, [managed("AB-cd")]);
        assert!(matches!(sort_out(vec![four_k], "abcd"), Known::Unsure));
        assert!(matches!(sort_out(vec![Managed { jellyfin_id: None, ..managed("") }], "abcd"), Known::Unsure));
        assert!(matches!(sort_out(Vec::new(), "abcd"), Known::Unmanaged));
    }

    #[test]
    fn a_name_is_typed_without_its_punctuation() {
        assert!(is_typed("Frieren: Beyond Journey’s End", "frieren beyond journey's end"));
        assert!(!is_typed("Frieren: Beyond Journey’s End", "frieren"));
        assert!(!is_typed("Frieren", ""));
        assert!(is_typed("葬送のフリーレン", "葬送のフリーレン"));
        assert!(!is_typed("!!!", ""));
        assert!(is_typed("!!!", "!!!"));
    }
}
