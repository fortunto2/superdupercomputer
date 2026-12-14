# romanoff

This crate computes density bounds for integers of the form **p + bᵏ**, where p is
prime and k ≥ 0. Base 2 gives Romanoff’s constant C₄₅.

* `romlow` computes singular-series tails and exact residue-class sums for
  Tomar’s second-moment lower bound. For C₄₅, `l4s-run` combines groups of
  primes into cells and evaluates the lower bound with directed rounding.
  On the upper side, `upper-hist` counts how many residue classes admit each
  possible number of surviving exponents in a period.
* `rompool` distributes `romlow enum` over SuperDuperComputer workers.
  It splits the base orbits into ranges, records completed ranges in a ledger
  and merges their exact sums. Enable it with `--features pool`.

## Check the enumerator

From the workspace root, run the following commands with stable Rust and Cargo.

```sh
cargo run --release -j2 -p romanoff --bin romlow -- check
cargo run --release -j2 -p romanoff --features pool --bin rompool -- --help
```

`romlow check` compares the class sums with brute force on seven small moduli
covering bases 2, 3, 5, 6, 7 and 10. A mismatch gives a nonzero exit status.
Neither command needs a pool server.

## Reproduce the C₄₅ lower bound

The [v1.4.0 certificate](https://github.com/fortunto2/romanoff-c45/tree/v1.4.0/certs/c45-lower)
supplies the weights, tail bound and cell parameters in `run.json`. The commands
below verify the input hash and run the full computation locally. The final
JSON goes to standard output and progress goes to standard error.

```sh
curl -fsSLo run.json https://raw.githubusercontent.com/fortunto2/romanoff-c45/v1.4.0/certs/c45-lower/run.json
echo '3c59f97d31a2771a65dbe457c972dca8f3e2451fa0d0c3927f678e47ad7aa3a8  run.json' | shasum -a 256 -c -
cargo run --release -j2 -p romanoff --bin romlow -- l4s-run run.json
```

The published [`engine.json`](https://github.com/fortunto2/romanoff-c45/blob/v1.4.0/certs/c45-lower/engine.json)
reports `d = 0.11140885461778269`. Runs can differ in the last digits of `d`,
`e_a` and `e_q_pquad` because parallel summation can change the order of
additions. The products `p_lin` and `p_quad` use a fixed prime order.
Compare the integer counts exactly and ignore the elapsed time (`seconds`).

| Field | Published value | Absolute tolerance |
| --- | ---: | ---: |
| `base_cells` | 324042752 | exact |
| `cop_bins` | 128 | exact |
| `d` | 0.11140885461778269 | `1e-14` |
| `e_a` | 1.4426950408884816 | `1e-12` |
| `e_q_pquad` | 1.9369063778496605 | `1e-12` |
| `p_lin` | 4.228050688978451 | `1e-14` |
| `p_quad` | 27.005386141559132 | `1e-14` |

This replay takes the stored inputs as given. See the certificate for the
independent cell evaluator and the checks on the tail estimates.

## Sources and license

The lower bound uses Tomar’s per-class second moments
([Hexagon 2611.00472v2](https://hexagonmath.org/abs/2611.00472v2)) and
Eriksson’s 71-prime modulus `L_4S`
([AIRR ARR-2026-67SVA6J4588YQS5T](https://airr.science/papers/ARR-2026-67SVA6J4588YQS5T/)).

The crate consolidates code from [romanoff-c45 v1.4.0](https://github.com/fortunto2/romanoff-c45/tree/v1.4.0)
([DOI 10.5281/zenodo.24796676](https://doi.org/10.5281/zenodo.24796676)), including a Rust port
of the seed histogram in [dp_seed2.cpp](https://github.com/fortunto2/romanoff-c45/blob/v1.4.0/dp_seed2.cpp).
The results index documents the [C₄₅ upper bound](https://github.com/fortunto2/discovery-lab-results/tree/main/results/45a-romanoff-upper),
[lower-bound checks of Tomar and Giraudin](https://github.com/fortunto2/discovery-lab-results/tree/main/results/45a-lower-verify-tomar-giraudin)
and [bounds for five other bases](https://github.com/fortunto2/discovery-lab-results/tree/main/results/45a-pbk-bounds).

[MIT License](LICENSE) © 2026 Rustam Salavatov.
