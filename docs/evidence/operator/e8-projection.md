# E8: projection to 1 million approvals per second

**This is a projection, not a measurement.** It extrapolates E2's uniform L=4 run on the shared Linux cloud-agent VM (8 logical CPUs) to a machine that does not exist here. Numbers come from `results/linux-smoke/operator/analysis/summary.json`.

| Method | Inputs (median, E2 uniform L=4) | Cores for 1,000,000 approvals/s |
|---|---|---:|
| (i) Lane cores only | 70,692/s ÷ 4 = 17,673/s per lane | ≈ 57 |
| (ii) All process CPU | 97.1 µs CPU per accepted payment (lanes, driver, settlement and deferred validation) | ≈ 97 |

How to read it:
- (i) is the operator's approval cost alone. It assumes per-lane speed holds; E2's near-linear scaling to 6 lanes and E9's absence of shared hot spots support that, but nothing beyond 6 lanes was measured.
- (ii) also counts everything else in the process, including the validator check that E10 shows needs its own cores at about 30,000 rows/s each.
- Settlement is the first thing likely to break: backpressure already appears at 4–6 lanes in E2. So a single settlement thread would not keep up with 57 lanes without changes. That is an inference, not a measurement.
- E7's bundling (k payments per signature) would cut both numbers, since E9 shows signature work is 86–91% of CPU time.
