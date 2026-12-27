"""Verify the bundled solutions. Only run trusted Python files. No model calls."""
import json
import runpy
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
CLI = ROOT / ("aicode.exe" if sys.platform == "win32" else "aicode")
TASKS = json.loads((HERE / "tasks.json").read_text(encoding="utf-8"))


def same(a, b):
    if type(b) is list:
        return type(a) is list and len(a) == len(b) and all(map(same, a, b))
    if type(b) is dict:
        return type(a) is dict and a.keys() == b.keys() and all(same(a[k], b[k]) for k in b)
    if type(b) in (int, float):
        return type(a) in (int, float) and a == b
    return type(a) is type(b) and a == b


def verify(task, ext):
    path = HERE / (task["name"] + "." + ext)
    cases = task["cases"]
    inputs = [c["input"] for c in cases]
    if ext == "ai":
        data = "".join(json.dumps(i) + "\n" for i in inputs)
        p = subprocess.run([CLI, "batch", path], input=data, capture_output=True,
                           encoding="utf-8", timeout=15)
        if p.returncode:
            raise RuntimeError(p.stdout + p.stderr)
        answers = [json.loads(row)["result"] for row in p.stdout.splitlines()]
    else:
        fn = runpy.run_path(str(path))[task["name"]]
        answers = [fn(**i) for i in inputs]
    for index, (actual, case) in enumerate(zip(answers, cases, strict=True)):
        if not same(actual, case["expect"]):
            raise ValueError(f"{path.name} case {index}: got {actual!r}, expected {case['expect']!r}")
    print(f"{path.name} passed {len(cases)} cases")


if __name__ == "__main__":
    wanted = sys.argv[1:]
    jobs = [(t, ext) for t in TASKS for ext in ("ai", "py")
            if not wanted or wanted == [t["name"], ext]]
    if not jobs:
        raise SystemExit("Use check.py [task ai|py]")
    for job in jobs:
        verify(*job)
