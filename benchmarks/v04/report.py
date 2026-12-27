"""Recount code tokens and summarize the recorded trial. Does not call a model."""
from pathlib import Path
import json
from statistics import median

import tiktoken

here = Path(__file__).resolve().parent
read = lambda file: (here / file).read_text(encoding="utf-8").strip()
times = json.loads(read("times.json"))
tasks = json.loads(read("tasks.json"))
encoders = [tiktoken.get_encoding(name) for name in ("o200k_base", "cl100k_base")]


def tokens(source):
    return [len(e.encode_ordinary(source)) for e in encoders]


def score(name, ext):
    attempts = [a for a in times if a["name"] == name and a["ext"] == ext]
    assert attempts[-1]["pass"]
    counts = tokens(read(f"{name}.{ext}"))
    draft = sum(a["draft_ms"] - a["start_ms"] for a in attempts)
    checked = sum(a["checked_ms"] - a["start_ms"] for a in attempts)
    return counts + [draft, checked]


print("Columns per language: o200k_base, cl100k_base, draft ms, through validation ms")
totals = {}
for ext in ("ai", "py"):
    rows = []
    for task in tasks:
        result = score(task["name"], ext)
        rows.append(result)
        print(f"{task['name']}.{ext}", *result)
    totals[ext] = list(map(sum, zip(*rows)))
    print("Total", ext, *totals[ext])
    print("Median (ms) through validation", median(row[-1] for row in rows))
print("AICode change from Python (%)", *(round(100*(a/p-1), 2) for a,p in zip(totals["ai"], totals["py"])))
print("AICode guide only", *tokens(read("../../PROMPT.md")))
