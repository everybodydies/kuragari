//! What comes with a title: its trailer, and the extras next to it (deleted
//! scenes, interviews, creditless openings).
//!
//! A trailer is a file on the server or a link to the web. A file wins: it
//! plays in Kuragari. A show's seasons can have extras of their own; they come
//! after the show's.

use futures_util::{StreamExt, stream};
use jellyfin::{Client, ExtraKind, ImageType, Item, ItemKind, ItemsQuery};

use crate::again::note;
use crate::cards::{CardData, format_duration, join, time_left, wide_card};

/// The [`CardData::kind`] of an extra: it has no page, a click plays it.
pub const KIND: &str = "extra";

/// Seasons asked for their extras at the same time.
const AT_ONCE: usize = 4;

/// Where a title's trailer is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trailer {
    /// On the server, see [`trailer_file`].
    File,
    /// A web page to open, mostly YouTube.
    Link(String),
}

/// The trailer of a title from `Client::item`, without asking the server.
pub fn trailer(item: &Item) -> Option<Trailer> {
    if item.local_trailer_count.is_some_and(|n| n > 0) {
        return Some(Trailer::File);
    }
    let links = || item.remote_trailers.iter().filter(|t| is_web(&t.url));
    // The list can start with a teaser or a clip. Many have no name at all.
    let named = links().find(|t| {
        let name = t.name.as_deref().unwrap_or_default().to_lowercase();
        name.contains("trailer") && !name.contains("teaser")
    });
    named.or_else(|| links().next()).map(|t| Trailer::Link(t.url.clone()))
}

/// The server passes on what a file next to the video says: nothing but a web
/// page is opened.
fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// The trailer to play for a [`Trailer::File`]. `None` if it is gone since.
pub async fn trailer_file(client: &Client, title: &str) -> jellyfin::Result<Option<String>> {
    Ok(client.local_trailers(title).await?.into_iter().next().map(|t| t.id))
}

/// The cards of the row "Extras": the other trailers, the title's extras, then
/// each season's. What didn't answer is left out, see [`note`].
pub async fn extras(client: &Client, item: &Item) -> Vec<CardData> {
    let trailers = async {
        if item.local_trailer_count.is_none_or(|n| n < 2) {
            return Vec::new();
        }
        // The first is behind the button.
        client.local_trailers(&item.id).await.inspect_err(note).unwrap_or_default().into_iter().skip(1).collect()
    };
    let own = async {
        if item.special_feature_count.is_none_or(|n| n == 0) {
            return Vec::new();
        }
        client.special_features(&item.id).await.inspect_err(note).unwrap_or_default()
    };
    let (trailers, own, seasons) = tokio::join!(trailers, own, of_seasons(client, item));
    let mut cards: Vec<CardData> = Vec::new();
    let all = trailers.iter().chain(&own).map(|e| (e, "")).chain(seasons.iter().map(|(e, season)| (e, season.as_str())));
    for (extra, season) in all {
        if !cards.iter().any(|c| c.id == extra.id) {
            cards.push(card(client, extra, season));
        }
    }
    cards
}

/// The extras of a show's seasons, each with the season's name.
async fn of_seasons(client: &Client, item: &Item) -> Vec<(Item, String)> {
    if item.kind != ItemKind::Series {
        return Vec::new();
    }
    // Not `Client::seasons`: that is asked for everywhere, and the count is
    // extra work for the server.
    let query = ItemsQuery::new().parent(&item.id).types([ItemKind::Season]).fields(["SpecialFeatureCount"]).for_page();
    let seasons = client.items(&query).await.inspect_err(note).unwrap_or_default().items;
    let with_some = seasons.into_iter().filter(|s| s.special_feature_count.is_some_and(|n| n > 0));
    stream::iter(with_some)
        .map(|season| async move {
            let extras = client.special_features(&season.id).await.inspect_err(note).unwrap_or_default();
            extras.into_iter().map(|e| (e, season.name.clone())).collect::<Vec<_>>()
        })
        .buffered(AT_ONCE)
        .concat()
        .await
}

/// An answer that lacks some, with the ones `shown` that it lacks in their old
/// places: a row that is there doesn't lose what the server didn't answer.
pub fn with_shown<T: Clone>(new: Vec<T>, shown: &[T], id: impl Fn(&T) -> &str) -> Vec<T> {
    let mut all = new;
    let place = |all: &[T], one: &T| all.iter().position(|c| id(c) == id(one));
    for (i, old) in shown.iter().enumerate() {
        if place(&all, old).is_none() {
            let after = i.checked_sub(1).and_then(|before| place(&all, &shown[before]));
            all.insert(after.map_or(0, |at| at + 1), old.clone());
        }
    }
    all
}

/// "Interview · 12 min · Season 1": a season's name can be long, and what is
/// cut off is the end. The name of the file is all there is to say about one
/// from a folder that is only called "extras".
fn card(client: &Client, extra: &Item, season: &str) -> CardData {
    let length = time_left(extra).or_else(|| extra.runtime_secs().filter(|s| *s > 0.0).map(format_duration));
    let subtitle = join(&[what(extra).to_string(), length.unwrap_or_default(), season.to_string()]);
    // Its own picture is a still from the video.
    let still = extra.image_tag(ImageType::Primary).map(|tag| client.image_url(&extra.id, ImageType::Primary, Some(crate::cards::THUMB_W), Some(tag)));
    let card = wide_card(client, extra);
    CardData {
        kind: KIND,
        safe_title: card.title.clone(),
        safe_subtitle: subtitle.clone(),
        subtitle,
        image_url: still.or(card.image_url),
        ..card
    }
}

/// What an extra is, in words. Empty if its name says it already, or if the
/// server doesn't know.
pub fn what(extra: &Item) -> &'static str {
    extra.extra_type.as_ref().and_then(label).filter(|l| !l.eq_ignore_ascii_case(extra.name.trim())).unwrap_or_default()
}

/// `None` if the server doesn't know.
fn label(kind: &ExtraKind) -> Option<&'static str> {
    Some(match kind {
        ExtraKind::Clip => "Clip",
        ExtraKind::Trailer => "Trailer",
        ExtraKind::BehindTheScenes => "Behind the scenes",
        ExtraKind::DeletedScene => "Deleted scene",
        ExtraKind::Interview => "Interview",
        ExtraKind::Scene => "Scene",
        ExtraKind::Sample => "Sample",
        ExtraKind::ThemeSong => "Theme song",
        ExtraKind::ThemeVideo => "Theme video",
        ExtraKind::Featurette => "Featurette",
        ExtraKind::Short => "Short",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::again::noting;
    use serde_json::{Value, json};
    use wiremock::matchers::{path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn item(v: Value) -> Item {
        serde_json::from_value(v).unwrap()
    }

    fn client(srv: &MockServer) -> Client {
        let device = jellyfin::DeviceInfo { client: "test".into(), version: "1".into(), device: "test".into(), device_id: "d".into() };
        let session = jellyfin::Session { access_token: "t".into(), user_id: "u1".into(), user_name: "u".into(), server_id: "s".into() };
        Client::new(&srv.uri(), device).unwrap().with_session(session)
    }

    async fn answers(srv: &MockServer, at: &str, body: Value) {
        Mock::given(path(at)).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(srv).await;
    }

    fn extra(id: &str, kind: &str) -> Value {
        json!({ "Id": id, "Name": id, "Type": "Video", "ExtraType": kind, "RunTimeTicks": 7_200_000_000_i64 })
    }

    fn link(trailers: Value) -> Option<Trailer> {
        trailer(&item(json!({ "Id": "m", "Type": "Movie", "RemoteTrailers": trailers, "LocalTrailerCount": 0 })))
    }

    #[test]
    fn a_file_wins_over_a_link() {
        let both = item(json!({ "Id": "m", "LocalTrailerCount": 1, "RemoteTrailers": [{ "Url": "https://youtu.be/a" }] }));
        assert_eq!(trailer(&both), Some(Trailer::File));
        assert_eq!(trailer(&item(json!({ "Id": "m" }))), None);
    }

    #[test]
    fn the_link_named_a_trailer_comes_before_a_teaser() {
        let to = |url: &str| Some(Trailer::Link(url.into()));
        let teaser = json!({ "Url": "https://youtu.be/t", "Name": "Teaser Trailer" });
        assert_eq!(link(json!([teaser, { "Url": "https://youtu.be/b", "Name": "Official Trailer" }])), to("https://youtu.be/b"));
        assert_eq!(link(json!([teaser, { "Url": "https://youtu.be/c", "Name": null }])), to("https://youtu.be/t"));
    }

    #[test]
    fn only_a_web_page_is_a_link() {
        assert_eq!(link(json!([{ "Url": "file:///etc/passwd", "Name": "Trailer" }, { "Url": "plugin://x" }, { "Url": null }])), None);
        assert_eq!(link(Value::Null), None);
    }

    #[tokio::test]
    async fn a_shows_row_has_trailers_then_its_own_then_the_seasons() {
        let srv = MockServer::start().await;
        answers(&srv, "/Items/show/LocalTrailers", json!([extra("one", "Trailer"), extra("two", "Trailer")])).await;
        answers(&srv, "/Items/show/SpecialFeatures", json!([extra("talk", "Interview"), extra("talk", "Interview")])).await;
        Mock::given(path("/Items"))
            .and(query_param("parentId", "show"))
            .and(query_param("fields", "SpecialFeatureCount"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Items": [
                { "Id": "s1", "Name": "Season 1", "Type": "Season", "SpecialFeatureCount": 1 },
                { "Id": "s2", "Name": "Season 2", "Type": "Season", "SpecialFeatureCount": 0 },
                { "Id": "s3", "Name": "Season 3", "Type": "Season", "SpecialFeatureCount": 1 },
            ] })))
            .mount(&srv)
            .await;
        answers(&srv, "/Items/s1/SpecialFeatures", json!([extra("NCOP", "Unknown")])).await;
        answers(&srv, "/Items/s3/SpecialFeatures", json!([extra("Clip", "Clip")])).await;
        let client = client(&srv);
        let show = item(json!({ "Id": "show", "Type": "Series", "LocalTrailerCount": 2, "SpecialFeatureCount": 2 }));
        let (cards, missed) = noting(extras(&client, &show)).await;
        assert!(missed.is_none());
        let lines: Vec<(&str, &str)> = cards.iter().map(|c| (c.title.as_str(), c.subtitle.as_str())).collect();
        assert_eq!(
            lines,
            [
                ("two", "Trailer · 12 min"),
                ("talk", "Interview · 12 min"),
                ("NCOP", "12 min · Season 1"),
                // Its name says it already.
                ("Clip", "12 min · Season 3"),
            ]
        );
        assert!(cards.iter().all(|c| c.kind == KIND));
        assert_eq!(trailer_file(&client, "show").await.unwrap().as_deref(), Some("one"));
    }

    #[tokio::test]
    async fn nothing_is_asked_for_a_film_without_any() {
        let srv = MockServer::start().await;
        let film = item(json!({ "Id": "m", "Type": "Movie", "LocalTrailerCount": 1, "SpecialFeatureCount": 0 }));
        assert!(extras(&client(&srv), &film).await.is_empty());
        assert!(srv.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_part_that_fails_is_noted_and_the_rest_stays() {
        let srv = MockServer::start().await;
        answers(&srv, "/Items/m/LocalTrailers", json!([extra("one", "Trailer"), extra("two", "Trailer")])).await;
        Mock::given(path("/Items/m/SpecialFeatures")).respond_with(ResponseTemplate::new(503)).mount(&srv).await;
        let film = item(json!({ "Id": "m", "Type": "Movie", "LocalTrailerCount": 2, "SpecialFeatureCount": 3 }));
        let (cards, missed) = noting(extras(&client(&srv), &film)).await;
        assert_eq!(cards.len(), 1);
        assert!(missed.is_some());
    }

    #[test]
    fn an_answer_with_gaps_keeps_what_was_shown() {
        let merged = |new: &[&'static str], shown: &[&'static str]| with_shown(new.to_vec(), shown, |c| *c).join("");
        assert_eq!(merged(&["b", "d"], &["a", "b", "c"]), "abcd");
        assert_eq!(merged(&["a", "c"], &["a", "b"]), "abc");
        assert_eq!(merged(&[], &["a", "b"]), "ab");
        assert_eq!(merged(&["a", "b"], &[]), "ab");
    }

    #[test]
    fn the_player_names_the_kind_only_once() {
        let titles = |name: &str| {
            let mut v = extra("x", "Interview");
            v["Name"] = json!(name);
            crate::play::player_titles(&item(v))
        };
        assert_eq!(titles("Interview"), ("Interview".into(), String::new()));
        assert_eq!(titles("The director"), ("The director".into(), "Interview".into()));
    }

    #[test]
    fn a_card_shows_the_still_and_what_is_left() {
        let client = Client::new("http://nas", jellyfin::DeviceInfo { client: "t".into(), version: "1".into(), device: "t".into(), device_id: "d".into() }).unwrap();
        let mut v = extra("x", "DeletedScene");
        v["ImageTags"] = json!({ "Primary": "tag" });
        v["UserData"] = json!({ "PlaybackPositionTicks": 3_600_000_000_i64, "PlayCount": 0, "IsFavorite": false, "Played": false });
        let c = card(&client, &item(v), "");
        assert_eq!(c.subtitle, "Deleted scene · 6 min left");
        assert!(c.image_url.unwrap().contains("/Items/x/Images/Primary"));
        assert!(c.started && (c.progress - 0.5).abs() < 0.01);
    }
}
