//! Searching by title: how a title on this device is matched to what was
//! typed, and My list's search over AniList and Simkl at once.
//!
//! My list's search has two parts. The user's own lists are searched here, as
//! they were last loaded ([`best`]), so they answer with every letter. Then
//! the services are asked together ([`both`]) and their answers are one list
//! ([`joined`]): movies and shows from Simkl, anime from AniList where the user
//! has it there ([`simkl_anime`]).

use std::pin::Pin;
use std::time::Duration;

use unicode_normalization::UnicodeNormalization;

use crate::my_list::AnimeOn;
use crate::tracking::Service;

/// A title or query as it is compared: lowercase, without accents and
/// apostrophes, other punctuation as spaces. "Pokémon: Mewtwo's Return" is
/// "pokemon mewtwos return".
pub fn fold(s: &str) -> String {
    s.nfkd()
        .filter(|c| !matches!(c, '\u{300}'..='\u{36f}' | '\'' | '’'))
        // Back together what isn't an accent (か + ゛ is another letter).
        .nfkc()
        .flat_map(char::to_lowercase)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// How well a title matches a query. Better ones are less.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Match {
    Whole,
    /// It starts with the query.
    Start,
    /// A word of it does.
    Word,
    /// It only holds every word of the query.
    Inside,
}

/// How well `title` matches `query`, which is [`fold`]ed. `None`: not at all.
pub fn rank(title: &str, query: &str) -> Option<Match> {
    let title = fold(title);
    if query.is_empty() || !query.split(' ').all(|word| title.contains(word)) {
        return None;
    }
    Some(if title == query {
        Match::Whole
    } else if title.starts_with(query) {
        Match::Start
    } else if title.contains(&format!(" {query}")) {
        Match::Word
    } else {
        Match::Inside
    })
}

/// The best match among the names of one title.
pub fn best<'a>(names: impl IntoIterator<Item = &'a str>, query: &str) -> Option<Match> {
    names.into_iter().filter_map(|n| rank(n, query)).min()
}

/// What a service said to the search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// It isn't connected, or not in use for what is searched.
    NotAsked,
    NotYet,
    Found,
    Nothing,
    Failed,
}

/// Whether the anime among Simkl's results show. AniList has the anime when it
/// is asked, and most of Simkl's don't say which of AniList's they are: with
/// both, one anime would show twice. Simkl's stand in when AniList has none.
pub fn simkl_anime(on: AnimeOn, anilist: Said) -> bool {
    match anilist {
        Said::NotAsked => true,
        Said::Nothing | Said::Failed => on.on_simkl(),
        Said::NotYet | Said::Found => false,
    }
}

/// The titles of both services in one list. Each comes with its [`best`]
/// match, `None` when the service found it by a name it doesn't tell. Among
/// equals the services take turns, each in its own order.
pub fn joined<T>(answers: impl IntoIterator<Item = Vec<(Option<Match>, T)>>) -> Vec<T> {
    let mut all: Vec<((bool, Option<Match>, usize), T)> = Vec::new();
    for titles in answers {
        all.extend(titles.into_iter().enumerate().map(|(i, (rank, t))| ((rank.is_none(), rank, i), t)));
    }
    // Stable: at the same place AniList's, given first, goes first.
    all.sort_by_key(|(at, _)| *at);
    all.into_iter().map(|(_, t)| t).collect()
}

/// A service's answer while it is on its way.
pub type Answering<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// An answer, or the wait for it.
pub enum Answer<T> {
    Here(T),
    Late(Answering<T>),
}

/// How much longer than the other service one may take. Titles that show
/// together don't push each other around, but a slow service shouldn't hold
/// back the other's.
const GRACE: Duration = Duration::from_millis(1500);

/// Both answers, unless one takes much longer than the other.
pub async fn both<T>(mut a: Answering<T>, mut b: Answering<T>) -> (Answer<T>, Answer<T>) {
    tokio::select! {
        first = &mut a => match tokio::time::timeout(GRACE, &mut b).await {
            Ok(second) => (Answer::Here(first), Answer::Here(second)),
            Err(_) => (Answer::Here(first), Answer::Late(b)),
        },
        first = &mut b => match tokio::time::timeout(GRACE, &mut a).await {
            Ok(second) => (Answer::Here(second), Answer::Here(first)),
            Err(_) => (Answer::Late(a), Answer::Here(first)),
        },
    }
}

/// The line over the results when only one service answered.
pub fn missing_note(service: Service, error: &str) -> String {
    format!("Titles from {} are missing. {error}", service.name())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_compare_without_case_accents_and_punctuation() {
        assert_eq!(fold("  Pokémon: Mewtwo's Return "), "pokemon mewtwos return");
        assert_eq!(fold("WALL·E"), "wall e");
        assert_eq!(fold("ＦＵＬＬ width"), "full width");
        // Another letter, not an accent.
        assert_eq!(fold("が"), "が");
        assert_ne!(fold("が"), fold("か"));
        assert_eq!(fold("?!"), "");
    }

    #[test]
    fn a_title_matches_by_its_best_name() {
        assert_eq!(best(["Sousou no Frieren", "Frieren: Beyond Journey's End"], "frieren"), Some(Match::Start));
        assert_eq!(best(["Sousou no Frieren"], "frieren"), Some(Match::Word));
        assert_eq!(best(["Frieren"], "frieren"), Some(Match::Whole));
        assert_eq!(best(["Beyond Journey's End"], "end beyond"), Some(Match::Inside));
        assert_eq!(best(["Frieren"], "frieren two"), None);
        assert_eq!(best(["Frieren"], ""), None, "nothing typed finds nothing");
    }

    #[test]
    fn the_best_matches_of_both_come_first() {
        let anilist = vec![(Some(Match::Start), "a1"), (Some(Match::Word), "a2"), (None, "a3")];
        let simkl = vec![(Some(Match::Whole), "s1"), (Some(Match::Start), "s2"), (Some(Match::Word), "s3")];
        assert_eq!(joined([anilist, simkl]), ["s1", "a1", "s2", "a2", "s3", "a3"]);
    }

    #[test]
    fn an_anime_never_shows_from_both() {
        for on in [AnimeOn::TOGETHER, AnimeOn::SEPARATELY, AnimeOn::NOT_SIMKL, AnimeOn::NOT_ANILIST] {
            assert!(!simkl_anime(on, Said::Found));
            assert!(!simkl_anime(on, Said::NotYet));
            assert!(simkl_anime(on, Said::NotAsked));
            assert_eq!(simkl_anime(on, Said::Failed), on != AnimeOn::NOT_SIMKL);
        }
    }

    fn after(ms: u64, says: &'static str) -> Answering<&'static str> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            says
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_service_does_not_hold_back_the_other() {
        assert!(matches!(both(after(900, "a"), after(100, "b")).await, (Answer::Here("a"), Answer::Here("b"))));
        let (Answer::Late(a), Answer::Here("b")) = both(after(5000, "a"), after(100, "b")).await else { panic!("AniList's should be late") };
        assert_eq!(a.await, "a", "the answer still comes");
    }
}
