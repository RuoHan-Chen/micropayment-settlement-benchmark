# Project Progress

## Current State

- Design: approved, reviewed through three adversarial rounds, final review score 9/10.
- Repository setup: complete locally.
- Implementation: Stages 00 through 02 complete; Stage 03 not started.
- Authoritative benchmark machine: Apple M4, 24 GB RAM, macOS.

## Active Increment

**Stage 02: three required strategies**

Status: Complete, pending PR review.

### Objective

Implement individual per-payment apply, ordered batch apply and plain net clearing behind one lifecycle, each reproducing the reference acceptance manifest and checkpoints.

### Lifecycle (`payments_core::strategy::Strategy`)

- `submit(payment) -> Decision`: verify the signature, run the duplicate, sequence and funds checks, and admit.
- `pending()`, `close() -> Option<Artifact>`: close everything admitted since the last close.
- `apply(artifact)`: settle the artifact, all or nothing.
- `admitted_balances()`, `settled_balances()`, `reset()`.

Strategy behavior:

- `individual`: one state; a payment is settled when `submit` accepts it, so nothing is ever pending.
- `ordered-batch`: keeps every accepted payment; the artifact is the ordered payment list, re-executed in order by `apply`.
- `net-clearing`: keeps one signed delta per touched account; the artifact is the nonzero deltas in account order, and `apply` checks that they sum to zero before writing.

All three share one admission component (same base checks, same order) and never call the reference ledger. Admitted credits are spendable before settlement, matching the reference rule.

`replay` resets a strategy, streams the trace, closes after every `batch_size` accepted payments plus one final partial close, and fails on the first divergence in payment ID, decision, payer/payee post-balance, checkpoint hash, settled-versus-admitted state after a close, final hash, counts, trace checksum or conservation.

### Completion gate

All three strategies independently reproduce the reference acceptance manifest and final-state checkpoints for the required workloads (uniform and repeated pairs). Met; see results below.

### Verification (Linux cloud agent, rustc 1.95.0; correctness evidence only)

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --release -p payments-core --bin smoke -- scenarios/smoke.toml
cargo run --release -p payments-core --bin smoke -- scenarios/m0-uniform-10k.toml
cargo run --release -p payments-core --bin replay -- scenarios/m0-uniform-10k.toml --batch-size 100
cargo run --release -p payments-core --bin replay -- scenarios/m0-repeated-pairs-10k.toml --batch-size 100
git diff --check
```

- Format, clippy and `git diff --check`: clean.
- `cargo test --workspace`: 22 passed, 0 failed (11 from Stage 01, 11 new). New tests replay every strategy at 100, 1,000 and 10,000 payments on both workloads with batch sizes 1, 7, 100 and 1,000, and cover exact close counts, apply atomicity on bad artifacts, replay of a settled trace, reset, divergence detection and a 48-case property test.
- Both smoke runs exit 0 with all invariants true.
- `replay` exits 0 on both 10K scenarios; every strategy matches all 10 checkpoints and the reference final hash. Artifact sizes are correctness-run byte counts, not performance results:

| Scenario | Strategy | Accepted | Closes | Artifact entries | Artifact bytes |
|---|---|---:|---:|---:|---:|
| uniform 10K | individual | 9,908 | 0 | 0 | 0 |
| uniform 10K | ordered-batch | 9,908 | 100 | 9,908 | 951,168 |
| uniform 10K | net-clearing | 9,908 | 100 | 19,611 | 392,220 |
| repeated pairs 10K | individual | 9,898 | 0 | 0 | 0 |
| repeated pairs 10K | ordered-batch | 9,898 | 99 | 9,898 | 950,208 |
| repeated pairs 10K | net-clearing | 9,898 | 99 | 12,593 | 251,860 |

### Non-goals

- No timing, benchmark harness, result schema, watchdog, concurrency, durable storage, Commonware adapter, saturation tests or CI.

## Completed Increments

- Repository design and agent execution contract.
- Stage 00 (Linux cloud agent; smoke and feasibility evidence only):
  - `cargo test -p commonware-clearing --locked -j 4` at Commonware `40723078` with rustc 1.99.1: exit 0; 56 unit, 61 end-to-end and 1 doc-test passed; wall time 3:18; peak RSS 0.91 GiB.
  - Legacy PR #4664 at `dd6d60c`: `publication.py plan --workers 4 ...` exited 0. No execution mode is safe, because every one reaches `fixtures.rs:36` `WORKERS = 16`.
  - Three-system evidence table and architecture primer written.
  - Adapter decision: GO for a partial adapter covering `Request::verify`, `Verified::admit`, `Receipt::issue`, `Close::assemble` and `Close::check`. `Checked::settle` and `Checked::apply` use QMDB and stay in the native track.

- Stage 01 (Linux cloud agent, rustc 1.95.0; correctness evidence only):
  - Workspace with `crates/payments-core`: scenario schema, signed payment trace, seeded generator, reference ledger, acceptance manifest with checkpoint hashes, and the `smoke` binary.
  - Reference rules: checks run in the order duplicate ID, account range, signature, malformed, sequence, funds. Rejections change no balance or sequence but record the ID. Credits are spendable immediately in trace order. The 1 through 100 amount range applies to valid payments only.
  - `m0-uniform-10k.toml`: 9,908 accepted, 31 duplicate, 31 out-of-order, 30 insufficient-funds; realized rejection rate 0.92%; trace checksum `53753449...`, final hash `ada9bc1d...`.

## Deviations

- Stage 00 ran on a Linux cloud agent, not the M4. No headline numbers were produced.
- The current-crate tests need a full (non-sparse) workspace checkout; the first sparse attempt failed with a missing `actor/Cargo.toml`.
- The legacy harness was not executed. Its 16-worker requirement is recorded as an unexecuted safety deviation.
- The preliminary finding that validator settle is store-free was wrong. `Checked::settle` stages QMDB batches.
- Stage 01 ran on a Linux cloud agent, not the M4. Its results are correctness evidence only.
- Stage 01 covers the scenario schema and trace format from the design's Day 1 list. The result schema and safety watchdog are left to Stage 03, where the implementation plan places measurement.
- Stage 02 ran on a Linux cloud agent. Its results are correctness evidence only.
- The Stage 02 lifecycle is synchronous and single-worker. The design's `scheduled_at`, admission handles, `await_ack` timestamps and `snapshot_metrics` are measurement concerns and are left to Stage 03.
- `individual` has no separate close step, so its artifact count and bytes are zero. Stage 03 must define its per-payment settlement record before comparing artifact bytes across strategies.
- Dependencies are built at `opt-level = 3` in the dev profile so signature-heavy tests stay fast.

- The merged current Commonware crate has no official clearing benchmark target. Stage 00 now uses current end-to-end tests for smoke evidence and the unmerged PR #4664 harness only for labeled historical replication.

## Risks

- `commonware-clearing` is ALPHA; pin commit `40723078` and expect API breaks on upgrade.
- No published operator acknowledgement-throughput number exists, so the external comparison relies on settlement-stage timings only.
- The partial adapter excludes QMDB, so its results must be labeled normalized-mechanism rather than native-guarantee.
- The reference ledger records an ID as seen before checking the signature, so a forged record can block a later valid record with the same ID. The generator never emits this case; strategies must copy the rule to match the manifest.
- The strategies share one admission component. A bug there would affect all three alike, so the reference ledger stays a separate implementation.
- With rejections present, close boundaries rarely fall on checkpoint positions. Batched strategies are then checked at checkpoints through admitted balances, and settled balances are checked against admitted balances after every close and against the final hash.
- Net clearing can carry more rows than payments on the uniform workload (two rows per payment when accounts rarely repeat). Netting only compresses when accounts repeat within a close.
- The manifest holds one entry per payment in memory (about 40 bytes each), which is fine up to the 10M-payment scenario cap.

## Recommended Next Increment

Stage 03: finite-trace benchmark harness. Add stage timing, the result schema, the resource watchdog and raw JSON/CSV output at 10K and 100K payments, then 1M if the safety budget allows.
