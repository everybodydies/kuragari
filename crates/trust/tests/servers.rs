//! Against real TLS servers with certificates of their own.

use std::io;
use std::sync::{Arc, Mutex};

use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, DnType, IsCa, KeyPair, PKCS_ECDSA_P256_SHA256};
use rustls::ServerConfig;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use trust::{Fingerprint, For, Server, Why, relay};

/// A certificate and the key the server has for it.
#[derive(Debug, Clone)]
struct Made {
    certificate: CertificateDer<'static>,
    key: Arc<KeyPair>,
}

impl Made {
    fn print(&self) -> Fingerprint {
        Fingerprint::of(&self.certificate)
    }
}

fn params(name: &str) -> CertificateParams {
    let mut params = CertificateParams::new(vec![name.to_owned()]).unwrap();
    params.distinguished_name.push(DnType::CommonName, name);
    params
}

fn own_made(params: CertificateParams) -> Made {
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).unwrap();
    Made { certificate: params.self_signed(&key).unwrap().der().clone(), key: Arc::new(key) }
}

/// Issued by "Home CA", which the device doesn't know.
fn issued(params: CertificateParams) -> Made {
    let mut ca = CertificateParams::default();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.distinguished_name.push(DnType::CommonName, "Home CA");
    let ca = CertifiedIssuer::self_signed(ca, KeyPair::generate().unwrap()).unwrap();
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).unwrap();
    Made { certificate: params.signed_by(&key, &ca).unwrap().der().clone(), key: Arc::new(key) }
}

/// Hands out whatever it has now.
#[derive(Debug)]
struct Shown(Mutex<Made>);

impl ResolvesServerCert for Shown {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let made = self.0.lock().unwrap().clone();
        let key = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(made.key.serialize_der()));
        let key = CryptoProvider::get_default().unwrap().key_provider.load_private_key(key).unwrap();
        // Without the check that they go together: a thief has only the certificate.
        Some(Arc::new(CertifiedKey::new(vec![made.certificate], key)))
    }
}

fn json(body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

struct Site {
    url: String,
    server: Server,
    shown: Arc<Shown>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Site {
    async fn start(made: Made) -> Self {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let shown = Arc::new(Shown(Mutex::new(made)));
        let config = ServerConfig::builder_with_provider(CryptoProvider::get_default().unwrap().clone()).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_cert_resolver(shown.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("https://localhost:{}", listener.local_addr().unwrap().port());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let heard = asked.clone();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let (acceptor, heard) = (acceptor.clone(), heard.clone());
                tokio::spawn(async move {
                    let mut stream = acceptor.accept(stream).await?;
                    let mut head = Vec::new();
                    while !head.ends_with(b"\r\n\r\n") {
                        head.push(stream.read_u8().await?);
                    }
                    let head = String::from_utf8_lossy(&head).into_owned();
                    // "/beside-8921": the service at that port.
                    let beside = head.split_once("/beside-").map(|(_, at)| at.chars().take_while(char::is_ascii_digit).collect::<String>());
                    let beside = beside.map(|port| {
                        format!("HTTP/1.1 302 Found\r\nLocation: https://localhost:{port}/there\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    });
                    let playback = json(r#"{"PlaySessionId":"p","MediaSources":[{"Id":"1","Container":"mkv","SupportsDirectPlay":true,"MediaStreams":[
                        {"Type":"Subtitle","Index":2,"Codec":"srt","IsExternal":true,"DeliveryUrl":"/Videos/1/1/Subtitles/2/0/Stream.srt"}]}]}"#);
                    let answer = if let Some(beside) = &beside {
                        beside
                    } else if head.contains("/PlaybackInfo") {
                        &playback
                    } else if head.starts_with("GET /away") {
                        "HTTP/1.1 302 Found\r\nLocation: http://example.com/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    } else if head.to_ascii_lowercase().contains("range: bytes=1-2") {
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 1-2/5\r\nContent-Length: 2\r\nConnection: close\r\n\r\nel"
                    } else {
                        "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nSet-Cookie: a=b\r\nConnection: close\r\n\r\nhello"
                    };
                    heard.lock().unwrap().push(head);
                    stream.write_all(answer.as_bytes()).await?;
                    stream.shutdown().await?;
                    io::Result::Ok(())
                });
            }
        });
        let server = Server::of(&url).unwrap();
        Self { url, server, shown, asked }
    }

    fn shows(&self, made: &Made) {
        *self.shown.0.lock().unwrap() = made.clone();
    }

    fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    async fn answers(&self, client: &reqwest::Client) -> bool {
        client.get(&self.url).send().await.is_ok()
    }
}

fn client(whom: For) -> reqwest::Client {
    trust::secure(reqwest::Client::builder(), whom).build().unwrap()
}

#[tokio::test]
async fn only_the_certificate_that_was_trusted_passes() {
    let (first, second) = (own_made(params("localhost")), own_made(params("localhost")));
    let site = Site::start(first.clone()).await;
    let client = client(For::address(&site.url));

    assert!(!site.answers(&client).await);
    assert_eq!(site.asked(), 0, "nothing was sent");
    let refused = trust::refused(&site.server).unwrap();
    assert_eq!((refused.fingerprint, refused.why, refused.instead_of), (first.print(), Why::OwnMade, None));
    assert!(refused.valid_until.is_some());

    trust::trust(site.server.clone(), first.print());
    assert!(site.answers(&client).await);
    assert_eq!(trust::refused(&site.server), None);

    site.shows(&second);
    assert!(!site.answers(&client).await);
    let refused = trust::refused(&site.server).unwrap();
    assert_eq!((refused.fingerprint, refused.instead_of), (second.print(), Some(first.print())));

    site.shows(&first);
    assert!(site.answers(&client).await);
    trust::forget(&site.server);
    assert!(!site.answers(&client).await);
}

#[tokio::test]
async fn the_certificate_without_its_key_is_no_use() {
    let real = own_made(params("localhost"));
    let thief = Made { certificate: real.certificate.clone(), key: own_made(params("localhost")).key };
    let site = Site::start(thief).await;
    trust::trust(site.server.clone(), real.print());
    assert!(!site.answers(&client(For::address(&site.url))).await);
    assert!(!site.answers(&client(For::Any)).await);
    assert_eq!(site.asked(), 0);
}

#[tokio::test]
async fn trust_is_for_one_server() {
    let made = own_made(params("localhost"));
    let (one, other) = (Site::start(made.clone()).await, Site::start(made.clone()).await);
    trust::trust(one.server.clone(), made.print());
    assert!(one.answers(&client(For::address(&one.url))).await);
    assert!(!other.answers(&client(For::address(&other.url))).await);
    // A client of the one that is sent on to the same one by another name.
    let by_number = one.url.replace("localhost", "127.0.0.1");
    assert!(client(For::address(&one.url)).get(by_number).send().await.is_err());
}

#[tokio::test]
async fn an_address_without_https_can_lead_to_one_with_it() {
    // Not "localhost", as here it is noted by host alone and the other tests use that one.
    let made = own_made(params("127.0.0.1"));
    let mut site = Site::start(made.clone()).await;
    site.url = site.url.replace("localhost", "127.0.0.1");
    site.server = Server::of(&site.url).unwrap();
    // It is at another port, and the redirect there isn't what this is about.
    let client = client(For::address("http://127.0.0.1:8096/jf"));
    assert!(!site.answers(&client).await);
    let refused = trust::refused(&site.server).unwrap();
    assert_eq!((refused.fingerprint, refused.server), (made.print(), site.server.clone()));
    trust::trust(site.server.clone(), made.print());
    assert!(site.answers(&client).await);
}

#[tokio::test]
async fn it_says_why() {
    let day = |year| rcgen::date_time_ymd(year, 1, 1);
    let mut expired = params("localhost");
    (expired.not_before, expired.not_after) = (day(2020), day(2021));
    for (made, why) in [(issued(params("localhost")), Why::UnknownIssuer), (own_made(expired), Why::OwnMade)] {
        let site = Site::start(made.clone()).await;
        let client = client(For::address(&site.url));
        assert!(!site.answers(&client).await);
        let refused = trust::refused(&site.server).unwrap();
        assert_eq!(refused.why, why);
        if why == Why::UnknownIssuer {
            assert_eq!(refused.issuer.as_deref(), Some("Home CA"));
        } else {
            assert_eq!(refused.valid_until, Some(1_609_459_200));
        }
        trust::trust(site.server.clone(), made.print());
        assert!(site.answers(&client).await, "{why:?}");
    }
}

#[tokio::test]
async fn a_change_is_told_once() {
    let (first, second) = (own_made(params("localhost")), own_made(params("localhost")));
    let site = Site::start(second.clone()).await;
    let told = Arc::new(Mutex::new(Vec::new()));
    let (heard, own) = (told.clone(), site.server.clone());
    trust::on_news(move |server, refused| {
        if *server == own {
            heard.lock().unwrap().push(refused.map(|r| (r.fingerprint, r.instead_of)));
        }
    });
    trust::trust(site.server.clone(), first.print());
    let client = client(For::address(&site.url));
    for _ in 0..3 {
        assert!(!site.answers(&client).await);
    }
    let changed = Some((second.print(), Some(first.print())));
    assert_eq!(*told.lock().unwrap(), [changed]);
    *site.shown.0.lock().unwrap() = first;
    assert!(site.answers(&client).await);
    assert_eq!(*told.lock().unwrap(), [changed, None]);
}

#[tokio::test]
async fn mpv_has_a_way_to_a_trusted_server_only() {
    let made = own_made(params("localhost"));
    let site = Site::start(made.clone()).await;
    let rt = tokio::runtime::Handle::current();
    let file = format!("{}/Videos/1/stream.mkv?ApiKey=a%2Fb", site.url);
    assert_eq!(relay::address(&rt, &file), file, "nothing is trusted yet");
    assert_eq!(relay::address(&rt, "/home/me/film.mkv"), "/home/me/film.mkv");

    trust::trust(site.server.clone(), made.print());
    let way = relay::address(&rt, &file);
    assert!(way.starts_with("http://127.0.0.1:") && way.ends_with("/Videos/1/stream.mkv?ApiKey=a%2Fb"), "{way}");
    // As mpv, which knows nothing of certificates here.
    let mpv = reqwest::Client::new();
    let answer = mpv.get(&way).header("Range", "bytes=1-2").header("Cookie", "no").send().await.unwrap();
    assert_eq!(answer.status(), 206);
    assert_eq!(answer.headers()["content-range"], "bytes 1-2/5");
    assert_eq!(answer.text().await.unwrap(), "el");
    let asked = site.asked.lock().unwrap().last().cloned().unwrap();
    assert!(asked.starts_with("GET /Videos/1/stream.mkv?ApiKey=a%2Fb HTTP"), "{asked}");
    assert!(!asked.to_ascii_lowercase().contains("cookie"));

    // Parts of a stream are named beside it.
    let beside = url::Url::parse(&way).unwrap().join("hls1/main/0.ts").unwrap();
    assert_eq!(mpv.get(beside).send().await.unwrap().text().await.unwrap(), "hello");

    let mut wrong = url::Url::parse(&way).unwrap();
    wrong.set_path("/0123456789abcdef0123456789abcdef/Videos/1/stream.mkv");
    assert_eq!(mpv.get(wrong).send().await.unwrap().status(), 404);
    assert_eq!(mpv.post(&way).send().await.unwrap().status(), 405);
    let away = relay::address(&rt, &format!("{}/away", site.url));
    assert_eq!(mpv.get(away).send().await.unwrap().status(), 502);

    site.shows(&own_made(params("localhost")));
    assert_eq!(mpv.get(&way).send().await.unwrap().status(), 502);
    relay::forget(&site.server);
    assert_eq!(mpv.get(&way).send().await.unwrap().status(), 404);
}

#[tokio::test]
async fn signing_in_says_who_was_turned_down_and_no_more() {
    let site = Site::start(own_made(params("localhost"))).await;
    let device = jellyfin::DeviceInfo { client: "c".into(), version: "1".into(), device: "d".into(), device_id: "i".into() };
    let address = site.url.replace("//", "//me:secret@");
    let Err(e) = jellyfin::Client::discover(&address, device).await else { panic!("nobody trusts it") };
    assert_eq!(e.refused_by(), Some(site.server.clone()));
    // It can be logged.
    assert!(!format!("{e:?} {e}").contains("secret"), "{e:?}");
    assert!(!e.to_string().contains("System"), "{e}");
}

/// The parts of a DER sequence, each with its head.
fn parts(der: &[u8]) -> Vec<&[u8]> {
    let size = |der: &[u8]| match der[1] {
        long @ 0x81.. => {
            let head = 2 + usize::from(long & 0x7f);
            (head, der[2..head].iter().fold(0, |size, byte| size << 8 | usize::from(*byte)))
        }
        short => (2, usize::from(short)),
    };
    let (head, all) = size(der);
    let (mut rest, mut parts) = (&der[head..head + all], Vec::new());
    while !rest.is_empty() {
        let (head, size) = size(rest);
        let (part, after) = rest.split_at(head + size);
        parts.push(part);
        rest = after;
    }
    parts
}

fn sequence(parts: &[&[u8]]) -> Vec<u8> {
    let inside = parts.concat();
    let size = u16::try_from(inside.len()).unwrap();
    let size = if size < 0x100 { vec![0x81, size as u8] } else { [&[0x82], size.to_be_bytes().as_slice()].concat() };
    [&[0x30], size.as_slice(), &inside].concat()
}

/// As `openssl x509 -req` makes one: of the first version, without extensions.
#[tokio::test]
async fn one_of_the_first_version_can_be_trusted_too() {
    let mut made = own_made(params("localhost"));
    let whole = parts(&made.certificate);
    let inside: Vec<&[u8]> = parts(whole[0]).into_iter().filter(|part| !matches!(part[0], 0xa0 | 0xa3)).collect();
    made.certificate = sequence(&[&sequence(&inside), whole[1], whole[2]]).into();

    let site = Site::start(made.clone()).await;
    let client = client(For::address(&site.url));
    assert!(!site.answers(&client).await);
    assert!(trust::refused(&site.server).is_some());
    trust::trust(site.server.clone(), made.print());
    assert!(site.answers(&client).await);

    // Its key is still asked for.
    site.shows(&Made { key: own_made(params("localhost")).key, ..made });
    assert!(!site.answers(&client).await);
}

#[tokio::test]
async fn an_http_address_leads_to_the_question_too() {
    let site = Site::start(own_made(params("localhost"))).await;
    let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = http.local_addr().unwrap().port();
    let to = site.url.clone();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = http.accept().await.unwrap();
            let _ = stream.read(&mut [0; 4096]).await;
            let answer = format!("HTTP/1.1 308 Permanent Redirect\r\nLocation: {to}/there\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            stream.write_all(answer.as_bytes()).await.unwrap();
        }
    });
    let client = seerr::Client::new(&format!("http://localhost:{port}/seerr"), "key").unwrap();
    assert!(client.status().await.is_err());
    assert_eq!(client.moved_to(), Some(format!("{}/seerr", site.url)));

    let device = jellyfin::DeviceInfo { client: "c".into(), version: "1".into(), device: "d".into(), device_id: "i".into() };
    let Err(e) = jellyfin::Client::discover(&format!("http://localhost:{port}"), device).await else { panic!("nobody trusts it") };
    assert_eq!(e.refused_by(), Some(site.server.clone()), "{e:?}");
    assert!(trust::refused(&site.server).is_some());
}

#[tokio::test]
async fn two_services_at_one_host_are_not_mixed_up() {
    let (jellyfin, seerr) = (Site::start(own_made(params("localhost"))).await, Site::start(own_made(params("localhost"))).await);
    let (at_jellyfin, at_seerr) = ("http://localhost:18096", "http://localhost:15055");
    let client = client(For::address(at_seerr));
    trust::sent_on(at_seerr, &seerr.url);
    // Jellyfin's comes in between.
    trust::sent_on(at_jellyfin, &jellyfin.url);
    assert!(!seerr.answers(&client).await);
    assert_eq!(trust::behind(at_seerr), Some(seerr.server.clone()));
    assert_eq!(trust::behind(at_jellyfin), Some(jellyfin.server.clone()));
    assert!(trust::refused(&seerr.server).is_some());
    assert_eq!(trust::refused(&jellyfin.server), None);
}

#[tokio::test]
async fn trust_ends_at_the_port() {
    // The same certificate, as a service beside it can have.
    let made = own_made(params("localhost"));
    let (site, other) = (Site::start(made.clone()).await, Site::start(made.clone()).await);
    trust::trust(site.server.clone(), made.print());
    let device = || jellyfin::DeviceInfo { client: "c".into(), version: "1".into(), device: "d".into(), device_id: "i".into() };
    let to_other = format!("{}/beside-{}", site.url, other.server.port());

    let client = jellyfin::Client::new(&site.url, device()).unwrap();
    assert!(client.get_bytes(&format!("{}/there", site.url)).await.is_ok());
    assert!(client.get_bytes(&to_other).await.is_err(), "sent on to it");
    assert!(client.get_bytes(&other.url).await.is_err(), "asked for it");
    // Without https:// it tries further addresses, and says this if none is Jellyfin.
    for typed in [to_other.as_str(), to_other.trim_start_matches("https://")] {
        let Err(e) = jellyfin::Client::discover(typed, device()).await else { panic!("it is another server") };
        assert!(matches!(&e, jellyfin::Error::Redirected(to) if to.starts_with(&other.url)), "{e:?}");
    }
    assert_eq!(other.asked(), 0);
    assert_eq!((trust::refused(&site.server), trust::refused(&other.server)), (None, None));
}

#[tokio::test]
async fn only_mpv_goes_through_here() {
    let made = own_made(params("localhost"));
    let site = Site::start(made.clone()).await;
    trust::trust(site.server.clone(), made.print());
    let device = jellyfin::DeviceInfo { client: "c".into(), version: "1".into(), device: "d".into(), device_id: "i".into() };
    let client = jellyfin::Client::new(&site.url, device).unwrap();
    client.set_session(Some(jellyfin::Session { access_token: "token".into(), user_id: "u".into(), ..Default::default() }));
    let start = client.playback_info("1").await.unwrap();

    // A download gets its subtitles itself, signed in.
    client.get_bytes(&start.external_subtitles[0].url).await.unwrap();
    let asked = site.asked.lock().unwrap().last().unwrap().to_lowercase();
    assert!(asked.contains("stream.srt") && asked.contains("authorization: "), "{asked}");

    let start = start.for_mpv();
    for url in [&start.stream_url, &start.external_subtitles[0].url] {
        assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    }
}
