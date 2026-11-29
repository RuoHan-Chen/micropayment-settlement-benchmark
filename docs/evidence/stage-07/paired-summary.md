records: 120, invalid: 0, peak RSS GiB: 0.03

| scenario | strategy | metric | pairs | median at 1 | median at 64 | mean paired difference | 95% half-width | excludes zero |
|---|---|---|---:|---:|---:|---:|---:|---|
| m1-repeated-pairs-100k | individual | completion payments/s | 10 | 30,058.21 | 72,633.13 | +42,560.82 | 383.95 | yes |
| m1-repeated-pairs-100k | individual | CPU s per 1M accepted | 10 | 34.06 | 14.08 | -19.97 | 0.17 | yes |
| m1-repeated-pairs-100k | individual | submit p50 us | 10 | 32.26 | 852.98 | +820.87 | 0.26 | yes |
| m1-repeated-pairs-100k | individual | submit p99 us | 10 | 45.14 | 1,093.58 | +1,041.17 | 36.70 | yes |
| m1-repeated-pairs-100k | individual | settlement bytes/accepted | 10 | 96.00 | 96.00 | +0.00 | 0.00 | no |
| m1-repeated-pairs-100k | net-clearing | completion payments/s | 10 | 29,713.97 | 72,251.22 | +42,563.22 | 746.57 | yes |
| m1-repeated-pairs-100k | net-clearing | CPU s per 1M accepted | 10 | 34.44 | 14.15 | -20.49 | 0.37 | yes |
| m1-repeated-pairs-100k | net-clearing | submit p50 us | 10 | 32.65 | 855.61 | +823.07 | 0.44 | yes |
| m1-repeated-pairs-100k | net-clearing | submit p99 us | 10 | 45.55 | 1,096.60 | +1,021.66 | 52.55 | yes |
| m1-repeated-pairs-100k | net-clearing | settlement bytes/accepted | 10 | 3.99 | 3.99 | +0.00 | 0.00 | no |
| m1-repeated-pairs-100k | ordered-batch | completion payments/s | 10 | 29,821.26 | 72,492.41 | +42,249.45 | 1,094.10 | yes |
| m1-repeated-pairs-100k | ordered-batch | CPU s per 1M accepted | 10 | 34.31 | 14.13 | -20.16 | 0.26 | yes |
| m1-repeated-pairs-100k | ordered-batch | submit p50 us | 10 | 32.55 | 853.20 | +820.82 | 0.34 | yes |
| m1-repeated-pairs-100k | ordered-batch | submit p99 us | 10 | 45.33 | 1,110.73 | +1,139.74 | 169.53 | yes |
| m1-repeated-pairs-100k | ordered-batch | settlement bytes/accepted | 10 | 96.00 | 96.00 | +0.00 | 0.00 | no |
| m1-uniform-100k | individual | completion payments/s | 10 | 30,020.12 | 72,501.44 | +42,515.35 | 513.64 | yes |
| m1-uniform-100k | individual | CPU s per 1M accepted | 10 | 34.16 | 14.13 | -20.07 | 0.18 | yes |
| m1-uniform-100k | individual | submit p50 us | 10 | 32.33 | 854.51 | +822.03 | 0.33 | yes |
| m1-uniform-100k | individual | submit p99 us | 10 | 45.11 | 1,103.06 | +1,041.10 | 39.04 | yes |
| m1-uniform-100k | individual | settlement bytes/accepted | 10 | 96.00 | 96.00 | +0.00 | 0.00 | no |
| m1-uniform-100k | net-clearing | completion payments/s | 10 | 29,347.89 | 71,445.66 | +42,272.18 | 404.96 | yes |
| m1-uniform-100k | net-clearing | CPU s per 1M accepted | 10 | 34.93 | 14.35 | -20.70 | 0.38 | yes |
| m1-uniform-100k | net-clearing | submit p50 us | 10 | 32.82 | 860.24 | +827.24 | 0.47 | yes |
| m1-uniform-100k | net-clearing | submit p99 us | 10 | 46.09 | 1,111.21 | +1,048.34 | 35.27 | yes |
| m1-uniform-100k | net-clearing | settlement bytes/accepted | 10 | 36.22 | 36.22 | +0.00 | 0.00 | no |
| m1-uniform-100k | ordered-batch | completion payments/s | 10 | 29,745.60 | 72,221.90 | +42,149.60 | 931.98 | yes |
| m1-uniform-100k | ordered-batch | CPU s per 1M accepted | 10 | 34.43 | 14.16 | -20.21 | 0.25 | yes |
| m1-uniform-100k | ordered-batch | submit p50 us | 10 | 32.62 | 854.32 | +821.89 | 0.41 | yes |
| m1-uniform-100k | ordered-batch | submit p99 us | 10 | 45.55 | 1,112.72 | +1,067.17 | 24.19 | yes |
| m1-uniform-100k | ordered-batch | settlement bytes/accepted | 10 | 96.00 | 96.00 | +0.00 | 0.00 | no |
