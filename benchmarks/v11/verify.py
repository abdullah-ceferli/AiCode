"""Compare the v1.1 native demos and interpreter with Python on inputs and limits."""
import argparse
import json
import math
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
EXT = ".exe" if sys.platform == "win32" else ""
CLI = ROOT / ("aicode" + EXT)


def run(command, data):
    proc = subprocess.run(command, input=data, stdout=subprocess.PIPE, timeout=45)
    if proc.returncode != 1:
        raise RuntimeError(f"Expected a nonzero exit after invalid inputs: {proc.returncode}")
    return [json.loads(line) for line in proc.stdout.splitlines()]


def check(native, src, oracle):
    numbers = list(range(-5, 41)) + [1000, 2**63 - 1, 6]
    data = "".join(json.dumps({"n": n}) + "\n" for n in numbers).encode()
    vm = run([CLI, "batch", ROOT / "examples" / src], data)
    compiled = run([native], data)
    if len(vm) != len(numbers) or len(compiled) != len(numbers):
        raise RuntimeError("Missing batch response")
    for n, a, b in zip(numbers, vm, compiled):
        expected = oracle(n)
        if a != b:
            raise RuntimeError(f"Native mismatch at {n}: {a} != {b}")
        if isinstance(expected, str):
            if a["ok"] or a["error"]["code"] != expected:
                raise RuntimeError(f"Expected {expected} at {n}, got {a}")
        elif not a["ok"] or type(a["result"]) is not type(expected) or a["result"] != expected:
            raise RuntimeError(f"Expected {expected} at {n}, got {a}")
    print(f"{src} passed {len(vm)} interpreter/native comparisons")


def factorial(n):
    if n < 0:
        return "assertion"
    if n > 31:
        return "call_depth"
    if n > 20:
        return "overflow"
    return math.factorial(n)


def parity(n):
    if n < 0:
        return "assertion"
    if n > 30:
        return "call_depth"
    return n % 2 == 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--factorials", type=Path, default=ROOT / ("factorials" + EXT))
    parser.add_argument("--parity", type=Path, default=ROOT / ("parity" + EXT))
    args = parser.parse_args()
    check(args.factorials.resolve(), "factorials.ai", factorial)
    check(args.parity.resolve(), "parity", parity)
