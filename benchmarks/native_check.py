"""Compare the compiled rolling example, the interpreter and a simple independent calculation."""
from pathlib import Path
import json
import random
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
EXE = ".exe" if sys.platform == "win32" else ""
CLI = ROOT / ("aicode" + EXE)
NATIVE = Path(sys.argv[1]).resolve() if len(sys.argv) == 2 else ROOT / ("rolling" + EXE)
rng = random.Random(427)
cases = []
expected = []
for _ in range(1000):
    xs = [rng.randint(-100, 100) for _ in range(rng.randint(0, 90))]
    width = rng.randint(1, len(xs) + 5)
    cases.append({"xs": xs, "width": width})
    expected.append([sum(xs[i:i+width]) for i in range(len(xs) - width + 1)])

lines = "".join(json.dumps(case) + "\n" for case in cases).encode()
for command in ([NATIVE], [CLI, "batch", ROOT / "examples/rolling.ai"]):
    output = subprocess.run(command, input=lines, stdout=subprocess.PIPE, check=True, timeout=45)
    results = [json.loads(line) for line in output.stdout.splitlines()]
    if len(results) != len(cases):
        raise RuntimeError(f"{command[0]} returned {len(results)} lines for {len(cases)} inputs")
    for i, (result, wanted) in enumerate(zip(results, expected)):
        if result != {"ok": True, "result": wanted}:
            raise RuntimeError(f"{command[0]} disagrees on case {i} with input {cases[i]}")
    print(f"{command[0].name} matched all {len(results)} reference calculations")
