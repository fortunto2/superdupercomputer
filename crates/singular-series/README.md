# Singular-series audit

`singular-series` computes inclusive integer endpoints for seven constants,
including the twin-prime, Landau–Ramanujan and Meissel–Mertens constants.
This is an audit tool for published values, with no separate record claim.
It uses the [Romanoff](../romanoff/) sieve.

```sh
cargo build --release
cargo test check_sieve_and_saved_endpoints
cargo run --release -- 120
cargo run --release -- 120 mod4
cargo run --release -- 120 mertens
```

Divide each endpoint by 10 to the requested power. The test checks the sieve
against trial division and reproduces six intervals of width 10⁻¹²⁰ from
`bounds120.txt` and `bounds-mod4.txt`. The full suite also checks Mertens’
constant and published decimal prefixes. [MIT licence](LICENSE).
