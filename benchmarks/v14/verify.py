"""Compare the two-file example with an independent oracle and the native build."""
import json
from pathlib import Path
import random
import subprocess
import sys

root = Path(__file__).resolve().parents[2]
ext = ".exe" if sys.platform == "win32" else ""
cart = root / "examples/cart"
cases = json.loads((cart / "cases.json").read_bytes())
rng = random.Random(140)
for _ in range(1000):
    price, qty = rng.randrange(-100, 2500), rng.randrange(-10, 125)
    case = {"input": {"price": price, "qty": qty}}
    if min(price, qty) < 0:
        case["error"] = "assertion"
    else:
        case["expect"] = price * qty
    cases.append(case)

def execute(command):
    lines = b"".join(json.dumps(case["input"]).encode() + b"\n" for case in cases)
    result = subprocess.run(command, input=lines, stdout=subprocess.PIPE, timeout=45)
    assert result.returncode == 1, result.returncode
    rows = [json.loads(line) for line in result.stdout.splitlines()]
    for case, row in zip(cases, rows, strict=True):
        if "error" in case:
            assert not row["ok"] and row["error"]["code"] == case["error"], (row, case)
        else:
            assert row == {"ok": True, "result": case["expect"]}, (row, case)
    return rows

vm = execute([root / ("aicode" + ext), "batch", cart])
native = execute([root / ("cart" + ext)])
assert vm == native
print(f"Cart passed {len(vm)} interpreter/native comparisons, including {sum(not r['ok'] for r in vm)} errors.")
