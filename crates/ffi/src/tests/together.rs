//! Watch Together: what the app hears of a group, and two apps in step on a
//! real server.
//!
//! The live test runs only when `JELLYFIN_TEST_URL` is set (see
//! `scripts/dev-jellyfin.sh`), as SyncPlay is mostly the server's doing.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use jellyfin::SocketMessage;
use kuragari_core::together::line::Host as _;
use serde_json::{Value, json};

use super::{answer, fresh, launch, server, signed_in};
use crate::{GroupAct, Kuragari, Together, TogetherListener, WatchState};

/// A player that only keeps the time, and what the app was told.
#[derive(Default)]
struct Player(Mutex<Seat>);

#[derive(Default)]
struct Seat {
    group: Option<Together>,
    said: Vec<String>,
    /// The title in it, and since when it loads.
    title: Option<(String, Instant)>,
    loaded: bool,
    at: f64,
    since: Option<Instant>,
    rate: f64,
    /// How often it heard of changes on another device.
    elsewhere: u32,
    /// What it has still to say it did.
    acted: u32,
}

impl Seat {
    fn position(&self) -> f64 {
        self.at + self.since.map_or(0.0, |t| t.elapsed().as_secs_f64() * self.rate)
    }

    fn does(&mut self, act: GroupAct) {
        self.at = self.position();
        self.since = self.since.map(|_| Instant::now());
        match act {
            GroupAct::Seek { seconds } | GroupAct::Jump { seconds } => self.at = seconds,
            GroupAct::Play => self.since = Some(Instant::now()),
            GroupAct::Pause => self.since = None,
            GroupAct::Rate { rate } => self.rate = rate,
        }
    }
}

impl Player {
    fn seat(&self) -> MutexGuard<'_, Seat> {
        self.0.lock().expect("seat")
    }
}

impl TogetherListener for Player {
    fn changed(&self, group: Option<Together>) {
        self.seat().group = group;
    }

    fn said(&self, message: String, _: bool, _: bool) {
        self.seat().said.push(message);
    }

    fn play(&self, id: String, seconds: f64) {
        let mut seat = self.seat();
        *seat = Seat {
            title: Some((id, Instant::now())),
            at: seconds,
            rate: 1.0,
            group: seat.group.take(),
            said: std::mem::take(&mut seat.said),
            acted: seat.acted,
            ..Seat::default()
        };
    }

    fn changed_elsewhere(&self) {
        self.seat().elsewhere += 1;
    }

    fn stop(&self) {
        self.seat().title = None;
    }

    fn act(&self, acts: Vec<GroupAct>) {
        let mut seat = self.seat();
        acts.into_iter().for_each(|a| seat.does(a));
        seat.acted += 1;
    }
}

fn joined(group: &str, state: &str, names: &[&str]) -> Value {
    json!({ "MessageType": "SyncPlayGroupUpdate", "Data": {
        "GroupId": group, "Type": "GroupJoined",
        "Data": { "GroupId": group, "GroupName": "Friday", "State": state, "Participants": names }
    } })
}

fn update(kind: &str, data: Value) -> Value {
    json!({ "MessageType": "SyncPlayGroupUpdate", "Data": { "GroupId": "g", "Type": kind, "Data": data } })
}

fn hears(app: &Kuragari, message: Value) {
    app.inner.heard(SocketMessage::parse(&message.to_string()).expect("message"));
}

fn queue(item: &str, reason: &str) -> Value {
    update("PlayQueue", json!({
        "Reason": reason, "LastUpdate": "2026-01-01T00:00:00Z", "PlayingItemIndex": 0, "StartPositionTicks": 50_000_000,
        "IsPlaying": false, "Playlist": [{ "ItemId": item, "PlaylistItemId": "p1" }]
    }))
}

#[tokio::test]
async fn the_app_hears_of_its_group_and_what_to_play() {
    let (server, app) = signed_in().await;
    answer(&server, "GET", "/Items/film", json!({ "Id": "film", "Name": "Alfa", "Type": "Movie" })).await;
    let player = Arc::new(Player::default());
    app.start_together(player.clone());

    hears(&app, joined("g", "Idle", &["kim", "demo"]));
    let group = player.seat().group.clone().expect("group");
    assert_eq!((group.name.as_str(), group.state, group.plays_here), ("Friday", WatchState::Idle, false));
    assert_eq!(group.members[0].name, "demo (you)");
    assert_eq!(player.seat().said, ["Joined Friday"]);

    hears(&app, queue("film", "NewPlaylist"));
    let at = |p: &Player| p.seat().title.as_ref().map(|(id, _)| id.clone());
    assert_eq!((at(&player).as_deref(), player.seat().at), (Some("film"), 5.0));
    assert!(player.seat().group.as_ref().is_some_and(|g| g.plays_here));
    for _ in 0..50 {
        if player.seat().group.as_ref().is_some_and(|g| g.now_playing == "Alfa") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(player.seat().group.as_ref().map(|g| g.now_playing.clone()).as_deref(), Some("Alfa"));

    assert!(app.group_plays("film".into()) && !app.group_plays("other".into()));
    app.step_out();
    assert!(player.seat().group.as_ref().is_some_and(|g| g.is_out));
    app.pause_group(false);
    assert!(player.seat().group.as_ref().is_some_and(|g| !g.is_out), "Play comes back to the group");
    app.group_player_closed(true);
    assert!(player.seat().group.as_ref().is_some_and(|g| !g.plays_here && g.can_watch));
    assert!(player.seat().said.last().is_some_and(|s| s.starts_with("The group goes on without you")));

    hears(&app, update("GroupLeft", json!("g")));
    assert_eq!(player.seat().group, None);
    assert_eq!(player.seat().said.last().map(String::as_str), Some("You left the group"));

    // Signing out takes the group along.
    hears(&app, joined("g", "Idle", &["demo"]));
    app.sign_out().await.expect("sign out");
    assert_eq!(player.seat().group, None);
}

#[tokio::test]
async fn a_late_answer_about_the_last_sign_in_leaves_the_group_alone() {
    let server = server().await;
    let (app, player) = seated(&server.uri()).await;
    let session = app.inner.client().expect("signed in").session().expect("a session");
    let late = jellyfin::Client::new(&server.uri(), app.inner.device.clone()).expect("client");
    late.set_session(Some(jellyfin::Session { access_token: "of the last one".into(), ..session }));
    hears(&app, joined("g", "Idle", &["demo"]));
    assert!(player.seat().group.is_some());
    app.inner.expired(&late).await;
    assert!(player.seat().group.is_some(), "that one is over already");
    assert!(app.inner.client().is_ok());
}

/// One app with its player running.
async fn seated(url: &str) -> (Arc<Kuragari>, Arc<Player>) {
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    app.sign_in(url.into(), "demo".into(), "demo".into()).await.expect("sign in");
    let player = Arc::new(Player::default());
    app.start_together(player.clone());
    let (a, p) = (app.clone(), player.clone());
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(100)).await;
            for _ in 0..std::mem::take(&mut p.seat().acted) {
                a.group_acted();
            }
            let (loads, look) = {
                let mut seat = p.seat();
                let Some((_, since)) = seat.title.as_ref() else { continue };
                if since.elapsed() < Duration::from_millis(400) {
                    continue;
                }
                let loads = !std::mem::replace(&mut seat.loaded, true);
                (loads, (seat.position(), seat.since.is_none()))
            };
            if loads {
                a.group_file_loaded();
            }
            for act in a.group_tick(look.0, look.1, false, false) {
                p.seat().does(act);
            }
        }
    });
    (app, player)
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(15), "{what} never happened");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Passes connections on to `url` until they are cut.
async fn wire(url: &str) -> (String, tokio::sync::watch::Sender<u32>) {
    let there = url.trim_start_matches("http://").trim_end_matches('/').to_owned();
    let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = format!("http://{}", door.local_addr().expect("address"));
    let (cut, cuts) = tokio::sync::watch::channel(0);
    tokio::spawn(async move {
        while let Ok((mut here, _)) = door.accept().await {
            let (there, mut cuts) = (there.clone(), cuts.clone());
            cuts.mark_unchanged();
            tokio::spawn(async move {
                let Ok(mut there) = tokio::net::TcpStream::connect(there).await else { return };
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut here, &mut there) => {}
                    _ = cuts.changed() => {}
                }
            });
        }
    });
    (address, cut)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mark_on_one_device_is_heard_of_on_the_other() {
    let Ok(url) = std::env::var("JELLYFIN_TEST_URL") else {
        eprintln!("JELLYFIN_TEST_URL not set; skipping live test");
        return;
    };
    let (address, cut) = wire(&url).await;
    let ((ada, screen), (kim, tv)) = (seated(&address).await, seated(&url).await);
    let film = kim.search("Another Test Movie".into()).await.expect("search").first().expect("film").id.clone();
    let told = |p: &Player| std::mem::take(&mut p.seat().elsewhere);
    // Without any group: signing in is enough.
    tokio::time::sleep(Duration::from_secs(2)).await;
    told(&screen);
    told(&tv);
    ada.set_played(film.clone(), true, 0).await.expect("mark");
    until("kim hears", || told(&tv) == 1).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(told(&screen), 0, "it was marked there");

    // What was missed without a connection may be anything.
    cut.send_modify(|n| *n += 1);
    until("ada asks again", || told(&screen) == 1).await;
    // Not taken for the mark made here.
    tokio::time::sleep(Duration::from_secs(4)).await;
    kim.set_played(film, false, 0).await.expect("reset");
    until("ada hears", || told(&screen) == 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_connection_comes_back_to_the_group() {
    let Ok(url) = std::env::var("JELLYFIN_TEST_URL") else {
        eprintln!("JELLYFIN_TEST_URL not set; skipping live test");
        return;
    };
    let (address, cut) = wire(&url).await;
    let ((ada, screen), (kim, tv)) = (seated(&address).await, seated(&url).await);
    let film = kim.search("Big Test Movie".into()).await.expect("search").first().expect("film").id.clone();
    let plays = |p: &Player| p.seat().since.is_some();
    kim.create_group("Lost and found".into(), None, 0.0).await.expect("create");
    let id = tv.seat().group.as_ref().expect("in it").id.clone();
    ada.join_group(id.clone()).await.expect("join");
    kim.play_for_group(film, true).await.expect("play");
    until("playing", || plays(&screen) && plays(&tv)).await;

    cut.send_modify(|n| *n += 1);
    // The server has to notice too, and the group goes on or waits for Ada.
    tokio::time::sleep(Duration::from_secs(4)).await;
    until("both playing", || plays(&screen) && plays(&tv)).await;
    until("in step", || (screen.seat().position() - tv.seat().position()).abs() < 0.3).await;
    let members = || kim.watch_groups();
    let group = members().await.expect("list").into_iter().find(|g| g.id == id).expect("still there");
    assert_eq!(group.state, WatchState::Playing);
    // A pause reaches Ada again.
    kim.pause_group(true);
    until("the pause", || !plays(&screen) && !plays(&tv)).await;
    assert_eq!(screen.seat().group.as_ref().map(|g| g.id.clone()), Some(id));
    assert!(!screen.seat().said.iter().any(|s| s == "You left the group"), "{:?}", screen.seat().said);
    let back = tv.seat().said.iter().filter(|s| s.ends_with("joined the group")).count();
    assert_eq!(back, 2, "the connection was never lost: {:?}", tv.seat().said);
    for app in [ada, kim] {
        app.leave_group().await.expect("leave");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_apps_stay_in_step() {
    let Ok(url) = std::env::var("JELLYFIN_TEST_URL") else {
        eprintln!("JELLYFIN_TEST_URL not set; skipping live test");
        return;
    };
    let ((ada, screen), (kim, tv)) = (seated(&url).await, seated(&url).await);
    let film = ada.search("Big Test Movie".into()).await.expect("search").first().expect("film").id.clone();
    let plays = |p: &Player| p.seat().since.is_some();
    let apart = || (screen.seat().position() - tv.seat().position()).abs();

    ada.create_group("  ".into(), None, 0.0).await.expect("create");
    let id = screen.seat().group.as_ref().expect("in it").id.clone();
    assert_eq!(screen.seat().group.as_ref().expect("in it").name, "demo's group");
    let listed = kim.watch_groups().await.expect("list");
    assert!(listed.iter().any(|g| g.id == id && g.state == WatchState::Idle));
    kim.join_group(id.clone()).await.expect("join");
    let gone = kim.join_group("00000000000000000000000000000000".into()).await;
    assert!(gone.is_err_and(|e| e.to_string().contains("no longer exists")));

    ada.play_for_group(film, true).await.expect("play");
    until("playing", || plays(&screen) && plays(&tv)).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(apart() < 0.3, "{} apart", apart());

    kim.seek_group(20.0);
    until("the seek", || plays(&screen) && plays(&tv) && screen.seat().position() >= 20.0 && tv.seat().position() >= 20.0).await;
    kim.toggle_group(false);
    until("the pause", || !plays(&screen) && !plays(&tv)).await;
    assert!(apart() < 0.3, "{} apart", apart());

    // Ada's phone rings: Kim watches on, and Ada catches up.
    kim.toggle_group(true);
    until("playing again", || plays(&screen) && plays(&tv)).await;
    ada.step_out();
    screen.seat().does(GroupAct::Pause);
    let left = tv.seat().position();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(plays(&tv) && tv.seat().position() > left + 2.0, "the group waited");
    ada.pause_group(false);
    until("back", || plays(&screen) && apart() < 0.3).await;

    // Closed and opened again.
    ada.group_player_closed(false);
    screen.stop();
    assert!(screen.seat().group.as_ref().is_some_and(|g| g.can_watch));
    ada.watch_group();
    until("back again", || plays(&screen) && plays(&tv) && apart() < 0.3).await;

    kim.leave_group().await.expect("leave");
    assert_eq!(tv.seat().group, None);
    until("one member", || screen.seat().said.iter().any(|s| s.ends_with("left the group"))).await;
    ada.leave_group().await.expect("leave");
    assert_eq!(screen.seat().group, None);
}
