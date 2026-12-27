# AICode 0.8 measurements

[Recorded samples](results.json) compare the Windows x64 0.7.0 and 0.8.0 release binaries. All calculations ran locally. No AI model was timed.

## Context and edit tokens

Both tiktoken encodings, `o200k_base` and `cl100k_base`, gave the same counts for the contexts. Each tool response includes complete packed functions and direct dependency signatures. The test checks that each shared template reconstructs the exact original words.

| Requested functions | focus | brief | Reduction |
| --- | ---: | ---: | ---: |
| 4 similar pricing rules | 107 | 59 | 44.9% |
| 16 similar pricing rules | 383 | 131 | 65.8% |
| 4 different functions from examples/order | 94 | 90 | 4.3% |

These counts omit command text, final newlines, the task and the guide. A repeated template helps most when the source functions have the same shape. The compiler compares bytes when choosing a template. Token counts can vary by tokenizer and source.

For each project, 40 requests changed the one numeric rate in a pricing rule from 0 through 40. The following totals include the JSON envelope, function name, new code, test inputs and expected result. They exclude the reply, which has the same data in each mode.

| Encoding | Complete body | One-word patch | Reduction |
| --- | ---: | ---: | ---: |
| o200k_base | 1,760 | 1,440 | 18.2% |
| cl100k_base | 1,720 | 1,440 | 16.3% |

This task favors patches. A long unique match or a replacement of most of a function can cost more than a body edit.

## Local time to check an edit

| Project | v0.7 body | v0.8 body | v0.8 patch |
| --- | ---: | ---: | ---: |
| 333 functions | 0.460 ms | 0.278 ms | 0.256 ms |
| 993 functions | 1.089 ms | 0.584 ms | 0.615 ms |

The numbers are medians of 40 rounds per mode, after an initial successful run. The benchmark rotates the order of three open sessions each round. Each timed interval starts with sending prepared JSON and stops after reading a complete reply through pipes. Startup, generation, token counting and writing files are excluded. Each edit rebuilt three functions. The benchmark compared all 240 results with a separate pricing formula.

Checking the same body took 39.5% less time on the smaller fixture and 46.4% less on the larger one. Patches reduced the number of tokens in both cases. The patch took slightly longer than a body on the larger project. Results depend on project structure, workload and machine load.

## Reproduce

Use Python with tiktoken 0.14.0 and its encoding data. The first run may download tokenizer data. From the release directory, run the following command to measure 0.8 alone.

```powershell
python -I -B benchmarks/v08/measure.py --output results-local.json
```

Add `--baseline PATH_TO_V07_EXE` to compare with 0.7. Use `--repeats N` for 1 to 80 rounds. The script reuses [the v0.5 project generator](../v05/project.py).
