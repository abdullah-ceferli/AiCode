"""Check the shipped web example through both CLI dispatch and loopback HTTP."""
from concurrent.futures import ThreadPoolExecutor
from http.client import HTTPConnection
import json
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
CLI = ROOT / ("aicode.exe" if sys.platform == "win32" else "aicode")
APP = ROOT / "examples/web"


def invoke(*args):
    reply = json.loads(subprocess.check_output([CLI, "--locked", *args], cwd=ROOT, timeout=15))
    assert reply["ok"], reply
    return reply["result"]


def check_server(db):
    with subprocess.Popen([CLI, "--locked", "--db", db, "serve", APP, "0"],
                          stdout=subprocess.PIPE, cwd=ROOT) as proc:
        try:
            ready = json.loads(proc.stdout.readline())
            assert ready["ok"], ready

            def call(method, path, data=None):
                conn = HTTPConnection("127.0.0.1", ready["port"], timeout=6)
                try:
                    payload = None if data is None else json.dumps(data).encode()
                    conn.request(method, path, payload, {"Content-Type": "application/json"})
                    reply = conn.getresponse()
                    assert reply.headers.get_content_type() == "application/json"
                    return reply.status, json.loads(reply.read())
                finally:
                    conn.close()

            assert call("GET", "/health") == (200, {"ok": True})
            path = "/hello/Bak%C4%B1?greeting=Salam"
            assert call("GET", path) == (200, {"message": "Salam, Bakı"})
            assert call("GET", "/missing")[0] == 404
            assert call("POST", "/health", {})[0] == 405
            for data in [{}, {"text": " "}, {"text": 1}, {"text": "a" * 201}]:
                assert call("POST", "/notes", data)[0] == 422
            message = "A user's note — Bakı"
            saved = {"id": 1, "message": message}
            assert call("POST", "/notes", {"text": f"  {message}  "}) == (201, saved)
            assert call("GET", "/notes") == (200, [saved])
            with ThreadPoolExecutor(max_workers=4) as pool:
                replies = list(pool.map(lambda n: call("GET", f"/hello/{n}"), range(32)))
            assert replies == [(200, {"message": f"Hello, {n}"}) for n in range(32)]
        finally:
            proc.terminate()
            proc.wait(timeout=10)
    assert invoke("--db", db, "request", APP, "GET", "/notes") == {"status": 200, "body": [saved]}


if __name__ == "__main__":
    assert len(invoke("routes", APP)) == 4
    assert invoke("request", APP, "GET", "/hello/Ada") == {
        "status": 200, "body": {"message": "Hello, Ada"}}
    with tempfile.TemporaryDirectory() as folder:
        check_server(Path(folder) / "notes.db")
    print("Four checked routes, 42 live requests and SQLite persistence passed.")
