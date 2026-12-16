# j13nn design

One crate, layers pointing inward: `domain` <- `search` <- adapters (`cli`, `py`, `io`). The heuristic search and the
Python bindings share the domain kernel (covers, tau, swap scores); Python calls it through `py` (PyO3), never a
second copy. The exact enumerator verifies tau with its own hitting-set solver (`exact::verify::tau`).

## Ubiquitous language (one name per thing; a new name for an old thing is a bug)

| term | meaning | type |
|---|---|---|
| Vertex | 0..n-1 | `Vertex` (alias for `usize`) |
| Triple | a 3-set of vertices, a candidate edge | `Triple` |
| Hypergraph | linear 3-graph: every two edges share <= 1 vertex | `Hypergraph` (invariant checked on construction) |
| Cell | (n, m) target size | `Cell { n, m }` |
| Cover | a vertex set meeting every edge; tau = minimum size | `u32` vertex bitmask, `Covers::tau()` |
| CoverStats | per-vertex / per-pair counts and triple gains over the enumerated minimum covers, subject to the enumeration cap | `CoverStats` |
| Score | higher values are closer to tight | `Score` |
| Tight | connected, spanning, 13τ > 3(n + m) | `Score::tight` |
| Swap | remove one edge, add one legal triple | `Swap { out, inn }` |
| Proposal | logits over legal triples for a state (swaps are sampled separately from `SwapTable`) | `trait Proposal` |
| Chain / Restart | a sequence of annealing runs on one RNG stream / one run's result (its best graph, or its first tight one) | `Chain`, `Restart` |
| Event | JSONL line: restart done, new best, tight hit | `serde_json::Value` |
| Star | v's d edges {v,a,b} re-chosen on disjoint pairs; survivors = minimum covers of G - v meeting every pair | `StarMove` |
| Deficiency D | fewest survivors of a best star over v with tau(G - v) = target - 1; 0 = a tightness candidate one star away (exact only when the cover enumeration was complete and the search stayed within its node budget, `exact == true`; confirm with `Score::tight`) | `Polish::deficiency` |
| Double star | v's and w's edges re-chosen at once (degrees and the shared edge {v,w,x'} kept), H = G - v - w; survivors = covers of G' of size goal - 1 | `DoubleStar` |
| Item | one vertex set the double star must kill: a k-set of V(H) covering H, or a (k-1)-set covering H plus v or w | `star2::bb::Items` |
| D2 | fewest survivors of a best double star over pairs (v, w) with tau(G - v - w) >= goal - 2; 0 = a tightness candidate one double star away (exact only when the item enumeration was complete and the search stayed within its node budget, `exact == true`; confirm with `Score::tight`) | `examples/dstar.rs` |
| Class key | isomorphism-class key without nauty (WL + depth-1 individualisation) | `ClassKey` |
| Nest / Rollout | NRPA: one nested search from a fixed start graph / one sequence of `length` swaps drawn from the policy | `search::nrpa` |
| Policy | NRPA logit offsets: W per labelled triple (fresh per nest) + F per invariant feature code phi (kept across nests) | `Policy` |
| Band | scores >= tight tau - 1.2157 (8.7843 at (24,19)); default, configurable with `--band`; new classes there are reported, and star-polished only with `--star` | `NrpaConfig::band` |

## Modules

- `domain/`: `hypergraph.rs` (linearity, legal triples, connectivity, F7 check), `cover.rs` (tau, minimum-cover
  enumeration, `CoverStats`), `score.rs` (score, tight), `star.rs` (star re-attachment, exact when the cover enumeration is complete and the node budget holds), `census.rs` (exhaustive census of class C), `star2/` (double star, exact when the item enumeration is complete and the node budget holds: `bb.rs` branch and
  bound, `join.rs` the tau(H) = goal - 2 case as a join of two single-kind lists). Pure, no IO, no threads; property tests here.
- `search/`: `proposal.rs` (trait + Uniform, Heat, Cram), `neural.rs` (EqNet, PairNet), `swap.rs` (exact swap heat bath), `anneal.rs`
  (lns), `ils.rs` (iterated search with class-key tabu, star polish), `nrpa.rs` (nested rollout policy adaptation over the swap bath), `policy.rs` (NRPA policy and adaptation), `canon.rs` (class key without nauty), `runner.rs` (rayon chains, async restarts, stop on tight).
- `io/`: weights / CRAM table loading, JSONL events (golden fixtures in `fixtures/`).
- `exact/` (bin `j13`, feature `native`): decomp and dual enumerators, SMS cube solving (`smsg.rs`, `cnf.rs`, `ffi.rs`),
  star attachment, pool adapter, `verify.rs` (brute-force F7 check and its own tau).
- `cli/` (bin `j13nn-cli`) runs the search. `py/` (feature `python`): PyO3 module `j13nn` exposing, among others,
  `cover_stats`, `swap_scores`, `score`, `tau`, `anneal_swap`, `star_move`, `double_star`, `class_key`, `ils`.

## Contracts

- The Rust tests compare against saved outputs from the original C and Python implementations.
- The search checks degree, linearity and F7 constraints as it builds candidates.
  Rust computes the minimum cover size and checks the score against the tight
  condition above. The event writer emits the hit directly without a second verifier.
- The decomp enumerator checks output classes in `src/exact/verify.rs` using
  a hitting-set search for τ and a brute-force F7 isomorphism check.
- The dual enumerator checks that `verify::tau` meets the target and uses its
  own `has_f7` to reject forbidden configurations.

## Swap heat bath

Removing one edge can lower τ by at most one. The search enumerates the
original minimum covers once per step. For each removed edge it first looks
for covers of size τ − 1 disjoint from that edge. If none exist, it combines
the original covers with size-τ covers disjoint from the removed edge.

Each vertex has a bit set of covers containing it. The union for the three
vertices of a replacement triple gives the covers it meets. Grouping swaps
by score lets the sampler compute one exponential per group, draw a group
by total weight and then draw a member uniformly. If enumeration reached
`--ecap` or the triple eliminates every minimum cover, the search recomputes
the score before acceptance.

For a single thread on macOS, the (17,13) cell with 40 steps and initial
temperature 0.02 ran at 601–610 restarts/s in Rust and 53/s in the earlier
Python implementation with a C sampler. About 73% of restarts reached a
tight graph in both runs. Shared machine load made timings approximate.
