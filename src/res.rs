//! Machine and job resources for the worker's memory and disk guard (DESIGN.md "Memory and disk guard"):
//! RAM, available memory, swap in use, free disk, a process group's RSS, a directory's size.
use std::collections::HashMap;
use std::fs;
use std::path::Path;
#[cfg(target_os = "macos")]
use std::process::Command;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mem {
    pub ram_mb: u64,
    pub avail_mb: u64,
    pub swap_mb: u64,
}

#[cfg(target_os = "macos")]
fn sh(cmd: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(cmd).args(args).output().ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

#[cfg(target_os = "macos")]
pub fn mem() -> Mem {
    let ram_mb = sh("sysctl", &["-n", "hw.memsize"])
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map_or(0, |b| b >> 20);
    // available = free + inactive + speculative + purgeable pages (what vm_stat calls reclaimable)
    let avail_mb = sh("vm_stat", &[]).map_or(0, |s| {
        let page = s
            .split("page size of ")
            .nth(1)
            .and_then(|t| t.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(16384);
        let pages = |k: &str| {
            s.lines()
                .find(|l| l.starts_with(k))
                .and_then(|l| {
                    l.split(':')
                        .nth(1)?
                        .trim()
                        .trim_end_matches('.')
                        .parse::<u64>()
                        .ok()
                })
                .unwrap_or(0)
        };
        ((pages("Pages free")
            + pages("Pages inactive")
            + pages("Pages speculative")
            + pages("Pages purgeable"))
            * page)
            >> 20
    });
    // "total = 2048.00M  used = 123.45M  free = ..."
    let swap_mb = sh("sysctl", &["-n", "vm.swapusage"]).map_or(0, |s| {
        s.split("used = ")
            .nth(1)
            .and_then(|t| t.split_whitespace().next())
            .map_or(0, |v| {
                let (n, unit) = v.split_at(v.len() - 1);
                let n: f64 = n.parse().unwrap_or(0.0);
                match unit {
                    "G" => (n * 1024.0) as u64,
                    "K" => (n / 1024.0) as u64,
                    _ => n as u64,
                }
            })
    });
    Mem {
        ram_mb,
        avail_mb,
        swap_mb,
    }
}

#[cfg(not(target_os = "macos"))]
pub fn mem() -> Mem {
    let s = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kb = |k: &str| {
        s.lines()
            .find(|l| l.starts_with(k))
            .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    Mem {
        ram_mb: kb("MemTotal:") >> 10,
        avail_mb: kb("MemAvailable:") >> 10,
        swap_mb: kb("SwapTotal:").saturating_sub(kb("SwapFree:")) >> 10,
    }
}

/// Free space (MB) on the volume holding `p`.
pub fn disk_free_mb(p: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut st) } == 0)
        .then(|| (st.f_bavail as u64).saturating_mul(st.f_frsize as u64) >> 20)
}

/// RSS (MB) of every process group on the machine, one pass (a job is its own process group).
#[cfg(target_os = "macos")]
pub fn group_rss_mb() -> HashMap<i32, u64> {
    let mut m = HashMap::new();
    for l in sh("ps", &["-A", "-o", "pgid=,rss="])
        .unwrap_or_default()
        .lines()
    {
        let mut f = l.split_whitespace();
        if let (Some(g), Some(r)) = (f.next(), f.next()) {
            if let (Ok(g), Ok(r)) = (g.parse::<i32>(), r.parse::<u64>()) {
                *m.entry(g).or_default() += r >> 10;
            }
        }
    }
    m
}

#[cfg(not(target_os = "macos"))]
pub fn group_rss_mb() -> HashMap<i32, u64> {
    let page_kb = (unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64 / 1024).max(1);
    let mut kb: HashMap<i32, u64> = HashMap::new();
    for e in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let d = e.path();
        let Ok(stat) = fs::read_to_string(d.join("stat")) else {
            continue;
        };
        // pid (comm) state ppid pgrp ...: comm may hold spaces, so parse after the last ')'
        let Some(rest) = stat.rsplit_once(')').map(|x| x.1) else {
            continue;
        };
        let Some(pgrp) = rest
            .split_whitespace()
            .nth(2)
            .and_then(|x| x.parse::<i32>().ok())
        else {
            continue;
        };
        let rss = fs::read_to_string(d.join("statm"))
            .ok()
            .and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok())
            .unwrap_or(0);
        *kb.entry(pgrp).or_default() += rss * page_kb;
    }
    kb.into_iter().map(|(g, k)| (g, k >> 10)).collect()
}

/// Size (MB) of a directory tree; symlinks are not followed.
pub fn dir_mb(p: &Path) -> u64 {
    fn walk(p: &Path) -> u64 {
        let mut n = 0;
        for e in fs::read_dir(p).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => n += walk(&e.path()),
                Ok(t) if t.is_file() => n += e.metadata().map_or(0, |m| m.len()),
                _ => {}
            }
        }
        n
    }
    walk(p) >> 20
}

#[cfg(test)]
mod tests {
    #[test]
    fn probes_answer() {
        let m = super::mem();
        assert!(m.ram_mb > 0 && m.avail_mb > 0 && m.avail_mb <= m.ram_mb);
        assert!(super::disk_free_mb(std::path::Path::new("/")).is_some_and(|f| f > 0));
        let me = unsafe { libc::getpgrp() };
        assert!(super::group_rss_mb().contains_key(&me));
    }
}
