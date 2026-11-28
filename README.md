# Micropayment Settlement Benchmark

This performance-engineering project compares three required ways to process high-volume micropayments, with a fourth gated on feasibility:

1. Individual per-payment apply.
2. Ordered transaction batching.
3. Plain net clearing.
4. Commonware Bajillion, where its supported interfaces permit a fair comparison.

The project studies a shared outcome with different guarantees: agents receive fast off-chain payment confirmation while a smaller artifact is settled on-chain later. Commonware Bajillion is the primary protocol; Circle Gateway Nanopayments is a hosted TEE-based reference, and TigerBeetle is the classic modern batching reference. Neither Circle nor TigerBeetle is added to the controlled one-week benchmark.

## Status

Design approved and implementation not started. The next increment is a bounded feasibility spike covering the current Commonware crate, its legacy unpublished benchmark harness, and a source-backed Commonware/Circle/TigerBeetle comparison.

Read these files in order:

1. [`docs/designs/bajillion-benchmark-study.md`](docs/designs/bajillion-benchmark-study.md) for the full research design.
2. [`docs/implementation-plan.md`](docs/implementation-plan.md) for staged implementation packets.
3. [`PROGRESS.md`](PROGRESS.md) for the current authorized increment and evidence.
4. [`AGENTS.md`](AGENTS.md) for repository-wide agent instructions.

## Ground Rules

- The Apple M4 with 24 GB RAM is the authoritative benchmark machine.
- Cloud-agent and CI results are correctness and portability evidence, not headline performance results.
- No paid cloud service, public-service stress test, mainnet funds, or real credentials are required.
- Every increment stops at its completion gate and is reviewed before the next begins.

## Planned Workspace

The Rust workspace starts empty. Crates are added only after the Commonware feasibility spike identifies the compatible toolchain and integration boundary.

