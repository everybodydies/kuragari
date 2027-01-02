//! Finds Seerr at the address that was typed or copied from the browser, and
//! says what is wrong with one that doesn't work. The same in both apps.

use futures_util::stream::{FuturesOrdered, StreamExt};
use seerr::{Client, Error, Status};

use crate::address::is_local_address;

/// Where Seerr listens if nobody changed it.
const PORT: u16 = 5055;

/// What the addresses of Seerr's own pages begin with. Somebody who just copied
/// the API key has the address of "settings" in the browser.
const PAGES: [&str; 14] = [
    "blocklist", "blacklist", "collection", "discover", "issues", "login", "movie", "person", "profile", "requests",
    "search", "settings", "tv", "users",
];

/// Where Seerr may be, the likeliest first. Plain http and Seerr's own port only
/// at home: elsewhere the API key goes out unencrypted only to an address typed
/// with http://.
fn candidates(typed: &str) -> Vec<String> {
    let typed = typed.trim();
    let mut roots = vec![typed.to_owned()];
    roots.extend(without_page(typed));
    if typed.contains("://") || !is_local_address(typed) {
        return roots;
    }
    let mut all: Vec<String> = Vec::new();
    for scheme in ["https", "http"] {
        all.extend(roots.iter().map(|r| format!("{scheme}://{r}")));
    }
    for root in &roots {
        let (host, path) = root.split_at(root.find('/').unwrap_or(root.len()));
        let has_port = host.rsplit_once(':').is_some_and(|(_, port)| !port.ends_with(']'));
        if !has_port {
            all.push(format!("http://{host}:{PORT}{path}"));
        }
    }
    all
}

/// `http://nas:5055/settings/main` -> `http://nas:5055`. Empty if it isn't the
/// address of a page. Several if Seerr's own path may be named like a page, the
/// longest first.
fn without_page(typed: &str) -> Vec<String> {
    let start = typed.find("://").map_or(0, |i| i + 3);
    let end = typed.find(['?', '#']).unwrap_or(typed.len());
    let mut roots: Vec<String> = typed[start..end]
        .match_indices('/')
        .map(|(i, _)| start + i)
        .filter(|at| PAGES.contains(&typed[at + 1..end].split('/').next().unwrap_or_default()))
        .map(|at| typed[..at].to_owned())
        .collect();
    roots.reverse();
    roots
}

/// The client for the address where Seerr answers. Each place is asked without
/// the API key first: only Seerr gets that.
pub async fn find(typed: &str, api_key: &str) -> Result<Client, Error> {
    // Says what is wrong with the address or the key itself.
    Client::new(typed, api_key)?;
    let all = candidates(typed);
    let mut answers: FuturesOrdered<_> = all.iter().map(|address| async move { Client::new(address, "none")?.status().await }).collect();
    let mut asked = Vec::new();
    // The likeliest first: a port where nothing answers doesn't hold up the
    // ones before it.
    while let Some(answer) = answers.next().await {
        asked.push(answer);
        if let Some(address) = seerr_at(&all, &asked) {
            return Client::new(address, api_key);
        }
    }
    Err(why_not(asked))
}

/// Which of the addresses Seerr answered at. `asked` has the answers so far, in
/// the same order.
fn seerr_at<'a>(all: &'a [String], asked: &[Result<Status, Error>]) -> Option<&'a str> {
    // A bad certificate is no reason to go on without encryption at the same
    // place. Something else than Seerr may have it, so its own port still counts.
    // The encrypted places come first, so theirs is known by then.
    let place = |address: &str| address.split_once("://").map(|(_, rest)| rest.to_owned());
    let untrusted: Vec<_> =
        all.iter().zip(asked).filter(|(_, a)| a.as_ref().is_err_and(is_certificate)).map(|(a, _)| place(a)).collect();
    let mut answered = all.iter().zip(asked).filter(|(_, a)| a.is_ok()).map(|(a, _)| a.as_str());
    answered.find(|a| !a.starts_with("http://") || !untrusted.contains(&place(a)))
}

/// What to say when none will do.
fn why_not(asked: Vec<Result<Status, Error>>) -> Error {
    // The one that says the most. Without a key, a "no" isn't about the key.
    let says = |e: &Error| match e {
        e if is_certificate(e) => 0,
        e if redirected_to(e).is_some() => 1,
        Error::Network(_) => 3,
        _ => 2,
    };
    match asked.into_iter().filter_map(Result::err).min_by_key(says) {
        Some(Error::Unauthorized(m) | Error::Forbidden(m)) => Error::NotFound(m),
        Some(e) => e,
        None => Error::Network("no address".into()),
    }
}

fn is_certificate(e: &Error) -> bool {
    matches!(e, Error::Network(why) if why.contains("certificate"))
}

/// Where the server sent us. The client doesn't go along with the API key.
fn redirected_to(e: &Error) -> Option<&str> {
    let Error::Network(why) = e else { return None };
    why.split_once("redirected to ")?.1.split(',').next()
}

/// Why connecting failed, and what to check. Short, as the desktop has one line
/// for it, and without the address, which stands in the field below.
pub fn connect_error_text(e: &Error) -> String {
    if let Some(other) = redirected_to(e) {
        return format!("It leads on to {other}. Enter the address where Seerr itself answers.");
    }
    match e {
        Error::InvalidUrl(_) => format!("That isn't an address. Try one like 192.168.1.20:{PORT} or https://requests.example.com."),
        Error::NotFound(_) | Error::Decode(_) => {
            format!("Something answered there, but not Seerr. Check the address and port (usually {PORT}).")
        }
        e if is_certificate(e) => "The security certificate there isn't trusted. Use the address the certificate is for.".into(),
        // What a server without encryption answers to https.
        Error::Network(why) if why.contains("InvalidContentType") => {
            "Couldn't connect securely. If Seerr doesn't use https, start the address with http://.".into()
        }
        Error::Network(_) => "Couldn't reach Seerr there. Check the address and port, and that it's running.".into(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    #[test]
    fn plain_http_is_only_tried_at_home() {
        assert_eq!(candidates(" nas "), ["https://nas", "http://nas", "http://nas:5055"]);
        assert_eq!(candidates("192.168.1.20:5055"), ["https://192.168.1.20:5055", "http://192.168.1.20:5055"]);
        assert_eq!(candidates("[fd00::2]"), ["https://[fd00::2]", "http://[fd00::2]", "http://[fd00::2]:5055"]);
        assert_eq!(candidates("nas/seerr")[2], "http://nas:5055/seerr");
        assert_eq!(candidates("requests.example.com"), ["requests.example.com"]);
        assert_eq!(candidates("http://nas:5055"), ["http://nas:5055"]);
    }

    #[test]
    fn the_address_of_a_page_leads_to_its_server() {
        assert_eq!(without_page("http://nas:5055/settings/main"), ["http://nas:5055"]);
        assert_eq!(without_page("https://example.com/seerr/login?x=/tv/"), ["https://example.com/seerr"]);
        assert_eq!(without_page("nas:5055/settings"), ["nas:5055"]);
        // Seerr itself may be under "requests".
        assert_eq!(without_page("https://example.com/requests/settings/main"), ["https://example.com/requests", "https://example.com"]);
        for root in ["http://nas:5055", "http://nas:5055/", "https://example.com/seerr", "https://settings.example.com"] {
            assert!(without_page(root).is_empty(), "{root}");
        }
    }

    async fn seerr() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"version": "3.5.2"})))
            .mount(&server)
            .await;
        server
    }

    #[tokio::test]
    async fn an_address_without_http_finds_a_seerr_at_home() {
        let server = seerr().await;
        let typed = server.uri().replace("http://", "");
        assert_eq!(find(&typed, "key").await.unwrap().base_url(), server.uri());
    }

    #[tokio::test]
    async fn the_address_of_a_page_finds_seerr() {
        let server = seerr().await;
        let found = find(&format!("{}/settings/main", server.uri()), "key").await.unwrap();
        assert_eq!(found.base_url(), server.uri());
    }

    #[tokio::test]
    async fn a_seerr_under_the_name_of_a_page_stays_there() {
        let server = seerr().await;
        Mock::given(path("/requests/api/v1/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"version": "3.5.2"})))
            .mount(&server)
            .await;
        let typed = format!("{}/requests", server.uri());
        assert_eq!(find(&typed, "key").await.unwrap().base_url(), typed);
    }

    #[tokio::test]
    async fn a_silent_place_doesnt_hold_up_the_one_before_it() {
        let server = MockServer::start().await;
        let there = ResponseTemplate::new(200).set_body_json(json!({"version": "3.5.2"}));
        Mock::given(path("/requests/api/v1/status")).respond_with(there.clone()).mount(&server).await;
        Mock::given(path("/api/v1/status")).respond_with(there.set_delay(Duration::from_secs(15))).mount(&server).await;
        let typed = format!("{}/requests", server.uri());
        let found = tokio::time::timeout(Duration::from_secs(5), find(&typed, "key")).await.expect("no waiting").unwrap();
        assert_eq!(found.base_url(), typed);
    }

    #[test]
    fn a_bad_certificate_doesnt_lead_to_plain_http_at_the_same_place() {
        let all = candidates("nas");
        let there = || serde_json::from_value::<Status>(json!({"version": "3.5.2"})).map_err(|e| Error::Decode(e.to_string()));
        let untrusted = || Err(Error::Network("invalid peer certificate: UnknownIssuer".into()));
        let refused = || Err(Error::Network("Connection refused".into()));
        let asked = vec![untrusted(), there(), refused()];
        assert_eq!(seerr_at(&all, &asked), None);
        let e = why_not(asked);
        assert!(is_certificate(&e), "{e}");
        // The NAS's own page has the certificate, and Seerr its own port.
        assert_eq!(seerr_at(&all, &[untrusted(), there(), there()]), Some("http://nas:5055"));
        assert_eq!(seerr_at(&all, &[refused(), there()]), Some("http://nas"));
    }

    #[tokio::test]
    async fn only_seerr_gets_the_key() {
        for answer in [404, 401, 403] {
            let server = MockServer::start().await;
            Mock::given(header("x-api-key", "secret")).respond_with(ResponseTemplate::new(200)).expect(0).mount(&server).await;
            Mock::given(method("GET")).respond_with(ResponseTemplate::new(answer)).mount(&server).await;
            for typed in [server.uri(), server.uri().replace("http://", "")] {
                let e = find(&typed, "secret").await.unwrap_err();
                assert!(connect_error_text(&e).contains("not Seerr"), "{answer} at {typed}: {e}");
            }
        }
    }

    #[tokio::test]
    async fn a_server_that_leads_elsewhere_says_where() {
        let server = MockServer::start().await;
        let to = ResponseTemplate::new(302).insert_header("location", "https://login.example.com/start");
        Mock::given(method("GET")).respond_with(to).mount(&server).await;
        let e = find(&server.uri(), "key").await.unwrap_err();
        let text = connect_error_text(&e);
        assert!(text.contains("leads on to https://login.example.com."), "{text}");
    }

    #[test]
    fn what_is_wrong_is_said_in_plain_words() {
        let says = |e: Error| connect_error_text(&e);
        assert!(says(Error::NotFound("Not Found".into())).contains("not Seerr"));
        assert!(says(Error::Decode("html".into())).contains("not Seerr"));
        let refused = says(Error::Network("connection failed (Connection refused (os error 111))".into()));
        assert!(refused.contains("Couldn't reach Seerr") && !refused.contains("os error"), "{refused}");
        assert!(says(Error::Network("connection failed (received corrupt message of type InvalidContentType)".into())).contains("http://"));
        assert!(says(Error::Network("connection failed (invalid peer certificate: UnknownIssuer)".into())).contains("certificate"));
        assert!(says(Error::InvalidUrl("x".into())).contains("isn't an address"));
        assert!(says(Error::Unauthorized("no".into())).contains("API key"), "what Seerr says about the key stays");
    }
}
