//! Exact J13 window search (`j13` binary, feature `native`). See J13.md.
pub mod attach;
pub mod bench;
pub mod cnf;
pub mod decomp;
pub mod dual;
pub mod ffi;
pub mod pool;
pub mod smsg;
pub mod util;
pub mod verify;

/// A 3-graph as its edge list (vertices 0..n, each triple ascending).
pub type Graph = Vec<[usize; 3]>;
