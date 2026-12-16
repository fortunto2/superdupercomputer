//! The C/C++ engines linked into `j13` (build.rs): smsg, geng, genbg and dualgen as functions (the
//! binary runs them as `j13 <name> ARGS`, a multi-call binary), and nauty's canonical form.
use std::ffi::{c_char, c_int, CString};

extern "C" {
    fn sms_main(argc: c_int, argv: *const *const c_char) -> c_int;
    fn geng_main(argc: c_int, argv: *const *mut c_char) -> c_int;
    fn genbg_main(argc: c_int, argv: *const *mut c_char) -> c_int;
    fn dualgen_main(argc: c_int, argv: *const *mut c_char) -> c_int;
    fn j13_canon(n: c_int, m: c_int, edges: *const c_int, out: *mut u64) -> c_int;
}

/// The engines a `j13 <name> ARGS` call runs.
pub const ENGINES: [&str; 4] = ["smsg", "geng", "genbg", "dualgen"];

/// Run engine `name` with `args` (args[0] = the program name) in this process; returns its exit code.
pub fn run_engine(name: &str, args: &[String]) -> i32 {
    let owned: Vec<CString> = args
        .iter()
        .map(|a| CString::new(a.as_str()).unwrap())
        .collect();
    let mut argv: Vec<*mut c_char> = owned.iter().map(|a| a.as_ptr() as *mut c_char).collect();
    argv.push(std::ptr::null_mut());
    let argc = args.len() as c_int;
    // SAFETY: argv is a NULL-terminated array of NUL-terminated strings that outlive the call.
    let code = unsafe {
        match name {
            "smsg" => sms_main(argc, argv.as_ptr() as *const *const c_char),
            "geng" => geng_main(argc, argv.as_ptr()),
            "genbg" => genbg_main(argc, argv.as_ptr()),
            "dualgen" => dualgen_main(argc, argv.as_ptr()),
            _ => panic!("unknown engine {name}"),
        }
    };
    unsafe { libc::fflush(std::ptr::null_mut()) };
    code
}

/// Exact canonical form of a 3-graph on vertices 0..n: the canonically labelled incidence graph
/// (vertex nodes and edge nodes coloured apart), one row word per node. Equal keys = isomorphic.
pub fn canon(n: usize, edges: &[[usize; 3]]) -> Vec<u64> {
    let flat: Vec<c_int> = edges.iter().flatten().map(|&v| v as c_int).collect();
    let mut out = vec![0u64; n + edges.len()];
    // SAFETY: flat holds 3 * m ints, out holds n + m words, as j13_canon expects.
    let r = unsafe {
        j13_canon(
            n as c_int,
            edges.len() as c_int,
            flat.as_ptr(),
            out.as_mut_ptr(),
        )
    };
    assert_eq!(
        r,
        0,
        "canon: n + m = {} > 64 or a vertex outside 0..{n}",
        n + edges.len()
    );
    out
}
