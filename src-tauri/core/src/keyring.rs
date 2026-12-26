//! Key custody (Blueprint 1.9): a random 32-byte DB master key wrapped (a) by hardware pairs for daily use and
//! (b) by an Owner recovery code, so a backup restores on a new PC with the code and no vendor involvement.
//! Hardware wraps exist per usable part PAIR, so any 2 matching parts (of board/CPU/disk) unwrap the key.
use crate::crypto::{hkdf32, open, random_bytes, seal};
use crate::db::DbKey;
use crate::keyprotect::KeyProtector;
use crate::machine::MachineId;
use crate::{CoreError, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::path::Path;
use zeroize::Zeroizing;

const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Wrap {
    pair: String,
    sealed: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Keyring {
    v: u8,
    salt: String,
    /// v1: the hardware wraps. v2 (EA-01): always empty; the wraps are inside `hw_dpapi`.
    hw: Vec<Wrap>,
    recovery: String,
    /// EA-01 (v2): the hardware wraps, locked for the current Windows user (DPAPI). Older versions ignore this field,
    /// find no hardware wrap and send the Owner to their rehost screen (recovery code + licence).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hw_dpapi: Option<String>,
}

/// EA-01: the Windows lock's entropy: a fixed label plus this keyring's random salt.
const DPAPI_LABEL: &[u8] = b"TREZQORA_KEY_V2";

/// EA-05: the previous good keyring, next to `keyring.json`.
pub fn bak_path(path: &Path) -> std::path::PathBuf {
    path.with_extension("json.bak")
}

/// 128-bit recovery code as 26 base32 characters in groups of 4 (e.g. `ABCD-EFGH-...`).
pub fn generate_recovery_code() -> String {
    let bytes = random_bytes::<16>();
    let mut out = String::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for b in bytes {
        acc = (acc << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(ALPHABET[((acc >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out.as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("-")
}

/// Uppercases and strips separators; rejects characters outside the alphabet.
pub fn normalize_code(code: &str) -> Result<String> {
    let c: String = code
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if c.len() != 26 || !c.bytes().all(|b| ALPHABET.contains(&b)) {
        return Err(CoreError::Invalid("recovery code format is wrong".into()));
    }
    Ok(c)
}

fn hw_key(machine: &MachineId, pair: (usize, usize), salt: &[u8]) -> Zeroizing<[u8; 32]> {
    let ikm = format!("{}\u{1f}{}", machine.part(pair.0), machine.part(pair.1));
    let info = format!("TREZQORA_HW_WRAP_V1|{}{}", pair.0, pair.1);
    Zeroizing::new(hkdf32(ikm.as_bytes(), Some(salt), info.as_bytes()))
}

fn recovery_key(code: &str, salt: &[u8]) -> Result<Zeroizing<[u8; 32]>> {
    let norm = normalize_code(code)?;
    Ok(Zeroizing::new(hkdf32(norm.as_bytes(), Some(salt), b"TREZQORA_RECOVERY_WRAP_V1")))
}

impl Keyring {
    /// Creates a new master key. Returns (keyring, master key, recovery code to show once).
    pub fn create(machine: &MachineId) -> Result<(Keyring, DbKey, String)> {
        let master: DbKey = Zeroizing::new(random_bytes::<32>());
        let code = generate_recovery_code();
        let salt = random_bytes::<16>();
        let mut kr = Keyring {
            v: 1,
            salt: STANDARD.encode(salt),
            hw: Vec::new(),
            recovery: String::new(),
            hw_dpapi: None,
        };
        let rk = recovery_key(&code, &salt)?;
        kr.recovery = STANDARD.encode(seal(&rk, b"TZ-RECOVERY", master.as_slice())?);
        kr.rewrap_hw(machine, &master)?;
        Ok((kr, master, code))
    }

    fn salt_bytes(&self) -> Result<Vec<u8>> {
        STANDARD
            .decode(&self.salt)
            .map_err(|_| CoreError::Crypto("keyring is damaged".into()))
    }

    fn wraps_for(&self, machine: &MachineId, master: &[u8; 32]) -> Result<Vec<Wrap>> {
        let salt = self.salt_bytes()?;
        let mut wraps = Vec::new();
        for pair in machine.usable_pairs() {
            let sealed = seal(&hw_key(machine, pair, &salt), b"TZ-HW", master)?;
            wraps.push(Wrap {
                pair: format!("{}{}", pair.0, pair.1),
                sealed: STANDARD.encode(sealed),
            });
        }
        if wraps.is_empty() {
            return Err(CoreError::Invalid(
                "this computer exposes fewer than 2 usable hardware identifiers".into(),
            ));
        }
        Ok(wraps)
    }

    fn entropy(&self) -> Result<Vec<u8>> {
        let mut e = DPAPI_LABEL.to_vec();
        e.extend_from_slice(&self.salt_bytes()?);
        Ok(e)
    }

    /// Replaces the hardware wraps with ones for the current machine (rehost or part replacement). The result is
    /// hardware-only (`v: 1`); `seal_hw` / `try_seal` lock it for the Windows user.
    pub fn rewrap_hw(&mut self, machine: &MachineId, master: &[u8; 32]) -> Result<()> {
        self.hw = self.wraps_for(machine, master)?;
        self.hw_dpapi = None;
        self.v = 1;
        Ok(())
    }

    /// EA-01: fresh hardware wraps for this machine, locked for the Windows user by `p` (`v: 2`, no hardware-only
    /// wrap is kept). With a protector that has no lock (`NoProtector`) this is `rewrap_hw`.
    pub fn seal_hw(&mut self, machine: &MachineId, master: &[u8; 32], p: &dyn KeyProtector) -> Result<()> {
        if p.scheme().is_none() {
            return self.rewrap_hw(machine, master);
        }
        let wraps = Zeroizing::new(serde_json::to_vec(&self.wraps_for(machine, master)?)?);
        let locked = p.protect(&wraps, &self.entropy()?)?;
        self.hw = Vec::new();
        self.hw_dpapi = Some(STANDARD.encode(locked));
        self.v = 2;
        Ok(())
    }

    /// EA-01: locks the key for the Windows user only after a round trip in memory opened the same key with this
    /// machine; otherwise leaves the keyring as it was (hardware-only, the next start tries again). True when locked.
    pub fn try_seal(&mut self, machine: &MachineId, master: &[u8; 32], p: &dyn KeyProtector) -> bool {
        if p.scheme().is_none() {
            return false;
        }
        let mut candidate = self.clone();
        let ok = candidate.seal_hw(machine, master, p).is_ok()
            && candidate
                .unwrap_hw_with(machine, p)
                .is_ok_and(|(k, _)| k.as_slice() == master.as_slice());
        if ok {
            *self = candidate;
        }
        ok
    }

    /// True when the hardware wraps are locked for a Windows user (v2).
    pub fn is_protected(&self) -> bool {
        self.hw_dpapi.is_some()
    }

    /// Returns (master key, fully_matched). `fully_matched` is false when some usable pairs failed, meaning a
    /// part changed and the wraps should be refreshed with `rewrap_hw`. Reads only the hardware-only wraps (v1);
    /// a v2 keyring has none here, so this gives `HardwareMismatch` (what older versions see).
    pub fn unwrap_hw(&self, machine: &MachineId) -> Result<(DbKey, bool)> {
        self.unwrap_wraps(&self.hw, machine)
    }

    /// EA-01: like `unwrap_hw`, but a v2 keyring is first unlocked for the Windows user by `p`. When that fails
    /// (another Windows user, Windows reinstalled, a build without the lock) the answer is `KeyLocked`.
    pub fn unwrap_hw_with(&self, machine: &MachineId, p: &dyn KeyProtector) -> Result<(DbKey, bool)> {
        let Some(locked) = &self.hw_dpapi else {
            return self.unwrap_hw(machine);
        };
        if p.scheme().is_none() {
            return Err(CoreError::KeyLocked);
        }
        let locked = STANDARD
            .decode(locked)
            .map_err(|_| CoreError::Crypto("keyring is damaged".into()))?;
        let wraps = Zeroizing::new(p.unprotect(&locked, &self.entropy()?).map_err(|_| CoreError::KeyLocked)?);
        let wraps: Vec<Wrap> = serde_json::from_slice(&wraps).map_err(|_| CoreError::Crypto("keyring is damaged".into()))?;
        self.unwrap_wraps(&wraps, machine)
    }

    fn unwrap_wraps(&self, wraps: &[Wrap], machine: &MachineId) -> Result<(DbKey, bool)> {
        let salt = self.salt_bytes()?;
        let pairs = machine.usable_pairs();
        let mut found: Option<DbKey> = None;
        let mut ok = 0;
        for pair in &pairs {
            let name = format!("{}{}", pair.0, pair.1);
            if let Some(w) = wraps.iter().find(|w| w.pair == name) {
                let sealed = STANDARD
                    .decode(&w.sealed)
                    .map_err(|_| CoreError::Crypto("keyring is damaged".into()))?;
                if let Ok(k) = open(&hw_key(machine, *pair, &salt), b"TZ-HW", &sealed) {
                    if let Ok(arr) = <[u8; 32]>::try_from(k.as_slice()) {
                        found = Some(Zeroizing::new(arr));
                        ok += 1;
                    }
                }
            }
        }
        match found {
            Some(k) => Ok((k, ok == pairs.len() && pairs.len() == wraps.len())),
            None => Err(CoreError::HardwareMismatch),
        }
    }

    /// EA-01: `create`, then locked for the Windows user by `p` when the in-memory round trip works (else v1).
    pub fn create_with(machine: &MachineId, p: &dyn KeyProtector) -> Result<(Keyring, DbKey, String)> {
        let (mut kr, master, code) = Keyring::create(machine)?;
        kr.try_seal(machine, &master, p);
        Ok((kr, master, code))
    }

    pub fn unwrap_recovery(&self, code: &str) -> Result<DbKey> {
        let salt = self.salt_bytes()?;
        let sealed = STANDARD
            .decode(&self.recovery)
            .map_err(|_| CoreError::Crypto("keyring is damaged".into()))?;
        let rk = recovery_key(code, &salt)?;
        let k = open(&rk, b"TZ-RECOVERY", &sealed).map_err(|_| CoreError::Invalid("recovery code is not correct".into()))?;
        let arr = <[u8; 32]>::try_from(k.as_slice()).map_err(|_| CoreError::Crypto("keyring is damaged".into()))?;
        Ok(Zeroizing::new(arr))
    }

    /// Copy without hardware wraps: this is what travels inside `.trezbackup` files.
    /// EA-01: always the v1 format with no Windows lock, so backup files keep the same layout for every version.
    pub fn recovery_only(&self) -> Keyring {
        Keyring {
            v: 1,
            salt: self.salt.clone(),
            hw: Vec::new(),
            recovery: self.recovery.clone(),
            hw_dpapi: None,
        }
    }

    /// EA-05: flushed to disk before it replaces the old file. The previous good keyring is kept as
    /// `keyring.json.bak` (the new one when there is no good previous file), so losing `keyring.json` to a power cut
    /// does not need a restore. A damaged `keyring.json` never overwrites a good `.bak`.
    pub fn save(&self, path: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        let bak = bak_path(path);
        let previous = std::fs::read(path).ok().filter(|b| serde_json::from_slice::<Keyring>(b).is_ok());
        let bak_good = std::fs::read(&bak)
            .ok()
            .is_some_and(|b| serde_json::from_slice::<Keyring>(&b).is_ok());
        match previous {
            Some(prev) => crate::util::write_durable(&bak, &path.with_extension("json.bak.tmp"), &prev)?,
            None if !bak_good || !path.exists() => crate::util::write_durable(&bak, &path.with_extension("json.bak.tmp"), &bytes)?,
            None => {}
        }
        crate::util::write_durable(path, &path.with_extension("json.tmp"), &bytes)
    }

    /// EA-01 (plan section 4, steps 3 and 4): writes only `keyring.json` (flushed before the rename); the `.bak`
    /// is left as it is.
    pub fn write_main(&self, path: &Path) -> Result<()> {
        crate::util::write_durable(path, &path.with_extension("json.tmp"), &serde_json::to_vec_pretty(self)?)
    }

    /// EA-01: writes only `keyring.json.bak`, as a copy of this keyring.
    pub fn write_bak(&self, path: &Path) -> Result<()> {
        crate::util::write_durable(
            &bak_path(path),
            &path.with_extension("json.bak.tmp"),
            &serde_json::to_vec_pretty(self)?,
        )
    }

    /// Reads `keyring.json`; when it is missing or damaged, the `keyring.json.bak` copy (EA-05).
    pub fn load(path: &Path) -> Result<Keyring> {
        let main = std::fs::read(path)
            .map_err(CoreError::from)
            .and_then(|b| Ok(serde_json::from_slice(&b)?));
        match main {
            Ok(k) => Ok(k),
            Err(e) => match std::fs::read(bak_path(path)) {
                Ok(b) => serde_json::from_slice(&b).map_err(|_| e),
                Err(_) => Err(e),
            },
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(self)?)
    }

    pub fn from_bytes(b: &[u8]) -> Result<Keyring> {
        Ok(serde_json::from_slice(b)?)
    }
}
