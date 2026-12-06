//! A window owns its process: closing it ends the server. A browser tab does
//! not — closing it tells the server nothing — so a legato started by double-click
//! and shown in a browser outlived its page and kept running until someone
//! found it in the task manager. The page therefore holds a connection open for
//! as long as it lives, and the server watches those connections instead of a
//! window.
//!
//! The connection is a WebSocket rather than a request left pending. A browser
//! gives an origin six HTTP/1.1 connections, and one held for the whole session
//! would take a sixth of the parallel reads the panels rely on; WebSockets come
//! out of a separate allowance. Nothing is ever sent over it: the page has
//! nothing to say, and the server only needs to notice when the socket closes.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use hyper_util::rt::TokioIo;
use sha1::{Digest, Sha1};
use tokio::io::AsyncReadExt;

use super::{Params, Server, Signal, header_str, local_origin, param, plain, same_token};

/// The pages holding the session, and the signal that fires once none has for
/// long enough.
#[derive(Default)]
pub(crate) struct Presence(Mutex<Held>);

#[derive(Default)]
struct Held {
    /// `abandoned` was called: pages are asked to hold the session.
    held: bool,
    /// Each open socket, with what closes it.
    open: HashMap<u64, Signal>,
    next: u64,
    grace: Duration,
    /// Invalidates a countdown that was already running when a page arrived
    /// and left again: only the latest countdown may fire `gone`.
    generation: u64,
    gone: Signal,
    shut: bool,
}

impl Presence {
    pub fn holding(&self) -> bool {
        self.0.lock().unwrap().held
    }

    /// Drops every held socket, so that a server stopped by Ctrl+C tells its
    /// pages so rather than leaving them talking to a closed port.
    pub fn close_all(&self) {
        for close in self.0.lock().unwrap().open.values() {
            close.fire();
        }
    }
}

impl Server {
    /// Asks every page served from now on to hold the session, and returns a
    /// signal that fires once no page has held it: none arriving within `first`
    /// of the call, or none coming back within `grace` of the last one leaving.
    /// `grace` is what lets a reload through, since it closes the old socket
    /// before the new page opens its own.
    ///
    /// It must be called before the page is opened, because the page learns
    /// whether to hold the session from its own HTML.
    pub fn abandoned(&self, first: Duration, grace: Duration) -> Signal {
        let mut p = self.presence.0.lock().unwrap();
        p.held = true;
        p.grace = grace;
        self.countdown(&mut p, first);
        p.gone.clone()
    }

    /// Starts the wait for a page; the caller holds the lock.
    fn countdown(&self, p: &mut Held, d: Duration) {
        p.generation += 1;
        let generation = p.generation;
        let me = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(d).await;
            let mut p = me.presence.0.lock().unwrap();
            if generation == p.generation && p.open.is_empty() && !p.shut {
                p.shut = true;
                p.gone.fire();
            }
        });
    }

    fn arrive(&self) -> (u64, Signal) {
        let mut p = self.presence.0.lock().unwrap();
        p.next += 1;
        let id = p.next;
        let close = Signal::default();
        p.open.insert(id, close.clone());
        // Moving the generation on is what cancels a countdown in progress.
        p.generation += 1;
        (id, close)
    }

    fn leave(&self, id: u64) {
        let mut p = self.presence.0.lock().unwrap();
        p.open.remove(&id);
        if p.open.is_empty() && !p.shut {
            let grace = p.grace;
            self.countdown(&mut p, grace);
        }
    }
}

/// The constant RFC 6455 mixes into the handshake's key.
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// The page's end of the session: a WebSocket upgrade, then a socket read until
/// it closes. A WebSocket cannot carry a custom header, so the token comes in
/// the query string.
pub(crate) async fn handle_session(State(s): State<Server>, q: Params, mut req: Request) -> Response {
    if !same_token(param(&q, "token"), &s.token) {
        return plain(StatusCode::FORBIDDEN, "invalid or missing session token");
    }
    // A WebSocket handshake always carries Origin, and unlike fetch it is not
    // subject to CORS: this check is the whole of the cross-origin defence.
    if !local_origin(header_str(req.headers(), header::ORIGIN)) {
        return plain(StatusCode::FORBIDDEN, "cross-origin requests are not allowed");
    }
    if !s.presence.holding() {
        // A server that ends with its window, or never, has no use for the
        // socket. Refusing it keeps one count of what holds the process.
        return plain(StatusCode::NOT_FOUND, "session not held");
    }
    let key = header_str(req.headers(), "Sec-WebSocket-Key").to_string();
    if !header_str(req.headers(), header::UPGRADE).eq_ignore_ascii_case("websocket") || key.is_empty() {
        return plain(StatusCode::BAD_REQUEST, "websocket upgrade expected");
    }
    let upgrade = hyper::upgrade::on(&mut req);
    tokio::spawn(async move {
        let Ok(conn) = upgrade.await else { return };
        let (id, close) = s.arrive();
        let mut io = TokioIo::new(conn);
        // Whatever the page sends — nothing, then a close frame as it unloads —
        // is read and dropped; the read ends when the socket does.
        let drain = async {
            let mut buf = [0u8; 512];
            while matches!(io.read(&mut buf).await, Ok(n) if n > 0) {}
        };
        tokio::select! {
            _ = drain => {}
            _ = close.wait() => {}
        }
        s.leave(id);
    });

    let mut sum = Sha1::new();
    sum.update(key.as_bytes());
    sum.update(WS_GUID.as_bytes());
    let accept = base64::engine::general_purpose::STANDARD.encode(sum.finalize());
    let mut resp = StatusCode::SWITCHING_PROTOCOLS.into_response();
    let h = resp.headers_mut();
    h.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    h.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    h.insert("Sec-WebSocket-Accept", HeaderValue::from_str(&accept).unwrap());
    resp
}
