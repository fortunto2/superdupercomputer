//! Small process helpers of the `j13` binary: CPU seconds, temp dirs, parallel map, Python-style JSON values.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

/// This binary's path (the engines run as `j13 smsg ...` etc.).
pub fn exe() -> String {
    std::env::current_exe()
        .expect("current_exe")
        .display()
        .to_string()
}

/// CPU seconds of this process plus its waited-for children.
pub fn cpu() -> f64 {
    let one = |who| {
        // SAFETY: getrusage fills the struct.
        let mut r: libc::rusage = unsafe { std::mem::zeroed() };
        unsafe { libc::getrusage(who, &mut r) };
        let tv = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 * 1e-6;
        tv(r.ru_utime) + tv(r.ru_stime)
    };
    one(libc::RUSAGE_SELF) + one(libc::RUSAGE_CHILDREN)
}

static TMP: AtomicUsize = AtomicUsize::new(0);
/// A fresh directory under $TMPDIR (tempfile.mkdtemp(prefix=...)).
pub fn temp_dir(prefix: &str) -> PathBuf {
    loop {
        let k = TMP.fetch_add(1, Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("{prefix}{}_{k}", std::process::id()));
        if std::fs::create_dir(&d).is_ok() {
            return d;
        }
    }
}

pub fn die(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(1)
}

pub fn tail_str(s: &str, n: usize) -> &str {
    let mut i = s.len().saturating_sub(n);
    while !s.is_char_boundary(i) {
        i += 1;
    }
    &s[i..]
}

pub fn sha256_hex(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

/// A JSON string (flags are ASCII: Python's json.dumps gives the same text).
pub fn py_str(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}

/// Python's repr of a float: 12.0, 0.25, 1e-05.
pub fn py_float(x: f64) -> String {
    if x.is_finite() && x.fract() == 0.0 && x.abs() < 1e16 {
        format!("{x:.1}")
    } else {
        format!("{x}")
    }
}

/// A status value as Python's f-string prints it (leaves.tsv).
pub fn py_val(v: &Value) -> String {
    match v {
        Value::Number(n) if n.is_f64() => py_float(n.as_f64().unwrap()),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// f over items on up to `jobs` threads; results in item order (ThreadPoolExecutor.map).
pub fn par_map<T: Sync, R: Send>(items: &[T], jobs: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let out: Vec<std::sync::Mutex<Option<R>>> =
        items.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..jobs.max(1).min(items.len()) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= items.len() {
                    break;
                }
                *out[i].lock().unwrap() = Some(f(&items[i]));
            });
        }
    });
    out.into_iter()
        .map(|m| m.into_inner().unwrap().unwrap())
        .collect()
}

/// A graph as Python's repr of a list of tuples: [(0, 1, 2), (0, 3, 4)].
pub fn repr(g: &[[usize; 3]]) -> String {
    let es: Vec<String> = g
        .iter()
        .map(|[a, b, c]| format!("({a}, {b}, {c})"))
        .collect();
    format!("[{}]", es.join(", "))
}

/// Parse an edge list line: Python repr "[(0, 1, 2), ...]" or JSON "[[0,1,2],...]".
pub fn parse_graph(line: &str) -> Vec<[usize; 3]> {
    let nums: Vec<usize> = line
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().unwrap())
        .collect();
    assert!(nums.len().is_multiple_of(3), "not an edge list: {line}");
    nums.chunks(3).map(|c| [c[0], c[1], c[2]]).collect()
}
