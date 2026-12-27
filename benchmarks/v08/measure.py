"""Token counts and local edit/validation latency. No inference or model API."""
import argparse
from contextlib import ExitStack
import json
from pathlib import Path
import runpy
from statistics import median
import subprocess
from tempfile import TemporaryDirectory
from time import perf_counter_ns

ROOT = Path(__file__).resolve().parents[2]
# Reuse the independent pricing formula, project generator and encodings from v0.5.
shared = runpy.run_path(str(ROOT / "benchmarks/v05/project.py"))
CLI, ARGS = shared["CLI"], shared["ARGS"]
encode, tokens, check = shared["encode"], shared["tokens"], shared["check"]
command, expected = shared["command"], shared["expected"]


def exchange(process, message):
    start = perf_counter_ns()
    process.stdin.write(message + "\n")
    process.stdin.flush()
    reply = process.stdout.readline()
    elapsed_ms = (perf_counter_ns() - start) / 1e6
    return json.loads(reply), round(elapsed_ms, 5)


def counts(folder, names, baseline):
    focus = command(CLI, "focus", folder, *names)
    brief = command(CLI, "brief", folder, *names)
    if baseline:
        check(command(baseline, "focus", folder, *names), focus)
    return {"focus": tokens(focus), "brief": tokens(brief)}


def measure(folder, groups, baseline, repeats):
    files = shared["generate"](groups)
    for name, src in files.items():
        (folder / (name + ".ai")).write_text(src, encoding="utf-8")
    contexts = {}
    for n in (4, 16):
        names = [f"rule{i:03}" for i in range(n)]
        contexts[str(n)] = counts(folder, names, baseline)
        # Check the template really contains all selected code, not a shorter summary.
        brief = command(CLI, "brief", folder, *names).splitlines()
        template = brief[0].removeprefix("@ ").removesuffix(" -> int")
        for i, name in enumerate(names):
            colon, key, arg = brief[i + 1].split()
            check((colon, key), (":", name))
            check(template.replace("?", arg), files[name])
        check(brief[n+1:], ["gross int price int units -> int", "net int amount int rate -> int"])
    modes = {"v08_body": CLI, "v08_patch": CLI}
    if baseline:
        modes["baseline_body"] = baseline
    samples = {mode: [] for mode in modes}
    totals = {mode: [0, 0] for mode in modes}
    with ExitStack() as stack:
        sessions = {}
        for mode, exe in modes.items():
            proc = stack.enter_context(subprocess.Popen(
                [exe, "session", folder], text=True, encoding="utf-8",
                stdin=subprocess.PIPE, stdout=subprocess.PIPE))
            sessions[mode] = proc
            first, _ = exchange(proc, encode({"run": "main", "input": ARGS}))
            check(first, {"ok": True, "result": {"value": expected(groups, 0)}})
        order = list(modes)
        for i in range(1, repeats + 1):
            # Every session sees the identical change and independently calculated test.
            want = expected(groups, i)
            for mode in order:
                request = ({"patch": {"rule000": [str(i-1), str(i)]}}
                           if mode.endswith("patch") else {"body": {"rule000": shared["body"](i)}})
                request.update(run="main", input=ARGS, expect=want)
                message = encode(request)
                reply, ms = exchange(sessions[mode], message)
                check(reply, {"ok": True, "result": {"rebuilt": 3, "value": want}})
                totals[mode] = [a + b for a, b in zip(totals[mode], tokens(message))]
                samples[mode].append(ms)
            order = order[1:] + order[:1]
        for proc in sessions.values():
            proc.stdin.close()
            check(proc.wait(timeout=15), 0)
    return {"functions": len(files), "context_tokens": contexts, "request_tokens": totals,
            "median_ms": {mode: round(median(xs), 5) for mode, xs in samples.items()},
            "samples_ms": samples}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--baseline", type=Path, help="Optional v0.7 release executable")
    parser.add_argument("--repeats", type=int, choices=range(1, 81), default=40)
    parser.add_argument("--output", type=Path)
    options = parser.parse_args()
    baseline = options.baseline.resolve() if options.baseline else None
    report = {"version": command(CLI, "--version"),
              "baseline": command(baseline, "--version") if baseline else None,
              "tokenizers": [enc.name for enc in shared["ENC"]],
              "repeats": options.repeats, "projects": []}
    report["order_example"] = counts(ROOT / "examples/order", ["main", "subtotal", "discount", "shipping"], baseline)
    (ROOT / "target").mkdir(exist_ok=True)
    for groups in (30, 90):
        with TemporaryDirectory(dir=ROOT / "target") as folder:
            report["projects"].append(measure(Path(folder), groups, baseline, options.repeats))
    result = json.dumps(report, indent=2)
    if options.output:
        options.output.write_text(result + "\n", encoding="utf-8")
    else:
        print(result)


if __name__ == "__main__":
    main()
