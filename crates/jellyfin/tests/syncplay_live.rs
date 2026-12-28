//! Watch Together (SyncPlay) against a real Jellyfin server, with two
//! clients in one group.
//!
//! Skipped unless `JELLYFIN_TEST_URL` is set. Start the dev server with
//! `scripts/dev-jellyfin.sh`, then:
//!
//! ```sh
//! JELLYFIN_TEST_URL=http://localhost:8096 cargo test -p jellyfin --test syncplay_live
//! ```

use std::time::Duration;

use jellyfin::syncplay::{CommandKind, GroupUpdate, PlayerState, QueueReason, TimeSync};
use jellyfin::{Client, DeviceInfo, ItemKind, ItemsQuery, Socket, SocketMessage, TICKS_PER_SECOND};

fn server_url() -> Option<String> {
    std::env::var("JELLYFIN_TEST_URL").ok().filter(|s| !s.is_empty())
}

async fn sign_in(url: &str, name: &str) -> Client {
    let client = Client::new(
        url,
        DeviceInfo {
            client: "kuragari-tests".into(),
            version: "0.1.0".into(),
            device: format!("syncplay test {name}"),
            device_id: format!("kuragari-it-syncplay-{name}"),
        },
    )
    .expect("client");
    let user = std::env::var("JELLYFIN_TEST_USER").unwrap_or_else(|_| "demo".into());
    let pw = std::env::var("JELLYFIN_TEST_PASSWORD").unwrap_or_else(|_| "demo".into());
    client.authenticate_by_name(&user, &pw).await.expect("sign in");
    client
}

/// Reads messages until `pick` returns something (10 s limit).
async fn wait_for<T>(socket: &mut Socket, what: &str, mut pick: impl FnMut(&SocketMessage) -> Option<T>) -> T {
    let found = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match socket.next().await {
                Some(Ok(m)) => {
                    if let Some(v) = pick(&m) {
                        return v;
                    }
                }
                Some(Err(e)) => panic!("socket error waiting for {what}: {e}"),
                None => panic!("socket closed waiting for {what}"),
            }
        }
    })
    .await;
    found.unwrap_or_else(|_| panic!("timed out waiting for {what}"))
}

fn command(kind: CommandKind) -> impl FnMut(&SocketMessage) -> Option<jellyfin::syncplay::Command> {
    move |m| match m {
        SocketMessage::SyncPlayCommand(c) if c.command == kind => Some(c.clone()),
        _ => None,
    }
}

#[tokio::test]
async fn two_clients_watch_together() {
    let Some(url) = server_url() else {
        eprintln!("JELLYFIN_TEST_URL not set; skipping");
        return;
    };
    let a = sign_in(&url, "a").await;
    let b = sign_in(&url, "b").await;
    // Leftovers from an earlier failed run.
    let _ = a.syncplay_leave().await;
    let _ = b.syncplay_leave().await;

    // Clock sync against the server (same machine: offset near 0).
    let mut clock = TimeSync::default();
    for _ in 0..3 {
        clock.add(a.time_sample().await.expect("time sample"));
    }
    assert!(clock.offset_ms().abs() < 2000.0, "offset {}", clock.offset_ms());

    let mut sa = a.connect_socket().await.expect("socket a");
    let mut sb = b.connect_socket().await.expect("socket b");

    // A creates a group.
    let name = "Kuragari syncplay test";
    a.syncplay_create(name).await.expect("create");
    let info = wait_for(&mut sa, "GroupJoined (a)", |m| match m {
        SocketMessage::SyncPlayGroupUpdate(GroupUpdate::GroupJoined(i)) => Some(i.clone()),
        _ => None,
    })
    .await;
    assert_eq!(info.group_name, name);
    let groups = b.syncplay_groups().await.expect("list");
    assert!(groups.iter().any(|g| g.group_id == info.group_id), "group not listed: {groups:?}");

    // B joins.
    b.syncplay_join(&info.group_id).await.expect("join");
    wait_for(&mut sb, "GroupJoined (b)", |m| match m {
        SocketMessage::SyncPlayGroupUpdate(GroupUpdate::GroupJoined(i)) => Some(i.group_id.clone()),
        _ => None,
    })
    .await;
    wait_for(&mut sa, "UserJoined (a)", |m| match m {
        SocketMessage::SyncPlayGroupUpdate(GroupUpdate::UserJoined(_)) => Some(()),
        _ => None,
    })
    .await;
    let info = a.syncplay_group(&info.group_id).await.expect("group");
    // One name per user (both clients are the same user here).
    assert!(!info.participants.is_empty());

    // A plays a movie for the group; both get the same queue.
    let movie = a
        .items(&ItemsQuery::new().types([ItemKind::Movie]).recursive(true).limit(1))
        .await
        .expect("items")
        .items
        .into_iter()
        .next()
        .expect("a movie; run scripts/dev-jellyfin.sh");
    a.syncplay_set_queue(std::slice::from_ref(&movie.id), 0, 0).await.expect("set queue");
    let queue_of = |m: &SocketMessage| match m {
        SocketMessage::SyncPlayGroupUpdate(GroupUpdate::PlayQueue(q)) if q.reason == QueueReason::NewPlaylist => {
            Some(q.clone())
        }
        _ => None,
    };
    let qa = wait_for(&mut sa, "PlayQueue (a)", queue_of).await;
    let qb = wait_for(&mut sb, "PlayQueue (b)", queue_of).await;
    let entry = qa.playing().expect("playing entry").clone();
    assert_eq!(entry.item_id.replace('-', ""), movie.id.replace('-', ""));
    assert_eq!(qb.playing().map(|e| &e.playlist_item_id), Some(&entry.playlist_item_id));

    // Both ready: the server unpauses everyone at a common time.
    let ready = |c: &TimeSync| PlayerState {
        when: c.server_now(),
        position_ticks: 0,
        is_playing: false,
        playlist_item_id: entry.playlist_item_id.clone(),
    };
    a.syncplay_ready(&ready(&clock)).await.expect("ready a");
    b.syncplay_ready(&ready(&clock)).await.expect("ready b");
    let ua = wait_for(&mut sa, "Unpause (a)", command(CommandKind::Unpause)).await;
    let ub = wait_for(&mut sb, "Unpause (b)", command(CommandKind::Unpause)).await;
    assert_eq!(ua.when, ub.when);
    assert_eq!(ua.playlist_item_id, entry.playlist_item_id);

    // B pauses: both are told to pause.
    tokio::time::sleep(Duration::from_millis(500)).await;
    b.syncplay_pause().await.expect("pause");
    wait_for(&mut sa, "Pause (a)", command(CommandKind::Pause)).await;
    wait_for(&mut sb, "Pause (b)", command(CommandKind::Pause)).await;

    // A seeks to 30 s: both are told to seek there.
    a.syncplay_seek(30 * TICKS_PER_SECOND).await.expect("seek");
    let seek = wait_for(&mut sb, "Seek (b)", command(CommandKind::Seek)).await;
    assert_eq!(seek.position_ticks, Some(30 * TICKS_PER_SECOND));

    a.syncplay_ping(clock.rtt_ms()).await.expect("ping");

    // Next / previous move the group through a two-item queue.
    let movies: Vec<String> = a
        .items(&ItemsQuery::new().types([ItemKind::Movie]).recursive(true).limit(2))
        .await
        .expect("items")
        .items
        .into_iter()
        .map(|i| i.id)
        .collect();
    if movies.len() == 2 {
        a.syncplay_set_queue(&movies, 0, 0).await.expect("set queue");
        let q = wait_for(&mut sb, "PlayQueue (2 items)", queue_of).await;
        let first = q.playing().expect("entry").playlist_item_id.clone();
        b.syncplay_next(&first).await.expect("next");
        let moved = |reason: QueueReason| {
            move |m: &SocketMessage| match m {
                SocketMessage::SyncPlayGroupUpdate(GroupUpdate::PlayQueue(q)) if q.reason == reason => Some(q.clone()),
                _ => None,
            }
        };
        let q = wait_for(&mut sa, "PlayQueue NextItem", moved(QueueReason::NextItem)).await;
        assert_eq!(q.playing_item_index, 1);
        let second = q.playing().expect("entry").playlist_item_id.clone();
        a.syncplay_previous(&second).await.expect("previous");
        let q = wait_for(&mut sb, "PlayQueue PreviousItem", moved(QueueReason::PreviousItem)).await;
        assert_eq!(q.playing_item_index, 0);
    }

    // B leaves, then A.
    b.syncplay_leave().await.expect("leave b");
    wait_for(&mut sb, "GroupLeft (b)", |m| match m {
        SocketMessage::SyncPlayGroupUpdate(GroupUpdate::GroupLeft(_)) => Some(()),
        _ => None,
    })
    .await;
    wait_for(&mut sa, "UserLeft (a)", |m| match m {
        SocketMessage::SyncPlayGroupUpdate(GroupUpdate::UserLeft(_)) => Some(()),
        _ => None,
    })
    .await;
    a.syncplay_leave().await.expect("leave a");
    sa.close().await;
    sb.close().await;
}

/// The socket answers the server's keep-alive requests and stays open past
/// the server's 60 s timeout. Slow, so it also needs `JELLYFIN_TEST_SLOW=1`.
#[tokio::test]
async fn socket_stays_open() {
    let Some(url) = server_url() else { return };
    if std::env::var("JELLYFIN_TEST_SLOW").is_err() {
        eprintln!("JELLYFIN_TEST_SLOW not set; skipping");
        return;
    }
    let a = sign_in(&url, "keepalive").await;
    let mut socket = a.connect_socket().await.expect("socket");
    let _ = a.syncplay_leave().await;
    // Nothing should close the socket for 75 s.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(75);
    loop {
        match tokio::time::timeout_at(deadline, socket.next()).await {
            Err(_) => break,
            Ok(Some(Ok(_))) => continue,
            Ok(other) => panic!("socket ended: {other:?}"),
        }
    }
    // Still usable: a group update arrives.
    a.syncplay_create("Kuragari keepalive test").await.expect("create");
    wait_for(&mut socket, "GroupJoined", |m| match m {
        SocketMessage::SyncPlayGroupUpdate(GroupUpdate::GroupJoined(_)) => Some(()),
        _ => None,
    })
    .await;
    a.syncplay_leave().await.expect("leave");
}
