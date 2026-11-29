# Project Progress

## Current State

- Design: approved, reviewed through three adversarial rounds, final review score 9/10.
- Repository setup: complete locally.
- Implementation: Stages 00 through 03 complete; Stage 04 not started.
- Authoritative benchmark machine: Apple M4, 24 GB RAM, macOS.

## Active Increment

**Stage 03: finite-trace benchmark harness**

Status: Complete, pending PR review.

### Objective

Time the three strategies on fixed traces, sample memory, stop on unsafe resource use, and write raw JSON/CSV records and initial plots. Completion throughput here is not sustainable ingress throughput.

### What was added

- `crates/payments-bench`: `finite` binary, bench configuration, environment capture, memory watchdog, JSONL/CSV output.
- One run: the trace and reference manifest are built before timing. The measured loop submits each payment, closes and applies whenever `batch_size` accepted payments are pending, then does one final close. Decisions and the final settled hash are compared with the reference after timing; a mismatch marks the record `correctness_failure` and stops the bench.
- Per record: commit, dirty flag, Rust version, OS, hardware, build profile, strategy, scenario, seed, configuration, repetition, order index, termination reason, total/submit/close/apply seconds, submit p50/p95/p99, completion and settlement throughput, CPU seconds, peak RSS, closes, settlement entries and bytes, entry and byte compression, signature verifications, trace checksum and final hash.
- Strategy order is reshuffled every repetition from `order_seed`. One warm-up round is discarded, then five measured repetitions.
- Safety stops: resident memory above `max_rss_gib` (capped at 12), more than 2 GiB of swap growth, or one strategy run longer than `max_run_seconds` (capped at 60). A stop writes the partial records and exits nonzero.
- `individual` settlement record: one 96-byte payment record per accepted payment, so its entry and byte compression are 1.0 by definition.
- `scripts/plot_finite.py` (needs matplotlib) writes `finite-overview.png` and `summary.csv`.
- Scenarios `m1-{uniform,repeated-pairs}-{10k,100k,1m}.toml`; benches `bench/smoke.toml`, `bench/m1-core.toml`, `bench/m1-1m.toml`.

### Completion gate

Valid raw results and initial plots for uniform and repeated-pair workloads. Met on the Linux cloud agent as smoke evidence; the M4 run is still required for headline numbers.

### Verification (Linux cloud agent, Intel Xeon, 8 logical CPUs, 31.3 GiB, rustc 1.95.0; smoke evidence only)

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --release -p payments-bench --bin finite -- bench/smoke.toml /tmp/payments-smoke
cargo run --release -p payments-bench --bin finite -- bench/m1-core.toml results/linux-smoke/m1-core
cargo run --release -p payments-bench --bin finite -- bench/m1-1m.toml results/linux-smoke/m1-1m
python3 scripts/plot_finite.py results/linux-smoke/plots results/linux-smoke/m1-core results/linux-smoke/m1-1m
git diff --check
```

- Format, clippy and `git diff --check`: clean. `cargo test --workspace`: 27 passed, 0 failed (5 new harness tests, including the time-limit, memory-limit and correctness-failure stops).
- `m1-core`: 60 records, all valid, clean worktree at `86ce4c3`. `m1-1m`: 30 records, all valid, 22:00 wall time, process peak RSS 0.22 GiB (budget 12 GiB).
- Medians over five repetitions, in-memory, 1 worker, batch 1,000. Linux smoke numbers, not headline results:

| Scenario | Strategy | Completion (accepted/s) | Submit p99 (us) | Bytes per accepted | Entry compression |
|---|---|---:|---:|---:|---:|
| uniform 1M | individual | 30,020 | 43.2 | 96.0 | 1.00 |
| uniform 1M | ordered-batch | 30,146 | 43.1 | 96.0 | 1.00 |
| uniform 1M | net-clearing | 29,865 | 44.8 | 36.2 | 0.55 |
| repeated pairs 1M | individual | 29,899 | 44.5 | 96.0 | 1.00 |
| repeated pairs 1M | ordered-batch | 29,914 | 44.9 | 96.0 | 1.00 |
| repeated pairs 1M | net-clearing | 29,986 | 44.4 | 4.0 | 5.03 |

The 10K and 100K rows are within 2% of these; see `results/linux-smoke/plots/summary.csv`.

- Finding: completion throughput is the same for all three strategies (about 30K accepted/s). Each payment costs about 33 us to submit, almost all of it the Ed25519 signature check, while close plus apply is under 0.1% of the run. In memory, the strategies differ only in settlement size.

### Non-goals

- No saturation or open-loop load, concurrency, durable storage, Commonware adapter, CPU profiles or CI.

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

- Stage 02 (Linux cloud agent; correctness evidence only):
  - `individual`, `ordered-batch` and `net-clearing` behind `payments_core::strategy::Strategy`, with shared admission and a `replay` checker.
  - All three match the reference decisions, checkpoints and final hash on the uniform and repeated-pair workloads at 100, 1,000 and 10,000 payments.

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
- Stage 03 ran on a Linux cloud agent. Its timings are smoke evidence only; rerun the same commands on the M4 for headline numbers.
- Stage 03 memory mode has no receipt construction or durable commit, so those FR5 stages are not recorded. Submit time covers signature check, admission checks and admission as one interval.
- The first `m1-repeated-pairs-100k` run rejected 80% of payments because the 100 payers drained their 10,000-unit balances. The repeated-pair M1 scenarios now start at 10,000,000 units; the bad results were discarded before commit.
- The swap-growth stop was added after the committed result runs. It does not touch the measured loop, and the records carry the commit they ran at (`86ce4c3` and its results-only successor).
- The watchdog does not watch disk, because the harness writes only its result files (under 1 MB).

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
- Peak RSS is sampled for the whole process, which also holds the shared trace and manifest, so it is the same for every strategy in a scenario and does not isolate strategy memory.
- Signature verification dominates the in-memory path, so strategy differences in completion time are within run-to-run noise. Stage 04 saturation points are likely to coincide for the same reason.
- Submit latency is service time per payment on a closed loop. It is not latency under load; Stage 04 measures that from scheduled send times.

## Recommended Next Increment

Stage 04: minimum saturation and analysis. Add the non-repeating stream, the open-loop scheduler, queue sampling, the p99 limit and the queue-slope criterion, and find confirmed sustainable-throughput points for the three strategies.
