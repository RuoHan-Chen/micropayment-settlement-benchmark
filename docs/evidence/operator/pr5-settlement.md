# Operator Phase 2, PR 5: settlement thread and validator stage

Machine: shared Linux cloud VM (Intel Xeon, 8 logical CPUs, 31.3 GiB RAM);
`rustc 1.95.0 (59807616e 2026-04-14)`.

Branch: `devin/operator-pr5-settlement`, stacked on
`origin/devin/operator-pr4-lanes`.

## Implementation

- Shared close assembly and checking live in
  `payments_commonware::approval`; `BajillionPartial` and the engine use the
  same helpers. The PR 3 adapter golden guard remains unchanged.
- Settlement gathers each lane's handoffs and epoch outbox, sorts handoffs by
  account, checks the credit totals, assembles and stores the close, and
  stages per-lane credits in unbounded channels as soon as the epoch is
  complete. At the next boundary, lanes use `try_recv` and count a wait only
  when those credits are not yet available.
- Deferred validation runs in epoch order at shutdown. Concurrent validators
  consume closes over an unbounded channel, so validation does not block the
  settlement thread or approval lanes.
- `EngineReport.valid` is false for invalid closes, credit-accounting
  mismatches, or nonzero faults.
- Inferred API addition: `Authorizer::handoff_credit_total` is required so the
  generic engine can compare epoch outbox totals to totals represented by
  opaque handoffs.

## Required behavioral checks

The engine tests cover immediate adapter-close byte parity, deferred close
parity across lane counts 1, 2, 4, 6, and 8, the `e`/`e+1`/`e+2` credit
boundary, blocked settlement backpressure, a no-backpressure normal run,
deferred and concurrent validators, invalid-close reporting, fault-driven
invalidity, handoff-total mismatch detection, and all PR 4 lane tests.
Shutdown without a final epoch marker settles and validates a final close for
active terminal handoffs. `shutdown_with_closes()` returns any close not
already retrieved by `take_close()`; `shutdown()` remains a report-only wrapper.
The regression test byte-compares the returned terminal close with a second
run using explicit `end_epoch(0)` and `take_close(0)`. An idle terminal report
creates no close, and retrieving a close does not prevent deferred validation.

### Lane-count parity

All workloads use 5,003 payments. Each PR 5 lane run matched reference
decisions and balances, returned zero faults, and produced byte-identical
closes across lane counts.

| Lanes | Uniform accepted / rejected | Repeated pairs accepted / rejected | Hot recipient accepted / rejected | Tight balance accepted / rejected |
|---:|---:|---:|---:|---:|
| 1 | 4,956 / 47 | 4,962 / 41 | 4,959 / 44 | 3,066 / 1,937 |
| 2 | 4,956 / 47 | 4,962 / 41 | 4,959 / 44 | 3,066 / 1,937 |
| 4 | 4,956 / 47 | 4,962 / 41 | 4,959 / 44 | 3,066 / 1,937 |
| 6 | 4,956 / 47 | 4,962 / 41 | 4,959 / 44 | 3,066 / 1,937 |
| 8 | 4,956 / 47 | 4,962 / 41 | 4,959 / 44 | 3,066 / 1,937 |

The one-lane Immediate test also matched the adapter's decision records,
verification/acknowledgement counters, settled balances, and close bytes on
`smoke.toml` and `m0-uniform-10k.toml` at batch size 100. Deferred close bytes
matched across lane counts 1, 2, 4, 6, and 8. The boundary fixture rejects the
epoch-1 spend and accepts the same sender's first epoch-2 spend. The blocking
settler produces at least one backpressure event; the 20 ms normal-run delay
produces zero. Deferred and concurrent validator tests report all closes
valid; a corrupted close reports one invalid close. A separate fault test
reports `valid == false` while the close itself remains valid, and a
handoff-total mismatch test reports `valid == false` with zero faults.

## Verification

- `cargo test -p payments-engine -p payments-commonware`: 20 engine tests,
  8 commonware unit tests, and 3 API-probe integration tests passed. This
  includes the terminal-close and transactional-admission regressions plus
  the unchanged `old_adapter_decisions_unchanged` golden guard.
- `cargo fmt --all --check`: passed.
- `cargo clippy --workspace --all-targets -- -D warnings`: passed.
- `cargo test --workspace`: 81 tests passed, 0 failed on the prior PR 5
  state; the saturation test passed on that run.
- The required release smoke commands for `smoke.toml` and
  `m0-uniform-10k.toml` passed with conservation, manifest/replay agreement,
  and unchanged balances on duplicate replay all true.
- The required release replays for uniform and repeated-pairs 10K matched the
  reference for all three strategies (9908/92 and 9898/102 accepted/rejected,
  respectively).
- Finite smoke wrote 3 records to `/home/ubuntu/pr5-smoke`; all were valid.
- `bench/m3-smoke.toml` wrote 8 records to `/home/ubuntu/pr5-m3-smoke`; all
  were valid, including both `bajillion-partial` answer-key records.
- `git diff --check`: passed.
- Follow-up `git diff --check`: passed.

The first engine test run exposed an 8-event backpressure result in the
normal-run test: settlement only queued credits after receiving a lane pickup
signal. Settlement now stages credits into per-lane unbounded channels as soon
as all lane reports are complete; the normal-run and intentionally blocked
settlement tests both pass. A clippy warning about settlement-loop arity was
resolved by grouping its inputs in `SettlementContext`.

The required `Authorizer::handoff_credit_total` hook is an inferred API
addition because the engine cannot inspect a generic opaque handoff. The
test-only direct `commonware-codec = "=2026.11.0"` dependency decodes the
tampered close used by the invalid-close test; it adds no new dependency
version. No Commonware API conflict, new external package version, or `unsafe`
was introduced.
