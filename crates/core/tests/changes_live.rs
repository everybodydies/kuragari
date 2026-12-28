//! What is watched on one device shows on another, against a real Jellyfin
//! server.
//!
//! Skipped unless `JELLYFIN_TEST_URL` is set. Start the dev server with
//! `scripts/dev-jellyfin.sh`, then:
//!
//! ```sh
//! JELLYFIN_TEST_URL=http://localhost:8096 cargo test -p kuragari-core --test changes_live
//! ```

use std::sync::Arc;
use std::time::Duration;

use jellyfin::{Client, DeviceInfo, ItemKind, ItemsQuery, SocketMessage};
use kuragari_core::together::line::{self, Host, Line};
use tokio::runtime::Handle;
use tokio::sync::mpsc;

struct App {
    rt: Handle,
    line: Line,
    client: Client,
    told: mpsc::UnboundedSender<()>,
}

impl Host for App {
    fn rt(&self) -> &Handle {
        &self.rt
    }
    fn line(&self) -> &Line {
        &self.line
    }
    fn client(&self) -> Option<Client> {
        Some(self.client.clone())
    }
    fn heard(self: &Arc<Self>, _: SocketMessage) {}
    fn changed_elsewhere(self: &Arc<Self>) {
        let _ = self.told.send(());
    }
    fn reconnected(self: &Arc<Self>) {}
    fn signed_out(self: &Arc<Self>) {}
}

async fn sign_in(url: &str, name: &str) -> Client {
    let device = DeviceInfo {
        client: "kuragari-tests".into(),
        version: "0.1.0".into(),
        device: format!("changes test {name}"),
        device_id: format!("kuragari-it-changes-{name}"),
    };
    let client = Client::new(url, device).expect("client");
    let user = std::env::var("JELLYFIN_TEST_USER").unwrap_or_else(|_| "demo".into());
    let password = std::env::var("JELLYFIN_TEST_PASSWORD").unwrap_or_else(|_| "demo".into());
    client.authenticate_by_name(&user, &password).await.expect("sign in");
    client
}

#[tokio::test]
async fn hears_what_other_devices_do_and_not_what_it_does_itself() {
    let Some(url) = std::env::var("JELLYFIN_TEST_URL").ok().filter(|s| !s.is_empty()) else {
        eprintln!("JELLYFIN_TEST_URL not set; skipping");
        return;
    };
    let (here, there) = (sign_in(&url, "here").await, sign_in(&url, "there").await);
    let episodes = here.items(&ItemsQuery::new().recursive(true).types([ItemKind::Episode])).await.expect("episodes").items;
    let (one, other) = (&episodes[0].id, &episodes[4].id);
    let (told, mut hears) = mpsc::unbounded_channel();
    let app = Arc::new(App { rt: Handle::current(), line: Line::default(), client: here.clone(), told });
    line::connect(&app).await.expect("connected");

    // Stopped on the other device.
    let playback = there.playback_info(one).await.expect("playback");
    there.report_start(&playback.progress(0.0, false)).await.expect("start");
    there.report_stopped(&playback.progress(20.0, false)).await.expect("stop");
    tokio::time::timeout(Duration::from_secs(5), hears.recv()).await.expect("hears of the stop");

    // Marked here, in all the ways there are: nothing new.
    tokio::time::sleep(Duration::from_secs(3)).await;
    while hears.try_recv().is_ok() {}
    here.mark_played(other).await.expect("mark");
    here.update_user_data(other, 0, Some(false), None).await.expect("unmark");
    let playback = here.playback_info(other).await.expect("playback");
    here.report_start(&playback.progress(0.0, false)).await.expect("start");
    here.report_stopped(&playback.progress(20.0, false)).await.expect("stop");
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(hears.try_recv().is_err(), "told of its own changes");

    there.mark_unplayed(one).await.expect("reset");
    here.mark_unplayed(other).await.expect("reset");
}
