# Project Progress

## Current State

- Design: approved, reviewed through three adversarial rounds, final review score 9/10.
- Repository setup: complete locally.
- Implementation: Stage 00 and Stage 01 complete; Stage 02 not started.
- Authoritative benchmark machine: Apple M4, 24 GB RAM, macOS.

## Active Increment

**Stage 01: workspace and correctness foundation**

Status: Complete, pending PR review.

### Objective

Create the workspace components needed for deterministic correctness: scenario schema, compact signed payment trace and seeded generator, reference ledger, ordered acceptance manifest with checkpoint hashes, tests, and a local verification gate.

### Reference-ledger rules

- Checks run in this order: duplicate payment ID, account range, Ed25519 signature, malformed (self-payment or zero amount), per-payer sequence, funds.
- A rejected payment changes no balance and does not advance the payer's sequence, but its ID is recorded as seen.
- Accepted credits are spendable immediately by later payments in trace order.
- The 1 through 100 amount range applies to valid generated payments; injected insufficient-funds records exceed it by design.

### Completion gate

Identical traces reproduce from the same seed and the reference ledger passes conservation, rejection, duplicate, and replay invariants. Met; see results below.

### Verification (Linux cloud agent, rustc 1.95.0; correctness evidence only)

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --release -p payments-core --bin smoke -- scenarios/smoke.toml
cargo run --release -p payments-core --bin smoke -- scenarios/m0-uniform-10k.toml
git diff --check
```

- Format, clippy and `git diff --check`: clean.
- `cargo test --workspace`: 11 passed, 0 failed. Covers each rejection reason, check ordering, 100/1,000/10,000-payment traces on uniform and repeated-pair workloads, and a 64-case property test.
- `smoke.toml` (seed 7, 100 accounts, 100 payments, 5% injection): 96 accepted, 2 duplicate, 1 out-of-order, 1 insufficient-funds; all three invariants true; trace checksum `2aaf4895...`, final hash `44f4b421...`.
- `m0-uniform-10k.toml` (seed 1, 10,000 accounts, 10,000 payments): 9,908 accepted, 31 duplicate, 31 out-of-order, 30 insufficient-funds; realized rejection rate 0.92%; all three invariants true; trace checksum `53753449...`, final hash `ada9bc1d...`.

### Non-goals

- No settlement strategies, timing, benchmark harness, watchdog, Commonware dependency, durable storage, saturation tests or CI.

## Completed Increments

- Repository design and agent execution contract.
- Stage 00 (Linux cloud agent; smoke and feasibility evidence only):
  - `cargo test -p commonware-clearing --locked -j 4` at Commonware `40723078` with rustc 1.99.1: exit 0; 56 unit, 61 end-to-end and 1 doc-test passed; wall time 3:18; peak RSS 0.91 GiB.
  - Legacy PR #4664 at `dd6d60c`: `publication.py plan --workers 4 ...` exited 0. No execution mode is safe, because every one reaches `fixtures.rs:36` `WORKERS = 16`.
  - Three-system evidence table and architecture primer written.
  - Adapter decision: GO for a partial adapter covering `Request::verify`, `Verified::admit`, `Receipt::issue`, `Close::assemble` and `Close::check`. `Checked::settle` and `Checked::apply` use QMDB and stay in the native track.

## Deviations

- Stage 00 ran on a Linux cloud agent, not the M4. No headline numbers were produced.
- The current-crate tests need a full (non-sparse) workspace checkout; the first sparse attempt failed with a missing `actor/Cargo.toml`.
- The legacy harness was not executed. Its 16-worker requirement is recorded as an unexecuted safety deviation.
- The preliminary finding that validator settle is store-free was wrong. `Checked::settle` stages QMDB batches.
- Stage 01 ran on a Linux cloud agent, not the M4. Its results are correctness evidence only.
- Stage 01 covers the scenario schema and trace format from the design's Day 1 list. The result schema and safety watchdog are left to Stage 03, where the implementation plan places measurement.
- Dependencies are built at `opt-level = 3` in the dev profile so signature-heavy tests stay fast.

- The merged current Commonware crate has no official clearing benchmark target. Stage 00 now uses current end-to-end tests for smoke evidence and the unmerged PR #4664 harness only for labeled historical replication.

## Risks

- `commonware-clearing` is ALPHA; pin commit `40723078` and expect API breaks on upgrade.
- No published operator acknowledgement-throughput number exists, so the external comparison relies on settlement-stage timings only.
- The partial adapter excludes QMDB, so its results must be labeled normalized-mechanism rather than native-guarantee.
- The reference ledger records an ID as seen before checking the signature, so a forged record can block a later valid record with the same ID. The generator never emits this case; strategies must copy the rule to match the manifest.
- The manifest holds one entry per payment in memory (about 40 bytes each), which is fine up to the 10M-payment scenario cap.

## Recommended Next Increment

Stage 02: three required strategies (individual apply, ordered batch apply, plain net clearing) behind the shared lifecycle, each reproducing the reference acceptance manifest and checkpoints.
