# PR 6: bounded engine-driver smoke

This is a bounded correctness smoke, not a performance result or sustainability
claim. It exercises closed-loop runs with deferred and concurrent validators,
plus one low-rate open-loop point.

Command:

```sh
cargo run --release -p payments-bench --bin engine -- bench/engine-smoke.toml /home/ubuntu/pr6-engine-smoke-v2
```

The config uses 1,000 accounts, 10,000 deferred payments, 500-payment epochs,
one repetition, and an open-loop point at 2,000 offered payments/s with 0.1 s
warmup and 0.3 s measurement. Every record is checked against the answer key,
reference balances, and `EngineReport.valid`.

Shared Linux cloud-agent VM (Intel Xeon, 8 logical CPUs, 31.3 GiB RAM); these
are correctness-smoke observations, not performance claims:

| Driver | Lanes | Validators | Accepted | Valid | Pinned | Backpressure | p99 (ms) | Settled throughput (accepted/s, finite) |
|---|---:|---:|---:|---|---|---:|---:|---:|
| closed | 2 | 1 | 9,897 | true | true | 8 | 12.823193 | 35,957.778875 |
| closed | 2 | 0 | 9,897 | true | true | 9 | 16.350012 | 17,196.734446 |
| open | 1 | 0 | 792 | true | true | 0 | 0.213187 | — |
| closed | 1 | 0 | 9,897 | true | true | 0 | 13.502205 | 12,507.615166 |

All four records matched every answer-key decision and reference balance and
reported `EngineReport.valid = true`. The open point passed correctness, p99,
final-queue, and queue-slope checks. Closed-loop p99 is descriptive only; the
10 ms Amendment 1 threshold applies to open-loop points.

Closed-loop service latency is submit-to-outcome latency (includes
bounded-queue wait); descriptive only. `submit_wait_ns_total` separately
records time spent inside bounded submit calls. `settled_elapsed_seconds`
includes shutdown, final close assembly, and validation, and
`settled_throughput` is accepted payments divided by that elapsed time. Both
closed-loop rates are finite-completion measurements, never
sustainable-throughput claims. Open-loop latency remains measured from
scheduled arrival.

No PR 7 experiments were run and no results were written under `results/`.
