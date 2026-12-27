# Native loop measurements

From the repository root on Windows with a Rust toolchain and cached dependencies, run `.\benchmarks\v12\run.ps1 -Name rerun`. Pick an unused folder name. The script exports three programs, compiles them alongside the interpreter and handwritten Rust in one release executable, and writes local.json. The driver checks all answers before timing, warms up each variant, rotates their order over nine rounds and uses the median time per invocation. Each sample batches 16 calls at a time for at least 100 ms.

Times in microseconds for pre-parsed JSON with 10,000 integers per list on the development PC. The v1.1 executable was measured again with the same driver. The Rust column is from the v1.2 executable. Raw samples and answers are in v11.json and v12.json.

| Workload | Native 1.1 | Native 1.2 | Handwritten Rust | VM 1.2 |
| --- | ---: | ---: | ---: | ---: |
| Positive sum | 39.78 | 6.84 | 9.41 | 15.11 |
| Filtered squares | 52.84 | 9.18 | 8.96 | 18.78 |
| Dot product | 174.02 | 13.34 | 12.40 | 26.83 |

The comparison includes input validation and checked arithmetic. It excludes process startup, parsing text, compilation, I/O and model generation. Host load, CPU speed and compiler choices can affect the results. These are three eligible streaming loops. Other programs may see little or no change.

## Version 1.3 recheck

With the same driver, the v1.3 native medians were 6.95, 7.48 and 10.43 microseconds for the three tasks above, in order. Handwritten Rust in the same run measured 9.39, 7.61 and 9.69 microseconds. See [v13.json](v13.json). The timings are independent runs and do not indicate that v1.3 introduced a further speedup.
