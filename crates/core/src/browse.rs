//! What a library's grid asks the server for.

use jellyfin::{Client, Item, ItemFilter, ItemKind, ItemsQuery, MediaStream, SortBy, SortOrder};

/// Fewest HDR titles [`read`] collects before it shows them.
const HDR_MIN_TITLES: usize = 24;
/// Most titles one [`read`] looks through for HDR ones; scrolling reads on.
const HDR_MAX_SCAN: u32 = 1200;

/// What a library holds, by the name [`kinds_of`] and the grid's menus know.
pub fn collection_kind(view: &Item) -> &'static str {
    use jellyfin::CollectionType as C;
    match view.collection_type {
        Some(C::Movies) => "movies",
        Some(C::TvShows) => "tvshows",
        Some(C::BoxSets) => "boxsets",
        Some(C::HomeVideos) => "homevideos",
        Some(C::MusicVideos) => "musicvideos",
        _ => "mixed",
    }
}

/// What a library of `kind` lists: its films or shows, not the folders they
/// are in.
pub fn kinds_of(kind: &str) -> Vec<ItemKind> {
    match kind {
        "movies" => vec![ItemKind::Movie],
        "tvshows" => vec![ItemKind::Series],
        "boxsets" => vec![ItemKind::BoxSet],
        _ => vec![ItemKind::Movie, ItemKind::Series, ItemKind::Video],
    }
}

/// The order a grid of `kinds` picked by `sort` ("added", "released",
/// "rating", "watched"; anything else is by title).
pub fn order(sort: &str, descending: bool, kinds: &[ItemKind]) -> (Vec<SortBy>, SortOrder) {
    let shows = !kinds.is_empty() && kinds.iter().all(|k| *k == ItemKind::Series);
    let by = match sort {
        "added" => vec![SortBy::DateCreated, SortBy::SortName],
        "released" => vec![SortBy::PremiereDate, SortBy::ProductionYear, SortBy::SortName],
        "rating" => vec![SortBy::CommunityRating, SortBy::SortName],
        // A show's own play date doesn't move when an episode plays.
        "watched" if shows => vec![SortBy::SeriesDatePlayed, SortBy::SortName],
        "watched" => vec![SortBy::DatePlayed, SortBy::SortName],
        _ => vec![SortBy::SortName],
    };
    (by, if descending { SortOrder::Descending } else { SortOrder::Ascending })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Watched {
    #[default]
    Any,
    Unwatched,
    Watched,
    InProgress,
}

/// The order of a library's grid and what it shows. Nothing picked shows all.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Picks<'a> {
    /// As [`order`] knows it.
    pub sort: &'a str,
    pub descending: bool,
    pub watched: Watched,
    pub favourites: bool,
    pub genres: Vec<&'a str>,
    /// 1990 for the nineties.
    pub decades: Vec<i32>,
    /// The lowest rating that shows.
    pub rating: Option<f64>,
    pub uhd: bool,
    pub hdr: bool,
}

impl Picks<'_> {
    /// What to ask for, without the library. [`read`] sees to HDR, which the
    /// server can't filter by.
    pub fn query(&self, kinds: &[ItemKind]) -> ItemsQuery {
        let (by, order) = order(self.sort, self.descending, kinds);
        let mut q = ItemsQuery::new().for_page().sort(by, order).fields(CARD_FIELDS);
        match self.watched {
            Watched::Any => {}
            Watched::Unwatched => q = q.filter(ItemFilter::IsUnplayed),
            Watched::Watched => q = q.filter(ItemFilter::IsPlayed),
            Watched::InProgress => q = q.filter(ItemFilter::IsResumable),
        }
        if self.favourites {
            q = q.filter(ItemFilter::IsFavorite);
        }
        if !self.genres.is_empty() {
            q = q.genres(self.genres.iter().copied());
        }
        if !self.decades.is_empty() {
            q = q.years(self.decades.iter().flat_map(|d| *d..d.saturating_add(10)));
        }
        if let Some(rating) = self.rating {
            q = q.min_community_rating(rating);
        }
        if self.uhd {
            q = q.is_4k(true);
        }
        if self.hdr {
            // The video streams say which titles are HDR.
            q = q.fields(with_streams());
        }
        q
    }
}

/// Whether `q` came from picks with HDR on.
pub fn wants_hdr(q: &ItemsQuery) -> bool {
    q.fields.as_ref().is_some_and(|f| f.iter().any(|f| f == "MediaStreams"))
}

/// Whether `q` asks for 4K where the server ignores it: right in a collection
/// or a folder, whose query names no kinds.
fn seeks_4k(q: &ItemsQuery) -> bool {
    q.is_4k == Some(true) && q.include_item_types.is_empty()
}

/// Whether the app has to look for the titles that match `q` itself. The
/// server's count is of more than those then.
pub fn sifts(q: &ItemsQuery) -> bool {
    wants_hdr(q) || seeks_4k(q)
}

/// What [`sifts`] keeps, and `q` asks for what that has to know.
fn sieve(q: &mut ItemsQuery) -> impl Fn(&Item) -> bool + use<> {
    let (hdr, uhd) = (wants_hdr(q), seeks_4k(q));
    if uhd && !hdr {
        *q = std::mem::take(q).fields(with_streams());
    }
    move |item| (!hdr || is_hdr(item)) && (!uhd || main_video(item).and_then(crate::facts::resolution) == Some("4K"))
}

/// All that [`crate::cards::library_card`] shows and isn't sent anyway. A grid
/// loads thousands of titles, and some of the other fields make the server look
/// up more for each.
const CARD_FIELDS: [&str; 2] = [
    "DateCreated",
    // With it the server also says how much of a show was watched.
    "RecursiveItemCount",
];

fn with_streams() -> impl Iterator<Item = &'static str> {
    CARD_FIELDS.into_iter().chain(["MediaStreams"])
}

fn main_video(item: &Item) -> Option<&MediaStream> {
    let streams = if item.media_streams.is_empty() {
        item.media_sources.first().map(|s| s.media_streams.as_slice()).unwrap_or(&[])
    } else {
        item.media_streams.as_slice()
    };
    crate::facts::video_stream(streams)
}

/// Whether an item's main video is HDR (HDR10, HDR10+, HLG or Dolby Vision).
pub fn is_hdr(item: &Item) -> bool {
    main_video(item).is_some_and(|v| {
        v.video_range.as_deref().is_some_and(|r| r.eq_ignore_ascii_case("HDR"))
            || v.video_range_type.as_deref().is_some_and(|t| {
                let t = t.to_ascii_uppercase();
                t != "SDR" && t != "UNKNOWN" && !t.is_empty()
            })
    })
}

/// Some of what a query lists.
pub struct Found {
    pub items: Vec<Item>,
    /// How many of the server's titles that took: the next read starts after
    /// them.
    pub read: u32,
    /// What the server counts, or more than match, if the app [`sifts`].
    pub total: u32,
}

/// The page `query` asks for. What the server can't filter by ([`sifts`]) it
/// looks for itself: it reads pages until there are enough to fill a grid a bit or the library runs out, as
/// long as they are `wanted`.
pub async fn read(client: &Client, mut query: ItemsQuery, wanted: impl Fn() -> bool) -> jellyfin::Result<Found> {
    if !sifts(&query) {
        let page = client.items(&query).await.inspect_err(crate::again::note)?;
        return Ok(Found { read: page.items.len() as u32, items: page.items, total: page.total_record_count });
    }
    let keeps = sieve(&mut query);
    let mut found = Found { items: Vec::new(), read: 0, total: 0 };
    while wanted() {
        let page = client.items(&query).await.inspect_err(crate::again::note)?;
        let got = page.items.len() as u32;
        found.total = page.total_record_count;
        found.read += got;
        found.items.extend(page.items.into_iter().filter(&keeps));
        let next = query.start_index.unwrap_or(0) + got;
        if got == 0 || next >= found.total || found.items.len() >= HDR_MIN_TITLES || found.read >= HDR_MAX_SCAN {
            break;
        }
        query.start_index = Some(next);
    }
    Ok(found)
}

/// The first title of `listing` with `letter`, and how many come before it.
pub async fn first_with(
    client: &Client,
    mut listing: ItemsQuery,
    letter: &str,
    descending: bool,
    total: u32,
) -> jellyfin::Result<Option<(String, u32)>> {
    let sifts = sifts(&listing);
    let keeps = sieve(&mut listing);
    let mut with = listing.clone().name_starts_with(letter);
    // The server can't filter by that: read all with the letter, and look here.
    if !sifts {
        with = with.limit(1).fields(Vec::<String>::new());
    }
    let less = listing.name_less_than(letter).limit(1).fields(Vec::<String>::new());
    let (with, less) = tokio::try_join!(client.items(&with), client.items(&less))?;
    let first = with.items.iter().find(|i| keeps(i));
    let before = if descending {
        total.saturating_sub(less.total_record_count).saturating_sub(with.total_record_count)
    } else {
        less.total_record_count
    };
    Ok(first.map(|i| (i.id.clone(), before)))
}

/// The decades of these years, newest first: 2020, 2010, ...
pub fn decades(years: &[i32]) -> Vec<i32> {
    let mut d: Vec<i32> = years.iter().filter(|y| **y > 0).map(|y| y - y.rem_euclid(10)).collect();
    d.sort_unstable_by(|a, b| b.cmp(a));
    d.dedup();
    d
}

/// What Home's Favourites row lists: the kinds that have a heart, by name
/// (Jellyfin doesn't keep when something became a favourite).
pub fn favourites_query(limit: u32) -> ItemsQuery {
    ItemsQuery::new()
        .for_page()
        .types([ItemKind::Movie, ItemKind::Series, ItemKind::Video, ItemKind::MusicVideo, ItemKind::BoxSet])
        .recursive(true)
        .filter(ItemFilter::IsFavorite)
        .sort([SortBy::SortName], SortOrder::Ascending)
        .limit(limit)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn asks(picks: &Picks) -> Vec<(String, String)> {
        picks.query(&[ItemKind::Movie]).to_pairs().into_iter().map(|(k, v)| (k.to_string(), v)).collect()
    }

    #[test]
    fn picks_become_what_the_server_is_asked() {
        let picks = Picks {
            sort: "rating",
            descending: true,
            watched: Watched::Unwatched,
            favourites: true,
            genres: vec!["Drama", "War"],
            decades: vec![1990, 2020],
            rating: Some(7.0),
            uhd: true,
            hdr: false,
        };
        let pairs = asks(&picks);
        let get = |k: &str| pairs.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str());
        assert_eq!(get("sortBy"), Some("CommunityRating,SortName"));
        assert_eq!(get("sortOrder"), Some("Descending"));
        assert_eq!(get("filters"), Some("IsUnplayed,IsFavorite"));
        assert_eq!(get("genres"), Some("Drama|War"));
        assert!(get("years").is_some_and(|y| y.starts_with("1990,1991") && y.ends_with("2028,2029")));
        assert_eq!(get("minCommunityRating"), Some("7"));
        assert_eq!(get("is4K"), Some("true"));
        assert_eq!(get("fields"), Some("DateCreated,RecursiveItemCount"), "no more than the cards show");
    }

    #[test]
    fn nothing_picked_filters_nothing() {
        let pairs = asks(&Picks::default());
        for key in ["filters", "genres", "years", "minCommunityRating", "is4K"] {
            assert!(!pairs.iter().any(|(n, _)| n.eq_ignore_ascii_case(key)), "{key}");
        }
        assert!(!wants_hdr(&Picks::default().query(&[])));
        assert!(wants_hdr(&Picks { hdr: true, ..Default::default() }.query(&[])));
    }

    #[test]
    fn decades_come_newest_first_and_once() {
        assert_eq!(decades(&[1994, 1999, 2003, 0]), [2000, 1990]);
    }

    #[test]
    fn home_asks_for_favourite_titles_by_name() {
        let pairs = favourites_query(50).to_pairs();
        let get = |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("filters"), Some("IsFavorite"));
        assert_eq!(get("includeItemTypes"), Some("Movie,Series,Video,MusicVideo,BoxSet"));
        assert_eq!((get("recursive"), get("sortBy"), get("limit")), (Some("true"), Some("SortName"), Some("50")));
    }

    async fn server(with: serde_json::Value, with_total: u32) -> (MockServer, Client) {
        let server = MockServer::start().await;
        Mock::given(path("/Items"))
            .and(query_param("nameStartsWith", "s"))
            .and(query_param("parentId", "lib"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": with, "TotalRecordCount": with_total })))
            .mount(&server)
            .await;
        Mock::given(path("/Items"))
            .and(query_param("nameLessThan", "s"))
            .and(query_param("parentId", "lib"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": [], "TotalRecordCount": 700 })))
            .mount(&server)
            .await;
        let client = client(&server);
        (server, client)
    }

    /// A signed-in client for a mock server.
    fn client(srv: &wiremock::MockServer) -> Client {
        let device = jellyfin::DeviceInfo {
            client: "test".into(),
            device: "test".into(),
            device_id: "test".into(),
            version: "1".into(),
        };
        Client::new(&srv.uri(), device).unwrap().with_session(jellyfin::Session {
            access_token: "t".into(),
            user_id: "u".into(),
            user_name: "u".into(),
            server_id: "s".into(),
        })
    }

    #[tokio::test]
    async fn finds_the_first_title_and_what_is_before_it() {
        let (_server, client) = server(json!([{ "Id": "sicario", "Name": "Sicario" }]), 80).await;
        let listing = ItemsQuery::new().parent("lib");
        let up = first_with(&client, listing.clone(), "s", false, 1000).await.unwrap();
        assert_eq!(up, Some(("sicario".into(), 700)));
        // Z to A: the 220 after S come first.
        let down = first_with(&client, listing, "s", true, 1000).await.unwrap();
        assert_eq!(down, Some(("sicario".into(), 220)));
    }

    #[tokio::test]
    async fn finds_nothing_for_a_letter_without_titles() {
        let (_server, client) = server(json!([]), 0).await;
        assert_eq!(first_with(&client, ItemsQuery::new().parent("lib"), "s", false, 1000).await.unwrap(), None);
    }

    #[tokio::test]
    async fn an_hdr_grid_goes_to_the_first_hdr_title() {
        let video = |range: &str| json!([{ "Type": "Video", "VideoRange": range }]);
        let with = json!([
            { "Id": "sdr", "Name": "Se7en", "MediaStreams": video("SDR") },
            { "Id": "hdr", "Name": "Sicario", "MediaStreams": video("HDR") },
        ]);
        let (_server, client) = server(with, 2).await;
        let listing = ItemsQuery::new().parent("lib").fields(["MediaStreams"]);
        assert_eq!(first_with(&client, listing, "s", false, 1000).await.unwrap(), Some(("hdr".into(), 700)));
    }
}
