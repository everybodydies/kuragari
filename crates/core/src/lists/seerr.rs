//! Finds on Seerr what the library lacks.

use super::{Of, Sources, Target, Wanted, names, plain_name};
use crate::title_search::fold;

/// What Seerr has for a title.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub media_type: &'static str,
    pub id: i32,
    /// Its name there, which can differ from AniList's.
    pub name: String,
    /// Its year there, if Seerr said it.
    pub year: Option<i32>,
    /// Which season of it was looked for.
    pub of: Of,
}

impl Found {
    pub fn target(&self) -> Target {
        Target::Tmdb { media_type: self.media_type, id: self.id, of: self.of }
    }
}

/// How long Seerr gets to answer before it goes on without: the name for a
/// known TMDB id, or the page to open.
const NAME_WAIT: std::time::Duration = std::time::Duration::from_secs(4);
/// How many names of a title Seerr is asked for.
const NAMES: usize = 3;
/// How many seasons back a show is looked for.
const PREQUELS: usize = 4;

/// Looks a title up on Seerr: by its TMDB id if that is known, else by name,
/// and for a later season or cour by the show's. `None` if Seerr doesn't have
/// it. With a known id only that stops the request: if the name can't be had
/// in time, the title's does.
pub async fn find_on_seerr(from: &Sources, wanted: &Wanted) -> Result<Option<Found>, seerr::Error> {
    let c = &from.seerr;
    let title = &wanted.title;
    let Target::Tmdb { media_type, id, of } = wanted.target else { return search(from, wanted).await };
    let Ok(tmdb_id) = u64::try_from(id) else { return Ok(None) };
    let details = async {
        match media_type {
            "movie" => c.movie_details(tmdb_id).await.map(|d| (d.title, d.year)),
            _ => c.tv_details(tmdb_id).await.map(|d| (d.name, d.year)),
        }
    };
    let (name, year) = match tokio::time::timeout(NAME_WAIT, details).await {
        Ok(Ok(found)) => found,
        Ok(Err(e)) if e.is_unknown_title() => return Ok(None),
        Ok(Err(e)) => {
            log::warn!("seerr: the name of {title}: {e}");
            (title.to_string(), None)
        }
        Err(_) => (title.to_string(), None),
    };
    Ok(Some(Found { media_type, id, name, year, of }))
}

/// Where Seerr shows a title on the web: its page there, or the search for
/// its name if Seerr doesn't have it. If Seerr doesn't say in time, that goes
/// by whether its TMDB id is known.
pub async fn page_on_seerr(from: &Sources, wanted: &Wanted) -> String {
    let (c, title) = (&from.seerr, &wanted.title);
    match tokio::time::timeout(NAME_WAIT, find_on_seerr(from, wanted)).await {
        Ok(Ok(Some(found))) => return c.title_page(found.media_type, found.id),
        Ok(Ok(None)) => return c.search_page(title),
        Ok(Err(e)) => log::warn!("seerr: the page of {title}: {e}"),
        Err(_) => log::warn!("seerr: the page of {title}: no answer in time"),
    }
    match &wanted.target {
        Target::Tmdb { media_type, id, .. } => c.title_page(media_type, *id),
        Target::Search => c.search_page(title),
    }
}

/// Finds a title by name. A later season or cour isn't on Seerr by its own
/// name, but its show is.
async fn search(from: &Sources, wanted: &Wanted) -> Result<Option<Found>, seerr::Error> {
    let first = if wanted.is_anime() { Of::Season(1) } else { Of::Show };
    let own = from.seerr.search(&wanted.title, 1).await?.results;
    let same = own.iter().find(|r| is_kind(r, wanted.movie) && wanted.is_called(&r.title, r.year));
    if let Some(found) = same.and_then(|r| found(r, first)) {
        return Ok(Some(found));
    }
    let later = if wanted.is_anime() { wanted.later() } else { None };
    if later.is_some() {
        let names: Vec<&str> = wanted.names().collect();
        if let Some(found) = by_show_name(&from.seerr, &names, wanted.year).await? {
            return Ok(Some(found));
        }
    }
    // Under another name, but of the same year.
    let of = if wanted.is_anime() { Of::Unclear } else { first };
    if let Some(found) = pick_result(&own, wanted.year, wanted.movie).and_then(|r| found(r, of)) {
        return Ok(Some(found));
    }
    if wanted.is_anime() { by_prequel(from, wanted).await } else { Ok(None) }
}

/// The show that one of `names` is a later season or cour of.
async fn by_show_name(c: &seerr::Client, names: &[&str], year: Option<i32>) -> Result<Option<Found>, seerr::Error> {
    let mut shows: Vec<String> = Vec::new();
    for show in names.iter().filter_map(|n| plain_name(n)) {
        if !shows.iter().any(|s| fold(s) == fold(&show)) {
            shows.push(show);
        }
    }
    for show in shows.iter().take(NAMES) {
        let results = c.search(show, 1).await?.results;
        if let Some(found) = show_called(&results, show, year).and_then(|r| found(r, Of::Unclear)) {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// The show that is called `name`. Of several, the newest that had started in
/// `year`.
fn show_called<'a>(results: &'a [seerr::SearchResult], name: &str, year: Option<i32>) -> Option<&'a seerr::SearchResult> {
    let name = fold(name);
    let of_name = || results.iter().filter(|r| r.media_type == seerr::MediaType::Tv && fold(&r.title) == name);
    match year {
        Some(year) => of_name().filter(|r| r.year.is_some_and(|y| y <= year + 1)).max_by_key(|r| r.year),
        None => of_name().next().filter(|_| of_name().count() == 1),
    }
}

/// The show of the seasons before it, as AniList names them.
async fn by_prequel(from: &Sources, wanted: &Wanted) -> Result<Option<Found>, seerr::Error> {
    let mut at = wanted.anilist;
    for _ in 0..PREQUELS {
        let Some(id) = at else { break };
        let Some(page) = from.page(id).await else { break };
        let before = page.related.iter().find(|r| r.relation == "PREQUEL" && matches!(r.found.media.format.as_deref(), Some("TV" | "TV_SHORT" | "ONA")));
        let Some(media) = before.map(|r| &r.found.media) else { break };
        let tmdb = u32::try_from(media.id).ok().zip(from.mapper.as_ref()).and_then(|(id, m)| m.series_for_anilist(id)?.tmdb);
        if let Some(id) = tmdb.and_then(|t| i32::try_from(t).ok()) {
            let known = Wanted { target: Target::tv(id, Of::Unclear), ..wanted.clone() };
            return Box::pin(find_on_seerr(from, &known)).await;
        }
        let names: Vec<&str> = names(&media.title).collect();
        for name in names.iter().take(NAMES) {
            let results = from.seerr.search(name, 1).await?.results;
            let same = show_called(&results, name, media.year()).filter(|r| r.year.zip(media.year()).is_some_and(|(a, b)| a.abs_diff(b) <= 1));
            if let Some(found) = same.and_then(|r| found(r, Of::Unclear)) {
                return Ok(Some(found));
            }
        }
        if let Some(found) = by_show_name(&from.seerr, &names, media.year()).await? {
            return Ok(Some(found));
        }
        at = Some(media.id);
    }
    Ok(None)
}

fn is_kind(r: &seerr::SearchResult, movie: bool) -> bool {
    r.media_type == if movie { seerr::MediaType::Movie } else { seerr::MediaType::Tv }
}

fn found(r: &seerr::SearchResult, of: Of) -> Option<Found> {
    let movie = r.media_type == seerr::MediaType::Movie;
    Some(Found {
        media_type: if movie { "movie" } else { "tv" },
        id: i32::try_from(r.tmdb_id).ok()?,
        name: r.title.clone(),
        year: r.year,
        of: if movie { Of::Show } else { of },
    })
}

/// The Seerr result that is this title: same kind, and a year within one.
fn pick_result(results: &[seerr::SearchResult], year: Option<i32>, movie: bool) -> Option<&seerr::SearchResult> {
    results.iter().filter(|r| is_kind(r, movie)).find(|r| year.zip(r.year).is_some_and(|(a, b)| a.abs_diff(b) <= 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::EntryId;

    #[test]
    fn seerr_pick() {
        let r = |t: seerr::MediaType, id: u64, year: Option<i32>| seerr::SearchResult {
            media_type: t,
            tmdb_id: id,
            title: format!("Title {id}"),
            year,
            release_date: None,
            overview: String::new(),
            poster_path: None,
            backdrop_path: None,
            vote_average: None,
            status: seerr::MediaStatus::default(),
            requested: false,
            jellyfin_id: None,
        };
        let results = [r(seerr::MediaType::Movie, 1, Some(2023)), r(seerr::MediaType::Tv, 2, Some(2022)), r(seerr::MediaType::Tv, 3, Some(2023))];
        let pick = |year, movie| pick_result(&results, year, movie).map(|r| r.tmdb_id);
        assert_eq!(pick(Some(2023), false), Some(2), "first within a year");
        assert_eq!(pick(Some(2023), true), Some(1));
        assert_eq!(pick(Some(2010), false), None);
        assert_eq!(pick(None, false), None, "no year, no guess");
    }

    fn anime(target: Target, title: &str, year: Option<i32>) -> Wanted {
        Wanted { entry: Some(EntryId::AniList(5)), anilist: Some(5), target, title: title.into(), also: Vec::new(), year, movie: false }
    }

    fn film(id: i32, title: &str) -> Wanted {
        Wanted { movie: true, ..anime(Target::movie(id), title, None) }
    }

    #[tokio::test]
    async fn finds_the_seerr_name() {
        use wiremock::matchers::path;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let answer = |p: &'static str, body| {
            Mock::given(path(p)).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(&server)
        };
        answer("/api/v1/movie/900", serde_json::json!({ "id": 900, "title": "Your Name.", "releaseDate": "2016-08-26" })).await;
        answer(
            "/api/v1/search",
            serde_json::json!({ "page": 1, "results": [
                { "id": 7, "mediaType": "tv", "name": "Solo Leveling", "firstAirDate": "2024-01-07" }
            ]}),
        )
        .await;
        let c = seerr::Client::new(&server.uri(), "k").unwrap();

        let from = Sources::just(c);
        let found = find_on_seerr(&from, &film(900, "Kimi no Na wa.")).await.unwrap();
        assert_eq!(found, Some(Found { media_type: "movie", id: 900, name: "Your Name.".into(), year: Some(2016), of: Of::Show }));

        let found = find_on_seerr(&from, &anime(Target::Search, "Solo Leveling Season 2", Some(2025))).await.unwrap();
        assert_eq!(found, Some(Found { media_type: "tv", id: 7, name: "Solo Leveling".into(), year: Some(2024), of: Of::Unclear }));
        let found = find_on_seerr(&from, &anime(Target::Search, "Something else", Some(1999))).await.unwrap();
        assert_eq!(found, None);

        // An id Seerr doesn't know isn't found; one it fails on for now is
        // still requested, by the name we have.
        let fail = |p: &'static str, message: &str| {
            let body = serde_json::json!({ "message": message });
            Mock::given(path(p)).respond_with(ResponseTemplate::new(500).set_body_json(body)).mount(&server)
        };
        fail("/api/v1/movie/1", "[TMDB] Failed to fetch movie details: Request failed with status code 404").await;
        fail("/api/v1/movie/2", "Unable to retrieve movie.").await;
        assert_eq!(find_on_seerr(&from, &film(1, "Gone")).await.unwrap(), None);
        let found = find_on_seerr(&from, &film(2, "Busy")).await.unwrap();
        assert_eq!(found, Some(Found { media_type: "movie", id: 2, name: "Busy".into(), year: None, of: Of::Show }));
    }
    #[tokio::test]
    async fn opens_the_search_for_what_seerr_lacks() {
        use wiremock::matchers::{path, query_param};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let results = serde_json::json!({ "page": 1, "results": [
            { "id": 7, "mediaType": "tv", "name": "Solo Leveling", "firstAirDate": "2024-01-07" }
        ]});
        Mock::given(path("/api/v1/search"))
            .and(query_param("query", "Solo Leveling"))
            .respond_with(ResponseTemplate::new(200).set_body_json(results))
            .expect(2)
            .mount(&server)
            .await;
        let c = seerr::Client::new(&server.uri(), "k").unwrap();
        let from = Sources::just(c);
        let page = async |target, title, year| page_on_seerr(&from, &anime(target, title, year)).await;

        // Seerr fails on one for now, and doesn't know the other.
        let busy = ResponseTemplate::new(500).set_body_json(serde_json::json!({ "message": "Unable to retrieve movie." }));
        Mock::given(path("/api/v1/movie/900")).respond_with(busy).mount(&server).await;
        let gone = serde_json::json!({ "message": "[TMDB] Failed to fetch movie details: Request failed with status code 404" });
        Mock::given(path("/api/v1/movie/1")).respond_with(ResponseTemplate::new(500).set_body_json(gone)).mount(&server).await;
        let film = Target::movie;
        assert_eq!(page(film(900), "Your Name.", None).await, format!("{}/movie/900", server.uri()));
        assert_eq!(page(film(1), "Gone", None).await, format!("{}/search?query=Gone", server.uri()));
        assert_eq!(page(Target::Search, "Solo Leveling", Some(2024)).await, format!("{}/tv/7", server.uri()));
        // Another title of that name.
        assert_eq!(page(Target::Search, "Solo Leveling", Some(1999)).await, format!("{}/search?query=Solo%20Leveling", server.uri()));
        // Nothing is mocked for this one, so Seerr fails.
        assert_eq!(page(Target::Search, "Harbour & Co", Some(2024)).await, format!("{}/search?query=Harbour%20%26%20Co", server.uri()));
    }

    #[tokio::test]
    async fn finds_the_show_of_a_later_cour() {
        use wiremock::matchers::{path, query_param};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let answer = |text: &'static str, shows: &[(i32, &str, i32)]| {
            let results: Vec<_> =
                shows.iter().map(|(id, name, year)| serde_json::json!({ "id": id, "mediaType": "tv", "name": name, "firstAirDate": format!("{year}-01-07") })).collect();
            let body = serde_json::json!({ "page": 1, "results": results });
            Mock::given(path("/api/v1/search")).and(query_param("query", text)).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(&server)
        };
        answer("Dusk Cour 2", &[]).await;
        answer("Yuugure 2nd Season Part 2", &[]).await;
        answer("Yuugure", &[(1, "Yuugure no Uta", 2024)]).await;
        answer("Dusk", &[(2, "Dusk Till Dawn", 2024), (3, "Dusk", 1998), (4, "Dusk", 2020), (5, "Dusk", 2030)]).await;
        let from = Sources::just(seerr::Client::new(&server.uri(), "k").unwrap());
        let found = async |w: Wanted| find_on_seerr(&from, &w).await.unwrap().map(|f| (f.id, f.of));

        // Years after its first season, by the exact name: not a remake that
        // came later, and not something else that starts alike.
        assert_eq!(found(anime(Target::Search, "Dusk Cour 2", Some(2025))).await, Some((4, Of::Unclear)));
        let named = Wanted { also: vec!["Dusk Season 2 Part 2".into()], ..anime(Target::Search, "Yuugure 2nd Season Part 2", Some(2027)) };
        assert_eq!(found(named).await, Some((4, Of::Unclear)), "by its other name");
        // A show of Simkl's is all of it: its name is what it is called.
        let show = Wanted { entry: Some(EntryId::Simkl(trackers::simkl::Catalog::Tv, 1)), anilist: None, ..anime(Target::Search, "Dusk Cour 2", Some(2025)) };
        assert_eq!(found(show).await, None);
        // The first season is found by its own name and year.
        assert_eq!(found(anime(Target::Search, "Dusk", Some(2020))).await, Some((4, Of::Season(1))));
    }
}
