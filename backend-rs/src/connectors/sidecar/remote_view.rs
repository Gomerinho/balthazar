//! The WebSocket relay between a member's browser and the sidecar's remote-browser display
//! (`/remote/view/{processId}`): binary frames both ways, one side ending closes the other.

use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, WebSocket};
use futures::{SinkExt, StreamExt};
use http::{HeaderMap, HeaderName, HeaderValue, header};
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message as UpstreamMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::CloseFrame as UpstreamCloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::connectors::sidecar::client::API_KEY_HEADER;
use crate::error::{AppError, AppResult};
use crate::http::client_ip::RequestOrigin;

/// The VNC bytes travel as binary frames; noVNC asks for this subprotocol.
pub const SUBPROTOCOL: &str = "binary";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The size of the client's screen, for the sidecar's virtual display (the sidecar clamps it).
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}

pub type Upstream = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The largest message accepted from the member's browser: noVNC sends key, pointer and small
/// clipboard messages; nothing legitimate comes close to this.
pub const MAX_CLIENT_MESSAGE_BYTES: usize = 256 * 1024;

/// A browser WebSocket handshake carries cookies and is not covered by CORS: when it names an
/// Origin, that must be this server's own (scheme, host and port, explicit default ports and
/// IPv6 hosts included, as the CORS filter compares them). A client without one (not a browser)
/// is let through.
pub fn same_origin(origin: &RequestOrigin, headers: &HeaderMap) -> bool {
    let Some(value) = headers.get(header::ORIGIN) else {
        return true;
    };
    value
        .to_str()
        .is_ok_and(|o| crate::http::is_same_origin(origin, o))
}

/// `http(s)://host` as `ws(s)://host`, whatever the case of the scheme.
pub fn websocket_url(base: &str) -> String {
    match base.split_at_checked(4) {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => {
            // "s" of https keeps its case out of the way: ws:// or wss:// only.
            match rest.strip_prefix(['s', 'S']) {
                Some(after) => format!("wss{after}"),
                None => format!("ws{rest}"),
            }
        }
        _ => base.to_owned(),
    }
}

/// Opens the sidecar's end, presenting the shared key and the `binary` subprotocol.
pub async fn connect(url: &str, key: Option<&str>) -> AppResult<Upstream> {
    let unavailable = || {
        AppError::status(
            http::StatusCode::BAD_GATEWAY,
            "The remote browser is unavailable",
        )
    };
    let mut request = url.into_client_request().map_err(|_| unavailable())?;
    let headers = request.headers_mut();
    headers.insert(
        header::SEC_WEBSOCKET_PROTOCOL,
        HeaderValue::from_static(SUBPROTOCOL),
    );
    if let Some(key) = key {
        let value = HeaderValue::from_str(key).map_err(|_| unavailable())?;
        let name = HeaderName::from_bytes(API_KEY_HEADER.as_bytes()).map_err(|_| unavailable())?;
        headers.insert(name, value);
    }
    let (stream, _) =
        tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(request))
            .await
            .map_err(|_| unavailable())?
            .map_err(|_| unavailable())?;
    Ok(stream)
}

/// Pumps frames until either side ends, then closes the other.
pub async fn relay(client: WebSocket, upstream: Upstream) {
    let (mut client_tx, mut client_rx) = client.split();
    let (mut upstream_tx, mut upstream_rx) = upstream.split();

    let to_upstream = async {
        while let Some(Ok(message)) = client_rx.next().await {
            let forwarded = match message {
                Message::Binary(bytes) => UpstreamMessage::Binary(bytes),
                Message::Text(text) => UpstreamMessage::Text(text.as_str().into()),
                Message::Ping(bytes) => UpstreamMessage::Ping(bytes),
                Message::Pong(bytes) => UpstreamMessage::Pong(bytes),
                Message::Close(_) => break,
            };
            if upstream_tx.send(forwarded).await.is_err() {
                break;
            }
        }
        drop(
            upstream_tx
                .send(UpstreamMessage::Close(Some(UpstreamCloseFrame {
                    code: CloseCode::Normal,
                    reason: "".into(),
                })))
                .await,
        );
    };
    let to_client = async {
        while let Some(Ok(message)) = upstream_rx.next().await {
            let forwarded = match message {
                UpstreamMessage::Binary(bytes) => Message::Binary(bytes),
                UpstreamMessage::Text(text) => Message::Text(text.as_str().into()),
                UpstreamMessage::Ping(bytes) => Message::Ping(bytes),
                UpstreamMessage::Pong(bytes) => Message::Pong(bytes),
                UpstreamMessage::Close(_) => break,
                UpstreamMessage::Frame(_) => continue,
            };
            if client_tx.send(forwarded).await.is_err() {
                break;
            }
        }
        drop(
            client_tx
                .send(Message::Close(Some(CloseFrame {
                    code: 1000,
                    reason: "".into(),
                })))
                .await,
        );
    };
    tokio::select! {
        () = to_upstream => {}
        () = to_client => {}
    }
}
