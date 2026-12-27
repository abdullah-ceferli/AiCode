"""Build each release's own Rust export and alternate matched samples."""
import argparse
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import tempfile

here = Path(__file__).resolve().parent
root = here.parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("baseline", type=Path)
args = parser.parse_args()
old = args.baseline.resolve()
ext = ".exe" if sys.platform == "win32" else ""
cargo = ["cargo"]
if sys.platform == "win32" and shutil.which("rustup"):
    gnu = "stable-x86_64-pc-windows-gnu"
    if gnu in subprocess.check_output(["rustup", "toolchain", "list"], text=True):
        cargo.append("+" + gnu)
target = (root / "target").resolve()
target.mkdir(exist_ok=True)
cache = Path(os.environ.get("CARGO_TARGET_DIR", target)).resolve()

def build(path, base, source):
    compiler = base / ("aicode" + ext)
    subprocess.run([compiler, "export", source, path], check=True, stdout=subprocess.PIPE)
    shutil.copyfile(here / "cart_driver.rs", path / "src/main.rs")
    subprocess.run([*cargo, "build", "--release", "--offline", "--locked", "--target-dir", cache],
                   cwd=path, check=True)
    return shutil.copyfile(cache / "release" / ("aicode-native" + ext), path / ("bench" + ext))

with tempfile.TemporaryDirectory(dir=target) as tmp:
    folder = Path(tmp)
    binaries = [
        build(folder/"old", old, here / "functions.ai"),
        build(folder/"new", root, here / "functions.ai"),
        build(folder/"class", root, root / "examples/cart"),
    ]
    samples = [[], [], []]
    for turn in range(12):
        for i in range(3):
            j = (turn + (i if turn % 2 == 0 else -i)) % 3
            samples[j].append(float(subprocess.check_output([binaries[j]], timeout=15)))
medians = [statistics.median(row) for row in samples]
print(medians, file=sys.stderr)
print(json.dumps({"columns": ["v1.3 functions", "v1.4 functions", "v1.4 class"],
                  "median_ns": medians, "samples_ns": samples}, indent=2))
