"""Local session replay. No model calls. The v0.5 fixture supplies 993 functions."""
import argparse
import json
from pathlib import Path
import runpy
from statistics import median
import subprocess
from tempfile import TemporaryDirectory
from time import perf_counter_ns

ROOT = Path(__file__).resolve().parents[2]
SHARED = runpy.run_path(str(ROOT / "benchmarks/v05/project.py"))
CLI, ENCODINGS = SHARED["CLI"], SHARED["ENC"]
encode, equal = SHARED["encode"], SHARED["check"]
GROUPS, EDITS, ROUNDS = 90, 40, 5


def case(price, units, extra):
    gross = price * units
    return {
        "input": {"price": price, "units": units, "extra": extra},
        "expect": sum(gross * (100 - extra - i % 17) // 100 for i in range(GROUPS * 10)),
    }


def messages(cases, checked):
    before, after = "add extra 0", "add 0 extra"
    for _ in range(EDITS):
        patch = {"patch": {"rule000": [before, after]}}
        if checked:
            yield [encode(patch)]
        else:
            requests = [{"run": "main", **test} for test in cases]
            requests[0].update(patch)
            yield [encode(request) for request in requests]
        before, after = after, before


def replay(exe, folder, requests, cases, checked):
    args = [exe, "session", folder]
    if checked:
        args.append("--test")
    times, replies = [], []
    with subprocess.Popen(args, text=True, encoding="utf-8", stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE) as proc:
        def ask(line):
            proc.stdin.write(line + "\n")
            proc.stdin.flush()
            reply = proc.stdout.readline()
            if not reply:
                raise RuntimeError("No reply")
            return reply.rstrip("\r\n")

        # Compile the project and warm up every input before timing.
        for test in cases:
            answer = json.loads(ask(encode({"run": "main", **test})))
            equal(answer, {"ok": True, "result": {"value": test["expect"]}})
        for group in requests:
            start = perf_counter_ns()
            answers = [ask(line) for line in group]
            times.append(perf_counter_ns() - start)
            for i, answer in enumerate(answers):
                want = {"passed": len(cases)} if checked else {"value": cases[i]["expect"]}
                if i == 0:
                    want["rebuilt"] = 3
                equal(json.loads(answer), {"ok": True, "result": want})
            replies.extend(answers)
        proc.stdin.close()
        equal(proc.wait(timeout=15), 0)
    return times, replies


def measure(folder, baseline, cases):
    (folder / "cases.json").write_text(encode(cases), encoding="utf-8")
    versions = {"v09": baseline, "v10": CLI}
    requests = {k: list(messages(cases, k == "v10")) for k in versions}
    samples = {k: [] for k in versions}
    replies = {}
    for n in range(ROUNDS):
        order = list(versions)
        if n % 2:
            order.reverse()
        for k in order:
            times, answers = replay(versions[k], folder, requests[k], cases, k == "v10")
            samples[k].extend(times)
            if k in replies:
                equal(answers, replies[k])
            replies[k] = answers

    report = {"cases": len(cases)}
    for k in versions:
        lines = [line for group in requests[k] for line in group]
        row = {"requests": len(lines), "samples_ns": samples[k],
               "median_ms": round(median(samples[k]) / 1e6, 5)}
        for enc in ENCODINGS:
            def count(lines):
                return sum(len(enc.encode_ordinary(line)) for line in lines)
            row[enc.name] = {
                "requests": count(lines),
                "responses": count(replies[k]),
                "suite_once": count([encode(cases)]) if k == "v10" else 0,
            }
        report[k] = row
        print(len(cases), "cases", k, row["median_ms"], "ms", row["o200k_base"], flush=True)
    return report


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--output", type=Path)
    opts = parser.parse_args()
    baseline = opts.baseline.resolve()
    files = SHARED["generate"](GROUPS)
    versions = [subprocess.check_output([exe, "--version"], encoding="utf-8").strip()
                for exe in (baseline, CLI)]
    report = {"versions": versions, "functions": len(files), "edits": EDITS, "rounds": ROUNDS}
    (ROOT / "target").mkdir(exist_ok=True)
    with TemporaryDirectory(dir=ROOT / "target") as temp:
        folder = Path(temp)
        for name, src in files.items():
            (folder / (name + ".ai")).write_text(src, encoding="utf-8")
        tests = [case(1250, 3, 2), case(0, 4, 0), case(999, 1, 5), case(175, 2, 7)]
        report["workloads"] = [measure(folder, baseline, tests[:n]) for n in (1, 4)]
    if opts.output:
        opts.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
