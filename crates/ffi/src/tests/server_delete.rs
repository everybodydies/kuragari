//! Deleting from the server: nothing is sent while it can be undone.

use std::time::Duration;

use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::Kuragari;
use crate::tests::{answer, signed_in};

async fn with_movie() -> (MockServer, std::sync::Arc<Kuragari>) {
    let (server, app) = signed_in().await;
    answer(&server, "GET", "/Items/m1", json!({ "Id": "m1", "Type": "Movie", "Name": "Big", "CanDelete": true })).await;
    Mock::given(method("DELETE")).and(path("/Items/m1")).respond_with(ResponseTemplate::new(204)).mount(&server).await;
    (server, app)
}

/// Confirms deleting the movie.
async fn confirm(app: &Kuragari) -> u64 {
    let choices = app.server_delete_choices("m1".into()).await.expect("choices");
    assert_eq!(choices[0].button, "Delete movie");
    app.delete_from_server(choices[0].id).expect("offer").id
}

async fn deletes(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().iter().filter(|r| r.method.as_str() == "DELETE").count()
}

#[tokio::test]
async fn is_sent_once_undo_is_over() {
    let (server, app) = with_movie().await;
    let id = confirm(&app).await;
    assert_eq!(deletes(&server).await, 0);
    let done = app.finish_server_delete(id, 0).await.expect("done");
    assert_eq!((done.message.as_str(), done.error, done.gone.as_deref()), ("Deleted Big from the server", false, Some("m1")));
    assert_eq!(deletes(&server).await, 1);
    assert!(!app.undo_server_delete(id));
}

#[tokio::test]
async fn undone_it_is_never_sent() {
    let (server, app) = with_movie().await;
    let id = confirm(&app).await;
    // The same twice would leave one that Undo doesn't reach.
    let again = app.server_delete_choices("m1".into()).await.unwrap()[0].id;
    assert!(app.delete_from_server(again).is_err());
    let (ended, undone) = tokio::join!(app.finish_server_delete(id, 60), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        app.undo_server_delete(id)
    });
    assert_eq!((ended, undone), (None, true));
    app.finish_server_deletes(5).await;
    assert_eq!(deletes(&server).await, 0);
}

#[tokio::test]
async fn is_sent_at_once_when_the_app_is_left() {
    let (server, app) = with_movie().await;
    let id = confirm(&app).await;
    let (ended, ()) = tokio::join!(app.finish_server_delete(id, 60), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        app.finish_server_deletes(5).await;
        assert_eq!(deletes(&server).await, 1);
    });
    assert!(ended.is_some_and(|d| !d.error));
}

/// Sonarr can need long to remove a big show.
#[tokio::test]
async fn one_confirmed_after_coming_back_keeps_its_undo() {
    let (server, app) = with_movie().await;
    answer(&server, "GET", "/Items/slow", json!({ "Id": "slow", "Type": "Movie", "Name": "Slow", "CanDelete": true })).await;
    let slow = ResponseTemplate::new(204).set_delay(Duration::from_millis(1500));
    Mock::given(method("DELETE")).and(path("/Items/slow")).respond_with(slow).mount(&server).await;
    let choice = app.server_delete_choices("slow".into()).await.unwrap()[0].id;
    let id = app.delete_from_server(choice).unwrap().id;
    let (_, (), ended) = tokio::join!(app.finish_server_delete(id, 60), app.finish_server_deletes(20), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let next = confirm(&app).await;
        let (ended, undone) = tokio::join!(app.finish_server_delete(next, 60), async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            app.undo_server_delete(next)
        });
        assert!(undone);
        ended
    });
    assert_eq!(ended, None);
    assert_eq!(deletes(&server).await, 1);
}

#[tokio::test]
async fn signing_out_keeps_what_could_be_undone() {
    let (server, app) = with_movie().await;
    let id = confirm(&app).await;
    let (ended, ()) = tokio::join!(app.finish_server_delete(id, 60), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let _ = app.sign_out().await;
    });
    assert_eq!(ended.unwrap().message, "Big wasn't deleted from the server, because you signed out");
    assert_eq!(deletes(&server).await, 0);
}
