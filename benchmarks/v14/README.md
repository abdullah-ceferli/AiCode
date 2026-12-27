# AICode v1.4 measurements

## Cart

Each version constructs an item labeled tea with a price of 250 cents, validates price and quantity, and multiplies by three. The [v1.3 program](functions.ai) uses a struct and ordinary functions in one file. The [v1.4 project](../../examples/cart) splits a class, its methods and the caller across two files. The v1.4 compiler also ran the v1.3 program as a control. All three passed the same seven cases.

| Implementation | Packed tokens, both encodings | Interpreter (µs) | Native (µs) |
| --- | ---: | ---: | ---: |
| v1.3 functions | 77 | 1.154 | 1.706 |
| v1.4 functions | 77 | 1.056 | 1.600 |
| v1.4 class | 76 | 1.061 | 1.613 |

The interpreter was faster on this example. Class and function implementations within v1.4 differed by less than 1% on each backend. The timings vary across runs. The compiler can reuse validation already performed on a read-only input when reading its fields.

Times are medians of 12 samples per variant on the development PC with the order rotated and reversed. The interpreter uses `bench` for at least 300 ms per sample. The native harness compiles each release's exported Rust project, replaces its CLI with [the same driver](cart_driver.rs), checks the result 100 times, then measures batches for at least 150 ms per sample. Both pass in a pre-parsed JSON value. Startup, compilation, text parsing and printing are outside the timed loops.

[Token counts and interpreter samples](results.json) and [native samples](native.json) contain the raw timings in nanoseconds. The [independent check](verify.py) also compared 1,007 inputs between v1.4 native and interpreter builds, including 101 errors. The v1.3 compatibility run matched 2,191 replies across 16 programs.

## Token usage

| Text | o200k_base | cl100k_base |
| --- | ---: | ---: |
| 66 unchanged example and library files, v1.3 | 1,686 | 1,685 |
| Same files, v1.4 | 1,686 | 1,685 |
| Core guide, either release | 201 | 201 |
| Optional classes guide | 105 | 105 |
| All guides, v1.3 | 1,035 | 1,033 |
| All guides, v1.4 | 1,150 | 1,148 |

Both releases produced identical packed text for each existing file. Counts sum individual files after `pack` with final newlines removed. The class program's main file takes 25 tokens including its import, versus 24 for the old main function alone. The combined two-file example saves one token. The full guide also includes an expanded explanation of imports. Tokenization, retries, tool requests, file names and model response time affect actual AI costs. No model calls were used for this test.

## Other programs

The separate [numeric benchmark](../v12/README.md) measured v1.4 native medians of 6.71 µs for positive sum, 7.00 µs for filtered squares and 10.12 µs for dot product. Handwritten Rust in the same run measured 6.93, 6.90 and 11.66 µs. See the [nine-round samples](../v12/v14.json). These are 10,000-element calculations and timings only apply to the tested inputs.

## Reproduce on Windows

From the project root, point `$old` to a clean extracted v1.3 release. The first script needs Python with tiktoken and its tokenizer dictionaries. The native comparison needs a Rust toolchain and cached dependencies. The native and interpreter scripts print JSON to standard output.

```powershell
$old = "target/portable-v13"
python benchmarks/v14/measure.py $old
python -I -B benchmarks/v14/native.py $old
python -I -B benchmarks/v14/verify.py
python -I -B benchmarks/v09/compatibility.py --baseline "$old/aicode.exe"
.\benchmarks\v12\run.ps1 -Name numeric14 -Output local14.json
```
