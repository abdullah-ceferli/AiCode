"""Run in a Python environment with tiktoken. Pass the extracted v1.3 directory."""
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

assert cli(before, "--version") == "AICode 1.3.0"
assert cli(after, "--version") == "AICode 1.4.0"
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
baseline = here / "functions.ai"
cart = root / "examples/cart"
source = packed(before, baseline)
assert source == packed(after, baseline)
for binary, path in ((before, baseline), (after, baseline), (after, cart)):
    assert json.loads(cli(binary, "test", path, cart / "cases.json"))["passed"] == 7

tokens = {
    "encodings": [enc.name for enc in encodings],
    "shared_files": len(legacy),
    "shared_v13": count(*a),
    "shared_v14": count(*b),
    "guide_both": count(cli(after, "guide")),
    "guide_all_v13": count(cli(before, "guide", "all")),
    "guide_all_v14": count(cli(after, "guide", "all")),
    "classes_guide": count(cli(after, "guide", "classes")),
    "v13_cart_functions": count(source),
    "v14_cart_class": count(*(packed(after, path) for path in sorted(cart.glob("*.ai")))),
    "v13_cart_main": count("fn main " + source.split("fn main ")[-1]),
    "v14_cart_main": count(packed(after, cart / "main.ai")),
}
print(tokens, file=sys.stderr)

def bench(binary, path):
    row = json.loads(cli(binary, "bench", path, '{"price":250,"qty":3}'))
    assert row["result"] == 750
    return row["ns_per_run"]

tests = [(before, baseline), (after, baseline), (after, cart)]
samples = [[] for _ in tests]
# Balance every position in the rotation and both forward and reverse orders.
for turn in range(12):
    for i in range(3):
        j = (turn + (i if turn % 2 == 0 else -i)) % 3
        samples[j].append(bench(*tests[j]))
runtime = {"columns": ["v1.3 functions", "v1.4 functions", "v1.4 class"],
           "median_ns": [statistics.median(r) for r in samples], "samples_ns": samples}
print(runtime["median_ns"], file=sys.stderr)
print(json.dumps({"tokens": tokens, "cart_vm": runtime}, indent=2))
