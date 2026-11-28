# Incremental Implementation Plan

This plan exposes the complete project trajectory while authorizing implementation one increment at a time. Every increment begins from reviewed `main`, updates `PROGRESS.md`, and stops at its completion gate.

## Stage 00: Commonware Feasibility Spike

Pin and verify Commonware before designing adapters.

Deliver:

- Pinned upstream repository and commit.
- `commonware-clearing` version and required Rust toolchain.
- Required feature flags and supported platforms.
- Official benchmark target and smallest safe fixture.
- Exact build and smoke commands with captured output.
- Recommendation: native Bajillion in the controlled harness, native replication only, or unresolved.

Gate: successful reduced official run, or complete reproducible blocker evidence.

## Stage 01: Workspace and Correctness Foundation

Create only the workspace components needed for deterministic correctness:

- Scenario schema.
- Compact payment trace and deterministic generator.
- Reference ledger.
- Ordered acceptance manifest with affected-account balances and checkpoint hashes.
- Unit and property tests at 100, 1,000, and 10,000 payments.

Gate: identical traces reproduce from the same seed and the reference ledger passes conservation, rejection, duplicate, and replay invariants.

## Stage 02: Three Required Strategies

Implement behind the approved lifecycle:

- Individual per-payment apply.
- Ordered batch apply.
- Plain net clearing.

Gate: all three independently reproduce the reference acceptance manifest and final-state checkpoints for required workloads.

## Stage 03: Finite-Trace Benchmark Harness

Add stage timing, process-tree RSS sampling, raw JSON/CSV records, randomized strategy order, repeated runs, and safety stops.

Run finite traces at 10K and 100K payments first. Attempt 1M only after safe lower scales.

Gate: valid raw results and initial plots for uniform and repeated-pair workloads without calling completion throughput sustainable TPS.

## Stage 04: Native Commonware Evidence

Run the pinned Commonware benchmark with safe reduced fixtures. Integrate production Bajillion into the normalized ranking only if a supported API can disable strategy-specific accountability work without semantic distortion. Otherwise keep it in the native-guarantee track.

Gate: reproducible native results or documented blocker, plus an explicit comparison-layer decision.

## Stage 05: Saturation and Analysis

Add the deterministic non-repeating stream, open-loop scheduler, queue measurements, p99 limits, and queue-slope criterion.

Gate: confirmed sustainable-throughput points for the three required strategies with paired evidence and no correctness failures.

## Stage 06: Report-Ready Evidence

Generate final tables and figures for throughput, p99, CPU, peak RSS, encoded bytes, entry compression, and byte compression. Add the Circle architecture/evidence table and limitations.

Gate: every headline claim maps to a checked-in scenario and raw-result record.

## Stage 07: Optional Optimization

Proceed only if the report is already viable. Select one bottleneck from profile evidence, state the hypothesis before editing, implement one bounded change, and run identical paired before/after scenarios.

Gate: accept only when correctness is unchanged and the paired interval excludes zero improvement without a material regression. A rejected or neutral result is valid.

## Assignment Template

> Read the complete design and implementation plan for context. Implement only **Stage NN**. Do not begin later stages. First inspect the repository and propose the smallest compatible change. Preserve machine-safety limits, run the stage verification commands, update `PROGRESS.md` with evidence, and stop at the completion gate. If Commonware's real API conflicts with the design, report the exact conflict rather than inventing an abstraction.

