//! What there is to notify of, looked for while the app is closed.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use wiremock::matchers::{path, query_param, query_param_is_missing};
use wiremock::{Mock, Request, ResponseTemplate};

use super::{fresh, launch, server};
use crate::{LookSettings, News, NewsSettings};

fn episode(n: i32) -> Value {
    json!({ "Id": format!("e{n}"), "Name": format!("Part {n}"), "Type": "Episode", "SeriesId": "s", "SeriesName": "Glasshouse",
        "ParentIndexNumber": 2, "IndexNumber": n })
}

#[tokio::test]
async fn an_episode_added_while_the_app_was_closed_is_news_once() {
    let server = server().await;
    let started = ResponseTemplate::new(200).set_body_json(json!({ "Items": [episode(1)] }));
    Mock::given(path("/Items")).and(query_param("filters", "IsPlayed")).respond_with(started).mount(&server).await;
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    app.sign_in(server.uri(), "demo".into(), "demo".into()).await.expect("sign in");

    let there = Arc::new(Mutex::new(vec![episode(1)]));
    let list = there.clone();
    Mock::given(path("/Items"))
        .and(query_param_is_missing("filters"))
        .respond_with(move |_: &Request| ResponseTemplate::new(200).set_body_json(json!({ "Items": *list.lock().expect("lock") })))
        .mount(&server)
        .await;
    assert_eq!(app.look_for_news().await, []);
    app.set_news_settings(NewsSettings { episodes: true, requests: true, downloads: false }).expect("save");
    // What is there when it is turned on isn't news.
    assert_eq!(app.look_for_news().await, []);

    there.lock().expect("lock").insert(0, episode(2));
    let app = launch(&store, &secrets);
    app.restore().await.expect("restore");
    app.set_look_settings(LookSettings { hide_spoilers: true, ..Default::default() }).expect("save");
    let news = News { title: "Glasshouse".into(), body: "New episode: S2 · E2".into(), id: Some("e2".into()), downloads: false };
    assert_eq!(app.look_for_news().await, std::slice::from_ref(&news));
    // iOS closed the app before it was shown.
    let app = launch(&store, &secrets);
    assert_eq!(app.look_for_news().await, std::slice::from_ref(&news), "the sign-in can't be read yet");
    app.restore().await.expect("restore");
    assert_eq!(app.look_for_news().await, [news]);
    app.news_told().await;
    assert_eq!(app.look_for_news().await, []);

    there.lock().expect("lock").insert(0, episode(3));
    assert_eq!(app.look_for_news().await.len(), 1);
    app.sign_out().await.expect("sign out");
    assert_eq!(app.look_for_news().await, [], "it was for the account that signed out");
}
