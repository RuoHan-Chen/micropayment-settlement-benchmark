# Project Progress

## Current State

- Design: approved, reviewed through three adversarial rounds, final review score 9/10.
- Repository setup: complete locally.
- Implementation: Stages 00 through 04 complete; Stage 05 not started.
- Authoritative benchmark machine: Apple M4, 24 GB RAM, macOS.

## Active Increment

**Stage 04: minimum saturation and analysis**

Status: Complete, pending PR review.

### Objective

Offer load on an open-loop schedule and find, for each strategy, the highest confirmed rate that meets the FR6 sustainability criteria.

### What was added

- `crates/payments-bench/src/saturation.rs` and the `saturation` binary.
- Stream: one deterministic non-repeating trace sized for the longest phase at the highest rate (capped at 10M payments). Every point uses a prefix of it, so all strategies and rates see the same payments. Reference decisions are computed once before timing.
- Scheduler: payment `i` is due at `i / rate` on a monotonic clock. One worker spins until the next payment is due, submits it, and closes and applies when `batch_size` accepted payments are pending. Latency is acknowledgement time minus scheduled time, so time spent queued counts.
- Unfinished payments count as slower than every finished one. If the p99 rank falls on an unfinished payment, p99 is recorded as empty and the point fails.
- Queue depth (arrived minus processed) is sampled every `queue_sample_interval_ms`. The final window is the last 25% of the measurement interval and must hold at least 20 samples; the slope is a least-squares fit with a one-sided 95% upper bound.
- Search: a short closed-loop calibration sets the rate ceiling (1.5 times the calibrated rate). Screening doubles the rate from ceiling/32 until a point fails, then bisects four times. Confirmed rates are 50%, 70%, 80% and 90% of each strategy's screening knee, merged when within 5%, and every strategy runs every confirmed rate five times in a fresh random order per repetition.
- Per point: all Stage 03 environment fields, offered/acknowledged/accepted counts, p50/p95/p99/max latency, final and maximum queue depth, slope and bound, each criterion as its own pass flag, CPU seconds and peak RSS. `queue.csv` holds every queue sample of the confirmed points.
- `scripts/analyze_saturation.py` writes `sustainable.csv` (per-strategy sustainable rate and the paired difference against `individual` with a 95% interval), `confirmed-points.csv` and `saturation-overview.png`.
- Configs: `bench/m1b-saturation.toml`, `bench/m1b-near-knee.toml`, `bench/m1b-smoke.toml`; scenario `scenarios/m1b-uniform-stream.toml`.

### Completion gate

Confirmed sustainable-throughput points for the three required strategies with paired evidence and no correctness failures. Met on the Linux cloud agent as smoke evidence; the M4 run is still required for headline numbers.

### Verification (Linux cloud agent, Intel Xeon, 8 logical CPUs, 31.3 GiB, rustc 1.95.0; smoke evidence only)

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --release -p payments-bench --bin saturation -- bench/m1b-smoke.toml /tmp/payments-sat-smoke
./target/release/saturation bench/m1b-near-knee.toml results/linux-smoke/m1b-near-knee
./target/release/saturation bench/m1b-saturation.toml results/linux-smoke/m1b-saturation
python3 scripts/analyze_saturation.py results/linux-smoke/m1b-saturation results/linux-smoke/m1b-saturation/analysis
git diff --check
```

- Format, clippy and `git diff --check`: clean. `cargo test --workspace`: 33 passed, 0 failed (6 new saturation tests).
- `m1b-saturation` at clean commit `7b2f60c`: 104 points (44 screening, 60 confirmed), all `completed`, zero correctness failures, peak RSS 0.18 GiB.
- Screening knees: individual 29,868/s, ordered-batch 29,868/s, net-clearing 28,602/s. Confirmed rates: 14,301, 20,021, 22,882 and 25,742 payments/s.
- Sustainable offered rate over five paired repetitions (uniform, in-memory, 1 worker, batch 1,000, p99 limit 10 ms). Linux smoke numbers, not headline results:

| Strategy | Median | Min | Max | Mean difference vs individual (95% interval) |
|---|---:|---:|---:|---:|
| individual | 25,742 | 22,882 | 25,742 | n/a |
| ordered-batch | 25,742 | 22,882 | 25,742 | +572 (plus or minus 1,588) |
| net-clearing | 25,742 | 20,021 | 25,742 | -572 (plus or minus 2,971) |

- Finding: the three strategies sustain the same rate. Both paired intervals include zero, and the median is the highest rate confirmed (90% of the knee), so the true limit lies between 25,742/s and the knee near 29,900/s. This matches Stage 03: the signature check sets the service time and the settlement strategy does not move it in memory.
- 46 of 60 confirmed points are sustainable. 10 fail only the p99 limit; the other 4 also fail the slope bound, and 2 of those the final-queue limit. The failures are scattered across rates (for example net-clearing passes 3 of 5 at 14,301/s and 4 of 5 at 22,882/s), which points to host stalls rather than load.
- `m1b-near-knee` (first run, 75 points, clean commit `b160108`): confirmed only at 90%, 95% and 100% of the knee. 11 of 45 points passed, with no monotonic relation to rate. Kept as evidence that p99 this close to capacity is governed by host jitter on this VM.

### Non-goals

- No concurrency above one worker, durable storage, Commonware adapter, CPU profiles, optimization or CI.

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

- Stage 03 (Linux cloud agent; smoke evidence only):
  - `finite` harness with watchdog, JSONL/CSV records and plots. `m1-core` 60 records and `m1-1m` 30 records, all valid, peak RSS 0.22 GiB.
  - All three strategies complete at about 30K accepted/s (uniform and repeated pairs, 1M payments). Net clearing settles 36 bytes per accepted payment on uniform and 4 on repeated pairs, against 96 for the other two. See `results/linux-smoke/plots/summary.csv`.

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
- Stage 04 ran on a Linux cloud agent. Its rates are smoke evidence only; rerun on the M4 for headline numbers.
- Queue-slope criterion: FR6 requires the 95% upper bound of the final-window slope to be at most zero. A queue that is flat at zero has a bound just above zero, so the strict test passed only 2 of 60 confirmed points. The harness passes a point when the bound is at most `queue_slope_tolerance` times the offered rate (0.1%, about 26 payments/s of growth at the top rate) and records the strict result as `pass_queue_slope_strict`. The design should adopt a tolerance or a different stationarity test.
- Screening retries a failing rate once and fails it only if both attempts fail. Without this, one host stall inside a 10-second window failed rates as low as 20% of capacity and put the knees at 5K to 24K/s. Both attempts are recorded.
- Confirmed rates are 50% to 90% of the knee rather than a bracket around it. Sustainable throughput is therefore resolved to the nearest confirmed rate below the knee, not to the knee.
- Saturation covers the uniform workload only. Stage 03 showed the repeated-pair service time is the same.
- The scheduler and the strategy share one thread, and the thread spins while idle, so CPU seconds equal wall time and are not a cost measure for saturation points.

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
- Saturation p99 on a shared VM is sensitive to host stalls: at 90% load a stall takes about nine times its length to drain. Expect cleaner results on the M4, and rerun a point before reading meaning into a single failure.
- Only the uniform arrival process is tested. Bursty arrivals would lower the sustainable rate for every strategy.

## Recommended Next Increment

Stage 05: native Commonware evidence. Integrate the partial Bajillion adapter over the store-free helpers if it fits without semantic distortion, keep QMDB application in the native-guarantee track, and record an explicit comparison-layer decision.
