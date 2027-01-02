//! "Trust this server?": what is asked about a certificate the device doesn't
//! trust, and what was answered.
//!
//! Each answer is for one certificate and one server, and is saved. The `trust`
//! crate checks the connections by it. It goes away with the server ([`tidy`]).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use store::Store;
pub use trust::{Server, on_news};
use trust::{Fingerprint, Refused, Why, relay};

use crate::dates;
use crate::errors::capitalize;
use crate::seerr_link;

pub const KEY: &str = "trusted.certificates";
/// Both apps save the account that is signed in under it.
const ACCOUNT_KEY: &str = "jellyfin.account";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Saved {
    host: String,
    port: u16,
    fingerprint: String,
    /// When it was trusted, in seconds since 1970.
    since: i64,
}

impl Saved {
    fn server(&self) -> Server {
        Server::new(&self.host, self.port)
    }
}

fn saved(store: &Store) -> Vec<Saved> {
    store.get(KEY).unwrap_or_else(|e| {
        log::warn!("reading the trusted certificates: {e}");
        None
    }).unwrap_or_default()
}

/// Call it as the app starts, before anything connects.
pub fn start(store: &Store) {
    for one in saved(store) {
        match Fingerprint::parse(&one.fingerprint) {
            Some(print) => trust::trust(one.server(), print),
            None => log::warn!("a trusted certificate can't be read"),
        }
    }
    tidy(store);
}

/// Certificates of servers that aren't used any more.
pub struct Unused(Vec<Saved>);

/// Forgets the certificates of servers that aren't used any more. Call it
/// when an account was signed in to, and when Seerr was disconnected.
pub fn tidy(store: &Store) {
    forget(store, unused(store));
}

/// What [`tidy`] would forget. After signing out, [`forget`] comes only once the server
/// has heard of it, which can take a new connection.
pub fn unused(store: &Store) -> Unused {
    let account = store.get::<Value>(ACCOUNT_KEY);
    let seerr = store.get::<String>(seerr_link::URL_KEY);
    // Unread, it isn't known what is used.
    let (Ok(account), Ok(seerr)) = (account, seerr) else { return Unused(Vec::new()) };
    let account = account.as_ref().and_then(|a| a.get("server_url")?.as_str()).and_then(Server::of);
    let seerr = seerr.as_deref().and_then(Server::of);
    let is_used = |server: &Server| account.as_ref() == Some(server) || seerr.as_ref() == Some(server);
    Unused(saved(store).into_iter().filter(|s| !is_used(&s.server())).collect())
}

/// Forgets `those`, but for the ones that are used or were trusted again since.
pub fn forget(store: &Store, those: Unused) {
    let still = unused(store).0;
    keep(store, |s| !(those.0.contains(s) && still.contains(s)));
}

/// False: it couldn't be saved.
fn keep(store: &Store, stays: impl Fn(&Saved) -> bool) -> bool {
    let all = saved(store);
    let (stays, goes): (Vec<Saved>, Vec<Saved>) = all.into_iter().partition(stays);
    if goes.is_empty() {
        return true;
    }
    for one in goes {
        let server = one.server();
        trust::forget(&server);
        relay::forget(&server);
    }
    let is_saved = store.set(KEY, &stays).inspect_err(|e| log::warn!("saving the trusted certificates: {e}")).is_ok();
    // Or an older copy of the saved data could bring one back.
    store::rescue::copy_anew(store);
    is_saved
}

/// What hasn't been sent to the server yet, for the one who is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsent {
    Password,
    /// With Quick Connect.
    SignIn,
    ApiKey,
    /// Nothing is under way: it is signed in to already.
    Nothing,
}

/// A line about the certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub name: &'static str,
    pub value: String,
    /// The value is a fingerprint.
    pub is_print: bool,
    /// It is about the one that was trusted before.
    pub is_old: bool,
}

/// The question, ready to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub title: &'static str,
    pub text: String,
    pub facts: Vec<Fact>,
    pub note: String,
    pub no: &'static str,
    pub yes: &'static str,
    /// Another certificate was trusted for this server, so this is a warning.
    pub is_changed: bool,
    /// For [`accept`].
    pub server: Server,
    pub fingerprint: String,
}

/// What to ask about `server`. `None`: its certificate wasn't turned down, or
/// nobody should trust it. `device`: "this computer".
pub fn question(store: &Store, server: &Server, unsent: Unsent, device: &str) -> Option<Question> {
    let refused = trust::refused(server)?;
    let day = |unix| dates::at(unix).map(|at| dates::full(at.date()));
    let until = refused.valid_until.and_then(day);
    let fact = |name, value: String| Fact { name, value, is_print: false, is_old: false };
    let print = |name, value: String, is_old| Fact { name, value, is_print: true, is_old };
    let issuer = match (refused.why, &refused.issuer) {
        (Why::OwnMade, _) => "Itself".to_owned(),
        (_, Some(name)) => name.clone(),
        (_, None) => "Unknown".to_owned(),
    };
    let mut facts = vec![fact("Server", server.to_string()), fact("Issued by", issuer)];
    // The server's own certificate can be past its day too, and the text doesn't say so.
    let is_past = refused.valid_until.is_some_and(|until| until < store::unix_now());
    facts.extend(until.clone().map(|day| fact(if is_past { "Expired on" } else { "Valid until" }, day)));
    let fingerprint = refused.fingerprint.to_string();
    let host = server.host();
    Some(match refused.instead_of {
        Some(old) => {
            facts.push(print("New fingerprint", fingerprint.clone(), false));
            facts.push(print("The one you trusted", old.to_string(), true));
            let since = saved(store).iter().find(|s| s.server() == *server).and_then(|s| day(s.since));
            let since = since.map(|day| format!(" on {day}")).unwrap_or_default();
            Question {
                title: "This server's certificate has changed",
                text: format!(
                    "{host} no longer has the certificate you trusted{since}. That happens when you renew it or set up the \
                     server again. If you did neither, someone else could be answering in its place."
                ),
                facts,
                note: "Kuragari doesn't connect to this server until you trust the new one, and has sent it nothing. Your downloads still play."
                    .into(),
                no: "Not now",
                yes: "Trust new certificate",
                is_changed: true,
                server: server.clone(),
                fingerprint,
            }
        }
        None => {
            facts.push(print("Fingerprint (SHA-256)", fingerprint.clone(), false));
            let unsent = match unsent {
                Unsent::Password => "Your password hasn't been sent yet.",
                Unsent::SignIn => "Nothing has been sent yet.",
                Unsent::ApiKey => "Your API key hasn't been sent yet.",
                Unsent::Nothing => "Until you trust it, Kuragari doesn't connect to it.",
            };
            Question {
                title: "Trust this server?",
                text: format!("{} can't confirm that {host} is really your server, because {}", capitalize(device), because(&refused, until, device)),
                facts,
                note: format!(
                    "To be sure, compare the fingerprint with your server's. {unsent} Kuragari will trust only this \
                     certificate, and only for this server. You can take this back in Settings."
                ),
                no: "Cancel",
                yes: "Trust server",
                is_changed: false,
                server: server.clone(),
                fingerprint,
            }
        }
    })
}

fn because(refused: &Refused, until: Option<String>, device: &str) -> String {
    match refused.why {
        Why::OwnMade => "the server made its security certificate itself. That's normal for one you set up at home. \
                         Anywhere else, someone could be answering in its place."
            .into(),
        Why::UnknownIssuer => format!(
            "{device} doesn't know who issued its security certificate. That's normal if you issue your own. \
             Otherwise, someone could be answering in its place."
        ),
        Why::Expired => format!(
            "its security certificate expired{}. It may only need to be renewed, but someone could also be answering in its place.",
            until.map(|day| format!(" on {day}")).unwrap_or_default()
        ),
        Why::NotYetValid => format!("its security certificate isn't valid yet. Check first that the date and time of {device} are right."),
        Why::OtherName => "its security certificate is for another address. If that is your server's too, use it instead. \
                           Otherwise, someone could be answering in its place."
            .into(),
        Why::Other => format!("{device} doesn't accept its security certificate. Someone could be answering in its place."),
    }
}

/// The user trusts the certificate that was shown. `false`: that isn't saved, so it is
/// only for now. Nothing changes if the server has another one by now, such as the
/// trusted one again: the answer came too late.
pub fn accept(store: &Store, server: &Server, fingerprint: &str) -> bool {
    // What was shown, and not what the server has by now.
    let Some(print) = Fingerprint::parse(fingerprint) else { return false };
    let now = trust::refused(server).map(|r| r.fingerprint).or_else(|| trust::trusted(server));
    if now.is_some_and(|now| now != print) {
        return true;
    }
    let mut all = saved(store);
    all.retain(|s| s.server() != *server);
    all.push(Saved { host: server.host().into(), port: server.port(), fingerprint: fingerprint.into(), since: store::unix_now() });
    trust::trust(server.clone(), print);
    relay::forget(server);
    store.set(KEY, &all).inspect_err(|e| log::warn!("saving the trusted certificate: {e}")).is_ok()
}

/// The user no longer trusts the certificate of `server`. Connections that are open
/// stay so until the app makes its clients anew. `false`: that isn't saved, so it is
/// only for now.
#[must_use]
pub fn stop(store: &Store, server: &Server) -> bool {
    keep(store, |s| s.server() != *server)
}

/// What Settings says about a server.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Standing {
    /// "1 January 2027", or "" if none of its certificates is trusted by the user.
    pub since: String,
    /// The trusted one.
    pub fingerprint: String,
    /// Its certificate was turned down: there is a [`question`].
    pub is_refused: bool,
}

pub fn standing(store: &Store, url: &str) -> Standing {
    let Some(server) = Server::of(url) else { return Standing::default() };
    let is_refused = trust::refused(&server).is_some();
    let Some(one) = saved(store).into_iter().find(|s| s.server() == server) else {
        return Standing { is_refused, ..Standing::default() };
    };
    let since = dates::at(one.since).map(|at| dates::full(at.date())).unwrap_or_default();
    Standing { since, fingerprint: one.fingerprint, is_refused }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const PRINT: &str = "4B:0E:91:C7:5A:D2:38:F6:1D:A4:73:0C:E9:5F:B8:26:97:3C:E1:08:AB:64:F2:5D:10:C9:7E:43:B6:8A:2F:D5";

    fn server(url: &str) -> Server {
        Server::of(url).unwrap()
    }

    #[test]
    fn trust_goes_with_the_server() {
        let store = Store::open_in_memory().unwrap();
        let (jellyfin, seerr) = ("https://tidy.test:8920", "https://tidy.test:5055");
        for url in [jellyfin, seerr] {
            assert!(accept(&store, &server(url), PRINT));
        }
        store.set(ACCOUNT_KEY, &json!({ "server_url": format!("{jellyfin}/jf") })).unwrap();
        store.set(seerr_link::URL_KEY, seerr).unwrap();
        tidy(&store);
        assert!(!standing(&store, jellyfin).since.is_empty());

        store.delete(ACCOUNT_KEY).unwrap();
        tidy(&store);
        assert_eq!(standing(&store, jellyfin), Standing::default());
        assert_eq!(trust::trusted(&server(jellyfin)), None);
        assert_eq!(standing(&store, seerr).fingerprint, PRINT);

        assert!(stop(&store, &server(seerr)));
        assert_eq!(trust::trusted(&server(seerr)), None);
        assert_eq!(saved(&store), []);
    }

    #[test]
    fn signing_in_again_meanwhile_keeps_it() {
        let store = Store::open_in_memory().unwrap();
        let url = "https://meanwhile.test";
        accept(&store, &server(url), PRINT);
        let left = unused(&store);
        store.set(ACCOUNT_KEY, &json!({ "server_url": url })).unwrap();
        forget(&store, left);
        assert!(!standing(&store, url).since.is_empty());

        store.delete(ACCOUNT_KEY).unwrap();
        let left = unused(&store);
        // Another certificate is trusted there by now, for a sign-in that isn't done.
        trust::forget(&server(url));
        accept(&store, &server(url), &PRINT.replace("4B", "4C"));
        forget(&store, left);
        assert!(trust::trusted(&server(url)).is_some());
    }

    #[test]
    fn a_late_answer_does_not_replace_the_right_one() {
        let store = Store::open_in_memory().unwrap();
        let url = "https://late.test";
        accept(&store, &server(url), PRINT);
        // The server was turned down with another one, and has the first again.
        assert!(accept(&store, &server(url), &PRINT.replace("4B", "4C")));
        assert_eq!(trust::trusted(&server(url)).unwrap().to_string(), PRINT);
        assert_eq!(standing(&store, url).fingerprint, PRINT);
    }

    #[test]
    fn it_is_there_again_after_a_start() {
        let store = Store::open_in_memory().unwrap();
        let url = "https://start.test";
        store.set(ACCOUNT_KEY, &json!({ "server_url": url })).unwrap();
        accept(&store, &server(url), PRINT);
        trust::forget(&server(url));
        start(&store);
        assert_eq!(trust::trusted(&server(url)).unwrap().to_string(), PRINT);
    }

    #[test]
    fn what_cannot_be_read_is_not_trusted() {
        let store = Store::open_in_memory().unwrap();
        assert!(!accept(&store, &server("https://odd.test"), "4B:0E"));
        assert_eq!(trust::trusted(&server("https://odd.test")), None);
        assert_eq!(saved(&store), []);
    }
}
