# Project Progress

## Current State

- Design: approved, reviewed through three adversarial rounds, final review score 9/10.
- Repository setup: complete locally.
- Implementation: Stages 00 through 06 complete; Stage 07 (optional) not started.
- Authoritative benchmark machine: Apple M4, 24 GB RAM, macOS.

## Active Increment

**Stage 06: report-ready evidence**

Status: Complete, pending PR review.

### Objective

Produce final tables and figures for throughput, p99, CPU, peak RSS, encoded bytes, entry compression and byte compression, plus the Commonware/Circle/TigerBeetle evidence table, with every reported number traceable to a scenario and raw record.

### What was added

- `scripts/build_report.py <results-root> <output-directory>`: reads the raw `records.csv` and `points.csv` files and writes `finite-summary.{csv,md}`, `saturation-summary.{csv,md}`, `claims.csv`, `figures/finite-metrics.png` and `figures/saturation-frontier.png`. It exits non-zero if a claim references a scenario, bench config or raw file that is not checked in.
- `report/linux-smoke/`: the generated output for the Linux smoke results. `claims.csv` holds 157 claims, each with metric, median, min, max, runs, measurement type, layer, scenario file, bench config, raw file, record filter, commit, hardware and OS.
- `docs/report.md`: method, result tables with claim ids, figures, findings, the published-evidence table (source, hardware, stage measured, guarantee envelope), limitations and the M4 commands.

### Completion gate

Every headline claim maps to a checked-in scenario and raw-result record. Met for the Linux smoke results: every row of the measured tables in `docs/report.md` carries a claim id present in `claims.csv`. No M4 headline claim exists yet.

### Verification (Linux cloud agent; smoke evidence only)

```sh
python3 scripts/build_report.py results/linux-smoke report/linux-smoke
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git diff --check
```

- `build_report.py`: exit 0, 157 claims, no missing files. All 17 claim ids used in `docs/report.md` exist in `claims.csv`.
- No Rust code changed. Format, clippy and `git diff --check` clean; `cargo test --workspace`: 38 passed, 0 failed.
- No new benchmark was run; the report uses `m1-1m` (commit `5b923fe`), `m3-bajillion` (`d3e55b3`) and `m1b-saturation` (`7b2f60c`).

### Non-goals

- No new measurements, no M4 results, no optimization, no CPU profiles.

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

- Stage 04 (Linux cloud agent, rustc 1.95.0; smoke evidence only):
  - Open-loop saturation harness (`crates/payments-bench/src/saturation.rs`, `saturation` binary), `scripts/analyze_saturation.py`, configs `bench/m1b-*.toml`.
  - `m1b-saturation` at `7b2f60c`: 104 points (44 screening, 60 confirmed), all completed, zero correctness failures, peak RSS 0.18 GiB.
  - Screening knees: individual 29,868/s, ordered-batch 29,868/s, net-clearing 28,602/s. Median sustainable rate 25,742 payments/s for all three (p99 limit 10 ms); paired differences against individual are +572 (plus or minus 1,588) and -572 (plus or minus 2,971), both including zero.
  - 46 of 60 confirmed points sustainable. `m1b-near-knee` (confirmed at 90-100% of the knee) passed 11 of 45 points at random and is kept as evidence.

- Stage 05 (Linux cloud agent, rustc 1.95.0; smoke evidence only):
  - `crates/payments-commonware`: `BajillionPartial` over `commonware-clearing` `=2026.11.0` (`Request::verify`, `Verified::admit`, `State::acknowledge`, `Close::assemble`, `Close::check`, `Flow::settle`). No QMDB, certificates, receipts or challenges.
  - Decision: `bajillion-partial` is a normalized-mechanism result only. No native-guarantee timing: `Checked::settle` and `Proposal::apply` need QMDB stores and the crate ships no benchmark; the legacy harness hard-codes 16 workers.
  - `m3-bajillion` at `d3e55b3`: 80 valid records, peak RSS 0.10 GiB. At 100K payments `bajillion-partial` completes at 12,658/s (uniform, 132.3 bytes per accepted) and 20,608/s (repeated pairs, 13.8 bytes per accepted); the other three complete at about 29,000/s.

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

- Stage 05:
  - Stage 00 named `Receipt::issue` as part of the adapter. The adapter uses `State::acknowledge` (the operator's countersignature) instead and issues no receipts, because receipts open matrix cells of an already posted close and belong to the challenge path.
  - The simulated senders are given the reference decisions and the batch size, so each request extends the payer's last acknowledged state and restarts after each close. A real sender learns this from the operator's acknowledgement. Requests are built before timing.
  - The payer's authorization is its Bajillion state signature under a Commonware ed25519 key derived from the account index. The trace's own payment signature is not checked by this adapter, so a trace with invalid trace signatures would not be rejected the same way; current scenarios contain none.
  - `Close::check` consumes the close and keeps the checked matrix private, so `apply` also calls `Close::matrix` to build the next checkpoint. The validator therefore builds the matrix twice per close, which a QMDB-backed validator would not.
  - The checkpoint's balances root is a zero placeholder and payouts stay at genesis: no QMDB database exists in this adapter. `Close::check` does not read either.
  - `signature_verifications` in the records counts admission calls, not the validator's row checks.

- Stage 06:
  - The report contains Linux smoke numbers only, so it has no headline claims yet. The gate is met for the claims it does make.
  - The report's finite tables use the 10K and 100K rows from `m3-bajillion` (which reran the three baseline strategies beside the adapter) and not from `m1-core`; the two agree within noise.
  - The design's M2 items (hot-recipient workload, 4 workers) and M3 batch-size sweep were not run and are absent from the report.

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
- `bajillion-partial` omits the QMDB settle and apply steps and certificates, so its numbers understate a full validator and must not be read as Bajillion's performance.
- `commonware-clearing` is ALPHA; the adapter is pinned to `=2026.11.0` and may not compile against later releases.

## Recommended Next Increment

Rerun the report inputs on the Apple M4 (commands in `docs/report.md`) and regenerate `report/m4`. Stage 07 (one profile-guided optimization) is optional and should start only once the M4 report is viable.
