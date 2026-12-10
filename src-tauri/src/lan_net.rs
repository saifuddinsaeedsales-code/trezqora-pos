//! Stage 6 LAN plumbing (Blueprint 1.7): the axum sync server on the primary, a minimal HTTP/1.1 client for
//! secondaries (no HTTP client crate), the UDP beacon and the background workers. All security decisions live in
//! `trezqora_core::lan` / `sync`; this file only moves bytes.
//!
//! The server binds 127.0.0.1 unless the Owner turned on "allow other counters" (TV01, Owner PIN). Every sync
//! request is authenticated by the core; anything that fails is answered with an empty 403.
use crate::state::{ensure_boot, AppState, Boot};
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use serde::Serialize;
use std::collections::HashMap;
use std::future::Future;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::pin::Pin;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use trezqora_core::index::MedicineIndex;
use trezqora_core::lan::{self, Beacon, PairConfirm, PairHello, ReplayGuard};
use trezqora_core::sync;
use trezqora_core::tv;
use trezqora_core::util::{Clock, SystemClock};

pub const BEACON_PORT: u16 = 47816;
/// Largest sync request body (a 500-row batch is far below this) and the largest pairing message.
pub const MAX_SYNC_BODY: usize = 16 * 1024 * 1024;
pub const MAX_PAIR_BODY: usize = 4 * 1024;
/// Largest answer the client accepts.
const MAX_ANSWER: usize = 32 * 1024 * 1024;
/// A request body must arrive within this time; a connection lives at most `CONN_DEADLINE`.
const BODY_TIMEOUT: Duration = Duration::from_secs(15);
const CONN_DEADLINE: Duration = Duration::from_secs(30);
/// Concurrent connections, in total and from one address.
const MAX_CONNS: usize = 16;
const MAX_CONNS_PER_IP: usize = 4;

pub struct ServerHandle {
    pub addr: SocketAddr,
    stop: tokio::sync::oneshot::Sender<()>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub at: String,
    pub ok: bool,
    pub pushed: usize,
    pub pulled: usize,
    pub error: String,
}

// ------------------------------------------------------------------ server (primary)

/// Everything the server checks before it takes the app state lock (audit fix 3e): the paired counters' keys,
/// the replay guard and whether a pairing window is open. No database access happens here.
#[derive(Clone, Default)]
pub struct Gate {
    pub keys: lan::KeyCache,
    pub replay: Arc<std::sync::Mutex<ReplayGuard>>,
    /// Unix seconds until which pairing messages are read at all (0 = closed).
    pub pairing_until: Arc<AtomicI64>,
}

impl Gate {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn open_pairing(&self, ttl_secs: i64) {
        self.pairing_until.store(unix_now() + ttl_secs, Ordering::SeqCst);
    }
    pub fn close_pairing(&self) {
        self.pairing_until.store(0, Ordering::SeqCst);
    }
    fn pairing_open(&self) -> bool {
        unix_now() < self.pairing_until.load(Ordering::SeqCst)
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// The part of a request that runs under the app lock, once the gate let it through.
pub trait Backend: Clone + Send + Sync + 'static {
    fn sync(&self, path: &'static str, req: lan::Authed) -> Response;
    fn pair(&self, confirm: bool, body: &[u8]) -> Response;
}

#[derive(Clone)]
struct AppBackend {
    app: AppHandle,
    gate: Gate,
}

impl Backend for AppBackend {
    fn sync(&self, path: &'static str, req: lan::Authed) -> Response {
        let state = self.app.state::<AppState>();
        let Ok(g) = state.0.lock() else { return forbidden() };
        let now = g.clock.now_utc();
        let Some(ctx) = g.ctx.as_ref() else { return forbidden() };
        match sync::serve_authed(ctx, path, req, &now) {
            Ok(bytes) => (StatusCode::OK, bytes).into_response(),
            Err(_) => forbidden(),
        }
    }

    fn pair(&self, confirm: bool, body: &[u8]) -> Response {
        let state = self.app.state::<AppState>();
        let Ok(mut g) = state.0.lock() else { return forbidden() };
        let now = g.clock.now_utc();
        let crate::state::Inner { ctx, pairing, .. } = &mut *g;
        let (Some(ctx), Some(session)) = (ctx.as_ref(), pairing.as_mut()) else {
            return forbidden();
        };
        let out = if confirm {
            serde_json::from_slice::<PairConfirm>(body)
                .map_err(|_| ())
                .and_then(|c| lan::pair_confirm(ctx, session, &c, &now).map_err(|_| ()))
                .and_then(|r| serde_json::to_vec(&r).map_err(|_| ()))
        } else {
            serde_json::from_slice::<PairHello>(body)
                .map_err(|_| ())
                .and_then(|h| lan::pair_hello(ctx, session, &h, &now).map_err(|_| ()))
                .and_then(|r| serde_json::to_vec(&r).map_err(|_| ()))
        };
        if confirm && out.is_ok() {
            // The new counter syncs right away: load its key now rather than at the next worker tick.
            let _ = self.gate.keys.refresh(&ctx.conn, &ctx.db_key);
        }
        match out {
            Ok(bytes) => (StatusCode::OK, bytes).into_response(),
            Err(_) => forbidden(),
        }
    }
}

fn forbidden() -> Response {
    (StatusCode::FORBIDDEN, "").into_response()
}

#[derive(Clone)]
struct Srv<B: Backend> {
    gate: Gate,
    backend: B,
}

fn header<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name)?.to_str().ok()
}

/// Declared body size, refused when missing or above `cap` (checked before anything is read).
fn declared_len(h: &HeaderMap, cap: usize) -> Option<usize> {
    let n: usize = header(h, "content-length")?.trim().parse().ok()?;
    (n <= cap).then_some(n)
}

async fn read_body(body: Body, cap: usize) -> Option<Bytes> {
    tokio::time::timeout(BODY_TIMEOUT, axum::body::to_bytes(body, cap)).await.ok()?.ok()
}

/// Sync request: headers and size first, body only for a known counter with a fresh timestamp, then signature,
/// replay and decryption, and only then the app lock (inside `Backend::sync`).
async fn gate_sync<B: Backend>(srv: Srv<B>, path: &'static str, h: HeaderMap, body: Body) -> Response {
    let now = SystemClock.now_utc();
    let (Some(counter), Some(ts), Some(nonce), Some(sig)) = (
        header(&h, lan::H_COUNTER).and_then(|v| v.parse::<i64>().ok()),
        header(&h, lan::H_TS),
        header(&h, lan::H_NONCE),
        header(&h, lan::H_SIG),
    ) else {
        return forbidden();
    };
    if declared_len(&h, MAX_SYNC_BODY).is_none() || !srv.gate.keys.precheck(counter, ts, &now) {
        return forbidden();
    }
    let Some(ct) = read_body(body, MAX_SYNC_BODY).await else {
        return forbidden();
    };
    let req = lan::WireRequest {
        counter_id: counter,
        ts: ts.to_string(),
        nonce: nonce.to_string(),
        sig: sig.to_string(),
        ct: ct.to_vec(),
    };
    tauri::async_runtime::spawn_blocking(
        move || match lan::pre_authenticate(&srv.gate.keys, &srv.gate.replay, "POST", path, &req, &now) {
            Ok(authed) => srv.backend.sync(path, authed),
            Err(_) => forbidden(),
        },
    )
    .await
    .unwrap_or_else(|_| forbidden())
}

/// Pairing message: read only while the Owner has a pairing window open, and only a few KB.
async fn gate_pair<B: Backend>(srv: Srv<B>, confirm: bool, h: HeaderMap, body: Body) -> Response {
    if !srv.gate.pairing_open() || declared_len(&h, MAX_PAIR_BODY).is_none() {
        return forbidden();
    }
    let Some(bytes) = read_body(body, MAX_PAIR_BODY).await else {
        return forbidden();
    };
    tauri::async_runtime::spawn_blocking(move || srv.backend.pair(confirm, &bytes))
        .await
        .unwrap_or_else(|_| forbidden())
}

async fn h_push<B: Backend>(State(srv): State<Srv<B>>, h: HeaderMap, body: Body) -> Response {
    gate_sync(srv, sync::PATH_PUSH, h, body).await
}
async fn h_pull<B: Backend>(State(srv): State<Srv<B>>, h: HeaderMap, body: Body) -> Response {
    gate_sync(srv, sync::PATH_PULL, h, body).await
}
async fn h_hello<B: Backend>(State(srv): State<Srv<B>>, h: HeaderMap, body: Body) -> Response {
    gate_pair(srv, false, h, body).await
}
async fn h_confirm<B: Backend>(State(srv): State<Srv<B>>, h: HeaderMap, body: Body) -> Response {
    gate_pair(srv, true, h, body).await
}

fn router<B: Backend>(gate: Gate, backend: B) -> Router {
    Router::new()
        .route(sync::PATH_PUSH, post(h_push::<B>))
        .route(sync::PATH_PULL, post(h_pull::<B>))
        .route("/lan/pair/hello", post(h_hello::<B>))
        .route("/lan/pair/confirm", post(h_confirm::<B>))
        .layer(DefaultBodyLimit::max(MAX_SYNC_BODY))
        .with_state(Srv { gate, backend })
}

// Connection limits: at most MAX_CONNS at once, MAX_CONNS_PER_IP from one address, each cut after CONN_DEADLINE.

struct Limits {
    total: AtomicUsize,
    per_ip: std::sync::Mutex<HashMap<IpAddr, usize>>,
    max_total: usize,
    max_per_ip: usize,
    deadline: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            total: AtomicUsize::new(0),
            per_ip: std::sync::Mutex::new(HashMap::new()),
            max_total: MAX_CONNS,
            max_per_ip: MAX_CONNS_PER_IP,
            deadline: CONN_DEADLINE,
        }
    }
}

struct Permit {
    limits: Arc<Limits>,
    ip: IpAddr,
}

impl Permit {
    fn take(limits: &Arc<Limits>, ip: IpAddr) -> Option<Permit> {
        let mut m = limits.per_ip.lock().ok()?;
        let n = m.get(&ip).copied().unwrap_or(0);
        if n >= limits.max_per_ip || limits.total.load(Ordering::SeqCst) >= limits.max_total {
            return None;
        }
        m.insert(ip, n + 1);
        limits.total.fetch_add(1, Ordering::SeqCst);
        Some(Permit {
            limits: limits.clone(),
            ip,
        })
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        if let Ok(mut m) = self.limits.per_ip.lock() {
            if let Some(n) = m.get_mut(&self.ip) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    m.remove(&self.ip);
                }
            }
        }
        self.limits.total.fetch_sub(1, Ordering::SeqCst);
    }
}

struct LimitedStream {
    inner: tokio::net::TcpStream,
    deadline: Pin<Box<tokio::time::Sleep>>,
    _permit: Permit,
}

impl LimitedStream {
    fn expired(&mut self, cx: &mut Context<'_>) -> bool {
        self.deadline.as_mut().poll(cx).is_ready()
    }
}

fn timed_out() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::TimedOut, "connection deadline")
}

impl AsyncRead for LimitedStream {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if self.expired(cx) {
            return Poll::Ready(Err(timed_out()));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for LimitedStream {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, data: &[u8]) -> Poll<std::io::Result<usize>> {
        if self.expired(cx) {
            return Poll::Ready(Err(timed_out()));
        }
        Pin::new(&mut self.inner).poll_write(cx, data)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

struct LimitedListener {
    inner: tokio::net::TcpListener,
    limits: Arc<Limits>,
}

impl axum::serve::Listener for LimitedListener {
    type Io = LimitedStream;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            let (stream, addr) = match self.inner.accept().await {
                Ok(x) => x,
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            };
            if let Some(permit) = Permit::take(&self.limits, addr.ip()) {
                return (
                    LimitedStream {
                        inner: stream,
                        deadline: Box::pin(tokio::time::sleep(self.limits.deadline)),
                        _permit: permit,
                    },
                    addr,
                );
            }
            drop(stream); // over a limit: closed at once, nothing read
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.inner.local_addr()
    }
}

async fn serve_on<B: Backend>(
    listener: tokio::net::TcpListener,
    gate: Gate,
    backend: B,
    limits: Limits,
    stop: tokio::sync::oneshot::Receiver<()>,
) {
    let limited = LimitedListener {
        inner: listener,
        limits: Arc::new(limits),
    };
    let _ = axum::serve(limited, router(gate, backend))
        .with_graceful_shutdown(async {
            let _ = stop.await;
        })
        .await;
}

fn start_server(app: &AppHandle, addr: SocketAddr) -> ServerHandle {
    let (stop, rx) = tokio::sync::oneshot::channel::<()>();
    let gate = app.state::<Gate>().inner().clone();
    let backend = AppBackend {
        app: app.clone(),
        gate: gate.clone(),
    };
    let a = app.clone();
    tauri::async_runtime::spawn(async move {
        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => serve_on(listener, gate, backend, Limits::default(), rx).await,
            Err(e) => {
                let _ = a.emit(
                    "lan_error",
                    serde_json::json!({ "error": format!("sync server could not start on {addr}: {e}") }),
                );
            }
        }
    });
    ServerHandle { addr, stop }
}

// ------------------------------------------------------------------ client (secondary)

/// Minimal HTTP/1.1 POST over a plain TCP stream (LAN only). Returns the body of a 200 answer.
pub fn http_post(address: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Result<Vec<u8>, String> {
    let addr = address
        .to_socket_addrs()
        .map_err(|_| "bad counter address".to_string())?
        .next()
        .ok_or("bad counter address")?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|_| "the main counter is not reachable".to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(20))).map_err(|e| e.to_string())?;
    s.set_write_timeout(Some(Duration::from_secs(20))).map_err(|e| e.to_string())?;
    let extra: String = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/octet-stream\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes()).map_err(|e| e.to_string())?;
    s.write_all(body).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    s.take(MAX_ANSWER as u64 + 16 * 1024)
        .read_to_end(&mut raw)
        .map_err(|e| e.to_string())?;
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("bad answer from the main counter")?;
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let rest = &raw[split + 4..];
    let status = head.split_whitespace().nth(1).unwrap_or("");
    if status != "200" {
        return Err(if status == "403" {
            "the main counter refused the request (pairing, clock or key mismatch)".into()
        } else {
            format!("the main counter answered {status}")
        });
    }
    let len = head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(rest.len());
    Ok(rest.get(..len).ok_or("short answer from the main counter")?.to_vec())
}

/// A sync request: authentication in headers, ciphertext as the body.
fn post_sync(address: &str, path: &str, req: &lan::WireRequest) -> Result<Vec<u8>, String> {
    let counter = req.counter_id.to_string();
    let headers = [
        (lan::H_COUNTER, counter.as_str()),
        (lan::H_TS, req.ts.as_str()),
        (lan::H_NONCE, req.nonce.as_str()),
        (lan::H_SIG, req.sig.as_str()),
    ];
    http_post(address, path, &headers, &req.ct)
}

/// One sync round on a secondary. The state lock is released while the network call runs.
fn sync_once(app: &AppHandle) -> Result<(usize, usize), String> {
    let state = app.state::<AppState>();
    let lock = || state.0.lock().map_err(|_| "state is unavailable".to_string());
    let (client, address) = {
        let g = lock()?;
        let ctx = g.ctx.as_ref().ok_or("not ready")?;
        let c = sync::client(ctx).map_err(|e| e.to_string())?;
        let (ip, port): (String, i64) = ctx
            .conn
            .query_row("SELECT ip_address, port FROM counters WHERE id = ?1", [c.primary], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(|e| e.to_string())?;
        if ip.is_empty() || port == 0 {
            return Err("the main counter's address is not set".into());
        }
        (c, format!("{ip}:{port}"))
    };
    let (mut pushed, mut pulled) = (0, 0);
    loop {
        let next = {
            let g = lock()?;
            let ctx = g.ctx.as_ref().ok_or("not ready")?;
            sync::next_push(&ctx.conn, &client, &g.clock.now_utc()).map_err(|e| e.to_string())?
        };
        let Some((sent, n, before)) = next else { break };
        let raw = post_sync(&address, sent.path, &sent.req)?;
        let g = lock()?;
        let ctx = g.ctx.as_ref().ok_or("not ready")?;
        sync::finish_push(&ctx.conn, &client, &sent, before, &raw, &g.clock.now_utc()).map_err(|e| e.to_string())?;
        pushed += n;
    }
    loop {
        let (sent, after) = {
            let g = lock()?;
            let ctx = g.ctx.as_ref().ok_or("not ready")?;
            sync::next_pull(&ctx.conn, &client, &g.clock.now_utc()).map_err(|e| e.to_string())?
        };
        let raw = post_sync(&address, sent.path, &sent.req)?;
        let mut g = lock()?;
        let now = g.clock.now_utc();
        let crate::state::Inner { ctx, session, .. } = &mut *g;
        let ctx = ctx.as_mut().ok_or("not ready")?;
        let (n, stats, more) = sync::finish_pull(&ctx.conn, &client, &sent, after, &raw, &now).map_err(|e| e.to_string())?;
        pulled += n;
        if stats.master_changed {
            if let Ok(ix) = MedicineIndex::load(&ctx.conn) {
                ctx.index = ix;
            }
        }
        if n > 0 {
            let _ = session.reload(&ctx.conn);
        }
        if !more {
            break;
        }
    }
    Ok((pushed, pulled))
}

pub fn sync_now(app: &AppHandle) -> SyncStatus {
    let r = sync_once(app);
    let state = app.state::<AppState>();
    let now = state.0.lock().map(|g| g.clock.now_utc()).unwrap_or_default();
    let st = match r {
        Ok((pushed, pulled)) => SyncStatus {
            at: now,
            ok: true,
            pushed,
            pulled,
            error: String::new(),
        },
        Err(error) => SyncStatus {
            at: now,
            ok: false,
            pushed: 0,
            pulled: 0,
            error,
        },
    };
    if let Ok(mut g) = state.0.lock() {
        g.last_sync = Some(st.clone());
    }
    st
}

// ------------------------------------------------------------------ beacon + discovery

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub address: String,
    pub counter_code: String,
    pub pairing_available: bool,
    /// True only on a counter already paired with this shop (beacon HMAC checked).
    pub verified: bool,
}

fn send_beacon(app: &AppHandle) {
    let state = app.state::<AppState>();
    let payload = {
        let Ok(g) = state.0.lock() else { return };
        let Some(ctx) = g.ctx.as_ref() else { return };
        let Ok(l) = sync::lan_local(&ctx.conn) else { return };
        if !l.is_primary || !l.listen_lan {
            return;
        }
        let now = g.clock.now_utc();
        let open = g.pairing.as_ref().is_some_and(|p| p.is_open(&now));
        let Ok(secret) = ctx.chain_master_secret() else { return };
        match lan::make_beacon(&secret, &ctx.env.counter_code, l.lan_port, open).and_then(|b| Ok(serde_json::to_vec(&b)?)) {
            Ok(p) => p,
            Err(_) => return,
        }
    };
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        let _ = sock.set_broadcast(true);
        let _ = sock.send_to(&payload, ("255.255.255.255", BEACON_PORT));
    }
}

/// Listens for beacons for about 3 seconds.
pub fn discover(app: &AppHandle) -> Result<Vec<Found>, String> {
    let sock = UdpSocket::bind(("0.0.0.0", BEACON_PORT)).map_err(|e| format!("cannot listen for counters: {e}"))?;
    sock.set_read_timeout(Some(Duration::from_millis(300))).map_err(|e| e.to_string())?;
    let secret = {
        let state = app.state::<AppState>();
        let g = state.0.lock().map_err(|_| "state is unavailable".to_string())?;
        g.ctx.as_ref().and_then(|c| c.chain_master_secret().ok())
    };
    let mut out: Vec<Found> = Vec::new();
    let mut buf = [0u8; 2048];
    let until = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < until {
        let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
        let Ok(b) = serde_json::from_slice::<Beacon>(&buf[..n]) else {
            continue;
        };
        let address = format!("{}:{}", from.ip(), b.port);
        if out.iter().any(|f| f.address == address) {
            continue;
        }
        let verified = secret.as_ref().is_some_and(|s| lan::beacon_is_from_our_shop(s, &b));
        out.push(Found {
            address,
            counter_code: if verified { b.counter_code.clone() } else { String::new() },
            pairing_available: b.pairing_available,
            verified,
        });
    }
    Ok(out)
}

// ------------------------------------------------------------------ workers

/// Keeps the sync server bound as the Owner configured it (primary), runs the secondary's sync, and retries the
/// FBR queue (which, with no transport configured, only reschedules). Runs off the UI thread.
fn supervise(app: &AppHandle, tick: u64) {
    let state = app.state::<AppState>();
    let mut run_sync = false;
    {
        let Ok(mut g) = state.0.lock() else { return };
        ensure_boot(&mut g);
        if g.boot != Boot::Ready {
            return;
        }
        let Some(ctx) = g.ctx.as_ref() else { return };
        let Ok(l) = sync::lan_local(&ctx.conn) else { return };
        if l.is_primary {
            let _ = app.state::<Gate>().keys.refresh(&ctx.conn, &ctx.db_key);
            let ip = if l.listen_lan { [0, 0, 0, 0] } else { [127, 0, 0, 1] };
            let port = u16::try_from(l.lan_port).unwrap_or(47815);
            let want = SocketAddr::from((ip, port));
            if g.server.as_ref().map(|s| s.addr) != Some(want) {
                if let Some(old) = g.server.take() {
                    let _ = old.stop.send(());
                }
                g.server = Some(start_server(app, want));
            }
        } else {
            run_sync = l.lan_enabled;
        }
        if tick.is_multiple_of(4) {
            // About once a minute: move the external anchors (file + registry mirror) up to the DB value.
            if let Some(ctx) = g.ctx.as_ref() {
                let _ = ctx.refresh_anchor();
            }
        }
        if tick.is_multiple_of(40) {
            let now = g.clock.now_utc();
            if let Some(ctx) = g.ctx.as_ref() {
                let _ = tv::fbr_process_due(&ctx.conn, &tv::NotConfigured, &now);
            }
        }
    }
    if run_sync {
        let st = sync_now(app);
        let _ = app.emit("lan_sync", &st);
    }
}

pub fn spawn_workers(app: AppHandle) {
    let a = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut tick: u64 = 0;
        loop {
            let h = a.clone();
            let t = tick;
            let _ = tauri::async_runtime::spawn_blocking(move || supervise(&h, t)).await;
            tick = tick.wrapping_add(1);
            tokio::time::sleep(Duration::from_secs(15)).await;
        }
    });
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(3)).await;
            let h = app.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || send_beacon(&h)).await;
        }
    });
}

/// Restarts the server on the next tick (after the Owner changes the LAN switch).
pub fn restart_server(app: &AppHandle) {
    let state = app.state::<AppState>();
    if let Ok(mut g) = state.0.lock() {
        if let Some(old) = g.server.take() {
            let _ = old.stop.send(());
        }
    }
    let h = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = tauri::async_runtime::spawn_blocking(move || supervise(&h, 1)).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Answers one request. The whole request (head and Content-Length body) is read first: closing a socket with
    /// request bytes still unread makes the OS send a reset (RST) instead of a normal close, and the client can then
    /// lose the answer (os error 10054 on Windows, 104 on Linux).
    fn serve_once(answer: &'static [u8]) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            let head_end = loop {
                let n = s.read(&mut buf).unwrap();
                assert!(n > 0, "the client closed before the request head ended");
                req.extend_from_slice(&buf[..n]);
                if let Some(p) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                    break p + 4;
                }
            };
            let head = String::from_utf8_lossy(&req[..head_end]).to_string();
            let len: usize = head
                .lines()
                .find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    k.trim()
                        .eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse().ok())
                        .flatten()
                })
                .expect("the request has a Content-Length");
            let mut rest = vec![0u8; len.saturating_sub(req.len() - head_end)];
            s.read_exact(&mut rest).unwrap();
            s.write_all(answer).unwrap();
        });
        addr
    }

    #[test]
    fn http_post_reads_a_200_body_by_content_length() {
        let addr = serve_once(b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello");
        assert_eq!(http_post(&addr, "/lan/pull", &[], b"{}").unwrap(), b"hello");
    }

    #[test]
    fn http_post_reports_refusal_and_unreachable() {
        let addr = serve_once(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n");
        assert!(http_post(&addr, "/lan/pull", &[], b"{}").unwrap_err().contains("refused"));
        assert!(http_post("127.0.0.1:1", "/lan/pull", &[], b"{}").is_err());
        assert!(http_post("not an address", "/lan/pull", &[], b"{}").is_err());
    }

    // ---------------------------------------------------------------- audit fix 3e: flood and limits

    #[derive(Clone)]
    struct TestBackend {
        calls: Arc<AtomicUsize>,
        app_lock: Arc<std::sync::Mutex<()>>,
    }

    impl Backend for TestBackend {
        fn sync(&self, _path: &'static str, _req: lan::Authed) -> Response {
            let _g = self.app_lock.lock().unwrap();
            self.calls.fetch_add(1, Ordering::SeqCst);
            (StatusCode::OK, "").into_response()
        }
        fn pair(&self, _confirm: bool, _body: &[u8]) -> Response {
            let _g = self.app_lock.lock().unwrap();
            self.calls.fetch_add(1, Ordering::SeqCst);
            (StatusCode::OK, "").into_response()
        }
    }

    /// Starts the real router + limited listener on 127.0.0.1 with a counting backend.
    fn start(limits: Limits) -> (String, TestBackend, tokio::sync::oneshot::Sender<()>) {
        start_with(limits, Gate::new())
    }

    fn start_with(limits: Limits, gate: Gate) -> (String, TestBackend, tokio::sync::oneshot::Sender<()>) {
        let backend = TestBackend {
            calls: Arc::new(AtomicUsize::new(0)),
            app_lock: Arc::new(std::sync::Mutex::new(())),
        };
        let std_l = TcpListener::bind("127.0.0.1:0").unwrap();
        std_l.set_nonblocking(true).unwrap();
        let addr = std_l.local_addr().unwrap().to_string();
        let (stop, rx) = tokio::sync::oneshot::channel::<()>();
        let b = backend.clone();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(async move {
                let l = tokio::net::TcpListener::from_std(std_l).unwrap();
                serve_on(l, gate, b, limits, rx).await;
            });
        });
        (addr, backend, stop)
    }

    fn raw_request(addr: &str, req: &[u8]) -> Vec<u8> {
        let Ok(mut s) = TcpStream::connect(addr) else { return Vec::new() };
        let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = s.write_all(req);
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        out
    }

    #[test]
    fn unauthenticated_flood_never_reaches_the_lock_and_does_not_delay_a_sale() {
        let (addr, backend, _stop) = start(Limits::default());
        let big = vec![b'A'; 1024 * 1024];
        let flood: Vec<Vec<u8>> = vec![
            b"POST /lan/pull HTTP/1.1\r\nHost: x\r\nContent-Length: 8\r\nConnection: close\r\n\r\nnot json".to_vec(),
            [
                format!(
                    "POST /lan/push HTTP/1.1\r\nHost: x\r\nx-tz-counter: 2\r\nx-tz-ts: 2026-12-07 10:00:00\r\nx-tz-nonce: 00\r\nx-tz-sig: 00\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    big.len()
                )
                .into_bytes(),
                big.clone(),
            ]
            .concat(),
            b"POST /lan/push HTTP/1.1\r\nHost: x\r\nx-tz-counter: 2\r\nx-tz-ts: x\r\nx-tz-nonce: 00\r\nx-tz-sig: 00\r\nContent-Length: 999999999999\r\nConnection: close\r\n\r\n".to_vec(),
            b"POST /lan/pair/hello HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_vec(),
            b"POST /lan/pair/confirm HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_vec(),
        ];
        let stop_sale = Arc::new(std::sync::atomic::AtomicBool::new(false));
        // The "sale": takes the same lock the backend would take, again and again, and records the worst wait.
        let sale = {
            let lock = backend.app_lock.clone();
            let stop = stop_sale.clone();
            std::thread::spawn(move || {
                let mut worst = Duration::ZERO;
                while !stop.load(Ordering::SeqCst) {
                    let t = std::time::Instant::now();
                    let g = lock.lock().unwrap();
                    worst = worst.max(t.elapsed());
                    std::thread::sleep(Duration::from_millis(1));
                    drop(g);
                }
                worst
            })
        };
        let mut answered = 0;
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let (addr, flood) = (addr.clone(), flood.clone());
                std::thread::spawn(move || {
                    let mut forbidden = 0;
                    for _ in 0..25 {
                        for req in &flood {
                            let out = raw_request(&addr, req);
                            if out.starts_with(b"HTTP/1.1 403") {
                                forbidden += 1;
                            }
                        }
                    }
                    forbidden
                })
            })
            .collect();
        for w in workers {
            answered += w.join().unwrap();
        }
        stop_sale.store(true, Ordering::SeqCst);
        let worst = sale.join().unwrap();
        assert_eq!(
            backend.calls.load(Ordering::SeqCst),
            0,
            "no unauthenticated request may reach the app lock or the DB"
        );
        assert!(answered > 0, "the server answered the flood with 403");
        assert!(
            worst < Duration::from_millis(50),
            "a sale waited {worst:?} for the lock during the flood"
        );
    }

    #[test]
    fn per_address_connection_limit_and_deadline() {
        let limits = Limits {
            max_per_ip: 2,
            deadline: Duration::from_millis(300),
            ..Limits::default()
        };
        let (addr, backend, _stop) = start(limits);
        // Two idle connections are kept open; a third from the same address is closed at once.
        let a = TcpStream::connect(&addr).unwrap();
        let b = TcpStream::connect(&addr).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        let mut c = TcpStream::connect(&addr).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut buf = [0u8; 16];
        assert_eq!(c.read(&mut buf).unwrap_or(0), 0, "the over-limit connection must be closed");
        // An idle (slow-loris) connection is cut at the deadline.
        let mut a2 = a;
        a2.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let t = std::time::Instant::now();
        let _ = a2.read(&mut buf);
        assert!(t.elapsed() < Duration::from_secs(2), "idle connection was not cut");
        drop(b);
        assert_eq!(backend.calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn oversized_or_unpaired_requests_are_refused_before_the_body_is_read() {
        let h = |pairs: &[(&str, &str)]| {
            let mut m = HeaderMap::new();
            for (k, v) in pairs {
                m.insert(
                    axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                    axum::http::HeaderValue::from_str(v).unwrap(),
                );
            }
            m
        };
        assert_eq!(declared_len(&h(&[("content-length", "10")]), 16), Some(10));
        assert_eq!(declared_len(&h(&[("content-length", "17")]), 16), None);
        assert_eq!(declared_len(&h(&[]), 16), None);
        let g = Gate::new();
        assert!(!g.keys.precheck(2, "2026-12-07 10:00:00", "2026-12-07 10:00:00"), "unknown counter");
        assert!(!g.pairing_open());
        g.open_pairing(300);
        assert!(g.pairing_open());
        g.close_pairing();
        assert!(!g.pairing_open());
    }

    #[test]
    fn a_signed_request_in_headers_reaches_the_backend_once() {
        let gate = Gate::new();
        let keys = lan::LanKeys::derive(&[5u8; 32]);
        gate.keys.insert(2, keys.clone());
        let (addr, backend, _stop) = start_with(Limits::default(), gate);
        let now = SystemClock.now_utc();
        let req = lan::seal_request(&keys, "POST", sync::PATH_PULL, 2, &now, b"{\"after_id\":0}").unwrap();
        post_sync(&addr, sync::PATH_PULL, &req).unwrap();
        assert_eq!(backend.calls.load(Ordering::SeqCst), 1);
        // The same request again is a replay; signed for another path it is refused too.
        assert!(post_sync(&addr, sync::PATH_PULL, &req).is_err());
        let other = lan::seal_request(&keys, "POST", sync::PATH_PULL, 2, &now, b"{}").unwrap();
        assert!(post_sync(&addr, sync::PATH_PUSH, &other).is_err());
        assert_eq!(backend.calls.load(Ordering::SeqCst), 1);
    }
}
