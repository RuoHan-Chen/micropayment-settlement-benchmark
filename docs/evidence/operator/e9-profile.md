# E9: where the time goes (`perf`, L=1 and L=4)

Machine: shared Linux cloud-agent VM, 8 logical CPUs. `perf` 6.8.12, 999 Hz, self time (`--no-children`), sampling enabled only between the driver's first submit and the end of engine shutdown (`scripts/profile_engine.sh`, FIFO control), so request preparation is excluded and deferred validation inside shutdown is included. One closed-loop run each on `scenarios/e-uniform-400k-deferred.toml`. Reports: `results/linux-smoke/operator/e9-profile-L{1,4}/perf-symbols.txt`; raw `perf.data` is kept outside Git. Figure: `results/linux-smoke/operator/analysis/e9-profile.png`. Symbol classes are the regular expressions committed in `pr7-predictions.md`.

**Prediction:** at four lanes, signature work is still the largest share and no shared symbol exceeds 5%.

| | Signature work | Shared (sync/alloc) | Other | Largest shared symbol |
|---|---:|---:|---:|---|
| L=1 | 86.2% | 1.3% | 12.7% | `malloc` 0.39% |
| L=4 | 90.7% | 0.7% | 8.4% | `malloc` 0.32% |

**Result: confirmed.** The top symbols at both lane counts are `curve25519_dalek` field arithmetic (ed25519 verification and signing) and SHA-256/512 compression. No lock, channel or allocator symbol comes close to 5%. The lanes are not contending on anything shared; each approval is bound by its own signature work. The next speedups therefore come from fewer signatures per payment (E7) or more cores, not from removing contention.

Caveat: one run per lane count, and the window includes deferred validation, which is also signature work.
