//! AnimeThemes against a stand-in that answers as the real one did in
//! December 2026.

use serde_json::{Value, json};
use trackers::animethemes::{Client, ThemeKind};
use trackers::{AppInfo, Error};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn theme(kind: &str, sequence: Value, title: Value, staff: &[(&str, &str)], episodes: &[Value]) -> Value {
    let staff: Vec<Value> = staff.iter().map(|(role, name)| json!({ "role": role, "artist": { "name": { "main": name } } })).collect();
    let entries: Vec<Value> = episodes.iter().map(|e| json!({ "episodes": e })).collect();
    json!({ "type": kind, "sequence": sequence, "group": null, "entries": entries, "song": { "title": title, "staff": staff } })
}

fn anime(anilist: u64, title: &str, themes: &[Value]) -> Value {
    json!({
        "title": { "romaji": title, "english": null },
        "resourcesV2": [{ "site": "MAL", "externalId": 7 }, { "site": "ANILIST", "externalId": anilist }, { "site": "X", "externalId": null }],
        "themes": themes
    })
}

async fn answering(answer: ResponseTemplate) -> (MockServer, Client) {
    let server = MockServer::start().await;
    Mock::given(method("POST")).and(path("/")).respond_with(answer).mount(&server).await;
    let client = Client::at(&AppInfo::new("kuragari-test", "1.0"), &server.uri());
    (server, client)
}

fn found(anime: &[Value]) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "data": { "filterAnimeByExternalSite": anime } }))
}

#[tokio::test]
async fn reads_the_songs_of_the_entries_asked_for() {
    let sung = theme("OP", json!(1), json!({ "romaji": "Yuusha", "native": "勇者" }), &[("Lyrics", "Ayase"), ("Performance", "YOASOBI"), ("Featuring", "Ado"), ("Performance", "YOASOBI")], &[json!("1-16"), Value::Null]);
    let native = theme("ED", Value::Null, json!({ "romaji": null, "native": "bliss" }), &[("Composition", "Evan Call")], &[]);
    let mut dub = theme("IN", json!(2), json!({ "romaji": "Song" }), &[], &[json!("6-")]);
    dub["group"] = json!({ "name": "English Version" });
    // Not named yet, no song at all, and a kind that is new.
    let unnamed = theme("ED", json!(3), json!({ "romaji": " ", "native": null }), &[], &[]);
    let missing = json!({ "type": "OP", "sequence": 4, "group": null, "entries": [], "song": null });
    let new = theme("PV", json!(1), json!({ "romaji": "?" }), &[], &[]);
    let (server, client) = answering(found(&[anime(20, "Second", &[]), anime(10, "First", &[sung, native, dub, unnamed, missing, new])])).await;

    let songs = client.songs(&[10, 30, 20, 10]).await.unwrap();

    assert_eq!(songs.iter().map(|a| (a.anilist_id, a.title.as_str(), a.themes.len())).collect::<Vec<_>>(), [(10, "First", 3), (20, "Second", 0)]);
    let [op, ed, insert] = songs[0].themes.as_slice() else { panic!() };
    assert_eq!((op.kind, op.number, op.title.as_str()), (ThemeKind::Opening, Some(1), "Yuusha"));
    assert_eq!((op.artists.as_slice(), op.episodes.as_slice()), (&["YOASOBI".to_owned(), "Ado".into()][..], &["1-16".to_owned()][..]));
    assert_eq!((ed.kind, ed.number, ed.title.as_str(), ed.artists.len()), (ThemeKind::Ending, None, "bliss", 0));
    assert_eq!((insert.kind, insert.group.as_deref()), (ThemeKind::Insert, Some("English Version")));

    let asked: Vec<Request> = server.received_requests().await.unwrap();
    let body: Value = asked[0].body_json().unwrap();
    assert_eq!(body["variables"], json!({ "ids": [10, 30, 20, 10] }));
}

#[tokio::test]
async fn no_ids_ask_nothing() {
    let (server, client) = answering(found(&[])).await;
    assert_eq!(client.songs(&[]).await.unwrap(), []);
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn failures_say_what_went_wrong() {
    let (_server, client) = answering(ResponseTemplate::new(503)).await;
    assert!(matches!(client.songs(&[1]).await, Err(Error::Http { status: 503, .. })));

    let refused = ResponseTemplate::new(200).set_body_json(json!({ "errors": [{ "message": "Cannot query field" }] }));
    let (_server, client) = answering(refused).await;
    assert!(matches!(client.songs(&[1]).await, Err(Error::Decode(m)) if m == "Cannot query field"));

    let (_server, client) = answering(ResponseTemplate::new(429).insert_header("retry-after", "30")).await;
    assert!(matches!(client.songs(&[1]).await, Err(Error::RateLimited { .. })));
}
