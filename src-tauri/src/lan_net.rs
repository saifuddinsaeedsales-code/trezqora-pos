//! Stage 6 LAN plumbing (Blueprint 1.7): the axum sync server on the primary, a minimal HTTP/1.1 client for
//! secondaries (no HTTP client crate), the UDP beacon and the background workers. All security decisions live in
//! `trezqora_core::lan` / `sync`; this file only moves bytes.
//!
//! The server binds 127.0.0.1 unless the Owner turned on "allow other counters" (TV01, Owner PIN). Every sync
//! request is authenticated by the core; anything that fails is answered with an empty 403.
use crate::state::{ensure_boot, AppState, Boot};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use serde::Serialize;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use trezqora_core::index::MedicineIndex;
use trezqora_core::lan::{self, Beacon, PairConfirm, PairHello};
use trezqora_core::sync;
use trezqora_core::tv;
use trezqora_core::util::Clock;

pub const BEACON_PORT: u16 = 47816;
const MAX_BODY: usize = 32 * 1024 * 1024;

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

fn forbidden() -> Response {
    (StatusCode::FORBIDDEN, "").into_response()
}

fn handle_sync(app: &AppHandle, path: &'static str, body: &[u8]) -> Response {
    let state = app.state::<AppState>();
    let Ok(mut g) = state.0.lock() else { return forbidden() };
    let now = g.clock.now_utc();
    let crate::state::Inner { ctx, guard, .. } = &mut *g;
    let Some(ctx) = ctx.as_ref() else { return forbidden() };
    match sync::serve(ctx, guard, path, body, &now) {
        Ok(bytes) => (StatusCode::OK, bytes).into_response(),
        Err(_) => forbidden(),
    }
}

fn handle_pair(app: &AppHandle, confirm: bool, body: &[u8]) -> Response {
    let state = app.state::<AppState>();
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
    match out {
        Ok(bytes) => (StatusCode::OK, bytes).into_response(),
        Err(_) => forbidden(),
    }
}

async fn blocking(app: AppHandle, f: fn(&AppHandle, &[u8]) -> Response, body: Bytes) -> Response {
    tauri::async_runtime::spawn_blocking(move || f(&app, &body))
        .await
        .unwrap_or_else(|_| forbidden())
}

async fn h_push(State(app): State<AppHandle>, body: Bytes) -> Response {
    blocking(app, |a, b| handle_sync(a, sync::PATH_PUSH, b), body).await
}
async fn h_pull(State(app): State<AppHandle>, body: Bytes) -> Response {
    blocking(app, |a, b| handle_sync(a, sync::PATH_PULL, b), body).await
}
async fn h_hello(State(app): State<AppHandle>, body: Bytes) -> Response {
    blocking(app, |a, b| handle_pair(a, false, b), body).await
}
async fn h_confirm(State(app): State<AppHandle>, body: Bytes) -> Response {
    blocking(app, |a, b| handle_pair(a, true, b), body).await
}

fn start_server(app: &AppHandle, addr: SocketAddr) -> ServerHandle {
    let (stop, rx) = tokio::sync::oneshot::channel::<()>();
    let router = Router::new()
        .route(sync::PATH_PUSH, post(h_push))
        .route(sync::PATH_PULL, post(h_pull))
        .route("/lan/pair/hello", post(h_hello))
        .route("/lan/pair/confirm", post(h_confirm))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(app.clone());
    let a = app.clone();
    tauri::async_runtime::spawn(async move {
        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => {
                let _ = axum::serve(listener, router)
                    .with_graceful_shutdown(async {
                        let _ = rx.await;
                    })
                    .await;
            }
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
pub fn http_post(address: &str, path: &str, body: &[u8]) -> Result<Vec<u8>, String> {
    let addr = address
        .to_socket_addrs()
        .map_err(|_| "bad counter address".to_string())?
        .next()
        .ok_or("bad counter address")?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|_| "the main counter is not reachable".to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(20))).map_err(|e| e.to_string())?;
    s.set_write_timeout(Some(Duration::from_secs(20))).map_err(|e| e.to_string())?;
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes()).map_err(|e| e.to_string())?;
    s.write_all(body).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    s.take(MAX_BODY as u64 + 16 * 1024)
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
        let raw = http_post(&address, sent.path, &sent.body)?;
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
        let raw = http_post(&address, sent.path, &sent.body)?;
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
    use super::http_post;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn serve_once(answer: &'static [u8]) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf).unwrap();
            s.write_all(answer).unwrap();
        });
        addr
    }

    #[test]
    fn http_post_reads_a_200_body_by_content_length() {
        let addr = serve_once(b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello");
        assert_eq!(http_post(&addr, "/lan/pull", b"{}").unwrap(), b"hello");
    }

    #[test]
    fn http_post_reports_refusal_and_unreachable() {
        let addr = serve_once(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n");
        assert!(http_post(&addr, "/lan/pull", b"{}").unwrap_err().contains("refused"));
        assert!(http_post("127.0.0.1:1", "/lan/pull", b"{}").is_err());
        assert!(http_post("not an address", "/lan/pull", b"{}").is_err());
    }
}
