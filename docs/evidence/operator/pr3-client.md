# Operator Phase 1 PR 3: client and shared approval logic

Machine: shared Linux cloud VM, Intel Xeon, 8 logical CPUs, 31.3 GiB RAM,
Ubuntu 22.04 (x86_64); `rustc 1.95.0 (59807616e 2026-04-14)`; `nproc` = 8.

Branch `devin/operator-pr3-client` is based on
`origin/devin/operator-pr2-spend-rule` at
`90ee16efb2b73c4f760726b543fb696ab02063a8`.

## Change

- Added `payments-client` to the workspace. `Client` derives the same sender
  keys, prepares requests, advances only accepted sender state, and starts a
  fresh map on rollover. `roll_epoch` preserves the adapter's existing
  active-senders-only previous-root map, including the empty-root fallback for
  inactive senders.
- Centralized `NAMESPACE_BYTES`, `FIRST_EPOCH`, and `OPERATOR_SEED` in
  `payments-client`. This location is an implementation inference, not
  owner-approved.
- Added `payments-commonware::approval::{verify_request,
  admit_and_countersign}`. The adapter verifies inside `admit_with` and shares
  the same new-state admission and countersigning path.
- No engine or lanes were implemented in this increment.

## Pre-refactor regression guard

The goldens below were generated from the unchanged adapter at the PR 2 base,
before extracting the client or approval logic. The test serializes each
decision with `serde_json`, concatenates those bytes, and hashes them with
SHA-256. It also concatenates the encoded close bytes in order and hashes
them, and pins exact counters and the final settled-balance hash. Each case
is replayed twice with `reset`, matching the existing `replay_matches` flow.
The committed guard passed after the refactor.

`Counters` are shown as `requests_verified / states_acknowledged /
closes_checked / faults`.

| Scenario | Batch | Decision SHA-256 | Counters | Close bytes SHA-256 | Final settled-balance hash |
|---|---:|---|---|---|---|
| `smoke` | 100 | `6cedbe60a10a7564e91f109096f68f9ae5668cfb311051283f320cdf965dac99` | 98 / 96 / 1 / 0 | `8ea572fa55cbf2bf5287609e9bc26caaa484d3749ff3540f8cf9ddaab2d9a549` | `44f4b4216c4f435e3a538b4420c35b02de1fc2142475a8dc1c4fa00fbafaf1d3` |
| `smoke` | 1000 | `6cedbe60a10a7564e91f109096f68f9ae5668cfb311051283f320cdf965dac99` | 98 / 96 / 1 / 0 | `8ea572fa55cbf2bf5287609e9bc26caaa484d3749ff3540f8cf9ddaab2d9a549` | `44f4b4216c4f435e3a538b4420c35b02de1fc2142475a8dc1c4fa00fbafaf1d3` |
| `m0-uniform-10k` | 100 | `f799facd95f23eb338e9a2368a6c2ae987bf941207f72a1cf3f1f9b9891aabcf` | 9969 / 9908 / 100 / 0 | `cd419f9975d4c48a3469e70868ba2987dbd099575327be9afe58daa2aedec9cc` | `ada9bc1dfadb28f3ec8a0ba773c405084119050516eb192d264cce36ffb1071e` |
| `m0-uniform-10k` | 1000 | `f799facd95f23eb338e9a2368a6c2ae987bf941207f72a1cf3f1f9b9891aabcf` | 9969 / 9908 / 10 / 0 | `78818257aa3d0feec03323f1cf621b85329285b8ebb02467c79ae7b039578cbb` | `ada9bc1dfadb28f3ec8a0ba773c405084119050516eb192d264cce36ffb1071e` |
| `m0-repeated-pairs-10k` | 100 | `cf3e3f7bc49d00640e61f7c0494a24bba8b541ad6e063f9e3c921f7ec29919a4` | 9966 / 9898 / 99 / 0 | `f01d371cddc3b2b48fd54c93aa7aa21e33e25f1e675016bb85fa4232c8437c67` | `0bc58cc517738a11612c8d16d4f4bc3d60393e729b9dc83ef290bdd5423734ff` |
| `m0-repeated-pairs-10k` | 1000 | `cf3e3f7bc49d00640e61f7c0494a24bba8b541ad6e063f9e3c921f7ec29919a4` | 9966 / 9898 / 10 / 0 | `bdb489a357e80738ceecfdf5fda14a920f8062b459602d722ee9053380d8f083` | `0bc58cc517738a11612c8d16d4f4bc3d60393e729b9dc83ef290bdd5423734ff` |
| `hot-recipient-10k` (10 recipients, 800000 ppm) | 100 | `9b72bb3c7bcd75df4e5c4729ced4b04a46ec9ad46a9943b4f042831bd084e24e` | 9971 / 9913 / 100 / 0 | `db4e5fb25ab8a2df1dba2b3d42c81d802ea98986bf8ef94a72299fb17960ca62` | `aa7a98480e4bcbbdac50ce88c90e214b7542f00d5abff6f1e10c44d34d9819a4` |
| `hot-recipient-10k` (10 recipients, 800000 ppm) | 1000 | `9b72bb3c7bcd75df4e5c4729ced4b04a46ec9ad46a9943b4f042831bd084e24e` | 9971 / 9913 / 10 / 0 | `a5a662f31a9cbc7fb7055e00eef1a7b5836ee52ec182786db4bfdc3d6ecc14f1` | `aa7a98480e4bcbbdac50ce88c90e214b7542f00d5abff6f1e10c44d34d9819a4` |

## Verification

```sh
cargo test -p payments-commonware old_adapter_decisions_unchanged -- --nocapture  # pre-refactor: generated the goldens above
cargo test -p payments-commonware && cargo test -p payments-client  # commonware: 7 unit + 3 integration passed; client: 2 passed
cargo fmt --all --check  # passed
cargo clippy --workspace --all-targets -- -D warnings  # passed
cargo test --workspace  # 64 passed, 0 failed; saturation test passed
cargo run --release -p payments-core --bin smoke -- scenarios/smoke.toml  # passed; invariants true
cargo run --release -p payments-core --bin replay -- scenarios/m0-uniform-10k.toml --batch-size 100  # all 3 strategies matched
cargo run --release -p payments-core --bin replay -- scenarios/m0-repeated-pairs-10k.toml --batch-size 100  # all 3 strategies matched
cargo run --release -p payments-bench --bin finite -- bench/smoke.toml /tmp/payments-smoke  # 3 records written
cargo run --release -p payments-bench --bin finite -- bench/m3-smoke.toml /tmp/payments-m3-smoke  # 8 records written
python3 -c "import csv; rows=list(csv.DictReader(open('/tmp/payments-m3-smoke/records.csv', newline=''))); print('records', len(rows)); print('invalid', [(r['scenario'], r['strategy'], r['valid'], r['termination']) for r in rows if r['valid'] != 'true' or r['termination'] != 'completed']); print('bajillion', [(r['scenario'], r['valid'], r['termination']) for r in rows if r['strategy'] == 'bajillion-partial'])"  # 8 records; invalid=[]; both Bajillion records valid/completed
git diff --check  # passed
```

The `smoke` command accepted 96 payments and reported all invariants true.
The uniform replay matched for 9908 accepted payments (31 duplicate, 31 out
of order, 30 insufficient funds); the repeated-pairs replay matched for 9898
accepted payments (34 each duplicate, out of order, and insufficient funds).
Every one of the eight `m3-smoke` records had `valid=true` and
`termination=completed`, including both `bajillion-partial` answer-key runs.
