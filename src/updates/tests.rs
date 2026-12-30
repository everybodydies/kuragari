use wiremock::matchers::{header_exists, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;

fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn tags_are_versions_with_a_v() {
    assert_eq!(version_of("v0.4.0"), Some(v("0.4.0")));
    assert_eq!(version_of("0.4.0-beta.1"), Some(v("0.4.0-beta.1")));
    for other in ["", "v", "nightly", "v0.4", "vv0.4.0"] {
        assert_eq!(version_of(other), None, "{other}");
    }
}

#[test]
fn only_a_newer_version_is_news() {
    let news = |newest: &str, running: &str| {
        Known { newest: Some(v(newest)), ..Known::default() }.news(&v(running)).is_some()
    };
    assert!(news("0.10.0", "0.9.0"));
    assert!(news("0.4.0", "0.4.0-beta.2"));
    assert!(news("0.4.0-beta.10", "0.4.0-beta.9"));
    assert!(!news("0.4.0", "0.4.0"));
    assert!(!news("0.3.0", "0.4.0"));
    assert!(!news("0.4.0-beta.1", "0.4.0"));
    assert!(!news("0.4.0-beta.1", "0.3.0"));
    assert!(Known::default().news(&v("0.1.0")).is_none());
}

#[test]
fn asks_once_a_day_and_after_the_clock_went_back() {
    let known = Known { asked: 1_000_000, ..Known::default() };
    assert!(!known.due(1_000_000));
    assert!(!known.due(1_000_000 + DAY - 1));
    assert!(known.due(1_000_000 + DAY));
    assert!(known.due(999_999));
    assert!(Known::default().due(1_000_000));
}

#[test]
fn what_is_known_outlives_a_restart() {
    let known = Known { asked: 5, newest: Some(v("0.4.0")), told: Some(v("0.4.0")), installs: true };
    let json = serde_json::to_string(&known).unwrap();
    assert_eq!(serde_json::from_str::<Known>(&json).unwrap(), known);
}

#[cfg(target_os = "linux")]
#[test]
fn only_an_appimage_of_the_users_own_updates_itself() {
    let of = |exe: &str, image: Option<&str>, mounted: Option<&str>| Copy::of(exe.into(), image.map(Into::into), mounted.map(Into::into), |_| false);
    let mounted = Some("/tmp/.mount_kuragaAbC");
    let inside = "/tmp/.mount_kuragaAbC/usr/bin/kuragari";
    let home = "/home/a/.local/bin/kuragari";
    assert_eq!(of(inside, Some(home), mounted), Copy::AppImage(home.into()));
    // A package may hold the program, or the whole AppImage.
    assert_eq!(of("/usr/bin/kuragari", None, None), Copy::Package);
    assert_eq!(of(inside, Some("/opt/kuragari/kuragari.AppImage"), mounted), Copy::Package);
    // Unless someone put it there themselves.
    let by_hand = |exe: &str, image: &str| Copy::of(exe.into(), Some(image.into()), mounted.map(Into::into), |_| true);
    assert_eq!(by_hand(inside, "/opt/kuragari.AppImage"), Copy::AppImage("/opt/kuragari.AppImage".into()));
    assert_eq!(by_hand("/usr/bin/kuragari", "/opt/term.AppImage"), Copy::Package);
    // Built from source, and started from the terminal of another AppImage.
    assert_eq!(of("/home/a/kuragari/target/release/kuragari", Some("/home/a/term.AppImage"), Some("/tmp/.mount_term")), Copy::Other);
    assert_eq!(of("/usr/local/bin/kuragari", None, None), Copy::Other);
    assert_eq!(of(home, Some(home), Some("")), Copy::Other);
}

fn updates(newest: &str, copy: Copy, step: Step) -> Updates {
    let known = Known { newest: Some(v(newest)), installs: true, ..Known::default() };
    Updates { running: v("0.3.0"), copy, http: reqwest::Client::new(), state: Mutex::new(State { known, step, refused: None, installed: None, looking: false, turned: None, fetching: None }) }
}

#[test]
fn the_row_says_where_the_new_version_stands() {
    let image = || Copy::AppImage("/home/a/kuragari".into());
    let row = |newest: &str, copy: Copy, step: Step| {
        let u = updates(newest, copy, step);
        let (version, step, note) = row(&u.state(), &u);
        (version.map(|v| v.to_string()).unwrap_or_default(), step, note)
    };
    let is = |version: &str, step, note: &str| (version.to_string(), step, note.to_string());
    assert_eq!(row("0.4.0", Copy::Other, Step::None), is("0.4.0", UpdateStep::Page, ""));
    assert_eq!(row("0.4.0", image(), Step::None), is("0.4.0", UpdateStep::Offer, ""));
    assert_eq!(row("0.3.0", image(), Step::None), is("", UpdateStep::Offer, ""));
    assert_eq!(row("0.4.0", image(), Step::Fetching(43)), is("0.4.0", UpdateStep::Fetching, "43%"));
    assert_eq!(row("0.4.0", image(), Step::Failed("No.".into())), is("0.4.0", UpdateStep::Failed, "No."));
    // No checksum: only for the browser.
    let mut u = updates("0.4.0", image(), Step::None);
    u.state.get_mut().unwrap().known.installs = false;
    assert_eq!(super::row(&u.state(), &u).1, UpdateStep::Page);
}

#[test]
fn a_refused_version_stays_refused_and_the_next_one_is_not() {
    let row = |newest: &str, step: Step| {
        let mut u = updates(newest, Copy::AppImage("/home/a/kuragari".into()), step);
        u.state.get_mut().unwrap().refused = Some(v("0.4.0"));
        let (_, step, note) = row(&u.state(), &u);
        (step, note)
    };
    let refused = (UpdateStep::Refused, file::Failed::Unsigned.to_string());
    assert_eq!(row("0.4.0", Step::Failed("Not signed.".into())), refused);
    // Tried again, and that was cancelled or broke off.
    assert_eq!(row("0.4.0", Step::Fetching(3)).0, UpdateStep::Fetching);
    assert_eq!(row("0.4.0", Step::None), refused);
    assert_eq!(row("0.4.0", Step::Failed("Offline.".into())), refused);
    assert_eq!(row("0.4.1", Step::None).0, UpdateStep::Offer);
}

#[test]
fn an_installed_version_is_not_forgotten_before_the_restart() {
    let row = |newest: &str, step: Step| {
        let mut u = updates(newest, Copy::AppImage("/home/a/kuragari".into()), step);
        u.state.get_mut().unwrap().installed = Some(v("0.4.0"));
        let (version, step, _) = row(&u.state(), &u);
        (version.unwrap().to_string(), step)
    };
    let is = |version: &str, step| (version.to_string(), step);
    assert_eq!(row("0.4.0", Step::None), is("0.4.0", UpdateStep::Installed));
    // Another one came out, and was then taken back.
    assert_eq!(row("0.5.0", Step::None), is("0.5.0", UpdateStep::Offer));
    assert_eq!(row("0.5.0", Step::Fetching(3)), is("0.5.0", UpdateStep::Fetching));
    assert_eq!(row("0.3.0", Step::Failed("No.".into())), is("0.4.0", UpdateStep::Installed));
}

#[test]
fn a_button_that_just_changed_waits_for_the_next_click() {
    let u = updates("0.4.0", Copy::Other, Step::None);
    let mut state = u.state();
    assert!(state.settled());
    state.turn(Step::Fetching(0));
    assert!(!state.settled());
    state.turned = Instant::now().checked_sub(SETTLE);
    assert!(state.settled());
}

// ----- GitHub's answer ----------------------------------------------------------------

async fn answer(response: ResponseTemplate) -> reqwest::Result<Option<Release>> {
    let server = MockServer::start().await;
    // GitHub refuses requests without a User-Agent.
    Mock::given(method("GET")).and(header_exists("user-agent")).respond_with(response).mount(&server).await;
    let http = reqwest::Client::builder().user_agent("kuragari/test").build().unwrap();
    newest(&http, &server.uri()).await
}

fn asset(name: &str, digest: Option<&str>) -> serde_json::Value {
    serde_json::json!({ "name": name, "browser_download_url": format!("https://github.com/{name}"), "size": 5, "digest": digest, "state": "uploaded" })
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn reads_githubs_answer() {
    let release = |assets: Vec<serde_json::Value>| {
        ResponseTemplate::new(200).set_body_json(serde_json::json!({ "tag_name": "v0.4.0", "draft": false, "assets": assets }))
    };
    let image = "kuragari-v0.4.0-linux-x86_64.AppImage";
    let sources = asset("kuragari-v0.4.0-bundled-sources.tar", Some("sha256:00"));
    let signature = format!("{image}.minisig");
    let signed = asset(&signature, Some("sha256:cd"));
    let build = file::Build {
        name: image.into(),
        url: format!("https://github.com/{image}"),
        size: 5,
        sha256: "ab".into(),
        signature: format!("https://github.com/{signature}"),
    };
    let got = answer(release(vec![sources.clone(), signed.clone(), asset(image, Some("sha256:AB"))])).await.unwrap();
    assert_eq!(got, Some(Release { version: v("0.4.0"), build: Some(build) }));
    // Without a checksum it is only for the browser.
    for digest in [None, Some("md5:ab")] {
        let got = answer(release(vec![asset(image, digest), signed.clone()])).await.unwrap();
        assert_eq!(got, Some(Release { version: v("0.4.0"), build: None }));
    }
    // Not signed, signed for another file, or an older version's file.
    let old = "kuragari-v0.3.0-linux-x86_64.AppImage";
    for assets in [vec![image], vec![image, "other.minisig"], vec![old, "kuragari-v0.3.0-linux-x86_64.AppImage.minisig"]] {
        let assets = assets.into_iter().map(|a| asset(a, Some("sha256:ab"))).collect();
        assert_eq!(answer(release(assets)).await.unwrap(), None);
    }
    // One for the iPhone alone.
    assert_eq!(answer(release(vec![sources, asset("Kuragari.ipa", Some("sha256:ab"))])).await.unwrap(), None);
}

#[tokio::test]
async fn tells_no_release_from_no_answer() {
    // No release yet, or the repository is private.
    assert_eq!(answer(ResponseTemplate::new(404)).await.unwrap(), None);
    assert_eq!(answer(ResponseTemplate::new(200).set_body_string("<html>")).await.unwrap(), None);
    // Rate limited or down: worth another try.
    assert!(answer(ResponseTemplate::new(403)).await.is_err());
    assert!(answer(ResponseTemplate::new(502)).await.is_err());
}

#[tokio::test]
async fn check_now_says_why_there_is_nothing() {
    let running = v("0.9.0");
    assert_eq!(answer_text(&running, None), "Found nothing newer than Kuragari 0.9.0.");
    let refused = answer(ResponseTemplate::new(403)).await.unwrap_err();
    assert!(answer_text(&running, Some(&refused)).starts_with("GitHub couldn't say"));
    // Port 1 has nobody listening.
    let offline = newest(&reqwest::Client::new(), "http://127.0.0.1:1").await.unwrap_err();
    assert!(answer_text(&running, Some(&offline)).starts_with("GitHub can't be reached"));
}

// ----- The file -----------------------------------------------------------------------

/// A folder with an AppImage "old" in it, gone when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kuragari-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("kuragari"), "old").unwrap();
        Folder(dir)
    }

    fn image(&self) -> PathBuf {
        self.0.join("kuragari")
    }

    /// What is in the folder, with the image's content.
    fn holds(&self) -> (Vec<String>, String) {
        let names = std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        (names, std::fs::read_to_string(self.image()).unwrap())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A throwaway key, whose private half is gone, and what it signed: a file with
/// "brand new" in it, by the name [`SIGNED_NAME`].
const KEY: &str = "RWSEVC8Ni7g9Xe1SpPC4d3Ysh0Ym6lMQglQCVIlgtuhJWJOZz5iDoXOG";
const SIGNED_NAME: &str = "kuragari-v0.4.0-linux-x86_64.AppImage";
const SIGNATURE: &str = concat!(
    "untrusted comment: signature from minisign secret key\n",
    "RUSEVC8Ni7g9XYEMeStqoS2n/O33KyJjE4vU/5W4QZoJY6idCSanR8QN2qYb/whvUd9Y8kDxSgNRY0n9CGI71ILw1KW3cnq+9QA=\n",
    "trusted comment: kuragari-v0.4.0-linux-x86_64.AppImage\n",
    "/KbzOV1q6CL4f6upHSe+b2NeCpC7bE7rsCxGjflCtkj5foLq6PTuDzNbpv1ZNs72AQnrsGLbNpLU6Vf2XO5IBw==\n",
);
/// The same by another key.
const OTHERS_SIGNATURE: &str = concat!(
    "untrusted comment: signature from minisign secret key\n",
    "RUREh3xSHM3e3a9M3PWaRwccK97c0cOEE4Wxl6vgI3IceIxLkskgHSrVXTwXhivsHqfhhQQOnStxXRqGOooKxJKqYRkpYMRnYws=\n",
    "trusted comment: kuragari-v0.4.0-linux-x86_64.AppImage\n",
    "UiWRHUCt2JQ8B6/GtjvFj/SCyGfRG3/QlGfxCC4GrHyvA3d7BkuPs3R3bOtiP0hzJd5omqF/qi3o1Og3lIOoCw==\n",
);
/// The same by the right key, in minisign's old format.
const OLD_SIGNATURE: &str = concat!(
    "untrusted comment: signature from minisign secret key\n",
    "RWSEVC8Ni7g9XZnxCebQYjSB92bzzN0mXHWmvIyAJKDRv3fomeCogTRG/X4U4K2cSc/od4AQT2qR39j8p02t7sJU3JXxaQWaOwk=\n",
    "trusted comment: kuragari-v0.4.0-linux-x86_64.AppImage\n",
    "fEuCT932LhXLiAB7Nb69rLESXfAhykKRBrmImMMnXW2W9olnxQrzZd1G2BXJMBhbt2pG1EafXtCUge145pA4BQ==\n",
);

async fn download(folder: &Folder, response: ResponseTemplate, size: u64, sha256: String) -> Result<file::New, file::Failed> {
    download_signed(folder, response, size, sha256, SIGNED_NAME, ResponseTemplate::new(200).set_body_string(SIGNATURE)).await
}

async fn download_signed(
    folder: &Folder,
    response: ResponseTemplate,
    size: u64,
    sha256: String,
    name: &str,
    signature: ResponseTemplate,
) -> Result<file::New, file::Failed> {
    let server = MockServer::start().await;
    Mock::given(path("/new")).respond_with(response).mount(&server).await;
    Mock::given(path("/new.minisig")).respond_with(signature).mount(&server).await;
    let url = format!("{}/new", server.uri());
    let build = file::Build { name: name.into(), signature: format!("{url}.minisig"), url, size, sha256 };
    file::fetch(&reqwest::Client::new(), &build, &folder.image(), &[KEY.into()], |_| {}).await
}

#[cfg(unix)]
#[tokio::test]
async fn the_new_version_takes_the_old_ones_place() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new("place");
    std::fs::set_permissions(folder.image(), std::fs::Permissions::from_mode(0o750)).unwrap();
    // Left by a download that never ended.
    std::fs::write(folder.0.join(".kuragari-update.part"), "a longer leftover").unwrap();
    let new = download(&folder, ResponseTemplate::new(200).set_body_string("brand new"), 9, sha256(b"brand new")).await.unwrap();
    assert_eq!(folder.holds().1, "old");
    new.put_in_place(&folder.image()).unwrap();
    assert_eq!(folder.holds(), (vec!["kuragari".into()], "brand new".into()));
    assert_eq!(std::fs::metadata(folder.image()).unwrap().permissions().mode() & 0o777, 0o750);
}

#[tokio::test]
async fn a_bad_download_leaves_everything_as_it_was() {
    let folder = Folder::new("bad");
    let body = |b: &str| ResponseTemplate::new(200).set_body_string(b);
    let good = || sha256(b"brand new");
    for (response, damaged) in [
        (body("brand old"), true),
        (body("brand"), true),
        (body("brand new and more"), true),
        (ResponseTemplate::new(404), false),
    ] {
        let failed = download(&folder, response, 9, good()).await.unwrap_err();
        assert_eq!(matches!(failed, file::Failed::Damaged), damaged, "{failed:?}");
        assert_eq!(folder.holds(), (vec!["kuragari".into()], "old".into()));
    }
}

#[tokio::test]
async fn only_what_our_key_signed_for_this_version_is_installed() {
    let folder = Folder::new("signed");
    let long = SIGNATURE.repeat(100);
    let renamed = SIGNATURE.replace("v0.4.0", "v0.5.0");
    for (what, body, name, signature) in [
        // Somebody with the GitHub account: all fits but the signature.
        ("another file", "brand old", SIGNED_NAME, SIGNATURE),
        ("another key", "brand new", SIGNED_NAME, OTHERS_SIGNATURE),
        ("an old version as a new one", "brand new", "kuragari-v0.5.0-linux-x86_64.AppImage", SIGNATURE),
        ("the same with the name changed", "brand new", "kuragari-v0.5.0-linux-x86_64.AppImage", &renamed),
        ("the old format", "brand new", SIGNED_NAME, OLD_SIGNATURE),
        ("no signature", "brand new", SIGNED_NAME, ""),
        ("a web page", "brand new", SIGNED_NAME, "<html>\n<body>\ntrusted comment: \n"),
        ("far too much", "brand new", SIGNED_NAME, &long),
    ] {
        let response = ResponseTemplate::new(200).set_body_string(body);
        let signature = ResponseTemplate::new(200).set_body_string(signature);
        let failed = download_signed(&folder, response, 9, sha256(body.as_bytes()), name, signature).await.unwrap_err();
        assert!(matches!(failed, file::Failed::Unsigned) && failed.refused(), "{what}: {failed:?}");
        assert_eq!(folder.holds(), (vec!["kuragari".into()], "old".into()), "{what}");
    }
    let gone = download_signed(&folder, ResponseTemplate::new(200), 9, sha256(b""), SIGNED_NAME, ResponseTemplate::new(404)).await;
    assert!(matches!(gone, Err(file::Failed::Unreachable(_))));
}

#[tokio::test]
async fn a_cancelled_download_leaves_nothing() {
    let folder = Folder::new("cancelled");
    let slow = ResponseTemplate::new(200).set_body_string("brand new").set_delay(Duration::from_secs(60));
    let soon = tokio::time::timeout(Duration::from_millis(300), download(&folder, slow, 9, sha256(b"brand new"))).await;
    assert!(soon.is_err());
    assert_eq!(folder.holds(), (vec!["kuragari".into()], "old".into()));
}

#[tokio::test]
async fn a_moved_appimage_is_not_put_back() {
    let folder = Folder::new("moved");
    let new = download(&folder, ResponseTemplate::new(200).set_body_string("brand new"), 9, sha256(b"brand new")).await.unwrap();
    std::fs::rename(folder.image(), folder.0.join("elsewhere")).unwrap();
    assert!(matches!(new.put_in_place(&folder.image()), Err(file::Failed::Moved)));
    assert!(!folder.image().exists());
    let again = download(&folder, ResponseTemplate::new(200), 0, sha256(b"")).await;
    assert!(matches!(again, Err(file::Failed::Moved)));
}

#[test]
fn both_apps_have_one_version() {
    let config = include_str!("../../ios/Config/Kuragari.xcconfig");
    let iphone = config.lines().find_map(|line| line.strip_prefix("MARKETING_VERSION = ")).expect("a version");
    let here = v(env!("CARGO_PKG_VERSION"));
    // iOS takes only the three numbers, so a beta's ending stays out there.
    assert_eq!(iphone, format!("{}.{}.{}", here.major, here.minor, here.patch));
}
