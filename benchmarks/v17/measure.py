"""Run in a Python environment with tiktoken. Pass the extracted v1.5 directory."""
import argparse
import json
from pathlib import Path
import statistics
import subprocess
import sys

import tiktoken

here = Path(__file__).resolve().parent
root = here.parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("baseline", type=Path)
args = parser.parse_args()
old = args.baseline.resolve()
exe = "aicode.exe" if sys.platform == "win32" else "aicode"
before, after = old / exe, root / exe

def cli(binary, *params):
    return subprocess.check_output([binary, *params], encoding="utf-8", timeout=30).strip()

assert cli(before, "--version") == "AICode 1.5.0"
assert cli(after, "--version") == "AICode 1.7.0"
encodings = [tiktoken.get_encoding(name) for name in ("o200k_base", "cl100k_base")]

def count(*texts):
    return [sum(len(enc.encode_ordinary(s)) for s in texts) for enc in encodings]

def packed(binary, path):
    return cli(binary, "pack", path)

legacy = sorted(path.relative_to(old) for sub in ("libraries", "examples")
                for path in (old / sub).rglob("*.ai"))
a = [packed(before, old / file) for file in legacy]
b = [packed(after, root / file) for file in legacy]
assert a == b and a
assert cli(before, "guide") == cli(after, "guide")
cart = root / "examples/cart"
pricing = root / "examples/pricing"
tokens = {
    "encodings": [enc.name for enc in encodings],
    "shared_files": len(legacy),
    "shared_v15": count(*a),
    "shared_v17": count(*b),
    "guide_both": count(cli(after, "guide")),
    "errors_guide": count(cli(after, "guide", "errors")),
    "async_guide": count(cli(after, "guide", "async")),
    "pricing": count(*(packed(after, path) for path in sorted(pricing.glob("*.ai")))),
}
print(tokens, file=sys.stderr)

def bench(binary, path, payload, expected):
    row = json.loads(cli(binary, "bench", path, json.dumps(payload)))
    assert row["result"] == expected
    return row["ns_per_run"]

item = {"price": 250, "qty": 3}
tests = [(before, old / "examples/cart", item, 750), (after, cart, item, 750),
         (after, pricing, dict(item, deal=True), {"label": "Two for one", "total": 500})]
samples = [[] for _ in tests]
# Rotate test order to balance first and last positions.
for turn in range(12):
    for i in range(3):
        j = (turn + (i if turn % 2 == 0 else -i)) % 3
        samples[j].append(bench(*tests[j]))
runtime = {"columns": ["v1.5 cart", "v1.7 cart", "v1.7 pricing"],
           "median_ns": [statistics.median(r) for r in samples], "samples_ns": samples}
print(runtime["median_ns"], file=sys.stderr)
print(json.dumps({"tokens": tokens, "vm": runtime}, indent=2))
