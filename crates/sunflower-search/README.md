# Sunflower search (49a)

`sfsearch` explores additions and replacements in strongly 3-sunflower-free
families and optimizes labelled profiles. `sfpool` distributes searches.
The reference construction is [Fultz’s 26-point block](https://github.com/fitchmultz/c49a-sunflower-capacity/tree/313ca1236facb932f250767ff0053792955f41f3).
Use the [exact checker](../sunflower/) to verify candidates.

```sh
cargo build --release --bin sfsearch
cargo build --release --features pool --bin sfpool
cargo test negative_controls_are_not_addable
```

The test rejects three invalid additions and accepts each of Fultz’s additions
to Du’s block. The search uses the checker’s adapted data and algorithms.
[CC BY-NC-SA 4.0](LICENSE) applies. See the [checker attribution](../sunflower/LICENSE).
