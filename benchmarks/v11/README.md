# AICode 1.1 verification

## New examples

The [Python reference checks](verify.py) use 49 input lines each for [factorials](../../examples/factorials.ai) and [mutual recursion](../../examples/parity). They compare the packaged executables with the interpreter on the complete JSON response and check the expected values and error codes independently. The successful last request confirms that a failure does not stop a batch. All 98 comparisons passed on Windows x64.

The factorial example checks inputs, returns one for zero, and exceeds signed 64-bit range at 21. Above 31 it reaches the depth limit before multiplication. The parity example calls a different function for each decrement. With the entry point and the base case, input 30 reaches 32 active functions. Input 31 raises `call_depth`.

## Compatibility and timings

The batch comparison against v1.0.0 matched 2,191 replies across 16 programs, including 317 expected errors. The [integration tests](../../tests/v11.rs) cover recursive groups, file constants, editor rollback, source locations and the 1,024-function project limit.

The runtime benchmark uses two Windows x64 release builds with 10,000 items per list, except for the scalar expression. It times repeated execution of a compiled program on pre-parsed input. Startup, compilation, JSON parsing, printing, and AI generation are outside the timer. Every result is checked by Python.

The [initial run](runtime.json) alternated binaries for five pairs per workload. The [repeat run](repeat.json) used ten pairs so each binary ran first equally often. Each sample is an average over at least 300 ms. The table gives medians in **nanoseconds**. Lower times are better.

| Workload | 1.0 first | 1.1 first | 1.0 repeat | 1.1 repeat |
| --- | ---: | ---: | ---: | ---: |
| Integer sum | 16,625 | 9,861 | 14,326.5 | 14,522 |
| Sum of positive integers | 17,748 | 15,980 | 19,767 | 22,682 |
| Filtered squares | 23,845 | 15,298 | 25,361.5 | 22,176 |
| Float sum | 21,495 | 25,287 | 21,592.5 | 29,046 |
| Boolean count | 107,383 | 101,107 | 108,032.5 | 100,874 |
| Integer dot product | 50,047 | 44,017 | 56,218 | 42,585.5 |
| Scalar arithmetic | 79 | 82 | 77.5 | 77 |

The float sum took 17.6% more time in the first run and 34.5% more in the repeat. Filtered squares, boolean counts and integer dot products took less time in both runs. The direction of the differences for the other three workloads changed between runs. These observations apply to this machine and these inputs. The benchmark does not isolate the cause.

From the extracted package, use Python's standard library and a separate copy of v1.0.0 to repeat the checks.

```powershell
$old = 'D:\path\to\v1.0\aicode.exe'
python -I -B benchmarks/v11/verify.py
python -I -B benchmarks/v09/compatibility.py --baseline $old
python -I -B benchmarks/v09/runtime.py --baseline $old --repeats 5
python -I -B benchmarks/v09/runtime.py --baseline $old --repeats 10
```
