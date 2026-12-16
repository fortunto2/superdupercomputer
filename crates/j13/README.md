# J13 hypergraph search (5b)

`j13nn-cli` searches linear F7-free 3-graphs of maximum degree ≤ 4. It accepts
a connected graph spanning all n vertices when 13τ > 3(n + m), where m is the
edge count and τ is the minimum cover size. The research target is equality
at 13τ = 3(n + m) + 1. The separate census module backs the [Class C census through 13
vertices](https://doi.org/10.5281/zenodo.25184124). The search also explores
larger graphs. A search timeout gives no completeness guarantee.

The Rust library and Python module retain the name `j13nn`. Run these commands
from this directory. The first test recovers a tight graph after removing
each vertex star from each of ten known 17-vertex examples. The full suite
also checks neural scores and swaps against saved reference outputs.

```sh
cargo build --release --bin j13nn-cli
cargo test --test star k17_every_vertex_star_refound
cargo test
# Optional Python 3.10+ extension in an active virtual environment
maturin develop --release -F python
# Optional exact solver and pool client on Linux or macOS
sh native/fetch.sh
cargo build --release -F native --bin j13
cargo run --release -F native --bin j13 -- bench
```

The exact solver needs a C/C++ toolchain and static Boost.Program_options.
[Build and checkpoint details](J13.md) include the worker check.
[Search design](DESIGN.md) describes the algorithms and timings.

## Licence and inputs

The original code uses the [MIT licence](LICENSE). The fetch script downloads SMS at 0f53aae and
its CaDiCaL submodule (both MIT), applies our propagator patch and verifies
the nauty 2.8.8 archive (Apache-2.0) by SHA-256. Boost uses BSL-1.0.
These dependencies retain their own terms. When distributing a linked binary,
include their licences and copyright notices, preserve applicable Apache notices
and identify the SMS modifications. No upstream source tree is bundled.
