"""Run the package workflow in a fresh workspace with no network access."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[2]
exe = root / ("aicode.exe" if sys.platform == "win32" else "aicode")
examples = root / "examples/registry"

def run(*args):
    result = subprocess.check_output([exe, *args], cwd=work, timeout=20)
    value = json.loads(result)
    assert value["ok"], value
    return value

with tempfile.TemporaryDirectory() as temp:
    work = Path(temp)
    shutil.copytree(examples / "prices", work / "prices")
    shutil.copytree(examples / "cart", work / "cart", ignore=shutil.ignore_patterns("aicode-packages"))
    registry = ["--registry", "local"]
    run(*registry, "publish", "prices", "prices")
    assert run(*registry, "--locked", "test", "cart")["passed"] == 3
    run("env", "cart", "trial")
    original = (work / "cart/aicode.lock").read_bytes()
    (work / "prices/total.ai").write_text("int price int qty return add 1 mul price qty\n", encoding="utf-8")
    run("version", "prices", "1.1.0")
    run(*registry, "publish", "prices", "prices")
    assert run(*registry, "search", "pri")["packages"]["prices"] == ["1.1.0", "1.0.0"]
    run(*registry, "--env", "trial", "update", "cart", "prices")
    (work / "local").rename(work / "offline")
    args = ["--locked", "run", "cart", '{"price":250,"qty":3}']
    assert run(*args)["result"] == 750
    assert run("--env", "trial", *args)["result"] == 751
    assert (work / "cart/aicode.lock").read_bytes() == original
    run("--env", "trial", "--locked", "export", "cart", "native")
    assert (work / "native/src/generated.rs").is_file()
print("Registry restore, isolated update, offline execution and native export passed.")
