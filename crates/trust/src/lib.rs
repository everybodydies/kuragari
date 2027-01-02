//! Certificates that the device doesn't trust and the user does, each for one
//! server.
//!
//! Checking is never off: what the device trusts is fine, and what it refuses
//! only passes if it is, byte for byte, the certificate the user trusted for that
//! server. That the server also has the certificate's key is checked either way.
//! What was refused is kept ([`refused`]), so that the user can be asked.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use rustls::client::Resumption;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime};
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};
use url::Url;
use x509_parser::x509::X509Version;

pub mod relay;

/// A server as its address names it: `https` only, as nothing else has a certificate.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Server {
    host: String,
    port: u16,
}

impl Server {
    /// Of any address on it. `None`: it isn't an https address.
    pub fn of(url: &str) -> Option<Self> {
        let url = Url::parse(url).ok().filter(|u| matches!(u.scheme(), "https" | "wss"))?;
        Some(Self::new(url.host_str()?, url.port_or_known_default()?))
    }

    /// The same of an address without https.
    fn without_https(url: &str) -> Option<Self> {
        let url = Url::parse(url).ok().filter(|u| matches!(u.scheme(), "http" | "ws"))?;
        Some(Self::new(url.host_str()?, url.port_or_known_default()?))
    }

    pub fn new(host: &str, port: u16) -> Self {
        let host = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase();
        // One address can be written in several ways.
        let host = host.parse::<IpAddr>().map_or(host, |ip| ip.to_string());
        Self { host, port }
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Where it is noted what a server at this host had whose port isn't known.
    fn somewhere(host: &str) -> Self {
        Self { host: host.to_owned(), port: 0 }
    }
}

/// "jellyfin.home:8920", without the port where it is the usual one.
impl std::fmt::Display for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.host.contains(':'), self.port) {
            (false, 443) => write!(f, "{}", self.host),
            (true, 443) => write!(f, "[{}]", self.host),
            (false, port) => write!(f, "{}:{port}", self.host),
            (true, port) => write!(f, "[{}]:{port}", self.host),
        }
    }
}

/// The SHA-256 of a whole certificate.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    pub fn of(certificate: &[u8]) -> Self {
        Self(Sha256::digest(certificate).into())
    }

    /// As [`Display`](std::fmt::Display) writes it.
    pub fn parse(text: &str) -> Option<Self> {
        let mut bytes = [0; 32];
        let mut parts = text.split(':');
        for byte in &mut bytes {
            let part = parts.next().filter(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))?;
            *byte = u8::from_str_radix(part, 16).ok()?;
        }
        parts.next().is_none().then_some(Self(bytes))
    }
}

/// "4B:0E:91:…", as OpenSSL and browsers write it.
impl std::fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, byte) in self.0.iter().enumerate() {
            write!(f, "{}{byte:02X}", if i == 0 { "" } else { ":" })?;
        }
        Ok(())
    }
}

impl std::fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self}")
    }
}

/// Why the device doesn't trust a certificate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The server made it itself.
    OwnMade,
    /// Whoever issued it is unknown here.
    UnknownIssuer,
    Expired,
    NotYetValid,
    /// It is for another address.
    OtherName,
    Other,
}

/// A certificate that was turned down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub server: Server,
    pub fingerprint: Fingerprint,
    pub why: Why,
    /// Who issued it, if it says so.
    pub issuer: Option<String>,
    /// In seconds since 1970.
    pub valid_until: Option<i64>,
    /// The user trusted another one for this server.
    pub instead_of: Option<Fingerprint>,
}

impl Refused {
    /// `None`: nobody should be asked to trust it, as it is broken or was
    /// called back by who issued it.
    fn new(server: &Server, certificate: &[u8], error: &CertificateError) -> Option<Self> {
        if matches!(error, CertificateError::Revoked | CertificateError::BadEncoding) {
            return None;
        }
        let (_, read) = x509_parser::parse_x509_certificate(certificate).ok()?;
        let why = match error {
            _ if read.issuer() == read.subject() => Why::OwnMade,
            CertificateError::Expired | CertificateError::ExpiredContext { .. } => Why::Expired,
            CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => Why::NotYetValid,
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => Why::OtherName,
            CertificateError::UnknownIssuer => Why::UnknownIssuer,
            _ => Why::Other,
        };
        let name = |names: Vec<&x509_parser::x509::AttributeTypeAndValue>| {
            let name = names.first()?.as_str().ok()?;
            // Whoever made the certificate chose it: nothing that could pass for
            // more of the question it is shown in.
            let name: String = name.chars().filter(|c| !c.is_control() && !is_invisible(*c)).take(64).collect();
            Some(name.trim().to_owned()).filter(|n| !n.is_empty())
        };
        let issuer = name(read.issuer().iter_common_name().collect()).or_else(|| name(read.issuer().iter_organization().collect()));
        Some(Self {
            server: server.clone(),
            fingerprint: Fingerprint::of(certificate),
            why,
            issuer,
            valid_until: Some(read.validity().not_after.timestamp()),
            instead_of: trusted(server),
        })
    }
}

/// Marks that turn the direction of text or can't be seen.
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

type Listener = Arc<dyn Fn(&Server, Option<&Refused>) + Send + Sync>;

#[derive(Default)]
struct Known {
    trusted: HashMap<Server, Fingerprint>,
    refused: HashMap<Server, Refused>,
    /// Where http addresses were last sent on to. Another service at the same host
    /// has its own.
    sent_on: HashMap<Server, Server>,
    listener: Option<Listener>,
}

impl Known {
    fn forget_refused(&mut self, server: &Server) {
        self.refused.remove(server);
        self.refused.remove(&Server::somewhere(&server.host));
    }
}

/// For the whole app: each of its connections is checked by it.
fn known() -> MutexGuard<'static, Known> {
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    KNOWN.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner)
}

/// From now on `server` may have this certificate, and no other that the
/// device doesn't trust.
pub fn trust(server: Server, certificate: Fingerprint) {
    let mut known = known();
    known.forget_refused(&server);
    known.trusted.insert(server, certificate);
}

/// The certificate trusted for `server` no longer is. Connections that are open
/// stay so: whoever calls this makes its clients anew.
pub fn forget(server: &Server) {
    let mut known = known();
    known.trusted.remove(server);
    known.forget_refused(server);
}

pub fn trusted(server: &Server) -> Option<Fingerprint> {
    known().trusted.get(server).copied()
}

/// The certificate `server` had when it was last turned down, until one is
/// accepted.
pub fn refused(server: &Server) -> Option<Refused> {
    let known = known();
    if let Some(refused) = known.refused.get(server) {
        return Some(refused.clone());
    }
    let refused = known.refused.get(&Server::somewhere(&server.host))?;
    Some(Refused { server: server.clone(), instead_of: known.trusted.get(server).copied(), ..refused.clone() })
}

/// Call it before following a redirect to an address of the same host, with the
/// one first asked for: an error doesn't say where the request had got to.
pub fn sent_on(first: &str, to: &str) {
    if let (None, Some(from), Some(to)) = (Server::of(first), Server::without_https(first), Server::of(to)) {
        known().sent_on.insert(from, to);
    }
}

/// The server behind `url`: its own if it is an https address, or the one an http
/// address was sent on to.
pub fn behind(url: &str) -> Option<Server> {
    Server::of(url).or_else(|| known().sent_on.get(&Server::without_https(url)?).cloned())
}

/// Whether `to` is another https server at the host of `from`, whose certificate only
/// the user trusts: a check isn't told the port, so that one mustn't be asked over the
/// connections of this one.
pub fn is_beside(from: &str, to: &str) -> bool {
    let (Some(from), Some(to)) = (behind(from), Server::of(to)) else { return false };
    from.host == to.host && from.port != to.port && trusted(&from).is_some()
}

/// Calls `told` when a server's certificate is turned down, for each certificate
/// once, and with `None` when one is accepted again. From any thread. With
/// [`Refused::instead_of`] the server has another than the one trusted for it.
pub fn on_news(told: impl Fn(&Server, Option<&Refused>) + Send + Sync + 'static) {
    known().listener = Some(Arc::new(told));
}

/// Whether this is the certificate trusted for `server`, for connections that
/// iOS makes. Says so only for a certificate the device refuses itself.
pub fn is_trusted(server: &Server, certificate: &[u8]) -> bool {
    trusted(server) == Some(Fingerprint::of(certificate))
}

/// Notes what a check of `server` found.
fn note(server: &Server, refused: Option<Refused>) {
    let mut known = known();
    let last = match &refused {
        Some(refused) => known.refused.insert(server.clone(), refused.clone()),
        None => known.refused.remove(server),
    };
    let told = known.listener.clone().filter(|_| last != refused);
    // It may ask about what is noted here.
    drop(known);
    if let Some(told) = told {
        told(server, refused.as_ref());
    }
}

/// Which servers a client may use what the user trusts for.
#[derive(Debug, Clone)]
pub enum For {
    /// The one it is for. After a redirect to another, only what the device trusts.
    Server(Server),
    /// Any at the host of this address without https, which can lead to one with it.
    Host(Server),
    /// Any, as pictures come from several. It notes nothing.
    Any,
}

impl For {
    /// The server of `url`.
    pub fn address(url: &str) -> Self {
        if let Some(server) = Server::of(url) {
            return For::Server(server);
        }
        For::Host(Server::without_https(url).unwrap_or_else(|| Server::somewhere("")))
    }

    /// Where to note what `host` had, if it is one of these.
    fn noted_as(&self, host: &str) -> Option<Server> {
        match self {
            For::Server(server) => (server.host == host).then(|| server.clone()),
            For::Host(own) => (own.host == host).then(|| known().sent_on.get(own).cloned().unwrap_or_else(|| Server::somewhere(host))),
            For::Any => None,
        }
    }
}

#[derive(Debug)]
struct Verifier {
    device: Arc<dyn ServerCertVerifier>,
    algorithms: WebPkiSupportedAlgorithms,
    whom: For,
}

impl Verifier {
    /// rustls doesn't read certificates of X.509's first version, which
    /// `openssl x509 -req` makes. This does the same check with the key in it.
    /// `e`: what rustls said, for all others.
    fn by_an_old_one(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
        e: rustls::Error,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let Ok((_, read)) = x509_parser::parse_x509_certificate(certificate) else { return Err(e) };
        if read.version() != X509Version::V1 || !matches!(e, rustls::Error::InvalidCertificate(_)) {
            return Err(e);
        }
        let key = SubjectPublicKeyInfoDer::from(read.public_key().raw);
        let Ok(key) = webpki::RawPublicKeyEntity::try_from(&key) else { return Err(e) };
        let known = self.algorithms.mapping.iter().filter(|(scheme, _)| *scheme == signature.scheme).flat_map(|(_, known)| *known);
        match { known }.any(|a| key.verify_signature(*a, message, signature.signature()).is_ok()) {
            true => Ok(HandshakeSignatureValid::assertion()),
            false => Err(CertificateError::BadSignature.into()),
        }
    }

    fn is_trusted(&self, host: &str, certificate: &[u8]) -> bool {
        match &self.whom {
            For::Server(server) => server.host == host && is_trusted(server, certificate),
            // The port isn't known here. At the same host the same certificate
            // is the same server, or one that has its key.
            For::Host(own) if own.host != host => false,
            For::Host(_) | For::Any => {
                let print = Fingerprint::of(certificate);
                let known = known();
                if let For::Host(own) = &self.whom
                    && let Some(server) = known.sent_on.get(own)
                {
                    return known.trusted.get(server) == Some(&print);
                }
                known.trusted.iter().any(|(server, trusted)| server.host == host && *trusted == print)
            }
        }
    }
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let host = Server::new(&name.to_str(), 443).host;
        let own = self.whom.noted_as(&host);
        // First, as the device's check logs an error for each one that it refuses.
        let checked = if self.is_trusted(&host, certificate) {
            Ok(ServerCertVerified::assertion())
        } else {
            self.device.verify_server_cert(certificate, chain, name, ocsp, now)
        };
        let refused = match &checked {
            Ok(_) => None,
            Err(rustls::Error::InvalidCertificate(error)) => Some(error),
            // That says nothing of the certificate.
            Err(_) => return checked,
        };
        if let Some(server) = own {
            let found = refused.map(|error| Refused::new(&server, certificate, error));
            // One that nobody can be asked about isn't noted.
            if found.as_ref().is_none_or(Option::is_some) {
                note(&server, found.flatten());
            }
        }
        checked
    }

    // That the server has the certificate's key is checked for every one: a
    // certificate can be copied, as every server hands it out.

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.device.verify_tls12_signature(message, certificate, signature).or_else(|e| self.by_an_old_one(message, certificate, signature, e))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.device.verify_tls13_signature(message, certificate, signature).or_else(|e| self.by_an_old_one(message, certificate, signature, e))
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.device.supported_verify_schemes()
    }
}

fn config(whom: For, protocols: &[&[u8]]) -> Result<ClientConfig, rustls::Error> {
    let provider = CryptoProvider::get_default().cloned().unwrap_or_else(|| Arc::new(rustls::crypto::aws_lc_rs::default_provider()));
    let algorithms = provider.signature_verification_algorithms;
    let device = Arc::new(rustls_platform_verifier::Verifier::new(provider.clone())?);
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Verifier { device, algorithms, whom }))
        .with_no_client_auth();
    // A resumed session skips the check: a changed certificate would go unnoticed.
    config.resumption = Resumption::disabled();
    config.alpn_protocols = protocols.iter().map(|p| p.to_vec()).collect();
    Ok(config)
}

/// Has the client `builder` makes accept what the user trusts for `whom`.
/// With `http1_only` on the builder, use [`secure_http1`].
pub fn secure(builder: reqwest::ClientBuilder, whom: For) -> reqwest::ClientBuilder {
    with(builder, config(whom, &[b"h2", b"http/1.1"]))
}

/// The same for a client that speaks only HTTP/1.1, such as for a websocket.
pub fn secure_http1(builder: reqwest::ClientBuilder, whom: For) -> reqwest::ClientBuilder {
    with(builder.http1_only(), config(whom, &[b"http/1.1"]))
}

fn with(builder: reqwest::ClientBuilder, config: Result<ClientConfig, rustls::Error>) -> reqwest::ClientBuilder {
    match config {
        Ok(config) => builder.tls_backend_preconfigured(config),
        // reqwest's own check then, which trusts nothing else.
        Err(e) => {
            log::warn!("only what the device trusts is accepted: {e}");
            builder
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_its_host_and_port() {
        let of = |url| Server::of(url).map(|s| s.to_string());
        assert_eq!(of("https://Jellyfin.Home./jf/").as_deref(), Some("jellyfin.home"));
        assert_eq!(of("https://me:secret@jellyfin.home:8920/web").as_deref(), Some("jellyfin.home:8920"));
        assert_eq!(of("https://[FD00::1]:8920").as_deref(), Some("[fd00::1]:8920"));
        assert_eq!(of("http://jellyfin.home:8096"), None);
        assert_ne!(Server::of("https://a:1"), Server::of("https://a:2"));
    }

    #[test]
    fn a_fingerprint_reads_back() {
        let print = Fingerprint::of(b"a");
        assert!(print.to_string().starts_with("CA:97:81:12"));
        assert_eq!(Fingerprint::parse(&print.to_string()), Some(print));
        for wrong in ["", "CA:97", &format!("{print}:00"), &print.to_string().replace("CA", "+A")] {
            assert_eq!(Fingerprint::parse(wrong), None, "{wrong}");
        }
    }
}
