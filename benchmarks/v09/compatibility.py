"""Compare complete batch replies, error paths and exit status with an older AICode."""
import argparse
import json
from pathlib import Path
import random
import subprocess
import sys
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[2]
CLI = ROOT / ("aicode.exe" if sys.platform == "win32" else "aicode")


def cases(folder):
    rng = random.Random(90210)
    rows = [[rng.randrange(-12, 13) for _ in range(i % 57)] for i in range(125)]
    edge = [[], [0], [1, -1], [2**63 - 1, 1], [-(2**63), -1],
            [2**53 + 1], [2**63], [1e308, 1e308], [1e20, 1, -1e20],
            [None], [False], ["1"], [1, 2, 3.25]]
    formulas = [
        "ints xs return sum xs",
        "ints xs return prod xs",
        "floats xs return sum xs",
        "floats xs return prod xs",
        "ints xs return sum map xs v mul v v",
        "ints xs return sum filter xs v lt v 3",
        "ints xs return sum map filter xs v ne v 1 v mul v v",
        "ints xs return sum map filter xs v ge v 2 v sub 10 v",
        "ints xs return map xs x sum filter xs v ge v x",
        "bools xs return count xs x x",
    ]
    for i, code in enumerate(formulas):
        path = folder / f"test{i}.ai"
        path.write_text(code, encoding="utf-8")
        data = rows
        if code.startswith("bools"):
            data = [[v < 0 for v in row] for row in rows]
        if code.startswith("floats"):
            data = [[v / 7 for v in row] for row in rows]
        yield path, [{"xs": xs} for xs in edge + data]
    examples = ROOT / "examples"
    yield examples / "dot.ai", [{"a": xs, "b": xs[::-1]} for xs in edge + rows]
    yield examples / "rolling.ai", [{"xs": xs, "width": i % 6} for i, xs in enumerate(rows)]
    yield examples / "summary.ai", [{"xs": xs} for xs in rows]
    yield examples / "order", [{"prices": xs, "percent": 10} for xs in rows]
    yield examples / "tiers", [{"price": i * 5 - 50} for i in range(len(rows))]
    yield examples / "insights", [{"rows": [{"city": "Tbilisi", "score": n} for n in xs]} for xs in rows]


def run(exe, path, inputs):
    proc = subprocess.run([exe, "batch", path], input=inputs, stdout=subprocess.PIPE, timeout=30)
    replies = proc.stdout.splitlines()
    if len(replies) != inputs.count(b"\n"):
        raise RuntimeError(f"Unexpected number of replies from {exe} on {path.name}")
    if not any(json.loads(line)["ok"] for line in replies):
        raise RuntimeError(f"All inputs failed for {path.name}")
    return proc.returncode, replies


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--baseline", type=Path, required=True)
    old = parser.parse_args().baseline.resolve()
    (ROOT / "target").mkdir(exist_ok=True)
    total = errors = count = 0
    with TemporaryDirectory(dir=ROOT / "target") as tmp:
        for path, data in cases(Path(tmp)):
            lines = ["{", "{}", '{"xs":[],"xs":[]}'] + [json.dumps(row) for row in data]
            inputs = ("\n".join(lines) + "\n").encode()
            status, before = run(old, path, inputs)
            current, after = run(CLI, path, inputs)
            if status != current:
                raise RuntimeError(f"Exit status changed on {path.name}")
            for i, (a, b) in enumerate(zip(before, after)):
                if a != b:
                    raise RuntimeError(f"{path.name} row {i}: {a!r} != {b!r}")
                errors += int(not json.loads(a)["ok"])
            total += len(lines)
            count += 1
    print(f"Matched {total} replies across {count} programs, including {errors} errors.")


if __name__ == "__main__":
    main()
