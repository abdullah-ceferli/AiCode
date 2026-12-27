# AICode team coordinator

This optional Windows helper divides a job between two NVIDIA-hosted models. You or Codex write the plan, review the replies and decide what goes into the project. The helper runs once per command. It does not need an open Claude Code chat.

## Try it

From the AICode project directory, run the first command to preview the exact messages or the second for an offline demonstration.

```powershell
.\team.ps1
.\team.ps1 -Demo
```

The demo uses the checked-in [rolling function](../examples/rolling.ai) and [test cases](../examples/rolling.cases.json). It sends no requests. Demo reports are marked `offline-demo`. The example computes sums for each consecutive window. With a width of 2, the input `[4, -1, 3]` gives `[3, 2]`.

## Run a live job

The live mode uses the existing Claude + Free AI API installation, its configured Python runtime and its local LiteLLM gateway. It requires a working NVIDIA route and provider quota for each selected model. The launcher profile is read from `%LOCALAPPDATA%\ClaudeFreeAI\runtime\runtime.json` or the launcher's `CFA_DATA_DIR` override.

```powershell
.\team.ps1 -Run
```

The bundled [plan](rolling.json) asks Nemotron to implement the function and Kimi to design tests independently. Four additional checks stay local. To submit only one task, use `-Only nemotron` or `-Only kimi`. Preview the selection by omitting `-Run`.

```powershell
.\team.ps1 -Plan .\team\rolling.json -Only kimi
.\team.ps1 -Plan .\team\rolling.json -Only kimi -Run
```

Each command stages its own outputs under `.aicode-team\<run-id>\`. The terminal prints progress, `status.json` records completed workers and `report.json` includes verification results and token counts when reported. If one task fails, the other result is kept. The coordinator makes one request per selected worker and never substitutes a different model. A provider timeout or 404 is a failed job. The offline examples are never substituted for cloud replies.

## Write a plan

Make a copy of `rolling.json` or use the following structure. The shared `goal` goes to each selected worker. Each worker receives only its own `task` and the output instructions. For an AICode job, the coordinator also sends [the compact guide](../PROMPT.md). Include any required source excerpt in the task. No conversation history, project tree or arbitrary file attachments are read into the prompt.

```json
{
  "goal": "Work with a single input named n of type int. Compute its absolute value. Overflow is an error.",
  "nemotron": {"kind": "aicode", "task": "Write one compact function."},
  "kimi": {"kind": "cases", "task": "Test positive, negative, zero and the smallest signed 64-bit value."},
  "checks": [{"input":{"n":-7},"expect":7}]
}
```

- Remove a worker field to make a one-model plan. The only accepted names are `nemotron` and `kimi`. MiMo, Ollama, arbitrary URLs and replacement routes are excluded.
- `aicode` stages a compact function. The coordinator checks it with the bundled Rust executable against any local `checks` and generated `cases`. Without tests, it only checks compilation. A test run has a 15-second timeout.
- `cases` stages a JSON suite with 1 to 64 cases. A standalone suite receives format checks. Use `.\aicode.exe test examples/rolling.ai PATH_TO_CASES` to run it against an existing function.
- `rust` and `review` stage text for manual review. The helper never executes returned Rust, commands or scripts and never merges model responses. A successful job means the requested outputs arrived and any applicable checks passed.
- Optional `max_tokens` limits each reply to 128–4096 tokens, default 2048. Each prompt is limited to 24,000 characters. Short prompts and small tasks help control costs.

Review every preview before sending sensitive material. A simple pattern check catches some credential formats, but it cannot detect all private data. The launcher handles credentials and keeps its usual local logs. Staged files can contain project content and are excluded from the distribution archive.

## Verify without cloud access

Run `python -I -B -m unittest discover -s team -v` after building `aicode.exe`. The tests use mock workers, including a synchronization check for concurrent execution, and run the actual Rust verifier on example programs. The coordinator is separate from the AICode runtime. No additional Python packages are needed for previews, tests or the offline demo with Python 3.10+.
