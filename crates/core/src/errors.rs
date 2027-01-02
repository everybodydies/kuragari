//! What the user is told when Jellyfin can't be reached or refuses.
//!
//! `device` is what the app runs on, as the sentence names it: "this
//! computer", "this iPhone".

use crate::away::server_away;

/// What went wrong signing in, naming the address and what to check.
/// `sent` is what an unencrypted connection would give away ("password").
pub fn signin_error_text(e: &jellyfin::Error, address: &str, device: &str, sent: &str) -> String {
    match e {
        jellyfin::Error::QuickConnectOff => {
            "Quick Connect is turned off on this server. Sign in with your username and password instead.".into()
        }
        jellyfin::Error::NotJellyfin(_) => format!(
            "Something answered at {address}, but it isn't a Jellyfin server. Check the address and port (Jellyfin uses 8096 by default)."
        ),
        jellyfin::Error::InvalidUrl(_) => {
            format!("“{address}” isn't a server address. Try something like 192.168.1.20:8096 or https://jellyfin.example.com.")
        }
        jellyfin::Error::Redirected(to) if to.starts_with("http://") => format!(
            "{address} sends you on to {to}, which would send your {sent} unencrypted. Only sign in with that address on a network you trust."
        ),
        jellyfin::Error::Redirected(to) => {
            format!("{address} sends you on to {to}. If that is your server too, sign in with that address.")
        }
        e @ jellyfin::Error::Http(h) => {
            if e.is_certificate() {
                // A broken one, or one that was called back, isn't asked about.
                let is_asked = e.refused_by().is_some_and(|server| trust::refused(&server).is_some());
                let hint = if is_asked { " To trust it, sign in again and compare the fingerprint." } else { "" };
                format!("{address} has a security certificate {device} doesn't trust.{hint}")
            } else if e.is_tls() {
                format!("Couldn't make a secure connection to {address}. If the server doesn't use https, start the address with http://.")
            } else if h.is_timeout() {
                format!("{address} didn't answer in time. Check that the server is running and {device} can reach it.")
            } else {
                format!("Couldn't reach {address}. Check the address and its port, that the server is running, and that {device} is online.")
            }
        }
        jellyfin::Error::Status { status, .. } if *status >= 500 => {
            format!("The server at {address} had a problem (error {status}). Try again in a moment.")
        }
        other => format!("Sign-in failed: {}.", friendly(other)),
    }
}

/// Full sentence for a library that couldn't load.
pub fn library_error_text(e: &jellyfin::Error, server: &str, device: &str) -> String {
    let server = if server.is_empty() { "Your server" } else { server };
    match e {
        e if e.is_certificate() => format!("{server} has a security certificate {device} doesn't trust."),
        e if e.is_away() => server_away(server, e.by_proxy(), device),
        jellyfin::Error::Status { status, .. } if *status >= 500 => {
            format!("{server} had a problem (error {status}). Try again in a moment.")
        }
        other => format!("{}.", capitalize(&friendly(other))),
    }
}

pub fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The reason for `e` as a full sentence, for the player's error panel.
pub fn sentence(e: &jellyfin::Error) -> String {
    let reason = friendly(e);
    let mut chars = reason.chars();
    match chars.next() {
        Some(first) => format!("{}{}.", first.to_uppercase(), chars.as_str().trim_end_matches('.')),
        None => "Something went wrong.".into(),
    }
}

pub fn friendly(e: &jellyfin::Error) -> String {
    match e {
        e if e.is_away() => "the server can't be reached".into(),
        jellyfin::Error::NotJellyfin(_) => "that address isn't a Jellyfin server".into(),
        jellyfin::Error::InvalidUrl(_) => "that server address isn't valid".into(),
        // It names the address that was asked, with the id in it.
        jellyfin::Error::NotFound(_) => "the server doesn't have it".into(),
        jellyfin::Error::Redirected(to) => format!("the server sends you on to {to}"),
        // Its body is a proxy's page as often as not.
        jellyfin::Error::Status { status, .. } if *status >= 500 => format!("the server had a problem (error {status})"),
        other => other.to_string(),
    }
}

/// Logs a failure of something that is only tidying up, so that what goes
/// wrong there can still be found.
pub fn log_failure<T, E: std::fmt::Display>(doing: &str, result: Result<T, E>) {
    if let Err(e) = result {
        log::warn!("{doing} failed: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signin_errors_name_the_address() {
        let not_jf = signin_error_text(&jellyfin::Error::NotJellyfin("x".into()), "nas:8080", "this iPhone", "password");
        assert!(not_jf.contains("nas:8080") && not_jf.contains("isn't a Jellyfin server"));
        let moved =
            signin_error_text(&jellyfin::Error::Redirected("https://new.example".into()), "old.example", "this iPhone", "password");
        assert!(moved.contains("https://new.example") && moved.contains("old.example"), "{moved}");
        let plain = signin_error_text(&jellyfin::Error::Redirected("http://nas:8096".into()), "nas", "this iPhone", "password");
        assert!(plain.contains("http://nas:8096") && plain.contains("unencrypted"), "{plain}");
        let quick =
            signin_error_text(&jellyfin::Error::Redirected("http://nas:8096".into()), "nas", "this iPhone", "sign-in");
        assert!(quick.contains("your sign-in unencrypted") && !quick.contains("password"), "{quick}");
        let off = signin_error_text(&jellyfin::Error::QuickConnectOff, "nas", "this iPhone", "sign-in");
        assert!(off.contains("turned off") && off.contains("password"), "{off}");
        let bad = signin_error_text(&jellyfin::Error::InvalidUrl("x".into()), "ftp://nas", "this iPhone", "password");
        assert!(bad.contains("isn't a server address"));
        let down = signin_error_text(&jellyfin::Error::Status { status: 502, body: String::new() }, "nas", "this iPhone", "password");
        assert!(down.contains("error 502"));
    }

    #[test]
    fn library_errors_are_sentences() {
        let t = library_error_text(&jellyfin::Error::Status { status: 500, body: String::new() }, "Living Room", "this iPhone");
        assert!(t.starts_with("Living Room had a problem"));
        assert_eq!(capitalize("abc"), "Abc");
        assert_eq!(friendly(&jellyfin::Error::NotFound("/Items/a305e11d".into())), "the server doesn't have it");
        let proxy = jellyfin::Error::Status { status: 502, body: "<html>Bad gateway</html>".into() };
        assert_eq!(sentence(&proxy), "The server can't be reached.");
        assert_eq!(library_error_text(&proxy, "Nas", "this iPhone"), "Nas can't be reached. Check that the server is running.");
    }
}
