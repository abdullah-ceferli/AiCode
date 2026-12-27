"""Compare compact edit context and checked feedback latency. No model calls."""
import argparse
import json
from pathlib import Path
from statistics import median
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import perf_counter_ns

import tiktoken


ROOT = Path(__file__).resolve().parents[2]
CLI = ROOT / ("aicode.exe" if sys.platform == "win32" else "aicode")
ENC = [tiktoken.get_encoding(name) for name in ("o200k_base", "cl100k_base")]
HEADER = "int price int units int extra "
ARGS = {"price": 1250, "units": 3, "extra": 2}
TARGETS = ["rule000", "rule001", "rule002", "rule003"]


def encode(obj):
    return json.dumps(obj, separators=(",", ":"))


def tokens(text):
    return [len(enc.encode_ordinary(text)) for enc in ENC]


def command(exe, *args):
    return subprocess.check_output([exe, *args], encoding="utf-8", timeout=30).strip()


def body(rate):
    return f"return call net call gross price units add extra {rate}"


def combine(names):
    layer = [f"call {name} price units extra" for name in names]
    while len(layer) > 1:
        layer = [f"add {layer[i]} {layer[i+1]}" if i+1 < len(layer) else layer[i]
                 for i in range(0, len(layer), 2)]
    return HEADER + "return " + layer[0]


def generate(groups):
    files = {
        "gross": "int price int units return mul price units",
        "net": "int amount int rate return div mul amount sub 100 rate 100",
    }
    for i in range(10 * groups):
        files[f"rule{i:03}"] = HEADER + body(i % 17)
    for g in range(groups):
        files[f"group{g:02}"] = combine(f"rule{i:03}" for i in range(g*10, g*10 + 10))
    files["main"] = combine(f"group{g:02}" for g in range(groups))
    return files


def expected(groups, first):
    gross = ARGS["price"] * ARGS["units"]
    return sum(gross * (100 - ARGS["extra"] - (i % 17 if i else first)) // 100
               for i in range(10 * groups))


def check(actual, want):
    if actual != want:
        raise ValueError(f"expected {want}, received {actual}")


def elapsed(start):
    return round((perf_counter_ns()-start)/1e6, 4)


def measure(folder, groups, baseline, repeats):
    files = generate(groups)
    for name, src in files.items():
        (folder / (name+".ai")).write_text(src, encoding="utf-8")
    full = "\n".join(f"{name}.ai {files[name]}" for name in sorted(files))
    contexts = "\n".join(command(CLI, "context", folder, name) for name in TARGETS)
    focus = command(CLI, "focus", folder, *TARGETS)
    if baseline:
        check("\n".join(command(baseline, "context", folder, name) for name in TARGETS), contexts)
    for name in TARGETS:
        if files[name] not in focus:
            raise ValueError("missing selected function")
    for dependency in ("gross int", "net int"):
        check(focus.count(dependency), 1)
    requests = [{"body": {"rule000": body(i)}, "run": "main", "input": ARGS,
                 "expect": expected(groups, i)} for i in range(1, repeats+1)]
    complete = [{"edit": {"rule000": HEADER + r["body"]["rule000"]},
                 "run": "main", "input": ARGS, "expect": r["expect"]} for r in requests]
    counts = {"all_named_sources": tokens(full), "four_contexts": tokens(contexts),
              "focus": tokens(focus)}
    for label, batch in (("edit_requests", complete), ("body_requests", requests)):
        counts[label] = list(map(sum, zip(*(tokens(encode(r)) for r in batch))))
    delays = {"session": [], "fresh": []}
    if baseline:
        delays["v04"] = []
    leaf = folder / "rule000.ai"
    inp = encode(ARGS)
    first = expected(groups, 0)
    for exe in ([CLI, baseline] if baseline else [CLI]):
        check(json.loads(command(exe, "run", folder, inp)), {"ok": True, "result": first})
    start = perf_counter_ns()
    with subprocess.Popen([CLI, "session", folder], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True, encoding="utf-8") as proc:
        def send(message):
            proc.stdin.write(message + "\n")
            proc.stdin.flush()
            return json.loads(proc.stdout.readline())

        check(send(encode({"run": "main", "input": ARGS})), {"ok": True, "result": {"value": first}})
        initial = elapsed(start)
        for i, msg in enumerate(requests):
            payload = encode(msg)
            replacement = complete[i]["edit"]["rule000"]
            # Alternate order. Session edits stay in memory. Fresh processes read a saved file.
            order = list(delays)
            order = order[i % len(order):] + order[:i % len(order)]
            for mode in order:
                start = perf_counter_ns()
                if mode == "session":
                    answer = send(payload)
                    ms = elapsed(start)
                    check(answer, {"ok": True, "result": {"rebuilt": 3, "value": msg["expect"]}})
                else:
                    leaf.write_text(replacement, encoding="utf-8")
                    answer = json.loads(command(CLI if mode == "fresh" else baseline, "run", folder, inp))
                    ms = elapsed(start)
                    check(answer, {"ok": True, "result": msg["expect"]})
                delays[mode].append(ms)
        proc.stdin.close()
        check(proc.wait(timeout=10), 0)
    return {"functions":len(files), "tokens":counts, "session_start_and_run_ms":initial,
            "median_ms":{k:round(median(v),4) for k,v in delays.items()}, "samples_ms":delays}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--baseline", type=Path, help="Optional AICode 0.4 executable")
    parser.add_argument("--repeats", type=int, default=20, choices=range(1, 51))
    args = parser.parse_args()
    prior = args.baseline.resolve() if args.baseline else None
    output = {"version":command(CLI, "--version"),"baseline":command(prior,"--version") if prior else None,
              "tokenizers":[enc.name for enc in ENC],"repeats":args.repeats,"projects":[]}
    (ROOT / "target").mkdir(exist_ok=True)
    for n in (10,30):
        with TemporaryDirectory(dir=ROOT/"target") as folder:
            output["projects"].append(measure(Path(folder), n, prior if n==10 else None, args.repeats))
    print(json.dumps(output, indent=2))
