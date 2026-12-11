//! Machine identity: Motherboard UUID + CPU ID + primary disk serial, each hashed (Blueprint 1.6).
//! Blank/placeholder values are ignored and a license matches when 2 of 3 usable parts match.
use sha2::{Digest, Sha256};
use std::fmt;

const UNUSABLE: &str = "0000000000000000";

#[derive(Clone, Debug, Default)]
pub struct MachineParts {
    pub board: Option<String>,
    pub cpu: Option<String>,
    pub disk: Option<String>,
}

pub trait HardwareProbe: Send + Sync {
    fn probe(&self) -> MachineParts;
}

/// Fixed identity for tests and tools, and for reusing one boot's probe result in memory (`state::ensure_boot`).
pub struct FixedProbe(pub MachineParts);
impl HardwareProbe for FixedProbe {
    fn probe(&self) -> MachineParts {
        self.0.clone()
    }
}

pub fn is_placeholder(s: &str) -> bool {
    let t = s.trim().to_ascii_lowercase();
    if t.is_empty() || t.chars().all(|c| c == '0' || c == 'f' || c == '-') {
        return true;
    }
    [
        "o.e.m",
        "default string",
        "none",
        "not specified",
        "not applicable",
        "to be filled",
        "system serial",
        "unknown",
        "0123456789",
    ]
    .iter()
    .any(|p| t.contains(p))
}

fn hash_part(label: &str, v: &Option<String>) -> String {
    match v {
        Some(s) if !is_placeholder(s) => {
            let mut h = Sha256::new();
            h.update(label.as_bytes());
            h.update(b"|");
            h.update(s.trim().to_ascii_lowercase().as_bytes());
            crate::util::hex_encode(&h.finalize()[..8])
        }
        _ => UNUSABLE.to_string(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineId {
    parts: [String; 3],
}

impl MachineId {
    pub fn from_parts(p: &MachineParts) -> Self {
        MachineId {
            parts: [hash_part("board", &p.board), hash_part("cpu", &p.cpu), hash_part("disk", &p.disk)],
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let rest = s.trim().strip_prefix("TZM1-")?;
        let v: Vec<&str> = rest.split('-').collect();
        if v.len() != 3 || v.iter().any(|p| p.len() != 16 || !p.chars().all(|c| c.is_ascii_hexdigit())) {
            return None;
        }
        Some(MachineId {
            parts: [v[0].to_ascii_lowercase(), v[1].to_ascii_lowercase(), v[2].to_ascii_lowercase()],
        })
    }

    pub fn usable(&self, i: usize) -> bool {
        self.parts[i] != UNUSABLE
    }

    pub fn usable_count(&self) -> usize {
        (0..3).filter(|i| self.usable(*i)).count()
    }

    pub fn part(&self, i: usize) -> &str {
        &self.parts[i]
    }

    /// Index pairs (0..3) where both parts are usable: used for key wrapping (any 2 matching parts unwrap).
    pub fn usable_pairs(&self) -> Vec<(usize, usize)> {
        [(0, 1), (0, 2), (1, 2)]
            .into_iter()
            .filter(|(a, b)| self.usable(*a) && self.usable(*b))
            .collect()
    }

    /// `self` is the identity recorded in a license/keyring, `other` is this machine.
    /// Match rule (strict 2-of-3, every counter PC): at least 2 usable parts are equal. An identity with fewer
    /// than 2 usable parts never matches.
    pub fn matches(&self, other: &MachineId) -> bool {
        let eq = (0..3)
            .filter(|i| self.usable(*i) && other.usable(*i) && self.parts[*i] == other.parts[*i])
            .count();
        eq >= 2
    }
}

impl fmt::Display for MachineId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TZM1-{}-{}-{}", self.parts[0], self.parts[1], self.parts[2])
    }
}

/// Real hardware probe. Windows: one PowerShell call (WMIC is gone on current Windows). Other OS: development fallback only.
pub struct SystemProbe;

impl HardwareProbe for SystemProbe {
    fn probe(&self) -> MachineParts {
        probe_system()
    }
}

#[cfg(windows)]
fn probe_system() -> MachineParts {
    use std::os::windows::process::CommandExt;
    let script = "$ErrorActionPreference='SilentlyContinue'; \
        'B=' + (Get-CimInstance Win32_ComputerSystemProduct).UUID; \
        'C=' + (Get-CimInstance Win32_Processor | Select-Object -First 1).ProcessorId; \
        'D=' + (Get-CimInstance Win32_DiskDrive | Sort-Object Index | Select-Object -First 1).SerialNumber";
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(0x0800_0000)
        .output();
    let mut p = MachineParts::default();
    if let Ok(o) = out {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            let line = line.trim();
            if let Some(v) = line.strip_prefix("B=") {
                p.board = Some(v.to_string());
            } else if let Some(v) = line.strip_prefix("C=") {
                p.cpu = Some(v.to_string());
            } else if let Some(v) = line.strip_prefix("D=") {
                p.disk = Some(v.to_string());
            }
        }
    }
    p
}

#[cfg(not(windows))]
fn probe_system() -> MachineParts {
    let read = |p: &str| std::fs::read_to_string(p).ok().map(|s| s.trim().to_string());
    let cpu = read("/proc/cpuinfo").and_then(|s| s.lines().find(|l| l.starts_with("model name")).map(|l| l.to_string()));
    MachineParts {
        board: read("/sys/class/dmi/id/product_uuid").or_else(|| read("/etc/machine-id")),
        cpu,
        disk: None,
    }
}
