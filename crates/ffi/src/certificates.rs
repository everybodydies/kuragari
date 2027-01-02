//! "Trust This Server?", and what Settings says of the certificates that only
//! the user trusts. What is asked, saved and forgotten is in
//! `kuragari_core::certificates`, which the desktop app uses too. Here: how
//! Swift asks for it, and connecting anew after the answer.

use std::sync::Arc;

use kuragari_core::certificates::{self, Question, Server, Unsent};
use kuragari_core::seerr_link;

use crate::{Inner, Kuragari};

/// A line about the certificate.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrustFact {
    pub name: String,
    pub value: String,
    /// The value is a fingerprint.
    pub is_print: bool,
    /// It is about the one that was trusted before.
    pub is_old: bool,
}

/// Whether to trust a server whose certificate the iPhone doesn't.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrustQuestion {
    pub title: String,
    pub text: String,
    pub facts: Vec<TrustFact>,
    pub note: String,
    pub no: String,
    pub yes: String,
    /// Another certificate was trusted for this server, so this is a warning.
    pub is_changed: bool,
    pub host: String,
    pub port: u16,
    /// Of the certificate it is about.
    pub fingerprint: String,
}

impl From<Question> for TrustQuestion {
    fn from(q: Question) -> Self {
        let fact = |f: certificates::Fact| TrustFact { name: f.name.into(), value: f.value, is_print: f.is_print, is_old: f.is_old };
        TrustQuestion {
            title: q.title.into(),
            text: q.text,
            facts: q.facts.into_iter().map(fact).collect(),
            note: q.note,
            no: q.no.into(),
            yes: q.yes.into(),
            is_changed: q.is_changed,
            host: q.server.host().into(),
            port: q.server.port(),
            fingerprint: q.fingerprint,
        }
    }
}

/// What Settings says about a server.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServerTrust {
    /// "1 January 2027", or "" if none of its certificates is trusted by the user.
    pub since: String,
    /// The trusted one.
    pub fingerprint: String,
    /// Its certificate was turned down: there is a question.
    pub is_refused: bool,
}

/// Hears of it on any thread.
#[uniffi::export(with_foreign)]
pub trait TrustListener: Send + Sync {
    /// A certificate was turned down, or one is accepted again. `question`: a
    /// server in use has another one than the user trusts.
    fn changed(&self, question: Option<TrustQuestion>);
}

/// The user trusts this certificate of this server. For the connections that
/// iOS makes itself, which ask only about one that iOS doesn't trust.
/// `certificate`: the server's own, as DER.
#[uniffi::export]
pub fn is_trusted_certificate(host: String, port: u16, certificate: Vec<u8>) -> bool {
    trust::is_trusted(&Server::new(&host, port), &certificate)
}

#[uniffi::export]
impl Kuragari {
    pub fn watch_trust(&self, listener: Arc<dyn TrustListener>) {
        let inner = Arc::downgrade(&self.inner);
        certificates::on_news(move |server, refused| {
            let Some(inner) = inner.upgrade() else { return };
            // Signing in asks by itself, and a connection to Seerr that is being made too.
            let is_asked = refused.is_some_and(|r| r.instead_of.is_some()) && inner.uses(server);
            listener.changed(is_asked.then(|| inner.trust_question(server, Unsent::Nothing)).flatten());
        });
    }

    /// How it stands with Jellyfin's certificate, or with Seerr's.
    pub fn server_trust(&self, seerr: bool) -> ServerTrust {
        let now = certificates::standing(&self.inner.store, &self.inner.address_of(seerr));
        ServerTrust { since: now.since, fingerprint: now.fingerprint, is_refused: now.is_refused }
    }

    /// What to ask about the server in use, if its certificate was turned down.
    pub fn trust_question(&self, seerr: bool) -> Option<TrustQuestion> {
        self.inner.trust_question(&Server::of(&self.inner.address_of(seerr))?, Unsent::Nothing)
    }

    /// The user trusts the certificate that `question` was about. What was away
    /// because of it is asked at once. False: it couldn't be saved, so it is
    /// only until the app closes.
    pub fn trust(&self, question: TrustQuestion) -> bool {
        let server = Server::new(&question.host, question.port);
        let is_saved = certificates::accept(&self.inner.store, &server, &question.fingerprint);
        self.look_again();
        is_saved
    }

    /// No longer trusts the certificate of Jellyfin or of Seerr, and lets go of
    /// every connection that was made with it. Swift's own are for the app.
    /// False: it couldn't be saved, so it is trusted again at the next start.
    pub fn stop_trusting(&self, seerr: bool) -> bool {
        let inner = &self.inner;
        let Some(server) = Server::of(&inner.address_of(seerr)) else { return true };
        let is_saved = certificates::stop(&inner.store, &server);
        // Both can be behind one address.
        if Server::of(&inner.address_of(false)).as_ref() == Some(&server) {
            inner.connect_anew();
        }
        if Server::of(&inner.address_of(true)).as_ref() == Some(&server) {
            seerr_link::start(inner);
        }
        is_saved
    }
}

impl Inner {
    pub(crate) fn trust_question(&self, server: &Server, unsent: Unsent) -> Option<TrustQuestion> {
        certificates::question(&self.store, server, unsent, &self.this_device).map(Into::into)
    }

    /// Where Jellyfin or Seerr is, "" if it isn't connected.
    fn address_of(&self, seerr: bool) -> String {
        if seerr {
            self.seerr_link.client().map(|c| c.base_url().to_owned()).unwrap_or_default()
        } else {
            self.session().client.as_ref().map(|c| c.base_url().to_owned()).unwrap_or_default()
        }
    }

    fn uses(&self, server: &Server) -> bool {
        [false, true].into_iter().any(|seerr| Server::of(&self.address_of(seerr)).as_ref() == Some(server))
    }

    /// The same session with Jellyfin, over new connections.
    pub(crate) fn connect_anew(self: &Arc<Self>) {
        {
            let mut session = self.session();
            match session.client.as_ref().map(jellyfin::Client::anew) {
                Some(Ok(client)) => session.client = Some(client),
                Some(Err(e)) => log::warn!("connecting to the server anew: {e}"),
                None => return,
            }
        }
        self.client_changed.notify_waiters();
        self.line.connect_anew();
        self.hold_downloads();
        if let Some(desk) = self.downloads.get() {
            desk.look_again();
        }
    }
}
