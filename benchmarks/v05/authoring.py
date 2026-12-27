"""Replay the recorded body vs full edit trial and count the submitted code."""
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import runpy
import subprocess

HERE = Path(__file__).resolve().parent
fixture = runpy.run_path(str(HERE / "project.py"))
raw = json.loads((HERE / "authoring.json").read_text(encoding="utf-8"))
cases = {t["name"]: t["cases"] for t in raw["tasks"]}
files = fixture["generate"](30)
parent = fixture["ROOT"] / "target"
parent.mkdir(exist_ok=True)
with TemporaryDirectory(dir=parent) as tmp:
    for name, src in files.items():
        (Path(tmp) / (name+".ai")).write_text(src, encoding="utf-8")
    for mode in ("edit","body"):
        submitted = [row for row in raw["rows"] if row["mode"] == mode]
        counts = [fixture["tokens"](row["code"]) for row in submitted]
        elapsed = [sum(row[t] - row["start_ms"] for row in submitted)
                   for t in ("submitted_ms","checked_ms")]
        passed = 0
        for row in submitted:
            name = row["name"]
            lines = [{"run":name, **c} for c in cases[name]]
            lines[0][mode] = {name:row["code"]}
            data = "".join(fixture["encode"](line) + "\n" for line in lines)
            answers = subprocess.check_output([fixture["CLI"], "session", tmp], input=data,
                                              encoding="utf-8", timeout=30)
            for i,(line,case) in enumerate(zip(answers.splitlines(),cases[name],strict=True)):
                reply = json.loads(line)
                fixture["check"](reply["ok"], True)
                fixture["check"](reply["result"]["value"], case["expect"])
                if i==0:
                    fixture["check"](reply["result"]["rebuilt"],3)
                passed += 1
        print(mode, "passed", passed, "tokens", list(map(sum,zip(*counts))),
              "draft ms", elapsed[0], "through checks ms",elapsed[1])
