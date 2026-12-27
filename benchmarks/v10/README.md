# Checked sessions on a 993-function project

[Recorded samples](results.json) compare Windows x64 release binaries for AICode 0.9.0 and 1.0.0. The [replay script](measure.py) uses the existing v0.5 pricing project generator. This is an offline measurement of the compiler and its JSON protocol. It does not time a model or assess generated code.

## Results

Each row covers 40 prepared edits in one open session. The time is for one edit including all its checks.

| Checks per edit | Version | Requests | Request tokens | Response tokens | Suite text once | Median time |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | 0.9 | 40 | 1,680 | 720 | 0 | 0.470 ms |
| 1 | 1.0 | 40 | 680 | 640 | 23 | 0.464 ms |
| 4 | 0.9 | 160 | 4,520 | 2,120 | 0 | 1.121 ms |
| 4 | 1.0 | 40 | 680 | 640 | 79 | 0.975 ms |

With four checks per edit, the measured request traffic fell by 85.0%. Counting the 79 tokens to supply the suite once gives 759 tokens, a reduction of 83.2%. Median time to check an edit dropped by 13.0%. With one check, the timing difference was only 0.006 ms. Local timing varies with system load and hardware.

## What was measured

- Every edit swaps the equivalent expressions `add extra 0` and `add 0 extra` in one rule. Three functions are rebuilt. The same main function is evaluated on the same inputs in each version. Python independently calculates the expected totals.
- v0.9 receives the first check with the edit and each additional check as a separate request. A failed later check in that workflow would require a separate undo. v1.0 loads the suite once and verifies all cases before accepting an edit. The timed sequence contains only successful edits. The Rust tests cover failures and rollback separately.
- Each condition runs five times with alternating version order, for 200 samples per median. Timing starts with the first prepared request and ends after reading the final response for that edit. It includes local pipe traffic, compilation of the change, execution and reply serialization. It excludes process startup, loading the project and cases, warmup, and Python result validation.
- Both `o200k_base` and `cl100k_base` in tiktoken 0.14.0 gave the displayed counts. Each compact JSON line is counted separately without its newline. Shell commands, task instructions, model prompts, tool wrappers and any source context are excluded. The suite text column gives the extra cost if the suite must be authored once.
- A saved suite is useful for repeated checks with fixed expectations. When the intended behavior changes, update those expectations and start a new session. A host that already stores test inputs outside the model context may see a smaller token saving.

## Reproduce

Use Python with tiktoken and both tokenizer dictionaries available. The first tokenizer setup may need a download. The separate compatibility check only uses the Python standard library.

```powershell
$old = 'D:\path\to\v0.9\aicode.exe'
python -I -B benchmarks/v10/measure.py --baseline $old --output target/session-timings.json
python -I -B benchmarks/v09/compatibility.py --baseline $old
```

The v0.9 compatibility script also matched 2,191 batch replies across 16 programs, including 317 expected errors. The release passed 97 Rust tests and all 27 embedded checks. These tests overlap in coverage.
