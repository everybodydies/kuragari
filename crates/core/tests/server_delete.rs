//! Deleting from the server against stand-ins for Jellyfin and Seerr: what is
//! sent to which of them, and that nothing is when it mustn't be.

use jellyfin::{Client, DeviceInfo, Session};
use kuragari_core::server_delete::{Done, Job, carry_out, done_text, plan};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct Servers {
    jellyfin: MockServer,
    seerr: MockServer,
}

impl Servers {
    async fn start() -> Self {
        Servers { jellyfin: MockServer::start().await, seerr: MockServer::start().await }
    }

    fn client(&self) -> Client {
        let device = DeviceInfo { client: "test".into(), device: "test".into(), device_id: "test".into(), version: "1".into() };
        let session = Session { access_token: "t".into(), user_id: "u".into(), user_name: "demo".into(), server_id: "s".into() };
        Client::new(&self.jellyfin.uri(), device).unwrap().with_session(session)
    }

    fn seerr(&self) -> seerr::Client {
        seerr::Client::new(&self.seerr.uri(), "key").unwrap()
    }

    /// The movie as Jellyfin has it.
    async fn movie(&self, can_delete: bool) {
        self.item(json!({ "Id": "m1", "Type": "Movie", "Name": "Big", "CanDelete": can_delete, "ProviderIds": { "Tmdb": "7" } })).await;
    }

    async fn item(&self, item: Value) {
        let at = format!("/Items/{}", item["Id"].as_str().unwrap());
        let answer = ResponseTemplate::new(200).set_body_json(item);
        Mock::given(method("GET")).and(path(at)).respond_with(answer).mount(&self.jellyfin).await;
    }

    /// The movie as Seerr has it, `jellyfin_id` being the item it names.
    async fn on_seerr(&self, jellyfin_id: &str) {
        let info = json!({ "id": 12, "status": 5, "jellyfinMediaId": jellyfin_id, "externalServiceId": 3 });
        let answer = ResponseTemplate::new(200).set_body_json(json!({ "id": 7, "title": "Big", "mediaInfo": info }));
        Mock::given(method("GET")).and(path("/api/v1/movie/7")).respond_with(answer).mount(&self.seerr).await;
    }

    async fn delete_answers(&self, seerr: u16, jellyfin: u16) {
        for (server, at, status) in [(&self.seerr, "/api/v1/media/12/file", seerr), (&self.jellyfin, "/Items/m1", jellyfin)] {
            Mock::given(method("DELETE")).and(path(at)).respond_with(ResponseTemplate::new(status)).mount(server).await;
        }
    }

    async fn job(&self) -> Job {
        plan(&self.client(), Some(&self.seerr()), "m1").await.unwrap().choices.remove(0).job
    }

    /// The deletes that were sent: Seerr's, Jellyfin's.
    async fn deleted(&self) -> (usize, usize) {
        let count = async |s: &MockServer| {
            s.received_requests().await.unwrap().iter().filter(|r| r.method.as_str() == "DELETE").count()
        };
        (count(&self.seerr).await, count(&self.jellyfin).await)
    }
}

#[tokio::test]
async fn a_title_in_radarr_is_deleted_there_and_in_jellyfin() {
    let s = Servers::start().await;
    s.movie(true).await;
    s.on_seerr("m1").await;
    s.delete_answers(204, 204).await;
    let plan = plan(&s.client(), Some(&s.seerr()), "m1").await.unwrap();
    assert!(plan.choices[0].text.ends_with("The movie also leaves Radarr, so it isn't downloaded again."));
    // Asking deletes nothing.
    assert_eq!(s.deleted().await, (0, 0));
    let done = carry_out(&s.client(), Some(&s.seerr()), &plan.choices[0].job).await;
    assert_eq!(done, Ok(Done::Gone));
    assert_eq!(s.deleted().await, (1, 1));
}

#[tokio::test]
async fn without_jellyfins_permission_nothing_is_deleted() {
    let s = Servers::start().await;
    s.movie(false).await;
    s.on_seerr("m1").await;
    s.delete_answers(204, 204).await;
    let refused = plan(&s.client(), Some(&s.seerr()), "m1").await.unwrap_err();
    assert_eq!(refused, "Your Jellyfin account isn't allowed to delete Big.");

    // Also when it was taken away after the question.
    let before = Servers::start().await;
    before.movie(true).await;
    before.on_seerr("m1").await;
    let job = before.job().await;
    let e = carry_out(&s.client(), Some(&s.seerr()), &job).await.unwrap_err();
    assert_eq!(e, "Couldn't delete Big from the server: your Jellyfin account isn't allowed to");
    assert_eq!(s.deleted().await, (0, 0));
}

#[tokio::test]
async fn what_seerr_refuses_stays_in_jellyfin() {
    let s = Servers::start().await;
    s.movie(true).await;
    s.on_seerr("m1").await;
    s.delete_answers(403, 204).await;
    let job = s.job().await;
    let e = carry_out(&s.client(), Some(&s.seerr()), &job).await.unwrap_err();
    assert_eq!(e, "Couldn't delete Big from the server: your Seerr account isn't allowed to");
    assert_eq!(s.deleted().await, (1, 0));
    // Disconnected since: it would only be gone from Jellyfin.
    assert!(carry_out(&s.client(), None, &job).await.is_err());
    assert_eq!(s.deleted().await, (1, 0));
}

#[tokio::test]
async fn an_answer_that_takes_too_long_isnt_a_no() {
    let s = Servers::start().await;
    s.movie(true).await;
    s.on_seerr("m1").await;
    s.delete_answers(504, 204).await;
    let e = carry_out(&s.client(), Some(&s.seerr()), &s.job().await).await.unwrap_err();
    assert_eq!(e, "Seerr didn't say whether Big is deleted. Look again in a few minutes");
    assert_eq!(s.deleted().await, (1, 0));
}

#[tokio::test]
async fn files_radarr_deleted_can_leave_jellyfin_behind() {
    let s = Servers::start().await;
    s.movie(true).await;
    s.on_seerr("m1").await;
    s.delete_answers(204, 500).await;
    let job = s.job().await;
    let done = carry_out(&s.client(), Some(&s.seerr()), &job).await.unwrap();
    assert_eq!(done, Done::StillListed);
    assert_eq!(done_text(&job, done), "Radarr deleted Big. Jellyfin lists it until its next scan");
}

#[tokio::test]
async fn another_jellyfins_title_is_only_deleted_here() {
    let s = Servers::start().await;
    s.movie(true).await;
    s.on_seerr("elsewhere").await;
    s.delete_answers(204, 204).await;
    let job = s.job().await;
    assert_eq!(carry_out(&s.client(), Some(&s.seerr()), &job).await, Ok(Done::Gone));
    assert_eq!(s.deleted().await, (0, 1));
}

#[tokio::test]
async fn an_episode_never_takes_its_show_out_of_sonarr() {
    let s = Servers::start().await;
    s.item(json!({
        "Id": "m1", "Type": "Episode", "Name": "One", "SeriesName": "Show", "SeriesId": "s1", "CanDelete": true,
        "ParentIndexNumber": 1, "IndexNumber": 1, "ProviderIds": { "Tmdb": "7" }
    }))
    .await;
    s.on_seerr("m1").await;
    s.delete_answers(204, 204).await;
    let job = s.job().await;
    assert_eq!(carry_out(&s.client(), Some(&s.seerr()), &job).await, Ok(Done::Gone));
    assert_eq!(s.deleted().await, (0, 1));
    assert!(s.seerr.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn what_is_gone_already_counts_as_deleted() {
    let s = Servers::start().await;
    s.movie(true).await;
    s.on_seerr("m1").await;
    let job = s.job().await;
    let empty = Servers::start().await;
    assert_eq!(carry_out(&empty.client(), Some(&empty.seerr()), &job).await, Ok(Done::Gone));
    assert_eq!(empty.deleted().await, (0, 0));
}
