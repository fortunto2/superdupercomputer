//! Feature `native` (the `j13` binary): compiles SMS 0f53aae + smspatch with upstream CaDiCaL, nauty
//! 2.8.8 (library, geng, genbg) and native/dualgen.c into static archives linked into `j13`.
//! Sources come from `native/fetch.sh` (J13_SMS_SRC, J13_NAUTY_SRC override J13_SRC, default ~/.cache/j13-src/...).
//! Without the feature nothing is compiled, so `cargo test` and the Python wheel need no C toolchain.
use std::{
    env,
    path::{Path, PathBuf},
};

fn src_dir(var: &str, default: &str) -> PathBuf {
    println!("cargo:rerun-if-env-changed={var}");
    let configured = |key: &str| {
        env::var_os(key)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    configured(var).unwrap_or_else(|| {
        configured("J13_SRC")
            .unwrap_or_else(|| {
                PathBuf::from(env::var_os("HOME").expect("HOME")).join(".cache/j13-src")
            })
            .join(default)
    })
}

fn files(dir: &Path, ext: &str, skip: &[&str]) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e} (run native/fetch.sh)", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == ext))
        // macOS AppleDouble files (._x.cpp) ride along in tar copies made on a Mac
        .filter(|p| !p.file_name().unwrap().to_string_lossy().starts_with('.'))
        .filter(|p| !skip.iter().any(|s| p.file_name().unwrap() == *s))
        .collect();
    v.sort();
    v
}

/// Globals that geng.c and genbg.c both define (functions with different signatures and option flags):
/// each program gets its own prefixed copy (lld refuses the duplicates; ld64 merged them silently).
const GEN_CLASH: [&str; 9] = [
    "writeg6x",
    "writes6x",
    "writenauty",
    "canonise",
    "graph6",
    "nautyformat",
    "nooutput",
    "quiet",
    "sparse6",
];

fn base(cpp: bool) -> cc::Build {
    let mut b = cc::Build::new();
    b.cpp(cpp)
        .opt_level(3)
        .define("NDEBUG", None)
        .warnings(false);
    if let Ok(flags) = env::var("J13_CFLAGS") {
        // e.g. -march=x86-64-v2 for the Linux release
        for f in flags.split_whitespace() {
            b.flag(f);
        }
    }
    b
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=native");
    if env::var_os("CARGO_FEATURE_NATIVE").is_none() {
        return;
    }
    let git = |dir: &Path, args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| "unknown".into())
    };
    println!("cargo:rerun-if-env-changed=J13_SRC");
    let sms = src_dir("J13_SMS_SRC", "sms");
    let nauty = src_dir("J13_NAUTY_SRC", "nauty2_8_8");
    let dualgen = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("native/dualgen.c");
    println!("cargo:rerun-if-changed={}", dualgen.display());
    println!("cargo:rerun-if-changed={}", sms.join("src").display());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let here = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let dirty = if git(&here, &["status", "--porcelain", "--", "."]).is_empty() {
        ""
    } else {
        "+dirty"
    };
    println!(
        "cargo:rustc-env=J13_INFO=j13 repo {}{dirty}; SMS {} + smspatch (sms tree: {}); nauty {}; target {}; J13_CFLAGS '{}'",
        git(&here, &["rev-parse", "--short", "HEAD"]),
        git(&sms, &["rev-parse", "--short", "HEAD"]),
        if git(&sms, &["status", "--porcelain", "--untracked-files=no"]).is_empty() { "clean" } else { "patched" },
        nauty.file_name().unwrap().to_string_lossy(),
        env::var("TARGET").unwrap(),
        env::var("J13_CFLAGS").unwrap_or_default()
    );

    // CaDiCaL: every source but the two applications; NBUILD = no configure-generated build.hpp
    let cad = sms.join("cadical/src");
    base(true)
        .std("c++17")
        .define("NBUILD", None)
        .files(files(&cad, "cpp", &["cadical.cpp", "mobical.cpp"]))
        .compile("j13cadical");
    base(false)
        .define("NBUILD", None)
        .files(files(&cad, "c", &[]))
        .compile("j13citten");

    // SMS (src/CMakeLists.txt with SMS_CADICAL=upstream); main.cpp's main renamed sms_main
    std::fs::write(
        out.join("sms_cadical_config.hpp"),
        "#pragma once\n#define SMS_CADICAL_EXTENSIONS 0\n",
    )
    .unwrap();
    let s = sms.join("src");
    let mut b = base(true);
    b.std("c++20").include(&out).include(&cad).include(&s);
    match env::var("J13_BOOST_INCLUDE") {
        Ok(inc) => {
            b.include(inc);
        }
        Err(_) if cfg!(target_os = "macos") => {
            b.include("/opt/homebrew/opt/boost/include");
        }
        Err(_) => {}
    }
    for f in [
        "minimalityCheckCommon.cpp",
        "sms.cpp",
        "graph.cpp",
        "useful.cpp",
        "options.cpp",
        "minimalityCheck.cpp",
        "minimalityCheckColex.cpp",
        "minimalityCheck_dir.cpp",
        "cubing.cpp",
        "qbf/universal.cpp",
        "qbf/universal2.cpp",
        "qbf/qcirParser.cpp",
        "subgraph_isomorphism_cpp/input.cc",
        "subgraph_isomorphism_cpp/preprocess.cc",
        "subgraph_isomorphism_cpp/small_subgraph_solver.cc",
        "subgraph_isomorphism_cpp/solver.cc",
        "subgraph_isomorphism_cpp/subgraph_iso_cpp.cpp",
        "cadical_extensions/unavailable.cpp",
    ] {
        b.file(s.join(f));
    }
    b.files(files(&s.join("graphPropagators"), "cpp", &[]));
    b.file("native/sms_main.cpp");
    b.compile("j13sms");

    // nauty: library at MAXN = WORDSIZE = 64 (canon of incidence graphs up to 64 nodes), geng, genbg,
    // each program's main renamed; plus dualgen and the canon shim
    let nb = |b: &mut cc::Build| {
        b.include(&nauty)
            .define("WORDSIZE", "64")
            .define("MAXN", "WORDSIZE");
    };
    let mut b = base(false);
    nb(&mut b);
    for f in [
        "nauty.c",
        "nautil.c",
        "naugraph.c",
        "schreier.c",
        "naurng.c",
        "gtools.c",
    ] {
        b.file(nauty.join(f));
    }
    b.file("native/canon.c").compile("j13nauty");
    let mut b = base(false);
    nb(&mut b);
    b.define("GENG_MAIN", "geng_main");
    for f in GEN_CLASH {
        b.define(f, Some(format!("geng_{f}").as_str()));
    }
    b.file(nauty.join("geng.c")).compile("j13geng");
    let mut b = base(false);
    nb(&mut b);
    b.define("main", "genbg_main");
    for f in GEN_CLASH {
        b.define(f, Some(format!("genbg_{f}").as_str()));
    }
    b.file(nauty.join("genbg.c")).compile("j13genbg");
    base(false)
        .define("main", "dualgen_main")
        .file(&dualgen)
        .compile("j13dualgen");

    // boost::program_options, static (Homebrew on macOS, libboost-program-options-dev on Linux)
    let boost_lib = env::var("J13_BOOST_LIB").unwrap_or_else(|_| {
        if cfg!(target_os = "macos") {
            "/opt/homebrew/opt/boost/lib".into()
        } else {
            "/usr/lib/x86_64-linux-gnu".into()
        }
    });
    println!("cargo:rerun-if-env-changed=J13_BOOST_LIB");
    println!("cargo:rerun-if-env-changed=J13_BOOST_INCLUDE");
    println!("cargo:rerun-if-env-changed=J13_CFLAGS");
    println!("cargo:rustc-link-search=native={boost_lib}");
    println!("cargo:rustc-link-lib=static=boost_program_options");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "macos" {
        println!("cargo:rustc-link-lib=c++");
    } else {
        // libstdc++.a lives in gcc's own directory, not in the default library path
        if let Ok(o) = std::process::Command::new("c++")
            .arg("-print-file-name=libstdc++.a")
            .output()
        {
            let p = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
            if let Some(dir) = p.parent().filter(|d| d.is_absolute()) {
                println!("cargo:rustc-link-search=native={}", dir.display());
            }
        }
        println!("cargo:rustc-link-lib=static=stdc++");
    }
}
