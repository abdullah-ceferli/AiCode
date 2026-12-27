# AICode v1.6 and v1.7 measurements

## Correctness and concurrency

The interpreter and native executables passed 1,007 recovery cases and 1,007 parallel pricing cases. Each set contains seven fixed cases and 1,000 deterministic inputs checked against Python reference calculations. Each release matched all 2,191 compatibility replies from v1.5 across 16 programs, including 317 errors.

[verify.py](verify.py) runs a temporary server on the loopback interface. It waits for the second request before answering the first, so serialized requests would fail. Both the interpreter and native executable passed. A separate measurement delays each response by 100 ms with no synchronization barrier.

| Two local HTTP requests | Median elapsed time |
| --- | ---: |
| Sequential interpreter | 214.9 ms |
| Parallel interpreter | 114.0 ms |
| Parallel native | 112.4 ms |

The [six samples per mode](http.json) on one Windows PC include process startup. These times depend on the artificial delay. For very short computations the overhead of creating threads can exceed the benefit of running concurrently.

## Packed tokens and execution time

The default guide stayed at 201 tokens in both encodings. The optional error and async guides cost 77 and 81 tokens respectively. All 71 shared examples and library files produced identical packed text in v1.5 and v1.7. Both releases used 2,057 tokens on `o200k_base` and 2,058 on `cl100k_base`, summed file by file.

The [cart measurements](results.json) used three items at 250 cents. Across 12 samples per build in rotating order, median execution time in the interpreter was 1.034 µs on v1.5 and 1.057 µs on v1.7. This measures repeated execution after compilation. AI generation time and first-try accuracy were outside this test.

## Reproduce

From the extracted v1.7 Windows package with Python 3.10 or newer, run the following. The second and third scripts need a v1.5 baseline. Only the third script needs `tiktoken` with the two encodings.

```powershell
python benchmarks/v17/verify.py
python benchmarks/v09/compatibility.py --baseline target/portable-v15/aicode.exe
python benchmarks/v17/measure.py target/portable-v15
```

For a source build, use `aicode build` to compile `examples/recovery.ai`, `examples/parallel.ai` and `examples/parallel_http.ai` into separate new directories. Place the resulting `program.exe` files next to `aicode.exe` as `recovery.exe`, `parallel.exe` and `parallel_http.exe` respectively.
