# Romanoff survey checks

Independent arithmetic checks for the [Romanoff survey](https://doi.org/10.5281/zenodo.25238236).
The command names match table rows. The [survey companion](https://github.com/fortunto2/discovery-lab-results/tree/45a-romanoff-survey-v1/results/45a-romanoff-survey)
documents the inputs and scope of the certificate replays.

```sh
cargo build --release -p romanoff-survey-checks
cargo run --release -p romanoff-survey-checks -- M16
```

M16 checks that 2 has order 24 modulo 241 and prints
`printed cap numerator 115706139 / 100000000`. U04, A02, A05, F14, H and L
run additional self-contained checks. For external certificates, pass a base
identifier and the directory containing `cert_b<identifier>.json`.
The Python arithmetic scripts use SymPy and mpmath. [MIT licence](LICENSE).
