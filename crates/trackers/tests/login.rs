//! AniList loopback sign-in end to end: reqwest plays the browser.
//! Flow per "Implicit Grant" (docs.anilist.co/guide/auth/implicit): AniList
//! redirects to the registered URI with `#access_token=...` in the fragment;
//! the served page's JS forwards it to `/anilist-token`.

use std::time::Duration;

use trackers::Error;
use trackers::anilist::{LoopbackLogin, authorize_url, parse_pasted_token};

const JWT: &str = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJl";

fn browser() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

/// Loads the callback page like the browser does and reads the per-login
/// nonce its JS sends back.
async fn nonce(b: &reqwest::Client, port: u16) -> String {
    let html = b
        .get(format!("http://localhost:{port}/anilist-callback"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let start = html.find("var nonce = '").unwrap() + "var nonce = '".len();
    let len = html[start..].find('\'').unwrap();
    let nonce = html[start..start + len].to_owned();
    assert_eq!(nonce.len(), 32, "{nonce}");
    nonce
}

const OTHER_JWT: &str = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiIyIn0.ZXZpbA";

#[test]
fn builds_authorize_url() {
    assert_eq!(
        authorize_url("12345"),
        "https://anilist.co/api/v2/oauth/authorize?client_id=12345&response_type=token"
    );
}

#[tokio::test]
async fn full_browser_round_trip() {
    let login = LoopbackLogin::bind_on("12345", 0).await.unwrap();
    let port = login.port();
    assert_eq!(
        login.redirect_uri(),
        format!("http://localhost:{port}/anilist-callback")
    );
    assert!(login.authorize_url().contains("response_type=token"));
    let waiter = tokio::spawn(login.wait_for_token(Duration::from_secs(10)));

    let b = browser();
    // Browser noise first.
    let r = b
        .get(format!("http://127.0.0.1:{port}/favicon.ico"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);

    // 1. AniList's redirect lands on the callback (the fragment is not sent to servers).
    let r = b
        .get(format!("http://localhost:{port}/anilist-callback"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let frame = r.headers()["content-security-policy"].to_str().unwrap();
    assert!(frame.contains("frame-ancestors 'none'"), "{frame}");
    let html = r.text().await.unwrap();
    assert!(html.contains("location.hash") && html.contains("/anilist-token?"));
    let nonce = nonce(&b, port).await;

    // 2. The page's JS forwards the fragment with the nonce (same-origin fetch).
    let fragment = format!("access_token={JWT}&token_type=Bearer&expires_in=31536000");
    let r = b
        .get(format!(
            "http://127.0.0.1:{port}/anilist-token?nonce={nonce}&{fragment}"
        ))
        .header("sec-fetch-site", "same-origin")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert!(
        r.text()
            .await
            .unwrap()
            .contains("You can close this window")
    );

    assert_eq!(waiter.await.unwrap().unwrap(), JWT);

    // The listener is closed afterwards.
    assert!(
        b.get(format!("http://127.0.0.1:{port}/anilist-callback"))
            .send()
            .await
            .is_err()
    );
}

#[tokio::test]
async fn token_request_without_token_keeps_waiting() {
    let login = LoopbackLogin::bind_on("1", 0).await.unwrap();
    let port = login.port();
    let waiter = tokio::spawn(login.wait_for_token(Duration::from_secs(10)));
    let b = browser();
    let nonce = nonce(&b, port).await;
    let r = b
        .get(format!("http://127.0.0.1:{port}/anilist-token?nonce={nonce}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    let r = b
        .post(format!(
            "http://127.0.0.1:{port}/anilist-token?nonce={nonce}&access_token={JWT}"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 405);
    // Not a JWT.
    let r = b
        .get(format!(
            "http://127.0.0.1:{port}/anilist-token?nonce={nonce}&access_token=abc"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    let r = b
        .get(format!(
            "http://127.0.0.1:{port}/anilist-token?nonce={nonce}&access_token={JWT}"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(waiter.await.unwrap().unwrap(), JWT);
}

/// Another web page can reach the loopback port (`fetch(..., {mode: "no-cors"})`,
/// `<img src>`), but cannot read the callback page, so it lacks the nonce.
#[tokio::test]
async fn rejects_cross_origin_token_and_error() {
    let login = LoopbackLogin::bind_on("1", 0).await.unwrap();
    let port = login.port();
    let waiter = tokio::spawn(login.wait_for_token(Duration::from_secs(10)));
    let b = browser();
    // No nonce at all: token and error are both ignored.
    for query in [format!("access_token={OTHER_JWT}"), "error=x".to_owned()] {
        let r = b
            .get(format!("http://localhost:{port}/anilist-token?{query}"))
            .header("sec-fetch-site", "cross-site")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 403);
        let r = b
            .get(format!("http://localhost:{port}/anilist-token?{query}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 403);
    }
    // A wrong nonce.
    let r = b
        .get(format!(
            "http://localhost:{port}/anilist-token?nonce=00000000000000000000000000000000&access_token={OTHER_JWT}"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    // Even with the right nonce, a request marked cross-site is refused.
    let nonce = nonce(&b, port).await;
    let r = b
        .get(format!(
            "http://localhost:{port}/anilist-token?nonce={nonce}&access_token={OTHER_JWT}"
        ))
        .header("sec-fetch-site", "cross-site")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    // The callback page refuses to load in a frame.
    let r = b
        .get(format!("http://localhost:{port}/anilist-callback"))
        .header("sec-fetch-dest", "iframe")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    // The real page's request still works.
    let r = b
        .get(format!(
            "http://localhost:{port}/anilist-token?nonce={nonce}&access_token={JWT}"
        ))
        .header("sec-fetch-site", "same-origin")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(waiter.await.unwrap().unwrap(), JWT);
}

/// A browser preconnect that never sends a request must not hold up the
/// real one, nor cancel.
#[tokio::test]
async fn idle_connection_does_not_block() {
    let login = LoopbackLogin::bind_on("1", 0).await.unwrap();
    let port = login.port();
    let cancel = login.cancel_handle();
    let waiter = tokio::spawn(login.wait_for_token(Duration::from_secs(30)));
    let _idle = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let b = browser();
    let nonce = tokio::time::timeout(Duration::from_secs(2), nonce(&b, port))
        .await
        .expect("callback served while another connection is idle");
    assert_eq!(nonce.len(), 32);
    cancel.cancel();
    let err = tokio::time::timeout(Duration::from_secs(2), waiter)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert!(matches!(err, Error::Cancelled));
}

#[tokio::test]
async fn rejects_foreign_host_header() {
    let login = LoopbackLogin::bind_on("1", 0).await.unwrap();
    let port = login.port();
    let waiter = tokio::spawn(login.wait_for_token(Duration::from_secs(10)));
    let b = browser();
    let nonce = nonce(&b, port).await;
    let r = b
        .get(format!(
            "http://127.0.0.1:{port}/anilist-token?nonce={nonce}&access_token={OTHER_JWT}"
        ))
        .header("host", "attacker.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 421);
    let r = b
        .get(format!(
            "http://127.0.0.1:{port}/anilist-token?nonce={nonce}&access_token={JWT}"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(waiter.await.unwrap().unwrap(), JWT);
}

#[tokio::test]
async fn access_denied() {
    let login = LoopbackLogin::bind_on("1", 0).await.unwrap();
    let port = login.port();
    let waiter = tokio::spawn(login.wait_for_token(Duration::from_secs(10)));
    let b = browser();
    // An error in the callback's query only serves the page (its JS forwards it).
    let r = b
        .get(format!(
            "http://localhost:{port}/anilist-callback?error=access_denied"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.text().await.unwrap().contains("location.search"));
    let nonce = nonce(&b, port).await;
    let r = b
        .get(format!(
            "http://127.0.0.1:{port}/anilist-token?nonce={nonce}&error=access_denied&error_description=The+user+denied+the+request"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let err = waiter.await.unwrap().unwrap_err();
    assert!(
        matches!(&err, Error::AccessDenied(d) if d.contains("denied")),
        "{err:?}"
    );
}

#[tokio::test]
async fn timeout_and_cancel() {
    let login = LoopbackLogin::bind_on("1", 0).await.unwrap();
    let err = login
        .wait_for_token(Duration::from_millis(200))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Timeout));

    let login = LoopbackLogin::bind_on("1", 0).await.unwrap();
    let cancel = login.cancel_handle();
    let waiter = tokio::spawn(login.wait_for_token(Duration::from_secs(30)));
    tokio::time::sleep(Duration::from_millis(100)).await;
    cancel.cancel();
    let err = tokio::time::timeout(Duration::from_secs(2), waiter)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert!(matches!(err, Error::Cancelled));

    // Cancelling before waiting also works.
    let login = LoopbackLogin::bind_on("1", 0).await.unwrap();
    login.cancel_handle().cancel();
    assert!(matches!(
        login.wait_for_token(Duration::from_secs(30)).await,
        Err(Error::Cancelled)
    ));
}

#[tokio::test]
async fn port_in_use_is_an_io_error() {
    let first = LoopbackLogin::bind_on("1", 0).await.unwrap();
    let err = LoopbackLogin::bind_on("1", first.port()).await.unwrap_err();
    assert!(matches!(err, Error::Io(_)));
}

/// Another program on `[::1]` of our port would receive the redirect from a
/// browser that prefers IPv6: binding must fail rather than go IPv4-only.
#[tokio::test]
async fn ipv6_port_in_use_is_fatal() {
    let Ok(v6) = std::net::TcpListener::bind("[::1]:0") else {
        return; // No IPv6 on this machine.
    };
    let port = v6.local_addr().unwrap().port();
    if std::net::TcpListener::bind(("127.0.0.1", port)).is_err() {
        return; // IPv4 side taken too; nothing to test.
    }
    let err = LoopbackLogin::bind_on("1", port).await.unwrap_err();
    assert!(matches!(err, Error::Io(_)), "{err:?}");
}

#[test]
fn pasted_tokens() {
    assert_eq!(parse_pasted_token(&format!("  {JWT}\n")).unwrap(), JWT);
    assert_eq!(
        parse_pasted_token(&format!("http://localhost:47621/anilist-callback#access_token={JWT}&token_type=Bearer&expires_in=31536000")).unwrap(),
        JWT
    );
    assert!(matches!(
        parse_pasted_token("hello world"),
        Err(Error::InvalidInput(_))
    ));
    assert!(parse_pasted_token("").is_err());
}
