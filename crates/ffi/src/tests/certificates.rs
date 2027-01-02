//! Signing in to a server that made its certificate itself.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::ServerConfig;
use rustls::pki_types::PrivatePkcs8KeyDer;
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;
use wiremock::MockServer;

use super::{fresh, launch, server};
use crate::{Error, TrustListener, TrustQuestion, is_trusted_certificate};

type Shown = Arc<Mutex<TlsAcceptor>>;

/// A new certificate, and what answers with it.
fn own_made() -> (Vec<u8>, TlsAcceptor) {
    let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).expect("a certificate");
    let (certificate, key) = (made.cert.der().clone(), PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()));
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], key.into())
        .expect("its key");
    (certificate.to_vec(), TlsAcceptor::from(Arc::new(config)))
}

/// Puts https in front of `server`. Returns its port.
async fn in_front(server: &MockServer, shown: Shown) -> u16 {
    let (listener, to) = (TcpListener::bind("127.0.0.1:0").await.expect("a port"), *server.address());
    let port = listener.local_addr().expect("its address").port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let acceptor = shown.lock().expect("shown").clone();
            tokio::spawn(async move {
                let (Ok(mut from), Ok(mut to)) = (acceptor.accept(stream).await, TcpStream::connect(to).await) else { return };
                let _ = tokio::io::copy_bidirectional(&mut from, &mut to).await;
            });
        }
    });
    port
}

#[derive(Default)]
struct Heard(Mutex<Vec<TrustQuestion>>);

impl TrustListener for Heard {
    fn changed(&self, question: Option<TrustQuestion>) {
        self.0.lock().expect("heard").extend(question);
    }
}

#[tokio::test]
async fn the_password_waits_for_the_answer_and_a_change_is_told() {
    let server = server().await;
    let (certificate, first) = own_made();
    let shown: Shown = Arc::new(Mutex::new(first));
    let port = in_front(&server, shown.clone()).await;
    let address = format!("https://localhost:{port}");
    let (store, secrets) = fresh();
    let app = launch(&store, &secrets);
    let heard = Arc::new(Heard::default());
    app.watch_trust(heard.clone());
    let sign_in = || app.sign_in(address.clone(), "demo".into(), "demo".into());

    let Err(Error::Untrusted { question, message }) = sign_in().await else { panic!("nobody trusts it yet") };
    assert!(message.ends_with("To trust it, sign in again and compare the fingerprint."), "{message}");
    assert!(!question.is_changed && question.note.contains("Your password hasn't been sent yet"), "{question:?}");
    assert_eq!(server.received_requests().await.expect("recording").len(), 0);
    assert!(!is_trusted_certificate("localhost".into(), port, certificate.clone()));

    assert!(app.trust(question));
    assert!(is_trusted_certificate("LOCALHOST".into(), port, certificate.clone()));
    sign_in().await.expect("sign in");
    assert!(!app.server_trust(false).since.is_empty());
    assert!(heard.0.lock().expect("heard").is_empty(), "signing in asks by itself");

    // Another one, as after renewing it. The open connection would still do.
    *shown.lock().expect("shown") = own_made().1;
    app.inner.connect_anew();
    assert!(app.libraries().await.is_err());
    let now = heard.0.lock().expect("heard").clone();
    assert!(now.len() == 1 && now[0].is_changed, "{now:?}");
    assert!(app.server_trust(false).is_refused);

    // A third one, while the question about the second was open.
    *shown.lock().expect("shown") = own_made().1;
    assert!(app.libraries().await.is_err());
    assert!(app.trust(now[0].clone()));
    assert!(is_trusted_certificate("localhost".into(), port, certificate.clone()), "too late");
    let third = app.trust_question(false).expect("a question");
    assert_ne!(third.fingerprint, now[0].fingerprint);
    assert!(app.trust(third));
    assert!(!is_trusted_certificate("localhost".into(), port, certificate));
    assert!(!app.server_trust(false).is_refused);
    assert_eq!(app.trust_question(false), None);

    assert!(app.stop_trusting(false));
    assert!(app.libraries().await.is_err());
    assert!(app.trust_question(false).is_some_and(|q| !q.is_changed));
    let again = app.trust_question(false).expect("a question");
    app.trust(again);

    tokio::time::timeout(Duration::from_secs(10), app.sign_out()).await.expect("in time").expect("sign out");
    // Once the server has heard of it, over a connection that needs the trust.
    let saved = || store.get::<Vec<serde_json::Value>>("trusted.certificates").expect("readable").unwrap_or_default();
    tokio::time::timeout(Duration::from_secs(10), async {
        while !saved().is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("it goes with the server");
    let asked = server.received_requests().await.expect("recording");
    assert!(asked.iter().any(|r| r.url.path() == "/Sessions/Logout"), "the server still has the session");
}
