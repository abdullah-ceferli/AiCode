"""Loopback HTTP and SQL integration check. --mysql creates a disposable MySQL 8.0 instance."""
import argparse
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import ssl
import subprocess
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[2]
NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)
PAYLOAD = {"label": "O'Brien ☕", "amount": 2.75}


class Sensor(BaseHTTPRequestHandler):
    def do_GET(self):
        data = json.dumps(PAYLOAD).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *args):
        pass


@contextmanager
def database(folder, mysql):
    if not mysql:
        yield ["--db", folder / "readings.sqlite"], os.environ.copy()
        return
    daemon = shutil.which("mysqld")
    if not daemon or not shutil.which("mysqladmin"):
        raise RuntimeError("This optional test requires MySQL 8.0 mysqld and mysqladmin in PATH")
    base = Path(daemon).resolve().parents[1]
    data = folder / "mysql-data"
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    log = folder / "mysql.log"
    boot = [daemon, "--no-defaults", f"--basedir={base}", f"--datadir={data}",
            f"--log-error={log}", "--secure-file-priv=NULL", "--skip-log-bin",
            "--innodb-buffer-pool-size=32M"]
    subprocess.run(boot + ["--initialize"], check=True, timeout=90, creationflags=NO_WINDOW)
    login, stop = (secrets.token_hex(24) for _ in range(2))
    init = folder / "setup.sql"
    init.write_text(
        "ALTER USER 'root'@'localhost' ACCOUNT LOCK;\n"
        "CREATE DATABASE demo CHARACTER SET utf8mb4;\n"
        f"CREATE USER 'aicode_demo'@'127.0.0.1' IDENTIFIED BY '{login}';\n"
        "GRANT SELECT, INSERT, CREATE ON demo.* TO 'aicode_demo'@'127.0.0.1';\n"
        f"CREATE USER 'stop_demo'@'127.0.0.1' IDENTIFIED BY '{stop}';\n"
        "GRANT SHUTDOWN ON *.* TO 'stop_demo'@'127.0.0.1';\n", encoding="ascii")
    proc = subprocess.Popen(boot + [f"--init-file={init}", "--bind-address=127.0.0.1",
                                   f"--port={port}", "--mysqlx=OFF", "--local-infile=OFF",
                                   "--skip-name-resolve", f"--pid-file={folder/'server.pid'}"],
                            creationflags=NO_WINDOW)
    ready = False
    try:
        for _ in range(300):
            if proc.poll() is not None:
                raise RuntimeError("Temporary MySQL instance stopped during startup")
            if "ready for connections" in log.read_text(encoding="utf-8", errors="replace"):
                ready = True
                break
            time.sleep(0.1)
        if not ready:
            raise TimeoutError("Temporary MySQL did not start")
        init.unlink()
        cfg = {"host": "127.0.0.1", "port": port, "database": "demo", "user": "aicode_demo", "password": login}
        yield ["--mysql", "AICODE_TEST_DB"], dict(os.environ, AICODE_TEST_DB=json.dumps(cfg))
    finally:
        try:
            if ready and proc.poll() is None:
                subprocess.run(["mysqladmin", "--no-defaults", "--protocol=TCP", "--host=127.0.0.1",
                                f"--port={port}", "--user=stop_demo", "shutdown"],
                               env=dict(os.environ, MYSQL_PWD=stop), timeout=15, check=True,
                               creationflags=NO_WINDOW)
                proc.wait(timeout=12)
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)


def enable_https(server, folder):
    """Create a short-lived CA and server certificate confined to this test."""
    def openssl(*params):
        subprocess.run(["openssl", *params], cwd=folder, check=True, timeout=30,
                       creationflags=NO_WINDOW, stderr=subprocess.PIPE)
    openssl("req","-x509","-newkey","rsa:2048","-nodes","-days","1",
            "-subj","/CN=AICode test root","-addext","basicConstraints=critical,CA:TRUE",
            "-keyout","root.key","-out","root.pem")
    openssl("req","-newkey","rsa:2048","-nodes","-subj","/CN=127.0.0.1",
            "-keyout","server.key","-out","server.csr")
    (folder / "ext").write_text("subjectAltName=IP:127.0.0.1\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n")
    openssl("x509","-req","-in","server.csr","-CA","root.pem","-CAkey","root.key",
            "-CAcreateserial","-extfile","ext","-out","server.pem","-days","1")
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(folder / "server.pem", folder / "server.key")
    server.socket = context.wrap_socket(server.socket, server_side=True)
    return folder / "root.pem"


def check(exe, db, env, origin, native, ca):
    def run(cmd, source=None, ok=True):
        p = subprocess.run(cmd, env=env, input=source, encoding="utf-8", capture_output=True,
                           timeout=30, creationflags=NO_WINDOW)
        if (p.returncode == 0) != ok:
            raise RuntimeError(f"Unexpected exit {p.returncode}: {p.stdout} {p.stderr}")
        return json.loads(p.stdout)

    def verify(value, expected):
        if value != expected:
            raise ValueError(f"got {value}, expected {expected}")

    args = json.dumps({"url": origin + "/readings"})
    flags = [*db, "--net", origin]
    if ca:
        verify(run([exe, *flags, "run", ROOT / "examples/sync.ai", args], ok=False)["error"]["code"], "network")
        flags.extend(["--https-ca",ca])
    cli = [exe, *flags, "run", ROOT / "examples/sync.ai", args]
    verify(run(cli), {"ok": True, "result": [PAYLOAD]})
    # A failed program must leave no inserted row in this transactional table.
    failing = 'exec "INSERT INTO readings(label,amount) VALUES (?,0)" "failed" assert false return 0'
    verify(run([exe, *db, "run", "-"], failing, False)["error"]["code"], "assertion")
    read = 'return query "SELECT label,amount FROM readings" []'
    verify(run([exe, *db, "run", "-"], read), {"ok": True, "result": [PAYLOAD]})
    verify(run([exe, *db, "run", "-"], 'return query "SELECT ? AS n" 12')["result"], [{"n": 12}])
    if native:
        verify(run([native, *flags, args]), {"ok": True, "result": [PAYLOAD, PAYLOAD]})
    print(db[0], "passed", "HTTPS" if ca else "HTTP", "parameters, persistence, rollback" + (" and native parity" if native else ""))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=ROOT / "aicode.exe")
    parser.add_argument("--native", type=Path)
    parser.add_argument("--mysql", action="store_true", help="Also test a fresh local instance of MySQL 8.0")
    parser.add_argument("--https", action="store_true", help="Use local HTTPS with temporary certificates generated by OpenSSL")
    args = parser.parse_args()
    (ROOT / "target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT/"target") as certs, ThreadingHTTPServer(("127.0.0.1", 0), Sensor) as server:
        ca = enable_https(server, Path(certs)) if args.https else None
        scheme = "https" if ca else "http"
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            for use_mysql in ([False, True] if args.mysql else [False]):
                with tempfile.TemporaryDirectory(dir=ROOT/"target") as tmp:
                    with database(Path(tmp), use_mysql) as (settings, env):
                        check(args.exe.resolve(), settings, env, f"{scheme}://127.0.0.1:{server.server_port}",
                              args.native.resolve() if args.native else None, ca)
        finally:
            server.shutdown()
            thread.join()
