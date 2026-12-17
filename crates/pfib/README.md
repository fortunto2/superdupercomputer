# pfib: Sums of primes and Fibonacci numbers

For A = {p + F_n : p prime, n >= 0}, pfib computes an exact upper bound for
the upper density of A. It averages conditional profiles over a squarefree
modulus using the Fibonacci (Pisano) periods of its prime factors. The bound
uses exact integer arithmetic. Two counting methods must agree in the
nine-prime tests: a sieve for each prime and a direct recurrence modulo
each composite factor.

## Replay

Start at the superdupercomputer workspace root.

```sh
cargo build --release -p pfib --features pool
cd target/release
./pfib check
```

| Command | Result |
| --- | --- |
| `./pfib check` | Prints `PASS` on success |
| `./pfib upper` (nine primes) | `upper<=0.986970270602` |
| `./pfib upper --primes 2,3,7,17,19,23,5,11,31,13,47` | `upper<=0.985582534672` (about 20 s on one core) |
| `./pfib count --x 1e9` | `total=872706986`, an empirical fraction of 0.872706986 |

The computation has replay code and has yet to appear in a refereed paper.

## Prior bounds

[Liu and Xue](https://doi.org/10.1142/S1793042121500640) (IJNT, 2021)
proved a lower density bound of 0.0254905. [Wang and Chen](https://doi.org/10.1142/S1793042123500446)
(IJNT, 2023) raised it to 0.143. [Chen and Li](https://tucydabc.github.io/files/FibConf21st.pdf) (slides, pp. 11-12, 23-26)
excluded the odd classes 208641 and 218331 modulo 312018, implying an
upper density of at most 1 - 2/312018. The upper-bound literature has not
been fully checked, and we make no priority claim.

## Counting

The comma-separated list specifies all prime factors of the modulus M.
The unit contains whichever of 5, 11, 31 are present. The remaining primes
form the base. For each side we count surviving indices by phase modulo
the gcd of the two periods. The dot product counts compatible pairs
exactly by the Chinese remainder theorem. The program always computes and prints
`coarse=`, a weaker or equal bound by Jensen’s inequality obtained by grouping unit
vectors by total before clipping. M times the full period T must fit in a `u64`.
Memory grows with the periods and number of distinct profiles.
Counts include zero as a shift and both endpoints of [1,X]. The CLI limits
X to 4294967295 to keep the two sieve bitsets within 1 GiB combined.

## Inputs

For each residue r, x_r counts indices in one period T with gcd(r − F_n, M) = 1.
The inequality evaluated is upper density(A) ≤ (1/M) sum_r min(1, M x_r / (phi(M) T ln phi)).
Here phi(M) is Euler’s totient and phi is the golden ratio. The two trusted
analytic inputs are the prime number theorem in arithmetic progressions for
fixed modulus M and #{n : F_n <= X} = ln X / ln phi + O(1).

The default primes are 2,3,7,17,19,23,5,11,31. The code checks primality
and uniqueness and computes each period by iterating until (0,1) returns.
It relies on the positive-term series for the natural log of the golden
ratio. It checks a rational underestimate of the ratio, rounds down through
16 terms and rounds both final ceilings up by exact integer division.

## Adapter

Put worker executables in DIST as `pfib-macos-aarch64`, `pfib-linux-x86_64`,
etc., including the adapter host's platform. Set `DUPER_TOKEN` for the server.

```sh
./pfibpool --local --bins DIST --state STATE --chunk 78005
./pfibpool --server URL --bins DIST --state OTHER_STATE --chunk 78005
```

Both modes accept the same `--primes` as `upper`. Local mode runs jobs directly.
Repeat the command to reuse `done.jsonl` or use fresh state for an independent
replay. Chunks cover half-open ranges of base residues. The merge checks
that ranges cover the base exactly once, checks counts and clipped sums
against each piece’s mass and first moment, and verifies total mass M and
first moment T ϕ(M). Beyond these checks, worker arithmetic is trusted.
Each worker checks the default answer before handling pieces.

License: MIT.
