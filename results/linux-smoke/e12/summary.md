| Workload | Engine | 1 | 2 | 4 | 6 | 6 ÷ 1 |
|---|---|---:|---:|---:|---:|---:|
| uniform | Sender-owned lanes (Paygent) | 18,336 | 37,344 | 70,692 | 105,427 | 5.75× |
| uniform | Centralized, 20 µs cross-shard coordination (modeled) | 20,220 | 29,248 | 47,320 | 62,396 | 3.09× |
| uniform | Centralized, in-process locks | 18,826 | 35,978 | 61,547 | 85,148 | 4.52× |
| hot-recipient | Sender-owned lanes (Paygent) | 14,183 | 28,293 | 54,647 | 70,424 | 4.97× |
| hot-recipient | Centralized, 20 µs cross-shard coordination (modeled) | 19,088 | 28,948 | 40,505 | 62,038 | 3.25× |
| hot-recipient | Centralized, in-process locks | 19,753 | 33,587 | 67,189 | 101,959 | 5.16× |
