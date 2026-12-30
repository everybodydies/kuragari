//! The websocket against a small server of its own.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use jellyfin::{Client, DeviceInfo, Error, Session, SocketMessage};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};

async fn listen(path: &str) -> (TcpListener, Client) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let base = format!("http://{}{path}", listener.local_addr().expect("addr"));
    let device =
        DeviceInfo { client: "Kuragari".into(), version: "1".into(), device: "Test".into(), device_id: "dev 1".into() };
    let session: Session = serde_json::from_value(json!({
        "access_token": "tok-abc", "user_id": "u1", "user_name": "kim", "server_id": "s1"
    }))
    .expect("session");
    (listener, Client::new(&base, device).expect("client").with_session(session))
}

async fn accept(listener: &TcpListener) -> WebSocketStream<TcpStream> {
    let (tcp, _) = listener.accept().await.expect("accept");
    tokio_tungstenite::accept_async(tcp).await.expect("handshake")
}

fn message(kind: &str, data: serde_json::Value) -> Message {
    Message::text(json!({ "MessageType": kind, "Data": data }).to_string())
}

#[tokio::test]
async fn messages_arrive_and_keep_alives_are_answered() {
    let (listener, client) = listen("/jf").await;
    let server = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.expect("accept");
        #[allow(clippy::result_large_err)]
        let check = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
            assert_eq!(req.uri(), "/jf/socket?deviceId=dev+1");
            let auth = req.headers()["authorization"].to_str().expect("text");
            assert!(auth.contains("tok-abc"));
            Ok(resp)
        };
        let mut ws = tokio_tungstenite::accept_hdr_async(tcp, check).await.expect("handshake");
        ws.send(message("ForceKeepAlive", json!(60))).await.expect("send");
        let answer = ws.next().await.expect("open").expect("frame");
        assert!(answer.to_text().expect("text").contains("KeepAlive"));
        ws.send(Message::Ping(vec![1].into())).await.expect("send");
        assert_eq!(ws.next().await.expect("open").expect("frame"), Message::Pong(vec![1].into()));
        ws.send(message("LibraryChanged", json!("ü"))).await.expect("send");
        ws.close(None).await.expect("close");
    });
    let mut socket = client.connect_socket().await.expect("connects");
    let got = socket.next().await.expect("open").expect("message");
    assert_eq!(got, SocketMessage::Other { kind: "LibraryChanged".into(), data: json!("ü") });
    assert!(socket.next().await.is_none(), "closed by the server");
    server.await.expect("server");
}

#[tokio::test]
async fn a_lost_connection_ends_and_a_new_one_works() {
    let (listener, client) = listen("").await;
    let server = tokio::spawn(async move {
        // Gone without a goodbye.
        drop(accept(&listener).await);
        let mut ws = accept(&listener).await;
        ws.send(message("LibraryChanged", json!(1))).await.expect("send");
        ws
    });
    let mut socket = client.connect_socket().await.expect("connects");
    assert!(!matches!(socket.next().await, Some(Ok(_))));
    let mut socket = client.connect_socket().await.expect("connects again");
    assert!(matches!(socket.next().await, Some(Ok(_))));
    server.await.expect("server");
}

#[tokio::test]
async fn a_silent_server_counts_as_lost() {
    let (listener, client) = listen("").await;
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        ws.send(message("ForceKeepAlive", json!(1.2))).await.expect("send");
        ws
    });
    let mut socket = client.connect_socket().await.expect("connects");
    let _open = server.await.expect("server");
    let lost = tokio::time::timeout(Duration::from_secs(10), socket.next()).await.expect("notices");
    assert!(matches!(lost, Some(Err(Error::Socket(_)))), "{lost:?}");
}

/// A proxy that doesn't let websockets through, or answers with a stored one.
#[tokio::test]
async fn a_wrong_answer_is_no_websocket() {
    for answer in [
        "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n",
        "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n",
        "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
         Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n",
    ] {
        let (listener, client) = listen("").await;
        let server = tokio::spawn(async move {
            let (mut tcp, _) = listener.accept().await.expect("accept");
            let _ = tcp.read(&mut [0; 4096]).await;
            tcp.write_all(answer.as_bytes()).await.expect("write");
            tcp
        });
        let res = client.connect_socket().await;
        assert!(matches!(res, Err(Error::Socket(_))), "{answer}: {res:?}");
        server.await.expect("server");
    }
}
