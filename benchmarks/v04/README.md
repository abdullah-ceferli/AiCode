# AICode v0.4 coding trial

I wrote six short programs in both AICode and Python. Both versions of each program passed the four prewritten cases on their first attempt. The six AICode files used **11.9% fewer source tokens** in total. The observed time difference of **0.49 seconds across six tasks** is too small to establish a speed advantage.

| Task | AICode tokens | Python tokens | AICode seconds | Python seconds |
| --- | ---: | ---: | ---: | ---: |
| [calibrate](calibrate.ai) | 26 | [32](calibrate.py) | 3.298 | 3.378 |
| [labels](labels.ai) | 18 | [21](labels.py) | 2.688 | 2.957 |
| [enabled](enabled.ai) | 12 | [15](enabled.py) | 2.794 | 2.791 |
| [stock](stock.ai) | 25 | [27](stock.py) | 2.777 | 2.963 |
| [energy](energy.ai) | 24 | [23](energy.py) | 3.400 | 3.018 |
| [flags](flags.ai) | 13 | [16](flags.py) | 2.540 | 2.880 |
| **Total** | **118** | **134** | **17.497** | **17.987** |

### What the token counts cover

Both `o200k_base` and `cl100k_base` gave these counts using tiktoken 0.14.0. I counted each complete file separately after stripping outer whitespace. AICode uses the filename as the function name and declares input types. Python uses a named function with untyped parameters. The counts exclude task instructions, test cases, tool calls, hidden model tokens and replies.

The optional [AICode guide](../../PROMPT.md) costs 196 tokens on either tokenizer. Adding one copy to these six programs brings the AICode total to 314 tokens. If the model already knows Python, including that extra guide outweighs the 16-token source saving on this batch. These examples do not measure the cost of editing a large project.

### How I measured time

I used this single Codex session with no other models or model APIs. I prepared the [task descriptions and four cases per task](tasks.json) in advance. For each task the clock began when the local tool prepared the task prompt and ended when a new solution was saved and checked. Draft time ended when the tool received the completed source. It totaled 13.431 seconds for AICode and 13.919 for Python. The table includes saving, launching the local Python verifier, and running the cases. AICode used one batch process per solution. Python ran the corresponding function inside the verifier. These are wall-clock observations including model and tool latency. They do not measure isolated inference throughput or program runtime.

The first pass alternated AICode and Python in the order shown. The second pass switched languages for each task. I wrote the benchmark and knew both languages and the test cases. Prior solutions stayed in context, tasks were small, and there was only one trial per language per task. Small differences can be caused by scheduling, model response time and order. The timing used the first successful v0.4 release build before a follow-up optimization to list storage. The bundled programs were checked again on the final build.

### Recheck the results

From the repository root with `aicode.exe` and Python installed, run the following commands. The second uses the optional tiktoken package and its encoding data. The verifier executes the included Python examples, so use a trusted copy.

```powershell
python -I -B benchmarks/v04/check.py
python -I -B benchmarks/v04/report.py
```

The first command verifies all 48 results. The second recounts source tokens and summarizes the [recorded UTC timestamps](times.json) in milliseconds. Replaying the files cannot reproduce the original authoring time. To repeat the timing experiment, use fresh solutions and record new timestamps for each attempt.
