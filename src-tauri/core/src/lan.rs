//! LAN multi-counter security (Blueprint 1.7): SPAKE2 pairing, encrypted + signed request envelopes, replay
//! guard and the UDP beacon. Pure logic: the Tauri crate supplies the sockets. Sync rules live in `sync.rs`.
use crate::app::{open_secret, seal_secret, CoreContext};
use crate::audit;
use crate::auth::{self, AuthUser};
use crate::crypto::{hkdf32, open, random_bytes, seal};
use crate::util::{diff_secs, hex_decode, hex_encode};
use crate::{perms, CoreError, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, Mac};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::collections::HashMap;
use zeroize::{Zeroize, Zeroizing};

/// Requests whose timestamp differs from ours by more than this are refused.
pub const MAX_SKEW_SECS: i64 = 60;
/// Pairing code lifetime and wrong-code budget (Blueprint 1.7).
pub const PAIRING_TTL_SECS: i64 = 300;
pub const PAIRING_MAX_WRONG: u32 = 5;
const US: u8 = 0x1F;
const ID_A: &[u8] = b"TREZQORA-SECONDARY";
const ID_B: &[u8] = b"TREZQORA-PRIMARY";

/// One uniform message for every rejected LAN request, so a prober learns nothing about why.
pub fn unauthenticated() -> CoreError {
    CoreError::Forbidden("unauthenticated LAN request".into())
}

fn hmac32(key: &[u8], parts: &[&[u8]]) -> Result<Hmac<Sha256>> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).map_err(|_| CoreError::Crypto("bad mac key".into()))?;
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            m.update(&[US]);
        }
        m.update(p);
    }
    Ok(m)
}

fn mac_hex(key: &[u8], parts: &[&[u8]]) -> Result<String> {
    Ok(hex_encode(&hmac32(key, parts)?.finalize().into_bytes()))
}

fn mac_ok(key: &[u8], parts: &[&[u8]], tag_hex: &str) -> bool {
    match (hmac32(key, parts), hex_decode(tag_hex)) {
        (Ok(m), Ok(tag)) => m.verify_slice(&tag).is_ok(),
        _ => false,
    }
}

/// Encryption and signing keys derived from a counter's 32-byte `lan_shared_secret`.
#[derive(Clone)]
pub struct LanKeys {
    enc: Zeroizing<[u8; 32]>,
    mac: Zeroizing<[u8; 32]>,
}

impl LanKeys {
    pub fn derive(shared_secret: &[u8; 32]) -> Self {
        LanKeys {
            enc: Zeroizing::new(hkdf32(shared_secret, None, b"TREZQORA_LAN_ENC_V1")),
            mac: Zeroizing::new(hkdf32(shared_secret, None, b"TREZQORA_LAN_MAC_V1")),
        }
    }
}

/// Wire format of every LAN request and response body.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Envelope {
    pub counter_id: i64,
    pub ts: String,
    /// 16 random bytes, hex.
    pub nonce: String,
    /// Empty on requests; on responses the nonce of the request answered.
    #[serde(default)]
    pub reply_to: String,
    /// AES-256-GCM `nonce12 || ciphertext`, base64.
    pub ct: String,
    /// HMAC-SHA256 over method, path, counter, timestamp, nonce, reply_to and ciphertext.
    pub sig: String,
}

fn signed_parts<'a>(method: &'a str, path: &'a str, counter: &'a str, e: &'a Envelope) -> [&'a [u8]; 7] {
    [
        method.as_bytes(),
        path.as_bytes(),
        counter.as_bytes(),
        e.ts.as_bytes(),
        e.nonce.as_bytes(),
        e.reply_to.as_bytes(),
        e.ct.as_bytes(),
    ]
}

fn aad(method: &str, path: &str, counter_id: i64, ts: &str, nonce: &str, reply_to: &str) -> Vec<u8> {
    format!("{method}\u{1f}{path}\u{1f}{counter_id}\u{1f}{ts}\u{1f}{nonce}\u{1f}{reply_to}").into_bytes()
}

/// Encrypts and signs `body`. `reply_to` is empty for a request and the request nonce for a response.
pub fn seal_envelope(
    keys: &LanKeys,
    method: &str,
    path: &str,
    counter_id: i64,
    now: &str,
    reply_to: &str,
    body: &[u8],
) -> Result<Envelope> {
    let nonce = hex_encode(&random_bytes::<16>());
    let ct = STANDARD.encode(seal(&keys.enc, &aad(method, path, counter_id, now, &nonce, reply_to), body)?);
    let mut e = Envelope {
        counter_id,
        ts: now.to_string(),
        nonce,
        reply_to: reply_to.to_string(),
        ct,
        sig: String::new(),
    };
    let cid = counter_id.to_string();
    e.sig = mac_hex(keys.mac.as_slice(), &signed_parts(method, path, &cid, &e))?;
    Ok(e)
}

/// Checks the signature first, then decrypts. Does not check time or replay (see `ReplayGuard`).
pub fn open_envelope(keys: &LanKeys, method: &str, path: &str, e: &Envelope) -> Result<Vec<u8>> {
    let cid = e.counter_id.to_string();
    if !mac_ok(keys.mac.as_slice(), &signed_parts(method, path, &cid, e), &e.sig) {
        return Err(unauthenticated());
    }
    let ct = STANDARD.decode(e.ct.as_bytes()).map_err(|_| unauthenticated())?;
    open(&keys.enc, &aad(method, path, e.counter_id, &e.ts, &e.nonce, &e.reply_to), &ct).map_err(|_| unauthenticated())
}

fn skew_ok(ts: &str, now: &str) -> bool {
    matches!(diff_secs(ts, now), Ok(d) if d.abs() <= MAX_SKEW_SECS)
}

/// Remembers (counter, nonce) pairs seen inside the skew window, so a captured request cannot be replayed.
#[derive(Default)]
pub struct ReplayGuard {
    seen: HashMap<(i64, String), String>,
}

impl ReplayGuard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records the nonce; `false` when it was already used. Entries older than twice the skew window are dropped.
    pub fn check_and_record(&mut self, counter_id: i64, nonce: &str, now: &str) -> bool {
        self.seen
            .retain(|_, at| matches!(diff_secs(at, now), Ok(d) if d.abs() <= 2 * MAX_SKEW_SECS));
        let key = (counter_id, nonce.to_string());
        if self.seen.contains_key(&key) {
            return false;
        }
        self.seen.insert(key, now.to_string());
        true
    }
}

/// An authenticated, decrypted request.
pub struct Authed {
    pub counter_id: i64,
    pub keys: LanKeys,
    pub nonce: String,
    pub body: Vec<u8>,
}

// ---------------------------------------------------------------------------------------------------------------
// Request wire format (audit fix 3e). The authentication fields travel in HTTP headers so the primary can refuse a
// request before it reads or parses the body and before it touches the database or the app lock. The body is the
// ciphertext (base64 text of `nonce12 || ciphertext`). Responses stay an `Envelope` JSON body.

pub const H_COUNTER: &str = "x-tz-counter";
pub const H_TS: &str = "x-tz-ts";
pub const H_NONCE: &str = "x-tz-nonce";
pub const H_SIG: &str = "x-tz-sig";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireRequest {
    pub counter_id: i64,
    pub ts: String,
    pub nonce: String,
    pub sig: String,
    /// Request body: the base64 ciphertext.
    pub ct: Vec<u8>,
}

impl WireRequest {
    pub fn from_envelope(e: &Envelope) -> Self {
        WireRequest {
            counter_id: e.counter_id,
            ts: e.ts.clone(),
            nonce: e.nonce.clone(),
            sig: e.sig.clone(),
            ct: e.ct.as_bytes().to_vec(),
        }
    }

    fn envelope(&self) -> Option<Envelope> {
        Some(Envelope {
            counter_id: self.counter_id,
            ts: self.ts.clone(),
            nonce: self.nonce.clone(),
            reply_to: String::new(),
            ct: String::from_utf8(self.ct.clone()).ok()?,
            sig: self.sig.clone(),
        })
    }
}

/// Client side: encrypts and signs a request.
pub fn seal_request(keys: &LanKeys, method: &str, path: &str, counter_id: i64, now: &str, body: &[u8]) -> Result<WireRequest> {
    Ok(WireRequest::from_envelope(&seal_envelope(
        keys, method, path, counter_id, now, "", body,
    )?))
}

/// Keys of the active paired secondaries, held in memory outside the app state lock and the database, so a
/// request is authenticated without either. Rebuilt from the database after pairing and by the app's
/// background worker; the database is re-checked after authentication (a retired counter is refused there).
#[derive(Clone, Default)]
pub struct KeyCache(std::sync::Arc<std::sync::RwLock<HashMap<i64, LanKeys>>>);

impl KeyCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reloads every active paired secondary's keys from the database.
    pub fn refresh(&self, conn: &Connection, db_key: &[u8; 32]) -> Result<usize> {
        let rows: Vec<(i64, Vec<u8>)> = {
            let mut st = conn.prepare(
                "SELECT id, shared_secret_enc FROM counters WHERE is_active = 1 AND is_primary = 0 AND shared_secret_enc IS NOT NULL",
            )?;
            let r = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            r.collect::<std::result::Result<_, _>>()?
        };
        let mut map = HashMap::new();
        for (id, sealed) in rows {
            if let Ok(secret) = open_secret(db_key, &format!("lan_shared_secret|{id}"), &sealed) {
                map.insert(id, LanKeys::derive(&secret));
            }
        }
        let n = map.len();
        let mut w = self.0.write().map_err(|_| CoreError::Invalid("key cache unavailable".into()))?;
        *w = map;
        Ok(n)
    }

    /// Adds one counter's keys (used by the app's transport tests).
    pub fn insert(&self, id: i64, keys: LanKeys) {
        if let Ok(mut w) = self.0.write() {
            w.insert(id, keys);
        }
    }

    fn get(&self, id: i64) -> Option<LanKeys> {
        self.0.read().ok()?.get(&id).cloned()
    }

    /// Cheap check on the headers alone, before the body is read: a known counter and a fresh timestamp.
    pub fn precheck(&self, counter_id: i64, ts: &str, now: &str) -> bool {
        self.0.read().is_ok_and(|m| m.contains_key(&counter_id)) && skew_ok(ts, now)
    }
}

/// Server side: authenticates a request from a paired secondary with no database access and no app lock.
/// Order: known counter (key cache) -> timestamp skew -> signature -> nonce replay -> decrypt.
pub fn pre_authenticate(
    cache: &KeyCache,
    guard: &std::sync::Mutex<ReplayGuard>,
    method: &str,
    path: &str,
    req: &WireRequest,
    now: &str,
) -> Result<Authed> {
    let keys = cache.get(req.counter_id).ok_or_else(unauthenticated)?;
    if !skew_ok(&req.ts, now) {
        return Err(unauthenticated());
    }
    let e = req.envelope().ok_or_else(unauthenticated)?;
    let cid = e.counter_id.to_string();
    if !mac_ok(keys.mac.as_slice(), &signed_parts(method, path, &cid, &e), &e.sig) {
        return Err(unauthenticated());
    }
    {
        let mut g = guard.lock().map_err(|_| unauthenticated())?;
        if !g.check_and_record(e.counter_id, &e.nonce, now) {
            return Err(CoreError::Forbidden("replayed LAN request".into()));
        }
    }
    let body = open_envelope(&keys, method, path, &e)?;
    Ok(Authed {
        counter_id: e.counter_id,
        keys,
        nonce: e.nonce,
        body,
    })
}

/// Client side: opens the primary's response and checks it answers our request nonce and is fresh.
pub fn open_response(
    keys: &LanKeys,
    method: &str,
    path: &str,
    counter_id: i64,
    request_nonce: &str,
    raw: &[u8],
    now: &str,
) -> Result<Vec<u8>> {
    let e: Envelope = serde_json::from_slice(raw).map_err(|_| unauthenticated())?;
    if e.counter_id != counter_id || e.reply_to != request_nonce || !skew_ok(&e.ts, now) {
        return Err(unauthenticated());
    }
    open_envelope(keys, method, path, &e)
}

// ---------------------------------------------------------------------------------------------------------------
// Pairing (SPAKE2). The 6-digit code is only the SPAKE2 password; it never feeds a KDF directly.

/// What a new secondary receives once pairing succeeds. Secret fields are wiped on drop.
#[derive(Serialize, Deserialize)]
pub struct JoinGrant {
    pub counter_id: i64,
    pub counter_code: String,
    pub primary_machine_id: String,
    pub primary_counter_code: String,
    pub pharmacy_name: String,
    pub lan_shared_secret_hex: String,
    pub chain_master_secret_hex: String,
    /// R2-A: the primary's licence profile (`MODE|CURRENCY|TAX_MODE`). Missing in grants from older builds, which
    /// means the legacy profile.
    #[serde(default)]
    pub entitlement_profile: String,
}

impl Drop for JoinGrant {
    fn drop(&mut self) {
        self.lan_shared_secret_hex.zeroize();
        self.chain_master_secret_hex.zeroize();
    }
}

impl JoinGrant {
    pub fn lan_shared_secret(&self) -> Result<Zeroizing<[u8; 32]>> {
        to32(&self.lan_shared_secret_hex)
    }
    pub fn chain_master_secret(&self) -> Result<Zeroizing<[u8; 32]>> {
        to32(&self.chain_master_secret_hex)
    }
}

fn to32(hex: &str) -> Result<Zeroizing<[u8; 32]>> {
    let v = Zeroizing::new(hex_decode(hex)?);
    let arr = <[u8; 32]>::try_from(v.as_slice()).map_err(|_| CoreError::Crypto("bad secret length".into()))?;
    Ok(Zeroizing::new(arr))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PairHello {
    /// SPAKE2 message A, hex.
    pub msg_a: String,
    pub machine_id: String,
    pub counter_name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PairHelloReply {
    pub pair_id: String,
    pub msg_b: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PairConfirm {
    pub pair_id: String,
    pub confirm_a: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PairConfirmReply {
    pub confirm_b: String,
    /// The `JoinGrant` JSON sealed under a key derived from the SPAKE2 session key, base64.
    pub grant: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PairingCode {
    pub code: String,
    pub expires_at: String,
}

struct Pending {
    key: Zeroizing<Vec<u8>>,
    msg_a: Vec<u8>,
    msg_b: Vec<u8>,
    machine_id: String,
    counter_name: String,
}

/// Primary-side pairing window. Lives in memory only; restarting the app ends it.
pub struct PairingSession {
    code: Zeroizing<String>,
    expires_at: String,
    wrong: u32,
    open: bool,
    pending: Option<(String, Pending)>,
}

impl PairingSession {
    pub fn is_open(&self, now: &str) -> bool {
        self.open && matches!(diff_secs(now, &self.expires_at), Ok(d) if d < 0)
    }
    pub fn wrong_attempts(&self) -> u32 {
        self.wrong
    }
}

fn transcript(tag: &str, msg_a: &[u8], msg_b: &[u8]) -> Vec<u8> {
    let mut t = tag.as_bytes().to_vec();
    t.push(US);
    t.extend_from_slice(msg_a);
    t.push(US);
    t.extend_from_slice(msg_b);
    t
}

fn grant_key(session_key: &[u8]) -> Zeroizing<[u8; 32]> {
    Zeroizing::new(hkdf32(session_key, None, b"TREZQORA_PAIR_GRANT_V1"))
}

fn is_primary(conn: &Connection, counter_id: i64) -> Result<bool> {
    Ok(conn
        .query_row("SELECT is_primary FROM counters WHERE id = ?1", params![counter_id], |r| {
            r.get::<_, i64>(0)
        })
        .optional()?
        == Some(1))
}

fn active_counters(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT count(*) FROM counters WHERE is_active = 1", [], |r| r.get(0))?)
}

/// Owner opens a pairing window on the primary (Owner PIN, audit-logged). Refused when the license's
/// `max_counters` is already used by active counters.
pub fn start_pairing(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, now: &str) -> Result<(PairingSession, PairingCode)> {
    perms::owner_write_in(ctx, u, crate::entitlement::Module::MultiCounter, "LAN pairing")?;
    if !is_primary(&ctx.conn, ctx.env.counter_id)? {
        return Err(CoreError::Forbidden("pairing is started on the primary counter".into()));
    }
    let max = ctx.license.payload.max_counters;
    if active_counters(&ctx.conn)? >= max {
        return Err(CoreError::Invalid(format!("this license allows {max} counter(s); all are in use")));
    }
    crate::db::posting(
        &ctx.conn,
        &ctx.env,
        now,
        |e| matches!(e, CoreError::Auth(_)),
        || {
            auth::approve_with_owner_pin(&ctx.conn, &ctx.env, u.id, owner_pin, "LAN_PAIRING_START", "", now)?;
            audit::log(
                &ctx.conn,
                &ctx.env,
                "PAIRING_STARTED",
                Some(u.id),
                "",
                "pairing code valid 5 minutes",
                now,
            )?;
            Ok(())
        },
    )?;
    let n = u32::from_le_bytes(random_bytes::<4>()) % 1_000_000;
    let code = Zeroizing::new(format!("{n:06}"));
    let expires_at = crate::util::add_secs(now, PAIRING_TTL_SECS)?;
    let s = PairingSession {
        code: code.clone(),
        expires_at: expires_at.clone(),
        wrong: 0,
        open: true,
        pending: None,
    };
    Ok((
        s,
        PairingCode {
            code: code.to_string(),
            expires_at,
        },
    ))
}

fn record_wrong(conn: &Connection, ctx_env: &audit::Env, s: &mut PairingSession, now: &str) -> Result<()> {
    s.wrong += 1;
    crate::db::atomic(
        conn,
        |_| false,
        || {
            audit::log(
                conn,
                ctx_env,
                "PAIRING_WRONG_CODE",
                None,
                "",
                &format!("wrong attempt {} of {PAIRING_MAX_WRONG}", s.wrong),
                now,
            )?;
            if s.wrong >= PAIRING_MAX_WRONG {
                audit::log(conn, ctx_env, "PAIRING_INVALIDATED", None, "", "too many wrong pairing codes", now)?;
            }
            Ok(())
        },
    )?;
    if s.wrong >= PAIRING_MAX_WRONG {
        s.open = false;
        s.pending = None;
    }
    Ok(())
}

/// Primary: answers a secondary's SPAKE2 message. An earlier unconfirmed hello counts as a wrong attempt.
pub fn pair_hello(ctx: &CoreContext, s: &mut PairingSession, hello: &PairHello, now: &str) -> Result<PairHelloReply> {
    if !s.is_open(now) {
        return Err(CoreError::Forbidden("pairing is not open".into()));
    }
    if s.pending.take().is_some() {
        record_wrong(&ctx.conn, &ctx.env, s, now)?;
        if !s.is_open(now) {
            return Err(CoreError::Forbidden("pairing is not open".into()));
        }
    }
    let msg_a = hex_decode(&hello.msg_a).map_err(|_| CoreError::Invalid("bad pairing message".into()))?;
    let (state, msg_b) = Spake2::<Ed25519Group>::start_b(&Password::new(s.code.as_bytes()), &Identity::new(ID_A), &Identity::new(ID_B));
    let key = state.finish(&msg_a).map_err(|_| CoreError::Invalid("bad pairing message".into()))?;
    let pair_id = hex_encode(&random_bytes::<12>());
    s.pending = Some((
        pair_id.clone(),
        Pending {
            key: Zeroizing::new(key),
            msg_a,
            msg_b: msg_b.clone(),
            machine_id: hello.machine_id.trim().to_string(),
            counter_name: hello.counter_name.trim().to_string(),
        },
    ));
    Ok(PairHelloReply {
        pair_id,
        msg_b: hex_encode(&msg_b),
    })
}

/// Primary: checks the secondary's key confirmation. A mismatch means a wrong code (5 close the window).
/// On success registers the new counter (`max_counters` re-checked) and returns the sealed grant.
pub fn pair_confirm(ctx: &CoreContext, s: &mut PairingSession, c: &PairConfirm, now: &str) -> Result<PairConfirmReply> {
    if !s.is_open(now) {
        return Err(CoreError::Forbidden("pairing is not open".into()));
    }
    let (pid, p) = s
        .pending
        .take()
        .ok_or_else(|| CoreError::Invalid("no pairing in progress".into()))?;
    if pid != c.pair_id || !mac_ok(&p.key, &[&transcript("A", &p.msg_a, &p.msg_b)], &c.confirm_a) {
        record_wrong(&ctx.conn, &ctx.env, s, now)?;
        return Err(CoreError::Invalid("wrong pairing code".into()));
    }
    let conn = &ctx.conn;
    let max = ctx.license.payload.max_counters;
    if p.machine_id.is_empty() || p.machine_id.len() > 200 {
        return Err(CoreError::Invalid("bad machine id".into()));
    }
    let name = if p.counter_name.is_empty() {
        "Counter".to_string()
    } else {
        p.counter_name.chars().take(60).collect()
    };
    let lan_secret = Zeroizing::new(random_bytes::<32>());
    let chain_secret = ctx.chain_master_secret()?;
    let (counter_id, code, primary_machine, pharmacy) = crate::db::posting(
        conn,
        &ctx.env,
        now,
        |_| false,
        || {
            if active_counters(conn)? >= max {
                return Err(CoreError::Invalid(format!("this license allows {max} counter(s); all are in use")));
            }
            let taken: Option<i64> = conn
                .query_row("SELECT id FROM counters WHERE machine_id = ?1", params![p.machine_id], |r| r.get(0))
                .optional()?;
            if taken.is_some() {
                return Err(CoreError::Invalid("this computer is already registered as a counter".into()));
            }
            crate::sync::ensure_enabled(conn)?;
            let id: i64 = conn.query_row("SELECT COALESCE(MAX(id), 0) + 1 FROM counters", [], |r| r.get(0))?;
            let code = format!("C{id}");
            conn.execute(
            "INSERT INTO counters(id, counter_code, machine_id, counter_name, is_primary, shared_secret_enc, paired_at, last_seen_at, is_active)
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?6, 1)",
            params![id, code, p.machine_id, name, seal_secret(&ctx.db_key, &format!("lan_shared_secret|{id}"), &lan_secret)?, now],
        )?;
            audit::log(
                conn,
                &ctx.env,
                "COUNTER_PAIRED",
                None,
                &code,
                &format!("{name} ({})", p.machine_id),
                now,
            )?;
            let pm: String = conn.query_row("SELECT machine_id FROM counters WHERE id = ?1", params![ctx.env.counter_id], |r| {
                r.get(0)
            })?;
            let ph: String = conn.query_row("SELECT pharmacy_name FROM app_settings WHERE id = 1", [], |r| r.get(0))?;
            Ok((id, code, pm, ph))
        },
    )?;
    s.open = false; // single use
    let grant = JoinGrant {
        counter_id,
        counter_code: code,
        primary_machine_id: primary_machine,
        primary_counter_code: ctx.env.counter_code.clone(),
        pharmacy_name: pharmacy,
        lan_shared_secret_hex: hex_encode(lan_secret.as_slice()),
        chain_master_secret_hex: hex_encode(chain_secret.as_slice()),
        entitlement_profile: ctx.license.ent.profile(),
    };
    let json = Zeroizing::new(serde_json::to_vec(&grant)?);
    Ok(PairConfirmReply {
        confirm_b: mac_hex(&p.key, &[&transcript("B", &p.msg_a, &p.msg_b)])?,
        grant: STANDARD.encode(seal(&grant_key(&p.key), b"TREZQORA_GRANT", &json)?),
    })
}

/// Secondary side of pairing.
pub struct PairClient {
    state: Option<Spake2<Ed25519Group>>,
    msg_a: Vec<u8>,
    msg_b: Vec<u8>,
    key: Zeroizing<Vec<u8>>,
}

impl PairClient {
    pub fn hello(code: &str, machine_id: &str, counter_name: &str) -> Result<(PairClient, PairHello)> {
        let code = code.trim();
        if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
            return Err(CoreError::Invalid("the pairing code has 6 digits".into()));
        }
        let (state, msg_a) = Spake2::<Ed25519Group>::start_a(&Password::new(code.as_bytes()), &Identity::new(ID_A), &Identity::new(ID_B));
        let hello = PairHello {
            msg_a: hex_encode(&msg_a),
            machine_id: machine_id.to_string(),
            counter_name: counter_name.to_string(),
        };
        Ok((
            PairClient {
                state: Some(state),
                msg_a,
                msg_b: Vec::new(),
                key: Zeroizing::new(Vec::new()),
            },
            hello,
        ))
    }

    pub fn confirm(&mut self, reply: &PairHelloReply) -> Result<PairConfirm> {
        let state = self
            .state
            .take()
            .ok_or_else(|| CoreError::Invalid("pairing already confirmed".into()))?;
        self.msg_b = hex_decode(&reply.msg_b).map_err(|_| CoreError::Invalid("bad pairing message".into()))?;
        self.key = Zeroizing::new(
            state
                .finish(&self.msg_b)
                .map_err(|_| CoreError::Invalid("bad pairing message".into()))?,
        );
        Ok(PairConfirm {
            pair_id: reply.pair_id.clone(),
            confirm_a: mac_hex(&self.key, &[&transcript("A", &self.msg_a, &self.msg_b)])?,
        })
    }

    /// Checks the primary's confirmation, then opens the grant.
    pub fn open_grant(&self, reply: &PairConfirmReply) -> Result<JoinGrant> {
        if self.key.is_empty() || !mac_ok(&self.key, &[&transcript("B", &self.msg_a, &self.msg_b)], &reply.confirm_b) {
            return Err(CoreError::Invalid("the primary could not prove it knows the code".into()));
        }
        let sealed = STANDARD
            .decode(reply.grant.as_bytes())
            .map_err(|_| CoreError::Invalid("bad pairing grant".into()))?;
        let json = Zeroizing::new(open(&grant_key(&self.key), b"TREZQORA_GRANT", &sealed)?);
        Ok(serde_json::from_slice(&json)?)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Beacon

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Beacon {
    pub v: i64,
    pub counter_code: String,
    pub port: i64,
    pub pairing_available: bool,
    pub mac: String,
}

fn beacon_key(chain_master_secret: &[u8; 32]) -> Zeroizing<[u8; 32]> {
    Zeroizing::new(hkdf32(chain_master_secret, None, b"TREZQORA_BEACON_V1"))
}

pub fn make_beacon(chain_master_secret: &[u8; 32], counter_code: &str, port: i64, pairing_available: bool) -> Result<Beacon> {
    let p = port.to_string();
    let flag = if pairing_available { "1" } else { "0" };
    Ok(Beacon {
        v: 1,
        counter_code: counter_code.to_string(),
        port,
        pairing_available,
        mac: mac_hex(
            beacon_key(chain_master_secret).as_slice(),
            &[counter_code.as_bytes(), p.as_bytes(), flag.as_bytes()],
        )?,
    })
}

/// A paired counter checks the beacon's HMAC. Unpaired devices cannot, and only show "pairing available".
pub fn beacon_is_from_our_shop(chain_master_secret: &[u8; 32], b: &Beacon) -> bool {
    let p = b.port.to_string();
    let flag = if b.pairing_available { "1" } else { "0" };
    mac_ok(
        beacon_key(chain_master_secret).as_slice(),
        &[b.counter_code.as_bytes(), p.as_bytes(), flag.as_bytes()],
        &b.mac,
    )
}

// ---------------------------------------------------------------------------------------------------------------
// Counter list (TV01 LAN Sync Center)

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CounterRow {
    pub id: i64,
    pub counter_code: String,
    pub counter_name: String,
    pub is_primary: bool,
    pub is_active: bool,
    pub paired_at: Option<String>,
    pub last_seen_at: String,
}

pub fn list_counters(conn: &Connection) -> Result<Vec<CounterRow>> {
    let mut st =
        conn.prepare("SELECT id, counter_code, counter_name, is_primary, is_active, paired_at, last_seen_at FROM counters ORDER BY id")?;
    let rows = st.query_map([], |r| {
        Ok(CounterRow {
            id: r.get(0)?,
            counter_code: r.get(1)?,
            counter_name: r.get(2)?,
            is_primary: r.get::<_, i64>(3)? == 1,
            is_active: r.get::<_, i64>(4)? == 1,
            paired_at: r.get(5)?,
            last_seen_at: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

/// Owner retires a secondary (Owner PIN, primary only). Its key stops working at once; history stays.
pub fn deactivate_counter(ctx: &CoreContext, u: &AuthUser, owner_pin: &str, counter_id: i64, now: &str) -> Result<()> {
    perms::owner_write_in(ctx, u, crate::entitlement::Module::MultiCounter, "counter management")?;
    if !is_primary(&ctx.conn, ctx.env.counter_id)? {
        return Err(CoreError::Forbidden("counters are managed on the primary".into()));
    }
    crate::db::posting(
        &ctx.conn,
        &ctx.env,
        now,
        |e| matches!(e, CoreError::Auth(_)),
        || {
            auth::approve_with_owner_pin(
                &ctx.conn,
                &ctx.env,
                u.id,
                owner_pin,
                "COUNTER_DEACTIVATE",
                &counter_id.to_string(),
                now,
            )?;
            let n = ctx.conn.execute(
                "UPDATE counters SET is_active = 0 WHERE id = ?1 AND is_primary = 0",
                params![counter_id],
            )?;
            if n == 0 {
                return Err(CoreError::Invalid("no such secondary counter".into()));
            }
            audit::log(
                &ctx.conn,
                &ctx.env,
                "COUNTER_DEACTIVATED",
                Some(u.id),
                &format!("C{counter_id}"),
                "",
                now,
            )?;
            Ok(())
        },
    )
}
