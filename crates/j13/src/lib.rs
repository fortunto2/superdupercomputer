//! j13nn: the J13 search kernel. Layers point inward: `domain` <- `search` <- adapters (`io`,
//! the `j13nn-cli` binary in `cli/`, and the PyO3 module in `py/` behind the `python` feature).
pub mod domain;
#[cfg(feature = "native")]
pub mod exact;
pub mod io;
#[cfg(feature = "python")]
mod py;
pub mod search;
pub use search::neural::{EqNet, PairNet};
