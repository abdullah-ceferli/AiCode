"""Alternate two AICode release binaries on identical pre-parsed input.

Only the CLI's internal bench interval is recorded. Startup, parsing the
input JSON and compilation are outside the timed section.
"""
import argparse
import json
from pathlib import Path
from statistics import median
import subprocess
import sys
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[2]
CLI = ROOT / ("aicode.exe" if sys.platform=="win32" else "aicode")


def scenarios():
    xs = [(i * 37) % 101 - 50 for i in range(10000)]
    yield "integer sum", "ints xs return sum xs", {"xs": xs}, sum(xs)
    yield "positive sum", "ints xs return sum filter xs x gt x 0", {"xs":xs}, sum(x for x in xs if x>0)
    yield "filtered squares", "ints xs int low return sum map filter xs x ge x low x mul x x", {"xs":xs, "low":-10}, sum(x*x for x in xs if x>=-10)
    ys = [v / 4 for v in xs]
    yield "float sum", "floats xs return sum xs", {"xs":ys}, sum(ys)
    yield "boolean count", "bools xs return count xs x x", {"xs":[x>0 for x in xs]}, sum(x>0 for x in xs)
    yield "dot product", "ints xs ints ys return sum zip xs ys x y mul x y", {"xs":xs,"ys":xs}, sum(x*x for x in xs)
    yield "scalar", "int x return add mul x x 1", {"x":31}, 962


def measure(folder, executables, repeats):
    rows = []
    for j, (name, source, data, expected) in enumerate(scenarios()):
        path = folder/"trial.ai"
        path.write_text(source, encoding="utf-8")
        args = folder/"args.json"
        args.write_text(json.dumps(data,separators=(",",":")),encoding="utf-8")
        samples = {k:[] for k in executables}
        for i in range(repeats):
            order = list(executables.items())
            if (i+j) % 2:
                order.reverse()
            for mode, exe in order:
                result = json.loads(subprocess.check_output([exe,"bench",path,"@"+str(args)],timeout=30))
                if result.get("ok") is not True or result["result"] != expected:
                    raise ValueError(f"{mode} {name}: {result}")
                samples[mode].append(result["ns_per_run"])
        times = {k:median(v) for k,v in samples.items()}
        row={"name":name,"median_ns":times,"samples_ns":samples}
        if "before" in times:
            row["time_saved_pct"]=round(100*(1-times["after"]/times["before"]),1)
        print(name,times,row.get("time_saved_pct",""),flush=True)
        rows.append(row)
    return rows


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--baseline",type=Path)
    parser.add_argument("--repeats",type=int,default=5,choices=range(1,21))
    parser.add_argument("--output",type=Path)
    options=parser.parse_args()
    exes={"after":CLI}
    if options.baseline:
        exes["before"]=options.baseline.resolve()
    report={"versions":{k:subprocess.check_output([exe,"--version"],encoding="utf-8").strip()
                        for k,exe in exes.items()},"repeats":options.repeats,"list_length":10000}
    (ROOT/"target").mkdir(exist_ok=True)
    with TemporaryDirectory(dir=ROOT/"target") as temp:
        report["workloads"]=measure(Path(temp),exes,options.repeats)
    if options.output:
        options.output.write_text(json.dumps(report,indent=2)+"\n",encoding="utf-8")


if __name__=="__main__":
    main()
