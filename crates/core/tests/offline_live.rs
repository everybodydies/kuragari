//! What is watched without the server, sent to a real Jellyfin once it is
//! back, while another device watched on.
//!
//! Skipped unless `JELLYFIN_TEST_URL` is set. Start the dev server with
//! `scripts/dev-jellyfin.sh`, then:
//!
//! ```sh
//! JELLYFIN_TEST_URL=http://localhost:8096 cargo test -p kuragari-core --test offline_live
//! ```

use jellyfin::{Client, DeviceInfo, Item, ItemKind, ItemsQuery, MediaSource, TICKS_PER_SECOND};
use kuragari_core::downloads::Downloads;
use kuragari_core::marking::unmark;

async fn sign_in(url: &str, name: &str) -> Client {
    let device = DeviceInfo {
        client: "kuragari-tests".into(),
        version: "0.1.0".into(),
        device: format!("offline test {name}"),
        device_id: format!("kuragari-it-offline-{name}"),
    };
    let client = Client::new(url, device).expect("client");
    let user = std::env::var("JELLYFIN_TEST_USER").unwrap_or_else(|_| "demo".into());
    let password = std::env::var("JELLYFIN_TEST_PASSWORD").unwrap_or_else(|_| "demo".into());
    client.authenticate_by_name(&user, &password).await.expect("sign in");
    client
}

/// (watched, position in seconds, plays)
async fn state(client: &Client, id: &str) -> (bool, i64, u32) {
    let u = client.item(id).await.expect("item").user_data.expect("user data");
    (u.played, u.playback_position_ticks / TICKS_PER_SECOND, u.play_count)
}

#[tokio::test]
async fn what_was_watched_without_the_server_arrives_and_harms_nothing() {
    let Some(url) = std::env::var("JELLYFIN_TEST_URL").ok().filter(|s| !s.is_empty()) else {
        eprintln!("JELLYFIN_TEST_URL not set; skipping live test");
        return;
    };
    let (phone, tv) = tokio::join!(sign_in(&url, "phone"), sign_in(&url, "tv"));
    let account = phone.session().map(|s| (s.server_id, s.user_id)).expect("signed in");
    let query = ItemsQuery { include_item_types: vec![ItemKind::Episode], recursive: Some(true), ..Default::default() };
    let episodes = phone.items(&query).await.expect("episodes").items;
    let [half, further, seen, ..] = episodes.as_slice() else { panic!("three episodes to watch") };
    for e in [half, further, seen] {
        phone.mark_unplayed(&e.id).await.expect("fresh");
    }

    // Closed here while the server was gone.
    let list = Downloads::default();
    let stop = |item: &Item, seconds: i64, finished: bool| {
        let source = MediaSource { id: item.id.clone(), ..Default::default() };
        let at = jellyfin::syncplay::time_now();
        assert!(list.keep_streamed(item, &source, seconds * TICKS_PER_SECOND, finished, at, &account));
        list.stop_reported(&item.id, Some(&account), seconds * TICKS_PER_SECOND, finished, false);
    };
    stop(half, 12, false);
    stop(seen, 0, true);
    stop(further, 5, false);
    // The other device plays that one afterwards, beyond what clocks differ by.
    let later = kuragari_core::dates::text(store::unix_now() + 600).expect("date");
    tv.update_user_data(&further.id, 25 * TICKS_PER_SECOND, None, Some(&later)).await.expect("played on");

    let sent = list.send_progress(&phone, &account).await;
    assert_eq!((sent.count, sent.theirs().count()), (2, 1));
    assert!(!list.has_unsent(&account));
    assert_eq!(state(&tv, &half.id).await, (false, 12, 0));
    assert_eq!(state(&tv, &seen.id).await, (true, 0, 1));
    assert_eq!(state(&tv, &further.id).await.1, 25, "the other device got further");
    // Nothing goes out twice.
    assert_eq!(list.send_progress(&phone, &account).await.count, 0);

    // Unwatched by hand: that it was played once stays.
    unmark(&tv, &seen.id).await.expect("unwatched");
    let now = phone.item(&seen.id).await.expect("item").user_data.expect("user data");
    assert_eq!((now.played, now.play_count), (false, 1));
    assert!(now.last_played_date.is_some());
    for e in [half, further, seen] {
        phone.mark_unplayed(&e.id).await.expect("as before");
    }
}
