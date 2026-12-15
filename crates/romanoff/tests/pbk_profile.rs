use std::{fs, path::PathBuf, process::Command};

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("pbk-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn requires_explicit_directories() {
    for (args, missing) in [
        (&["solve", "3", "1", "8", "1"][..], "PBK_V1"),
        (&["controls"][..], "PBK_CACHE"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_pbk-profile"))
            .env("PBK_V1", ".")
            .env_remove(missing)
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(missing));
    }
}

#[test]
fn rejects_empty_input_directories() {
    let dir = TempDir::new("empty");
    for (args, path) in [
        (
            &["solve", "6", "1", "40", "14"][..],
            "PBK_V1/certs/pbk/upper/certs",
        ),
        (&["controls"][..], "PBK_CACHE/atoms-6.txt"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_pbk-profile"))
            .env("PBK_V1", &dir.0)
            .env("PBK_CACHE", &dir.0)
            .args(args)
            .output()
            .unwrap();
        let err = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(2), "{err}");
        assert!(err.contains(path), "{err}");
    }
}

#[test]
fn rejects_modified_certificate_before_parsing() {
    let dir = TempDir::new("bad-base");
    let cert = dir.0.join("certs/pbk/upper/certs/b6");
    fs::create_dir_all(&cert).unwrap();
    // v1.4.0 b6, with the hierarchy separator changed but all primes intact.
    let spec = "--base 6 --fuse 2 --sigma-limit 16000000 --hier 7 43 37 13 31 97 / 19 73 541 / 11 101 311 61 241 / 17 5953 | 29 197 421 / 53 313\n";
    let base = "7,43,37,13,31,97,19,73,541,11,101,311,61,241,17,5953,29,197,421,53,313\n";
    fs::write(cert.join("dp_args.txt"), spec.replacen('/', " ", 1)).unwrap();
    for (contents, file) in [("bad", "base.txt"), (base, "dp_args.txt")] {
        fs::write(cert.join("base.txt"), contents).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_pbk-profile"))
            .env("PBK_V1", &dir.0)
            .args(["solve", "6", "1", "40", "14"])
            .output()
            .unwrap();
        let err = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(2), "{err}");
        assert!(
            err.starts_with(&format!(
                "pbk-profile: PBK_V1/certs/pbk/upper/certs/b6/{file}: not the v1.4.0 file (sha256 "
            )),
            "{err}"
        );
    }
}

#[cfg(unix)]
#[test]
fn rejects_non_utf8_argument() {
    use std::os::unix::ffi::OsStrExt;
    let output = Command::new(env!("CARGO_BIN_EXE_pbk-profile"))
        .arg(std::ffi::OsStr::from_bytes(&[0xff]))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stderr, b"pbk-profile: argument is not valid UTF-8\n");
}

fn refused(args: &[&str], message: &str) {
    let output = Command::new(env!("CARGO_BIN_EXE_pbk-profile"))
        .env_remove("PBK_V1")
        .args(args)
        .output()
        .unwrap();
    let err = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(2), "{args:?}: {err}");
    assert!(
        err.starts_with(&format!("pbk-profile: {message}")),
        "{args:?}: {err}"
    );
}

#[test]
fn rejects_bad_parameters_before_loading_inputs() {
    for (b, limit, message) in [
        ("4", "1", "unsupported B 4"),
        ("x", "1", "invalid B"),
        ("6", "0", "LIMIT must be positive"),
        ("6", "-1", "invalid LIMIT"),
    ] {
        refused(&["base", b, limit], message);
        refused(&["solve", b, limit, "40,60", "14"], message);
    }
    refused(&["solve", "6", "1", "40,x", "14"], "invalid ORDERS");
    refused(&["solve", "6", "1", "40", "x"], "invalid K");
    for k in ["0", "18"] {
        refused(&["solve", "6", "1", "40", k], "K must be between");
    }
    refused(&["solve", "6", "1", "40", "14", "other"], "usage:");
}

#[test]
fn help_must_be_the_only_argument() {
    for flag in ["-h", "--help"] {
        refused(&[flag, "extra"], "usage:");
        assert!(replay(&[flag]).starts_with("usage:"));
    }
}

fn replay(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_pbk-profile"))
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

// v1.5.0 certs/pbk-v2/rs/replay.sh. Set PBK_V1 to the v1.4.0 checkout
// and PBK_CACHE to the directory containing the five atoms-B.txt files.
// cargo test -j2 --release -p romanoff --test pbk_profile -- --ignored --test-threads=1
macro_rules! solve_case {
    ($name:ident, $upper:literal, $ceil:literal, $($arg:literal),+) => {
        #[test]
        #[ignore = "requires PBK_V1 and full histograms"]
        fn $name() {
            let row = replay(&["solve", $($arg),+]);
            assert!(row.contains(concat!(" upper=", $upper, " ceil=", $ceil, " ")), "{row}");
        }
    };
}

solve_case!(
    unpaired_base_6,
    "0.262221820460",
    "0.26222183",
    "6",
    "2000000",
    "40,60",
    "14"
);
solve_case!(
    unpaired_base_3,
    "0.333188025234",
    "0.33318803",
    "3",
    "3000000",
    "8,42",
    "14"
);
solve_case!(
    unpaired_base_5,
    "0.372491518060",
    "0.37249152",
    "5",
    "3000000",
    "8,42",
    "14"
);
solve_case!(
    unpaired_base_7,
    "0.284607459669",
    "0.28460746",
    "7",
    "3000000",
    "24,40",
    "14"
);
solve_case!(
    unpaired_base_10,
    "0.256804533592",
    "0.25680454",
    "10",
    "3000000",
    "8,21",
    "14"
);
solve_case!(
    paired_base_3,
    "0.333187995270",
    "0.33318800",
    "3",
    "3000000",
    "8,42",
    "14",
    "paired"
);
solve_case!(
    paired_base_5,
    "0.372490695114",
    "0.37249070",
    "5",
    "3000000",
    "8,42",
    "14",
    "paired"
);
solve_case!(
    paired_base_7,
    "0.284607275796",
    "0.28460728",
    "7",
    "3000000",
    "24,40",
    "14",
    "paired"
);
solve_case!(
    paired_base_10,
    "0.256804392222",
    "0.25680440",
    "10",
    "3000000",
    "8,21",
    "14",
    "paired"
);

#[test]
#[ignore = "requires PBK_V1 and the full base-6 histogram"]
fn paired_base_six() {
    assert_eq!(replay(&["solve", "6", "2000000", "40,60", "14", "paired"]),
        "b=6 m=12 orders=[40, 60] paired=true limit=2000000 K=14 scalar_up=0.262252375906 upper=0.262220664927 ceil=0.26222067 pairs=49");
}

#[test]
#[ignore = "requires PBK_V1 and PBK_CACHE"]
fn controls() {
    let output = replay(&["controls"]);
    let mut lines = output.lines();
    assert_eq!(
        lines.next(),
        Some("b=2 m=4 C45 exact recombination 141020067608644857/2^58 ceil=0.48926165 PASS")
    );
    for (b, ceil) in [
        (6, 26225350),
        (3, 33321556),
        (5, 37274159),
        (7, 28465771),
        (10, 25691972),
    ] {
        let line = lines.next().unwrap();
        assert!(line.starts_with(&format!("b={b} m=1 upper=")), "{line}");
        assert!(line.ends_with(&format!(" ceil=0.{ceil} PASS")), "{line}");
    }
    assert_eq!(lines.next(), None);
}
