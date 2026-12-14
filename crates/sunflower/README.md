# sunflower

Exact checker for the 26-point block of [FultzC492026] on Tao's
[optimization constants page 49a](https://teorth.github.io/optimizationproblems/constants/49a.html)
(capacity of 3-sunflower-free families). A Rust port of Fultz's verifier: it checks that the block is strongly
3-sunflower-free, counts its port classes, checks the two-block join, and bounds the chain growth rate exactly.

```bash
cargo test -p sunflower --release                                   # known answers, negative controls, CLI exit codes
cargo run -p sunflower --release -- check --q 1.570435863839853     # prints `verdict PASS`, exits 0
```

Known answer: 105,486 sets; ports N00 N01 N10 N11 = 16010 26421 26421 36634; 0 nonconstant equal-intersection
triples in the block and in the 5,350,973,410 glued two-block pairs; rate floor 1.570435863839853484823470704518.
Exit codes: 0 PASS, 1 FAIL, 2 bad options or input.

The [showcase entry](https://github.com/fortunto2/discovery-lab-results/tree/main/results/49a-verify-fultz)
lists the inputs and limits of the check. Compared with showcase commit `55fd503`,
this port changes the formatting and makes the trie cursor fields public.

This port of Fultz's verifier is licensed under [CC BY-NC-SA 4.0](LICENSE).
The MIT license covers the scheduler.
