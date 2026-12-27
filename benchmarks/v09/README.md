# AICode 0.9 runtime measurements

Local Windows x64 release builds. Each list contains 10,000 items. The dot product takes two lists, and the scalar expression computes `x*x+1` for one integer. Smaller times are better.

| Workload | v0.8.0 (ns) | v0.9.0 (ns) | Time saved |
| --- | ---: | ---: | ---: |
| Integer sum | 94,409 | 14,317 | 84.8% |
| Sum of positive integers | 140,792 | 21,918 | 84.4% |
| Filtered sum of squares | 171,003 | 15,743 | 90.8% |
| Float sum | 281,240 | 34,831 | 87.6% |
| Count of true values | 236,202 | 114,746 | 51.4% |
| Integer dot product | 245,964 | 40,788 | 83.4% |
| Scalar arithmetic | 85 | 79 | 7.1% |

The [raw results](results.json) include every timing. The [runner](runtime.py) alternates the order of the two binaries across five pairs of runs. It checks each answer against a Python calculation. Each value above is the median of five measurements. Each measurement is the average time to run a compiled program over at least 300 ms of repetitions. The timer covers input validation, conversion of pre-parsed values, VM execution and producing a result value. It excludes process startup, compilation, parsing the input JSON and printing the result.

Performance varies with hardware, power state, other processes and program shape. For example, the five v0.9 dot product measurements ranged from 18,726 to 46,780 ns. A six-nanosecond difference on the scalar workload has little practical impact on a command launched from a shell. These tests do not measure native executables, AI generation time, model accuracy or token usage.

## Repeat the comparison

From the AICode release folder, set the path to a separate copy of the v0.8.0 executable and run these commands in PowerShell.

```powershell
$old = 'D:\path\to\v0.8\aicode.exe'
python -I -B benchmarks/v09/runtime.py --baseline $old --output target/timings.json
python -I -B benchmarks/v09/compatibility.py --baseline $old
```

Omit `--baseline` from the timing command for a single-version run. Both scripts use Python's standard library and temporary files under `target`.

## Correctness and access checks

- [Batch comparison](compatibility.py) matched 2,191 replies byte for byte across 16 programs, including 317 errors. It compares exit codes, verifies the response count and checks that a valid request still works after invalid inputs. The workload includes malformed JSON, duplicate keys, numeric edge cases, nested calculations, and the order, pricing and insights projects.
- [Rust tests](../../tests/v09.rs) include 2,400 independent integer results, overflow and instruction limits, exact conversion checks, access restrictions and audit reports. [Native parity tests](../../tests/native.rs) compare generated Rust and VM behavior.
- The local access review covered file mutations, SQLite queries, ambiguous HTTP headers and reporting potential I/O through reachable calls. It does not certify the program or the environment. No external AI models participated in these tests.
