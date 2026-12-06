| Workload | Engine | 1 | 2 | 4 | 6 | 6 ÷ 1 |
|---|---|---:|---:|---:|---:|---:|
| uniform | Sender-owned lanes (Paygent) | 18,336 | 37,344 | 70,692 | 105,427 | 5.75× |
| uniform | Centralized, 20 µs cross-shard coordination (modeled) | 19,829 | 30,168 | 40,942 | 60,845 | 3.07× |
| uniform | Centralized, in-process locks | 18,938 | 36,100 | 72,685 | 78,117 | 4.12× |
| hot-recipient | Sender-owned lanes (Paygent) | 14,183 | 28,293 | 54,647 | 70,424 | 4.97× |
| hot-recipient | Centralized, 20 µs cross-shard coordination (modeled) | 19,756 | 29,231 | 36,928 | 51,414 | 2.60× |
| hot-recipient | Centralized, in-process locks | 18,819 | 35,067 | 52,128 | 84,306 | 4.48× |
