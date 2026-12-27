# AICode 0.5 project benchmarks

I measured three parts of an edit on Windows x64. The first measures how much code a model needs to read. The second measures the delay between sending prepared code and seeing the result. The third includes my time writing new code in one Codex session.

## Context size

[The generator](project.py) makes a pricing project with a main function, groups of ten rules, and two shared functions. Each rule calls both helpers. All rules are reachable from main. Both tiktoken encodings, `o200k_base` and `cl100k_base`, gave the same counts for these inputs.

| Project | All packed sources with names | Four separate contexts | One focus request |
| --- | ---: | ---: | ---: |
| 113 functions | 3,006 | 179 | 107 |
| 333 functions | 8,946 | 179 | 107 |

`focus` saved **40.2%** compared with four separate `context` responses. It included the four selected bodies and each shared signature once. It omitted caller names, so use `context` when those names matter. The comparison counts CLI text without a final newline. It excludes the task, language guide and tool calls. The project has unusually regular dependencies. A selection with few shared calls may save less.

## Time to check a prepared edit

Each of 20 changes per project replaced one rule. I checked the entire calculation against a separate arithmetic formula. The session rebuilt the changed rule, its group and main. Each fresh-process run wrote the source file, started AICode, compiled the entire project and ran main. The order rotated across trials. The session sent a body and expectation to a running process and read the response through pipes. The table shows median elapsed milliseconds except for the single startup measurement.

| Project | Fresh 0.4 | Fresh 0.5 | 0.5 session startup and first run | 0.5 subsequent edits |
| --- | ---: | ---: | ---: | ---: |
| 113 functions | 17.09 | 17.15 | 17.13 | 0.39 |
| 333 functions | Above the 0.4 limit | 33.29 | 30.96 | 0.75 |

These times measure local validation including process and file overhead where applicable. The session keeps edits in memory. Saving an accepted edit to disk costs extra. Model generation time is excluded. See the [raw samples](results.json) for timings and complete request token totals.

## Timed authoring

I wrote six different rule changes on the 333-function fixture, once as a complete function and once as a body retaining the existing inputs. Each submission was checked against four fixed cases. I alternated which format came first, then switched formats for the second pass. All 48 comparisons passed on the first attempt.

| Six submissions | Code tokens | Draft time | Through validation |
| --- | ---: | ---: | ---: |
| Full functions | 125 | 15.274 s | 18.768 s |
| Bodies | 89 | 14.575 s | 18.049 s |

Retaining the input declarations saved **28.8% of source tokens** on these six functions. Both tokenizers agreed. The exact savings came from omitting the same three input declarations on each function. Counting full JSON requests including tests reduces the percentage. For instance, in the separate 333-function latency trial, 20 full requests took 1,000 tokens compared with 880 for body requests on `o200k_base`.

The clock began when the task was prepared for me and recorded submission when the tool received my source. The final timestamp includes local tool overhead and a fresh session process per submission for isolation. I knew the project and tests, and earlier solutions remained in context. The 0.72-second difference across six edits is too small to predict general AI coding speed. No other models or model APIs participated.

## Reproduce

Use Python with tiktoken 0.14.0 and the tokenizer data available. From the release directory run these commands.

```powershell
python -I -B benchmarks/v05/project.py
python -I -B benchmarks/v05/authoring.py
```

The first command generates temporary projects and times new edits. Pass `--baseline PATH_TO_OLD_EXE` to also measure 0.4 on the 113-function project. The second checks all recorded solutions, counts tokens and summarizes the original [tasks and timestamps](authoring.json). Replaying those solutions cannot recreate their writing time.
