"""Run after cargo build --release. Requires the optional tiktoken package."""
import json
from pathlib import Path
import subprocess
import sys

import tiktoken

root = Path(__file__).resolve().parents[1]
exe = Path(sys.argv[1]) if len(sys.argv) > 1 else root / "target/release/aicode"
if sys.platform == "win32" and not exe.suffix:
    exe = exe.with_suffix(".exe")
examples = root / "examples"
enc = [tiktoken.get_encoding(name) for name in ("o200k_base", "cl100k_base")]


def read(path):
    return path.read_text(encoding="utf-8").strip()


def counts(text):
    return [len(e.encode_ordinary(text)) for e in enc]


def command(*args):
    return subprocess.check_output([exe, *args], text=True, encoding="utf-8").strip()


def row(label, *texts):
    print(f"{label:24}", *("/".join(map(str, counts(text))).rjust(11) for text in texts))


print("Tokens: o200k_base/cl100k_base")
print(f"{'function':24} {'file':>11} {'one line':>11} {'Rust':>11} {'Python':>11}")
python = {
    "positive": "def positive(xs):return sum(x for x in xs if x>0)",
    "squares": "def squares(xs,low):return sum(x*x for x in xs if x>=low)",
    "clamp": "def clamp(xs,low,high):assert low<=high;return [min(high,max(low,x)) for x in xs]",
    "factorial": "def factorial(n):assert n>=0;return math.prod(range(1,n+1))",
    "dot": "def dot(a,b):assert len(a)==len(b);return sum(x*y for x,y in zip(a,b))",
}
totals = [[], [], [], []]
for line in read(root / "benchmarks/reference.rs").splitlines():
    if not line.startswith("pub fn "):
        continue
    name = line.split("(")[0].split()[-1]
    path = examples / (name + ".ai")
    command("check", path)
    text = read(path)
    compact = command("pack", path)
    sources = text, compact, line.removeprefix("pub "), python[name]
    row(name, *sources)
    for column, code in zip(totals, sources):
        column.append(counts(code))
print(f"{'sum of separate files':24}", *("/".join(map(str, map(sum, zip(*col)))).rjust(11) for col in totals))
print()
program = json.loads(read(examples / "positive.json"))
row("positive minified JSON", json.dumps(program, separators=(",", ":")))
row("compact guide", command("guide"))
order = examples / "order"
row("order source", "\n".join(read(p) for p in sorted(order.glob("*.ai"))))
row("order signatures", command("api", order))
row("shipping only", read(order / "shipping.ai"))
row("shipping context", command("context", order, "shipping"))
row("order packed", "\n".join(command("pack", p) for p in sorted(order.glob("*.ai"))))
scores = examples / "scores"
row("scores packed", "\n".join(command("pack", p) for p in sorted(scores.glob("*.ai"))))
row("report context", command("context", scores, "report"))
row("name context", command("context", scores, "display"))
