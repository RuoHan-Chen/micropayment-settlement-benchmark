# Agent Instructions

## Start Here

Read, in order:

1. `docs/designs/bajillion-benchmark-study.md`
2. `docs/implementation-plan.md`
3. `PROGRESS.md`
4. For the operator work: `docs/designs/bajillion-operator-engine.md`
5. For current operator decisions and rationale: `docs/designs/operator-decisions.md`

Background: the Bajillion paper that inspired the study (arXiv 2611.21883) is summarized, with a local PDF, in `docs/research/bajillion-paper.md`.

The benchmark design remains the source of truth for existing results. The
operator design specifies amendments for new operator experiments only.
`PROGRESS.md` identifies the only increment currently authorized for implementation.

## Execution Contract

- Read the full design for context, but implement only the active increment.
- Before editing, restate the active increment, affected files, assumptions, verification commands, and explicit non-goals.
- Do not start future increments early.
- Stop at the active increment's completion gate.
- Update `PROGRESS.md` with exact commands, results, deviations, risks, and the recommended next increment.
- For operator PRs, update `docs/designs/operator-decisions.md` when a current
  design choice changes; label consequential decisions inferred without owner
  approval, and remove superseded choices from that living document. Keep
  historical rationale in the PR and `PROGRESS.md`.
- If the design conflicts with Commonware's actual API, stop and report the exact conflict. Do not invent an abstraction and label it Bajillion.

## Safety and Scope

- Required work must run locally without paid cloud resources.
- Never load-test Circle Gateway or another public service.
- Never use mainnet funds, commit secrets, or add credentials to source files.
- Keep benchmark process-tree RSS below 12 GiB and benchmark temporary data below 20 GiB.
- Stop on more than 2 GiB of swap growth, unsafe disk pressure, loss of responsiveness, correctness divergence, or an unbounded workload.
- Worker cap: at most 4 workers on the Apple M4. Commonware's legacy benchmark (PR #4664) hard-codes 16 workers and may run only on the Linux cloud-agent VM, through `scripts/run_commonware_legacy.sh`, labeled as Linux evidence.
- Do not disable macOS thermal or power-management protections.
- Cleanup commands may target only explicit paths created by this project.

## Benchmark Integrity

- The study's measurements come from the Linux cloud-agent VM (owner decision, 2026-11-29); an Apple M4 rerun is optional and not required for any claim.
- State the machine (shared VM, 8 logical CPUs) and its limits beside every reported number. Keep any M4 results in `results/m4`, never mixed with the VM's.
- Use identical seeds for paired strategy comparisons.
- Do not call finite-trace completion throughput sustainable TPS.
- Label normalized-mechanism and native-guarantee results separately.
- Preserve raw result metadata behind every chart or headline claim.

## Git Workflow

- Branch from current `main` for each increment.
- Suggested branches: `devin/stage-00-commonware-spike` or `codex/stage-00-review`.
- Never have multiple agents edit the same branch simultaneously.
- Open a pull request for each implementation increment.
- Do not merge until the increment's tests and completion gate pass.
- Keep generated build output, temporary databases, large profiles, and secrets out of Git.

## Current Commands

The Rust toolchain is pinned to 1.95.0 by `rust-toolchain.toml`. Local verification gate, run before each pull request:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --release -p payments-core --bin smoke -- scenarios/smoke.toml
cargo run --release -p payments-core --bin smoke -- scenarios/m0-uniform-10k.toml
cargo run --release -p payments-core --bin replay -- scenarios/m0-uniform-10k.toml --batch-size 100
cargo run --release -p payments-core --bin replay -- scenarios/m0-repeated-pairs-10k.toml --batch-size 100
```

Bounded harness smoke run, also part of the gate:

```sh
cargo run --release -p payments-bench --bin finite -- bench/smoke.toml /tmp/payments-smoke
cargo run --release -p payments-bench --bin engine -- bench/engine-smoke.toml /home/ubuntu/pr6-engine-smoke
```

Finite-trace results and plots (`<machine>` is `linux-smoke`, the Linux VM's result directory, or `m4`; the plot script needs matplotlib):

```sh
cargo run --release -p payments-bench --bin finite -- bench/m1-core.toml results/<machine>/m1-core
cargo run --release -p payments-bench --bin finite -- bench/m1-1m.toml results/<machine>/m1-1m
python3 scripts/plot_finite.py results/<machine>/plots results/<machine>/m1-core results/<machine>/m1-1m
cargo run --release -p payments-bench --bin saturation -- bench/m1b-smoke.toml /tmp/payments-sat-smoke
cargo run --release -p payments-bench --bin saturation -- bench/m1b-saturation.toml results/<machine>/m1b-saturation
python3 scripts/analyze_saturation.py results/<machine>/m1b-saturation results/<machine>/m1b-saturation/analysis
```

Operator PR 7 experiments (E1-E4, E8-E10; long runs, Linux VM only) and their one-command analysis:

```sh
cargo run --release -p payments-bench --bin engine -- bench/e2-scaling-uniform.toml results/linux-smoke/operator/e2-scaling-uniform
scripts/profile_engine.sh bench/e9-profile-L4.toml results/linux-smoke/operator/e9-profile-L4
python3 scripts/analyze_operator.py results/linux-smoke/operator results/linux-smoke/operator/analysis
```

The full list of PR 7 commands is in `PROGRESS.md`.

Run `m1-1m` only after `m1-core` completes with every record valid. Commit code before running so records carry a clean commit.

`smoke` checks the reference ledger; `replay` checks every strategy against it. Both exit nonzero on a correctness failure.

Commonware evidence command verified in Stage 00 (full, non-sparse checkout of Commonware at `40723078231ef912d06e98f88583467d8a845585`):

```sh
cargo test -p commonware-clearing --locked -j 4
```

Do not run the legacy PR #4664 execution modes or its direct `cargo bench` path on the Apple M4: they use 16 hard-coded worker threads. On the Linux cloud-agent VM only, use `scripts/run_commonware_legacy.sh`. The legacy harness must never be described as a benchmark for the current crate.
