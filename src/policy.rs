//! Worker power policy: modes probed natively (DESIGN.md "Worker policy").
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Full,
    AcLow,
    Busy,
    Heat,
    Battery,
    Elsewhere,
    /// memory guard: available memory or swap past its threshold; running jobs go on, no new ones
    LowMem,
    /// disk guard: free disk on the cache or swap volume under 10 GB; running jobs go on, no new ones
    LowDisk,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Full => "full",
            Mode::AcLow => "ac-low",
            Mode::Busy => "busy",
            Mode::Heat => "heat",
            Mode::Battery => "battery",
            Mode::Elsewhere => "elsewhere",
            Mode::LowMem => "low-mem",
            Mode::LowDisk => "low-disk",
        }
    }
    /// running jobs continue (not SIGSTOPped)
    pub fn runs(self) -> bool {
        matches!(
            self,
            Mode::Full | Mode::AcLow | Mode::LowMem | Mode::LowDisk
        )
    }
    /// new jobs are leased
    pub fn takes_new(self) -> bool {
        matches!(self, Mode::Full | Mode::AcLow)
    }
    pub fn parse(s: &str) -> Option<Mode> {
        [
            Mode::Full,
            Mode::AcLow,
            Mode::Busy,
            Mode::Heat,
            Mode::Battery,
            Mode::Elsewhere,
            Mode::LowMem,
            Mode::LowDisk,
        ]
        .into_iter()
        .find(|m| m.name() == s)
    }
}

#[derive(Clone, Debug)]
pub struct Cfg {
    /// minutes without input before the machine counts as free; 0 = ignore input
    pub idle_min: u64,
    /// run at background priority while the user is active, instead of pausing
    pub busy_low: bool,
    /// home router's MAC (lowercase, ':'-separated); None = anywhere is home
    pub home_gw: Option<String>,
    /// fixed mode (tests, or a server that should always run)
    pub force: Option<Mode>,
}

/// One probe of the machine. `None` = unknown (treated as the permissive value).
#[derive(Clone, Debug, Default)]
pub struct Probe {
    pub on_ac: Option<bool>,
    /// 0 nominal, 1 moderate, 2+ heavy (macOS levels; Linux mapped from degrees C)
    pub thermal: Option<u32>,
    pub idle_min: Option<u64>,
    pub gw_mac: Option<String>,
    /// why nobody can be at the machine whatever the input timer says: "lid" (shut), "login" (login window),
    /// "locked" (screen locked). A shut lid still sees HID tickles from docks and peripherals.
    pub away: Option<&'static str>,
}

pub struct Policy {
    pub cfg: Cfg,
    hot: bool,
}

impl Policy {
    pub fn new(cfg: Cfg) -> Self {
        Self { cfg, hot: false }
    }

    /// The mode for this probe, and a one-line reason for the dashboard.
    pub fn decide(&mut self, p: &Probe) -> (Mode, String) {
        let detail = format!(
            "ac={} thermal={} idle={} gw={}",
            p.on_ac.map_or("?".into(), |b| b.to_string()),
            p.thermal.map_or("?".into(), |t| t.to_string()),
            match p.away {
                Some(a) => a.to_string(),
                None => p.idle_min.map_or("?".into(), |t| format!("{t}m")),
            },
            match (&self.cfg.home_gw, &p.gw_mac) {
                (None, _) => "any".to_string(),
                (Some(h), Some(g)) if h == g => "home".to_string(),
                (Some(_), _) => "away".to_string(),
            }
        );
        if let Some(m) = self.cfg.force {
            return (m, format!("forced; {detail}"));
        }
        let t = p.thermal.unwrap_or(0);
        if t >= 2 || (self.hot && t > 0) {
            self.hot = true;
            return (Mode::Heat, detail);
        }
        self.hot = false;
        if p.on_ac == Some(false) {
            return (Mode::Battery, detail);
        }
        if let Some(h) = &self.cfg.home_gw {
            if p.gw_mac.as_deref() != Some(h.as_str()) {
                return (Mode::Elsewhere, detail);
            }
        }
        let active = self.cfg.idle_min > 0
            && p.away.is_none()
            && p.idle_min.is_some_and(|i| i < self.cfg.idle_min);
        if active {
            return (
                if self.cfg.busy_low {
                    Mode::AcLow
                } else {
                    Mode::Busy
                },
                detail,
            );
        }
        if t >= 1 {
            return (Mode::AcLow, detail);
        }
        (Mode::Full, detail)
    }
}

/// Memory and disk guard on top of the power mode (a forced mode too): a machine that runs jobs takes no new
/// ones while available memory is under 15% of RAM, swap has grown by more than 10% of RAM above the lowest
/// level the worker has seen, or free disk is under 10 GB. Growth, not level: macOS keeps old swap long after
/// the pressure is gone (10.8 GB swap with 14 GB available on a 32 GB Mac, 12 Dec 2026).
pub const LOW_AVAIL_PCT: u64 = 15;
pub const SWAP_GROWTH_PCT: u64 = 10;
pub const LOW_DISK_MB: u64 = 10 * 1024;

pub fn guard(
    m: Mode,
    ram_mb: u64,
    avail_mb: u64,
    swap_growth_mb: u64,
    disk_free_mb: Option<u64>,
) -> (Mode, String) {
    let d = format!(
        "avail={avail_mb}M/{ram_mb}M swap+{swap_growth_mb}M disk={}M",
        disk_free_mb.map_or("?".into(), |x| x.to_string())
    );
    if !m.runs() {
        return (m, d);
    }
    if disk_free_mb.is_some_and(|f| f < LOW_DISK_MB) {
        return (Mode::LowDisk, d);
    }
    if ram_mb > 0
        && (avail_mb * 100 < ram_mb * LOW_AVAIL_PCT
            || swap_growth_mb * 100 > ram_mb * SWAP_GROWTH_PCT)
    {
        return (Mode::LowMem, d);
    }
    (m, d)
}

/// True inside WSL (the kernel release names Microsoft).
pub fn is_wsl() -> bool {
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .is_ok_and(|r| r.to_lowercase().contains("microsoft"))
}

fn sh(cmd: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(cmd).args(args).output().ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).to_string())
}

pub fn norm_mac(s: &str) -> String {
    // macOS arp prints "0:1a:2b:..." without leading zeros
    s.trim()
        .to_lowercase()
        .split([':', '-'])
        .map(|x| format!("{:0>2}", x))
        .collect::<Vec<_>>()
        .join(":")
}

#[cfg(target_os = "macos")]
pub fn probe() -> Probe {
    let batt = sh("pmset", &["-g", "batt"]);
    let on_ac = batt.map(|s| s.lines().next().unwrap_or("").contains("AC Power"));
    let thermal = sh(
        "notifyutil",
        &["-g", "com.apple.system.thermalpressurelevel"],
    )
    .and_then(|s| s.split_whitespace().nth(1).and_then(|x| x.parse().ok()));
    let idle_min = sh("ioreg", &["-c", "IOHIDSystem"]).and_then(|s| {
        s.lines()
            .find(|l| l.contains("HIDIdleTime"))
            .and_then(|l| l.split_whitespace().last()?.parse::<u64>().ok())
            .map(|ns| ns / 60_000_000_000)
    });
    let gw_mac = sh("route", &["-n", "get", "default"])
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.trim()
                    .strip_prefix("gateway:")
                    .map(|g| g.trim().to_string())
            })
        })
        .and_then(|gw| {
            let mac = |s: String| {
                s.split_whitespace()
                    .nth(3)
                    .filter(|m| m.contains(':'))
                    .map(norm_mac)
            };
            // the ARP entry expires after ~20 min of silence: one ping refills it
            sh("arp", &["-n", &gw]).and_then(mac).or_else(|| {
                let _ = sh("ping", &["-c", "1", "-t", "1", &gw]);
                sh("arp", &["-n", &gw]).and_then(mac)
            })
        });
    // nobody can be at the keyboard: lid shut, login window, screen locked
    let away = if sh("ioreg", &["-r", "-k", "AppleClamshellState", "-d", "4"])
        .is_some_and(|s| s.contains("\"AppleClamshellState\" = Yes"))
    {
        Some("lid")
    } else if sh("stat", &["-f", "%Su", "/dev/console"]).is_some_and(|s| s.trim() == "root") {
        Some("login")
    } else if sh("ioreg", &["-n", "Root", "-d1"])
        .is_some_and(|s| s.contains("\"CGSSessionScreenIsLocked\"=Yes"))
    {
        Some("locked")
    } else {
        None
    };
    Probe {
        on_ac,
        thermal,
        idle_min,
        gw_mac,
        away,
    }
}

#[cfg(target_os = "linux")]
pub fn probe() -> Probe {
    use std::fs;
    // AC: any "Mains" supply online; no supply at all = a desktop/server = on AC
    let mut on_ac = None;
    if let Ok(rd) = fs::read_dir("/sys/class/power_supply") {
        let mut mains = vec![];
        for e in rd.flatten() {
            let p = e.path();
            if fs::read_to_string(p.join("type")).is_ok_and(|t| t.trim() == "Mains") {
                mains.push(fs::read_to_string(p.join("online")).is_ok_and(|o| o.trim() == "1"));
            }
        }
        on_ac = Some(mains.is_empty() || mains.iter().any(|x| *x));
    }
    let mut max_c: Option<f64> = None;
    if let Ok(rd) = fs::read_dir("/sys/class/thermal") {
        for e in rd.flatten() {
            if let Some(v) = fs::read_to_string(e.path().join("temp"))
                .ok()
                .and_then(|s| s.trim().parse::<f64>().ok())
            {
                let c = v / 1000.0;
                max_c = Some(max_c.map_or(c, |m: f64| m.max(c)));
            }
        }
    }
    let thermal = max_c.map(|c| {
        if c >= 90.0 {
            2
        } else if c >= 80.0 {
            1
        } else {
            0
        }
    });
    // default gateway from /proc/net/route (hex little-endian), its MAC from /proc/net/arp
    let gw = fs::read_to_string("/proc/net/route").ok().and_then(|s| {
        s.lines().skip(1).find_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() > 2 && f[1] == "00000000").then(|| {
                let v = u32::from_str_radix(f[2], 16).unwrap_or(0).to_le_bytes();
                format!("{}.{}.{}.{}", v[0], v[1], v[2], v[3])
            })
        })
    });
    let gw_mac = gw.and_then(|g| {
        fs::read_to_string("/proc/net/arp").ok().and_then(|s| {
            s.lines().skip(1).find_map(|l| {
                let f: Vec<&str> = l.split_whitespace().collect();
                (f.len() > 3 && f[0] == g).then(|| norm_mac(f[3]))
            })
        })
    });
    // idle: X11 via xprintidle; under WSL the Windows user's input (GetLastInputInfo through powershell.exe:
    // valid when the worker runs in that user's session, e.g. a logon task); headless = unknown (never busy)
    let idle_min = sh("xprintidle", &[])
        .and_then(|s| s.trim().parse::<u64>().ok().map(|ms| ms / 60_000))
        .or_else(|| wsl_idle_ms().map(|ms| ms / 60_000));
    Probe {
        on_ac,
        thermal,
        idle_min,
        gw_mac,
        away: None,
    }
}

#[cfg(target_os = "linux")]
const WSL_IDLE_PS: &str = r#"Add-Type @"
using System; using System.Runtime.InteropServices;
public class LabIdle { [StructLayout(LayoutKind.Sequential)] struct L { public uint s; public uint t; }
 [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref L l);
 public static long Ms() { L l = new L(); l.s = 8; if (!GetLastInputInfo(ref l)) return -1; return (long)(uint)Environment.TickCount - l.t; } }
"@
[LabIdle]::Ms()
"#;

/// Milliseconds since the Windows user's last input, when this Linux is WSL with interop.
/// The script goes as -EncodedCommand: `-Command -` runs stdin line by line and breaks the here-string.
#[cfg(target_os = "linux")]
fn wsl_idle_ms() -> Option<u64> {
    if !std::path::Path::new("/proc/sys/fs/binfmt_misc/WSLInterop").exists() {
        return None;
    }
    let utf16: Vec<u8> = WSL_IDLE_PS
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let enc = base64(&utf16);
    let ps = [
        "powershell.exe",
        "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe",
    ];
    for exe in ps {
        let Ok(out) = Command::new(exe)
            .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &enc])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
        else {
            continue;
        };
        return String::from_utf8_lossy(&out.stdout)
            .lines()
            .rev()
            .find_map(|l| l.trim().parse::<i64>().ok())
            .filter(|v| *v >= 0)
            .map(|v| v as u64);
    }
    None
}

#[cfg(target_os = "linux")]
fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() {
                T[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    s
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn probe() -> Probe {
    // AI-TODO: Windows probes (GetSystemPowerStatus, GetLastInputInfo, GetIpNetTable2)
    Probe::default()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pol(home: Option<&str>) -> Policy {
        Policy::new(Cfg {
            idle_min: 10,
            busy_low: false,
            home_gw: home.map(String::from),
            force: None,
        })
    }
    fn p(ac: bool, t: u32, idle: u64, gw: &str) -> Probe {
        Probe {
            on_ac: Some(ac),
            thermal: Some(t),
            idle_min: Some(idle),
            gw_mac: Some(gw.into()),
            away: None,
        }
    }
    #[test]
    fn guard_modes() {
        assert_eq!(
            guard(Mode::Full, 32000, 20000, 0, Some(50000)).0,
            Mode::Full
        );
        assert_eq!(
            guard(Mode::Full, 32000, 4000, 0, Some(50000)).0,
            Mode::LowMem
        );
        assert_eq!(
            guard(Mode::AcLow, 32000, 20000, 4000, Some(50000)).0,
            Mode::LowMem
        );
        assert_eq!(
            guard(Mode::Full, 32000, 20000, 2000, Some(50000)).0,
            Mode::Full
        );
        assert_eq!(
            guard(Mode::Full, 32000, 20000, 0, Some(5000)).0,
            Mode::LowDisk
        );
        assert_eq!(guard(Mode::Busy, 32000, 1000, 0, Some(5000)).0, Mode::Busy);
        assert!(Mode::LowMem.runs() && !Mode::LowMem.takes_new());
    }
    #[test]
    fn away_beats_input() {
        let mut x = pol(None);
        let mut q = p(true, 0, 0, "x");
        assert_eq!(x.decide(&q).0, Mode::Busy);
        q.away = Some("lid");
        assert_eq!(x.decide(&q).0, Mode::Full);
        q.on_ac = Some(false);
        assert_eq!(x.decide(&q).0, Mode::Battery);
    }
    #[test]
    fn modes() {
        let mut x = pol(Some("aa:bb:cc:dd:ee:ff"));
        assert_eq!(x.decide(&p(true, 0, 30, "aa:bb:cc:dd:ee:ff")).0, Mode::Full);
        assert_eq!(
            x.decide(&p(false, 0, 30, "aa:bb:cc:dd:ee:ff")).0,
            Mode::Battery
        );
        assert_eq!(
            x.decide(&p(true, 0, 30, "11:22:33:44:55:66")).0,
            Mode::Elsewhere
        );
        assert_eq!(x.decide(&p(true, 0, 2, "aa:bb:cc:dd:ee:ff")).0, Mode::Busy);
        assert_eq!(
            x.decide(&p(true, 1, 30, "aa:bb:cc:dd:ee:ff")).0,
            Mode::AcLow
        );
        assert_eq!(x.decide(&p(true, 2, 30, "aa:bb:cc:dd:ee:ff")).0, Mode::Heat);
        // hysteresis: stays in heat until nominal
        assert_eq!(x.decide(&p(true, 1, 30, "aa:bb:cc:dd:ee:ff")).0, Mode::Heat);
        assert_eq!(x.decide(&p(true, 0, 30, "aa:bb:cc:dd:ee:ff")).0, Mode::Full);
        let mut y = pol(None);
        assert_eq!(y.decide(&Probe::default()).0, Mode::Full); // unknown everything: a server
    }
    #[test]
    fn mac() {
        assert_eq!(norm_mac("0:1a:B:dd:e:ff"), "00:1a:0b:dd:0e:ff");
    }
}
