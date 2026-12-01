# Micropayment Settlement Benchmark

This performance-engineering project compares three required ways to process high-volume micropayments, with a fourth gated on feasibility:

1. Individual per-payment apply.
2. Ordered transaction batching.
3. Plain net clearing.
4. Commonware Bajillion, where its supported interfaces permit a fair comparison.

The project studies a shared outcome with different guarantees: agents receive fast off-chain payment confirmation while a smaller artifact is settled on-chain later. Commonware Bajillion is the primary protocol; Circle Gateway Nanopayments is a hosted TEE-based reference, and TigerBeetle is the classic modern batching reference. Neither Circle nor TigerBeetle is added to the controlled one-week benchmark.

## Status

The benchmark study is implemented and its 12-PR core stack is merged to `main`.
The next authorized increment is the operator engine's Commonware API feasibility
probe (Phase 1, PR 1); no operator code is implemented yet.

Read these files in order:

1. [`docs/designs/bajillion-benchmark-study.md`](docs/designs/bajillion-benchmark-study.md) for the full research design.
2. [`docs/implementation-plan.md`](docs/implementation-plan.md) for staged implementation packets.
3. [`PROGRESS.md`](PROGRESS.md) for the current authorized increment and evidence.
4. [`AGENTS.md`](AGENTS.md) for repository-wide agent instructions.

For the operator extension, also read
[`docs/designs/bajillion-operator-engine.md`](docs/designs/bajillion-operator-engine.md)
and its living [`design decisions`](docs/designs/operator-decisions.md).

## Ground Rules

- The Linux cloud-agent VM is the benchmark machine (owner decision, 2026-11-29). An Apple M4 rerun is optional; if run, it stays capped at 4 workers.
- No paid cloud service, public-service stress test, mainnet funds, or real credentials are required.
- Every increment stops at its completion gate and is reviewed before the next begins.

## Workspace

The Rust workspace contains the core strategies, benchmark harness,
partial Commonware adapter, and local Gateway model. The planned client and
operator-engine crates are described in the operator design; they do not exist
yet.
