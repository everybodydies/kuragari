//! The intro and credits markers of downloads the server had none for yet, as
//! is usual for an episode that was auto-downloaded: it is still to be looked
//! through there.

use super::server::is_away;
use super::*;

/// Seconds until a download without markers is first asked about again.
const FIRST_WAIT: i64 = 60 * 60;

/// The longest wait: some titles never get any.
const LONGEST_WAIT: i64 = 30 * 24 * 60 * 60;

pub(super) fn to_save(found: Vec<jellyfin::MediaSegment>) -> Vec<SavedSegment> {
    found.into_iter().map(|s| SavedSegment { kind: segment_kind_str(s.kind).into(), start: s.start_secs, end: s.end_secs }).collect()
}

impl Entry {
    /// The id to ask for the markers it lacks. `None`: it has some, or the
    /// server has another cut now, which they would be of.
    fn lacks_markers(&self) -> Option<&str> {
        let fits = self.newer.as_ref().is_none_or(|n| n.same_cut);
        let lacks = self.state == State::Done && !self.removed && self.segments.is_empty() && fits;
        let source = self.source_id().filter(|_| lacks)?;
        Some(crate::versions::file_id(&self.item, source))
    }

    fn markers_due(&self, now: i64) -> bool {
        // Unless the clock was set back.
        !(0..self.markers_wait).contains(&(now - self.markers_asked))
    }

    /// The file is new, and the server may still be looking through it.
    pub(super) fn asked_for_markers(&mut self, now: i64) {
        (self.markers_asked, self.markers_wait) = (now, FIRST_WAIT);
    }
}

impl Downloads {
    /// Gets the markers for the finished downloads of `account` that have none.
    /// Whether the list is to be saved. `go_on`: whether the server is still
    /// there to be asked.
    pub async fn fill_markers(&self, client: &Client, account: &Account, now: i64, go_on: impl Fn() -> bool) -> bool {
        let due: Vec<(String, String)> = self
            .with_entries(|es| {
                let due = es.iter().filter(|e| e.belongs_to(account) && e.markers_due(now));
                due.filter_map(|e| Some((e.id.clone(), e.lacks_markers()?.to_owned()))).collect()
            })
            .unwrap_or_default();
        let mut changed = false;
        for (id, file) in due {
            if !go_on() {
                break;
            }
            let found = match client.media_segments(&file).await {
                Ok(found) => Some(to_save(found)),
                Err(e) => {
                    log::debug!("markers of {id}: {e}");
                    if is_away(client, &e).await {
                        break;
                    }
                    None
                }
            };
            changed |= self.with_entries(|es| {
                // Deleted or downloaded again meanwhile, it isn't this one's.
                let Some(e) = es.iter_mut().find(|e| e.id == id && e.lacks_markers() == Some(&file)) else { return false };
                e.markers_asked = now;
                e.markers_wait = match found {
                    // Some titles never get any, so it asks less and less.
                    Some(found) => {
                        e.segments = found;
                        (e.markers_wait * 2).clamp(FIRST_WAIT, LONGEST_WAIT)
                    }
                    // That tells nothing about the title.
                    None => e.markers_wait.max(FIRST_WAIT),
                };
                true
            }) == Some(true);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const HOUR: i64 = 60 * 60;

    fn account() -> Account {
        ("server".into(), "me".into())
    }

    async fn server() -> (MockServer, Client) {
        let server = MockServer::start().await;
        let device = jellyfin::DeviceInfo { client: "test".into(), device: "test".into(), device_id: "test".into(), version: "1".into() };
        let session = jellyfin::Session { server_id: "server".into(), user_id: "me".into(), access_token: "t".into(), ..Default::default() };
        let client = Client::new(&server.uri(), device).unwrap().with_session(session);
        (server, client)
    }

    fn finished(id: &str) -> Entry {
        let (server_id, user_id) = account();
        Entry {
            id: id.into(),
            item: Item { id: id.into(), kind: ItemKind::Episode, ..Item::default() },
            state: State::Done,
            media_source: Some(MediaSource { id: id.into(), ..MediaSource::default() }),
            added: 1_000_000,
            markers_asked: 1_000_010,
            markers_wait: FIRST_WAIT,
            server_id,
            user_id,
            ..Entry::default()
        }
    }

    fn list(entries: Vec<Entry>) -> Downloads {
        Downloads::new((entries, Vec::new()), Default::default())
    }

    async fn has_markers(server: &MockServer) {
        let body = serde_json::json!({ "Items": [{ "Id": "x", "ItemId": "e", "Type": "Intro", "StartTicks": 100_000_000, "EndTicks": 900_000_000 }], "TotalRecordCount": 1 });
        Mock::given(path("/MediaSegments/e")).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(server).await;
    }

    #[tokio::test]
    async fn markers_made_after_the_download_are_saved_with_it() {
        let (server, client) = server().await;
        has_markers(&server).await;
        let has = SavedSegment { kind: "credits".into(), start: 1.0, end: 2.0 };
        let rest = [
            Entry { user_id: "someone".into(), ..finished("another") },
            Entry { segments: vec![has], ..finished("has") },
            Entry { newer: Some(Newer::default()), ..finished("replaced") },
            Entry { state: State::Queued, ..finished("queued") },
        ];
        let list = list([finished("e")].into_iter().chain(rest).collect());
        let at = 1_000_000 + 2 * HOUR;
        assert!(!list.fill_markers(&client, &account(), at, || false).await);
        assert!(list.fill_markers(&client, &account(), at, || true).await);
        let saved = list.with_entry("e", |e| e.segments.clone()).unwrap();
        assert_eq!(saved, [SavedSegment { kind: "intro".into(), start: 10.0, end: 90.0 }]);
        assert!(!list.fill_markers(&client, &account(), at + 1000 * HOUR, || true).await, "it has them");
        assert_eq!(server.received_requests().await.unwrap().len(), 1, "only about the one that lacks them");
    }

    #[tokio::test]
    async fn one_that_never_gets_any_is_asked_about_less_and_less() {
        let (server, client) = server().await;
        let list = list(vec![finished("e")]);
        let mut now = 1_000_010;
        // Every 15 minutes for 60 days.
        for _ in 0..60 * 24 * 4 {
            now += HOUR / 4;
            list.fill_markers(&client, &account(), now, || true).await;
        }
        let asked = server.received_requests().await.unwrap().len();
        assert!((8..=14).contains(&asked), "{asked}");
    }

    #[tokio::test]
    async fn a_server_that_is_away_is_asked_again_soon() {
        let (server, client) = server().await;
        let away = Mock::given(path("/MediaSegments/e")).respond_with(ResponseTemplate::new(503)).mount_as_scoped(&server).await;
        let list = list(vec![finished("e"), finished("e2")]);
        let at = 1_000_000 + 2 * HOUR;
        assert!(!list.fill_markers(&client, &account(), at, || true).await);
        drop(away);
        has_markers(&server).await;
        assert!(list.fill_markers(&client, &account(), at + 1, || true).await);
        assert_eq!(list.with_entry("e", |e| e.segments.len()), Some(1));
    }

    #[tokio::test]
    async fn an_error_does_not_make_the_wait_longer() {
        let (server, client) = server().await;
        Mock::given(path("/MediaSegments/e")).respond_with(ResponseTemplate::new(500)).mount(&server).await;
        let info = serde_json::json!({ "Id": "server", "ServerName": "Home", "Version": "10.10.0" });
        Mock::given(path("/System/Info/Public")).respond_with(ResponseTemplate::new(200).set_body_json(info)).mount(&server).await;
        let list = list(vec![finished("e")]);
        for i in 1..=5 {
            list.fill_markers(&client, &account(), 1_000_010 + 2 * i * HOUR, || true).await;
        }
        assert_eq!(list.with_entry("e", |e| e.markers_wait), Some(FIRST_WAIT));
    }

    #[test]
    fn who_is_asked_about() {
        let e = finished("e");
        assert!(!e.markers_due(1_000_020), "it was just asked");
        assert!(Entry { markers_asked: 0, markers_wait: 0, ..e.clone() }.markers_due(1_000_020), "from before this was kept");
        let mut moved = e.clone();
        moved.move_to(Item { id: "new".into(), ..e.item.clone() });
        assert!(moved.markers_due(1_000_020), "its title has a new id");
        let with = |same_cut| Entry { newer: Some(Newer { source: "e".into(), same_cut, ..Newer::default() }), ..e.clone() };
        assert!(with(true).lacks_markers().is_some());
        assert!(with(false).lacks_markers().is_none(), "they are of another cut");
    }
}
