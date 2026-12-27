"""Run from a release with aicode and the recovery, parallel and parallel_http binaries."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import random
import statistics
import subprocess
import sys
import threading
import time

root = Path(__file__).resolve().parents[2]
ext = ".exe" if sys.platform == "win32" else ""
exe = root / ("aicode" + ext)
rng = random.Random(170)

def cases(name):
    data = json.loads((root / f"examples/{name}.cases.json").read_bytes())
    for _ in range(1000):
        if name == "recovery":
            n = rng.choice([None, False, "42", rng.randint(-5, 20), rng.randint(0, 50)])
            args = {"data": {"count": n}}
            if n is None:
                answer = {"count": 1}
            elif type(n) is not int:
                answer = {"error": "input_type"}
            elif n < 0:
                answer = {"error": "thrown"}
            else:
                answer = {"count": n}
        else:
            left, right = (rng.choice([2**63-1, rng.randint(-10, 50)]) for _ in range(2))
            qty = rng.randint(-2, 20)
            args = {"left": left, "right": right, "qty": qty}
            answer = [x*qty if min(x, qty) >= 0 and x*qty < 2**63 else None for x in (left, right)]
        data.append({"input": args, "expect": answer})
    return data

for name in ("recovery", "parallel"):
    rows = cases(name)
    lines = b"".join(json.dumps(row["input"]).encode() + b"\n" for row in rows)
    for command in [[exe, "batch", root / f"examples/{name}.ai"], [root / (name+ext)]]:
        replies = subprocess.check_output(command, input=lines, timeout=60).splitlines()
        for reply, case in zip(replies, rows, strict=True):
            assert json.loads(reply) == {"ok": True, "result": case["expect"]}, (case, reply)
    print(name, len(rows), "cases matched the reference in both backends.",file=sys.stderr)

# A serial implementation cannot pass the rendezvous. The timed runs use no barrier.
class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/join/"):
            try:
                self.server.gate.wait(timeout=3)
            except threading.BrokenBarrierError:
                self.send_error(503)
                return
        else:
            time.sleep(0.100)
        self.send_response(201 if self.path.endswith("/first") else 202)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def log_message(self, *args):
        pass

with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
    origin = f"http://127.0.0.1:{server.server_port}"
    grant = ["--net", origin]
    commands = {
        "sequential_vm": [exe, *grant, "run", root/"benchmarks/v17/sequential.ai"],
        "parallel_vm": [exe, *grant, "run", root/"examples/parallel_http.ai"],
        "parallel_native": [root/("parallel_http"+ext), *grant],
    }
    def request(mode, kind):
        data = json.dumps({k:f"{origin}/{kind}/{k}" for k in ("first","second")})
        start = time.perf_counter()
        reply = subprocess.check_output([*commands[mode], data], timeout=10)
        elapsed = (time.perf_counter()-start)*1000
        assert json.loads(reply) == {"ok": True, "result": [201,202]}, reply
        return round(elapsed, 3)

    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        for mode in ("parallel_vm", "parallel_native"):
            server.gate = threading.Barrier(2)
            request(mode, "join")
            print(mode, "both HTTP requests arrived before either reply.",file=sys.stderr)
        samples = {name: [] for name in commands}
        for i in range(6):
            names = list(commands)
            for mode in names[i%3:] + names[:i%3]:
                samples[mode].append(request(mode, "delay"))
    finally:
        server.shutdown()
        thread.join()
print(json.dumps({"server_delay_ms":100, "samples_ms":samples,
                  "median_ms":{k:round(statistics.median(v), 3) for k,v in samples.items()}},indent=2))
