# E12: sender-owned lanes vs a centralized sharded engine

Question: does sender-indexed approval (each payment touches only the payer's state) scale better
than a centralized engine that shards accounts and updates both payer and payee on every payment?

Machine: shared Linux cloud-agent VM, Intel Xeon, 8 logical CPUs, 31.3 GiB RAM, Rust 1.95.0,
release build. All numbers are finite-trace completion rates (accepted payments ÷ wall time over a
400,000-payment closed-loop trace), not sustained TPS. Median of 5 runs (lanes on the hot-recipient
trace: median of 3); the chart shows min–max.

![scaling](../../results/linux-smoke/e12/scaling.png)

## Engines

| | Sender-owned lanes (`engine` bin) | Centralized sharded engine (`central` bin) |
|---|---|---|
| Routing | payer → lane `payer % L` | payer → worker `payer % N` |
| State a payment touches | payer's cumulative map only | payer's and payee's balances |
| Per-payment work | Commonware request verify, countersign, cumulative-map update, deferred-spend check | ed25519 payer signature check (`Admission::verify_many` on one payment), then lock payer shard and payee shard in index order, debit, credit |
| Cross-shard coordination | none during approval | both shard locks; optional modeled delay held under both locks |
| Settlement / validation | separate thread; closes validated after timing | none (balances are final on apply) |

The centralized baseline does less work per payment (no countersignature, no cumulative map) and
holds its locks for ~100 ns, so on one machine it is a best case for the centralized design.
`cross_shard_delay_us = 20` spins for 20 µs while holding both locks on every cross-shard transfer,
a **modeled** stand-in for a network round trip or two-phase commit between shards on different
machines. It is not a measurement of any real distributed ledger. Cross-shard share was 50%, 75%
and 83% of payments at 2, 4 and 6 shards on both workloads.

## Results (accepted payments/s)

| Workload | Engine | 1 | 2 | 4 | 6 | 6 ÷ 1 |
|---|---|---:|---:|---:|---:|---:|
| uniform | Sender-owned lanes | 18,336 | 37,344 | 70,692 | 105,427 | 5.75× |
| uniform | Centralized, in-process locks | 18,826 | 35,978 | 61,547 | 85,148 | 4.52× |
| uniform | Centralized, 20 µs coordination (modeled) | 20,220 | 29,248 | 47,320 | 62,396 | 3.09× |
| hot recipient | Sender-owned lanes | 14,183 | 28,293 | 54,647 | 70,424 | 4.97× |
| hot recipient | Centralized, in-process locks | 19,753 | 33,587 | 67,189 | 101,959 | 5.16× |
| hot recipient | Centralized, 20 µs coordination (modeled) | 19,088 | 28,948 | 40,505 | 62,038 | 3.25× |

Uniform = `scenarios/e-uniform-400k-deferred.toml`; hot recipient =
`scenarios/e11-hot-recipient-400k-deferred.toml` (80% of payments to 10 receivers). Same seed and
trace for both engines on each workload.

## Findings

1. **On one machine with in-memory locks, the centralized engine keeps up or wins.** Signature
   checks (~50 µs) dominate and the two-shard critical section is tiny, so contention stays low,
   even with 80% of traffic going to 10 receivers. At 6 workers it reached 85k/s (uniform) and
   102k/s (hot recipient) against the lanes' 105k and 70k. Sender indexing shows no single-box
   advantage here.
2. **Lanes keep scaling when cross-shard coordination costs something.** With 20 µs of modeled
   coordination the centralized engine scales 3.1–3.3× at 6 shards; lanes, which never coordinate
   during approval, scale 5.0–5.8×. At 6 workers lanes are 1.7× faster on uniform traffic and 1.1×
   faster on the hot-recipient trace.
3. **The hot-recipient trace is the lanes' weak spot in this run**: their 1-lane rate drops to
   14.2k/s (18.3k uniform), so their margin there is small. The centralized engine's scaling under
   modeled coordination is about the same on both workloads (3.25× vs 3.09×).

The defensible claim: sender-indexed clearing removes per-payment coordination between shards, so
its advantage grows with the cost of that coordination (distributed shards), not with lock cost on
one machine.

## Limitations

- The uniform lane numbers are the E2 records from `results/linux-smoke/operator/e2-scaling-uniform`
  (commit `09c6f88`, earlier session on the same VM type), copied to `e12/lanes-uniform`; every
  other series ran in this session. The VM is shared and run-to-run spread is large (see min–max).
- Lanes on the hot-recipient trace are slower at 1 worker (14.2k vs 18.3k uniform). Not
  investigated.
- The 20 µs delay is a model. Real cross-machine coordination is usually slower (hundreds of µs),
  which would widen the gap; a faster interconnect would narrow it.
- The centralized engine skips countersignatures and the cumulative map, so absolute rates favor it.\n- It checks sequence numbers but credits receivers immediately, unlike the reference ledger's\n  deferred spend rule, so its accept/reject decisions differ slightly (394,014 vs 395,985 accepted\n  on uniform; 395,368 vs 395,976 on hot recipient). Rates count accepted payments only.
- Lanes do not credit receivers until close (deferred spend); the centralized engine credits
  immediately. That is the design difference under test, not an equal guarantee.

## Reproduce

```sh
cargo build --release -p payments-bench --bins
./target/release/central bench/e12-central-uniform.toml results/linux-smoke/e12/central-uniform
./target/release/central bench/e12-central-hot-recipient.toml results/linux-smoke/e12/central-hot-recipient
./target/release/engine bench/e11-hot-recipient.toml results/linux-smoke/e12/lanes-hot-recipient
python3 scripts/plot_central.py results/linux-smoke/e12
```
