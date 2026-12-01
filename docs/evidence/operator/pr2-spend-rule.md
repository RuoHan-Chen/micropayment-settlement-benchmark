# Operator Phase 1, PR 2: deterministic spend rule

Machine: shared Linux cloud VM, 8 logical CPUs (`nproc`), Intel Xeon.
Toolchain: `rustc 1.95.0 (59807616e 2026-04-14)`.

## Results

`SpendRule::Immediate` remains the default. Under
`DeferredTwoEpochs`, credits received in epoch `e` contribute to total
balances immediately and become spendable at the first operation in `e+2`.
Epoch is `position / epoch_length` for zero-based trace position; it is not
included in signed payment bytes. `epoch_length = 1000` in the three deferred
scenario copies is an inferred choice for this report, not an owner-approved
parameter.

Release smoke JSON was generated for all 11 original scenarios before the
behavior change in `/home/ubuntu/pr2-baseline/` and after the change in
`/home/ubuntu/pr2-current/`. The `diff -u` result was empty for all 11
original scenarios. Counts below are deterministic smoke counts, not timings.
All six scenarios report `conservation=true`,
`manifest_matches_replay=true`, and `replay_leaves_balances_unchanged=true`.

| Scenario | accepted | duplicate | invalid_signature | out_of_order | insufficient_funds | malformed | realized_rejection_rate | Invariants |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| `m0-uniform-10k` | 9908 | 31 | 0 | 31 | 30 | 0 | 0.0092 | all true |
| `m0-uniform-10k-deferred` | 9908 | 31 | 0 | 31 | 30 | 0 | 0.0092 | all true |
| `m0-repeated-pairs-10k` | 9898 | 34 | 0 | 34 | 34 | 0 | 0.0102 | all true |
| `m0-repeated-pairs-10k-deferred` | 9898 | 34 | 0 | 34 | 34 | 0 | 0.0102 | all true |
| `m2-hot-recipient-100k` | 99060 | 314 | 0 | 313 | 313 | 0 | 0.0094 | all true |
| `m2-hot-recipient-100k-deferred` | 99060 | 314 | 0 | 313 | 313 | 0 | 0.0094 | all true |

The required tight-balance generator/ledger test observes strictly more
insufficient-funds rejections under deferred spending than under Immediate.
The three report-scenario pairs produced identical counts under both rules.

## Commands and verification

```sh
rustc --version
nproc
# Captured before the behavior change:
for f in scenarios/*.toml; do cargo run -q --release -p payments-core --bin smoke -- "$f" > "/home/ubuntu/pr2-baseline/$(basename "$f" .toml).json"; done
# Regenerated after the behavior change:
for f in scenarios/*.toml; do cargo run -q --release -p payments-core --bin smoke -- "$f" > "/home/ubuntu/pr2-current/$(basename "$f" .toml).json"; done
for baseline in /home/ubuntu/pr2-baseline/*.json; do name=$(basename "$baseline"); diff -u "$baseline" "/home/ubuntu/pr2-current/$name" || exit; done
cargo test -p payments-core
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p payments-bench saturation::tests::a_light_load_is_sustainable_and_an_overload_is_not -- --nocapture
cargo run --release -p payments-core --bin smoke -- scenarios/smoke.toml
cargo run --release -p payments-core --bin smoke -- scenarios/m0-uniform-10k.toml
cargo run --release -p payments-core --bin replay -- scenarios/m0-uniform-10k.toml --batch-size 100
cargo run --release -p payments-core --bin replay -- scenarios/m0-repeated-pairs-10k.toml --batch-size 100
cargo run --release -p payments-bench --bin finite -- bench/smoke.toml /tmp/payments-smoke
cargo run --release -p payments-core --bin replay -- scenarios/m0-uniform-10k-deferred.toml --batch-size 100
git diff --check
```

`cargo test -p payments-core`: 34 passed. Formatting and workspace clippy
passed. `cargo test --workspace` had one timing-sensitive failure in
`saturation::tests::a_light_load_is_sustainable_and_an_overload_is_not`
(queue-slope condition); the focused rerun passed (1 passed). Both Immediate
smoke commands passed with all invariants true; both Immediate replay commands
matched the reference for every strategy. The bounded finite smoke run wrote
three records. Deferred replay failed as intended with:

```text
spend_rule deferred_two_epochs is supported only by the reference ledger and generator until the operator engine
```

The original-scenario release smoke comparison was:

```text
release smoke JSON diff is empty for 11 original scenarios
```
