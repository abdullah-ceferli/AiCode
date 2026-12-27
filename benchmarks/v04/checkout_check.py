"""Compare checkout.ai and its native executable on 1,000 fixed-seed inputs."""
import json
from pathlib import Path
import random
import subprocess
import sys

root = Path(__file__).resolve().parents[2]
if len(sys.argv) != 2:
    raise SystemExit("Usage: checkout_check.py PATH_TO_NATIVE_CHECKOUT")
rng = random.Random(404)
keys = ["A", "tea", "", "☕", "a/b", 'x"y', "α", "2"]
lines, expected = [], []
for _ in range(1000):
    prices = {k: rng.randrange(16000) / 16 for k in keys}
    cart = rng.choices(keys, k=rng.randrange(64))
    lines.append(json.dumps({"prices": prices, "cart": cart}) + "\n")
    # All terms are exact binary fractions and totals fit the significand.
    expected.append(sum((prices[k] for k in cart), 0.0))

for cmd in ([Path(sys.argv[1]).resolve()], [root / "aicode.exe", "batch", root / "examples/checkout.ai"]):
    process = subprocess.run(cmd, input="".join(lines), encoding="utf-8", stdout=subprocess.PIPE,
                             timeout=60, check=True)
    for i, (line, want) in enumerate(zip(process.stdout.splitlines(), expected, strict=True)):
        got = json.loads(line)
        if got != {"ok": True, "result": want} or type(got["result"]) is not float:
            raise ValueError(f"{cmd[0]} failed case {i}, got {got}, expected {want}")
    print(f"{cmd[0].name} matched all {len(expected)} checkout results")
