"""Compare the shipment program in the VM and native code with independent expectations."""
import json
from pathlib import Path
import random
import subprocess
import sys

root = Path(__file__).resolve().parents[2]
ext = ".exe" if sys.platform == "win32" else ""
src = root / "examples/shipment.ai"
cases = json.loads(src.with_suffix(".cases.json").read_bytes())
rng = random.Random(130)
for i in range(1000):
    obj = {"id": rng.randrange(-100000, 100000), "state": rng.choice(["Ready", "Sent"]), "weight": rng.randrange(1, 101)}
    error = None
    if i % 10 == 0:
        obj["state"] = "sent"
        error = "variant"
    elif i % 10 == 1:
        del obj["id"]
        error = "field"
    elif i % 10 == 2:
        obj["id"] = False
        error = "input_type"
    elif i % 10 == 3:
        obj["weight"] = -1
        error = "assertion"
    row = {"input": {"parcel": obj}}
    if error:
        row["error"] = error
    else:
        row["expect"] = dict(obj, state="Sent")
    cases.append(row)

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

vm = execute([root / ("aicode" + ext), "batch", src])
native = execute([root / ("shipment" + ext)])
assert vm == native
print(f"Shipment passed {len(vm)} interpreter/native comparisons, including {sum(not r['ok'] for r in vm)} errors.")
