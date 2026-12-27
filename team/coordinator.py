"""Run one bounded text task per cloud model via Claude + Free AI API's gateway."""
from __future__ import annotations

import argparse
import concurrent.futures
import contextlib
import datetime as dt
import http.client
import json
import re
import subprocess
import sys
import time
import uuid
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
ROUTES = {
    "nemotron": ("nvidia-550b", "nvidia/nemotron-3-ultra-550b-a55b", "NVIDIA_API_KEY"),
    "kimi": ("nvidia-kimi-k3-1-pro", "moonshotai/kimi-k3.1-pro", "KIMI_NVIDIA_API_KEY"),
}
SUFFIX = {"aicode": ".ai", "cases": ".cases.json", "rust": ".rs.txt", "review": ".txt"}
RULES = {
    "aicode": "Return one complete compact AICode function. No markdown or explanation.",
    "cases": (
        'Return only a JSON array of cases. Each item is {"input":{...},"expect":value} '
        'or {"input":{...},"error":"code"}. No markdown.'
    ),
    "rust": "Return Rust source only, without Markdown fences. It will be reviewed manually.",
    "review": "Return concise findings, with a concrete example and fix for each issue.",
}
SECRET = re.compile(r"(?i)(?:nvapi-|sk-cfa-|sk-proj-|bearer\s+\S+|(?:api[_-]?key|password|authorization)\s*[:=]\s*\S+)")


class Problem(Exception):
    """A safe message suitable for the console and local report."""


def unique(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise Problem("Duplicate JSON field.")
        result[key] = value
    return result


def parse(text):
    def invalid(_):
        raise Problem("Non-finite JSON number.")

    try:
        return json.loads(text, object_pairs_hook=unique, parse_constant=invalid)
    except (ValueError, RecursionError) as exc:
        raise Problem("Invalid JSON.") from exc


def check_cases(cases):
    if not isinstance(cases, list) or not 1 <= len(cases) <= 64:
        raise Problem("Supply 1 to 64 test cases.")
    for i, case in enumerate(cases):
        if (not isinstance(case, dict) or not isinstance(case.get("input"), dict)
                or set(case) not in ({"input", "expect"}, {"input", "error"})
                or ("error" in case and not isinstance(case["error"], str))):
            raise Problem(f"Invalid case {i}. Supply input plus expect or error.")


def prepare(plan, guide):
    if not isinstance(plan, dict) or set(plan) - {"goal", "checks", *ROUTES}:
        raise Problem("Plan fields can only be goal, checks, nemotron and kimi.")
    goal = plan.get("goal")
    if not isinstance(goal, str) or not goal.strip():
        raise Problem("Supply a shared goal.")
    jobs = {}
    for name in ROUTES:
        if name not in plan:
            continue
        spec = plan[name]
        if not isinstance(spec, dict) or set(spec) - {"kind", "task", "max_tokens"}:
            raise Problem(f"Expected kind, task and optional max_tokens for {name}.")
        kind, task, cap = spec.get("kind"), spec.get("task"), spec.get("max_tokens", 2048)
        if not isinstance(kind, str) or kind not in RULES or not isinstance(task, str) or not task.strip():
            raise Problem(f"Invalid task or kind for {name}.")
        if type(cap) is not int or not 128 <= cap <= 4096:
            raise Problem("Each output limit must be between 128 and 4096 tokens.")
        system = RULES[kind]
        if kind == "aicode":
            system += "\n" + guide.strip()
        user = goal.strip() + "\n\n" + task.strip()
        if len(system) + len(user) > 24000 or SECRET.search(system + "\n" + user):
            raise Problem(f"{name} prompt exceeds 24000 characters or contains a possible credential.")
        jobs[name] = {
            "kind": kind,
            "payload": {
                "model": ROUTES[name][0],
                "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
                "max_tokens": cap,
                "stream": True,
                "stream_options": {"include_usage": True},
            },
        }
    if not jobs:
        raise Problem("Add a nemotron or kimi task.")
    if "checks" in plan:
        check_cases(plan["checks"])
        if not any(j["kind"] == "aicode" for j in jobs.values()):
            raise Problem("Local checks require an aicode job.")
    return jobs


def deployments(catalog, jobs):
    selected = []
    for name in jobs:
        alias, upstream, key = ROUTES[name]
        model = next((m for m in catalog if m.get("id") == alias), None)
        if (not model or not model.get("enabled", True) or model.get("local")
                or model.get("model") != "nvidia_nim/" + upstream
                or model.get("api_base") != "https://integrate.api.nvidia.com/v1"
                or model.get("key_env") != key):
            raise Problem(f"{name} is absent, disabled or routed differently in the launcher.")
        selected.append(model)
    return selected


@contextlib.contextmanager
def transport(launcher_dir, jobs):
    # Use the launcher's existing provider guard, credentials, quota reporting and cleanup.
    # Never start a Claude conversation or ask the launcher to load its entire model list.
    app = launcher_dir.resolve() / "app"
    if not (app / "launcher.py").is_file():
        raise Problem("Could not find the installed Claude + Free AI API launcher.")
    sys.path.insert(0, str(app))
    import launcher

    models = deployments(launcher.catalog(), jobs)
    ready = []
    blocked = {}
    for model in models:
        alias = model["id"]
        if launcher.cooldown_status(alias).startswith("Rate limited until"):
            blocked[alias] = "Provider cooldown is still active."
        elif not launcher.load_secret(model["key_env"]):
            blocked[alias] = "Launcher credential missing."
        else:
            ready.append(model)
    gateway = launcher.Gateway()
    try:
        if ready:
            gateway.ensure(ready)
            token = launcher.gateway_key()

        def send(payload):
            if payload["model"] in blocked:
                raise Problem(blocked[payload["model"]])
            return request(gateway.port, token, payload)

        yield send
    finally:
        gateway.close()


def provider_error(status, body):
    # The launcher maps upstream failures to HTTP 400. Never include raw responses.
    code = re.search(rb"(?:HTTP |Error code: |status code[:= ]+)([45]\d\d)", body, re.I)
    if code:
        status = int(code[1])
    reason = {
        401: "Authentication rejected", 403: "Access denied", 404: "Model endpoint not found",
        429: "Rate or quota limit", 503: "Provider unavailable", 504: "Provider timeout",
    }.get(status, "Request failed")
    return Problem(f"{reason} (HTTP {status}). No automatic retry or fallback.")


def read_stream(response):
    parts, usage = [], {}
    size = 0
    finish = None
    deadline = time.monotonic() + 200
    while True:
        line = response.readline(131073)
        if not line:
            raise Problem("Gateway stream ended before completion.")
        size += len(line)
        if len(line) > 131072 or size > 8 * 1024 * 1024 or time.monotonic() > deadline:
            raise Problem("Gateway stream exceeded size or time limits.")
        if not line.startswith(b"data:"):
            continue
        data = line[5:].strip()
        if data == b"[DONE]":
            break
        chunk = parse(data)
        if chunk.get("error"):
            raise provider_error(500, data)
        usage = chunk.get("usage") or usage
        for choice in chunk.get("choices", []):
            delta = choice.get("delta") or {}
            if delta.get("tool_calls") or delta.get("function_call"):
                raise Problem("Tool calls are not permitted.")
            if delta.get("content"):
                parts.append(delta["content"])
            finish = choice.get("finish_reason") or finish
    if finish == "length":
        raise Problem("Model reached its output cap. Incomplete result discarded.")
    if finish != "stop":
        raise Problem("Incomplete or non-text response. Nothing applied.")
    return "".join(parts), {k: usage[k] for k in ("prompt_tokens", "completion_tokens")
                            if type(usage.get(k)) is int}


def request(port, token, payload):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=200)
    try:
        conn.request("POST", "/v1/chat/completions", json.dumps(payload).encode(), {
            "Authorization": "Bearer " + token, "Content-Type": "application/json",
        })
        response = conn.getresponse()
        if response.status != 200:
            raise provider_error(response.status, response.read(65536))
        return read_stream(response)
    finally:
        conn.close()


def artifact(kind, content):
    if not isinstance(content, str) or not content.strip() or len(content) > 65536:
        raise Problem("Empty or oversized model output.")
    content = content.strip()
    if SECRET.search(content):
        raise Problem("Reply resembles a credential and was discarded.")
    if kind != "review":
        fenced = re.fullmatch(r"\x60{3}[^\n]*\n(.*?)\n\x60{3}", content, re.S)
        if fenced:
            content = fenced[1].strip()
    if kind == "cases":
        cases = parse(content)
        check_cases(cases)
        content = json.dumps(cases, ensure_ascii=False, indent=2, allow_nan=False)
    return content + "\n"


def write_json(path, obj):
    path.write_text(json.dumps(obj, indent=2, ensure_ascii=False, allow_nan=False) + "\n", encoding="utf-8")


def verify(exe, source, tests):
    cmd = [str(exe), "test", str(source), str(tests)] if tests else [str(exe), "check", str(source)]
    proc = subprocess.run(cmd, stdin=subprocess.DEVNULL, capture_output=True, timeout=15, check=False)
    outcome = parse(proc.stdout)
    if not isinstance(outcome, dict) or (proc.returncode == 0) != (outcome.get("ok") is True):
        raise Problem("Unexpected result from the local AICode verifier.")
    return outcome


def execute(jobs, checks, send, folder, exe, log=print, *, demo=False):
    folder.mkdir(parents=True, exist_ok=False)
    report = {"mode": "offline-demo" if demo else "cloud", "workers": {}, "verification": [], "ok": True}
    if checks:
        write_json(folder / "checks.json", checks)

    def work(name):
        job = jobs[name]
        started = time.monotonic()
        content, counts = send(job["payload"])
        file = folder / (name + SUFFIX[job["kind"]])
        file.write_text(artifact(job["kind"], content), encoding="utf-8")
        return {"file": file.name, "seconds": round(time.monotonic() - started, 2), **counts}

    with concurrent.futures.ThreadPoolExecutor(max_workers=len(jobs)) as pool:
        running = {pool.submit(work, name): name for name in jobs}
        for name in jobs:
            log(f"{name} started ({jobs[name]['kind']})")
        for future in concurrent.futures.as_completed(running):
            name = running[future]
            try:
                result = future.result()
                log(f"{name} finished in {result['seconds']}s. Saved {result['file']}")
            except Exception as error:
                result = {"error": str(error) if isinstance(error, Problem) else type(error).__name__}
                report["ok"] = False
                log(f"{name} failed. {result['error']}")
            report["workers"][name] = result
            write_json(folder / "status.json", report["workers"])

    def files(kind):
        return [folder / r["file"] for n, r in report["workers"].items()
                if "file" in r and jobs[n]["kind"] == kind]

    suites = ([folder / "checks.json"] if checks else []) + files("cases")
    for source in files("aicode"):
        for tests in suites or [None]:
            try:
                result = verify(exe, source, tests)
            except Exception as exc:
                result = {"ok": False, "error": type(exc).__name__}
            label = tests.name if tests else "compile"
            report["verification"].append({"candidate": source.name, "suite": label, "result": result})
            report["ok"] &= result.get("ok") is True
            log(f"{source.name} / {label} {'passed' if result.get('ok') else 'failed'}")
    write_json(folder / "report.json", report)
    return report


def offline_sample(payload):
    # Fixed, prewritten fixtures only. This function is never a cloud fallback.
    sample = "rolling.ai" if payload["model"] == ROUTES["nemotron"][0] else "rolling.cases.json"
    return (ROOT / "examples" / sample).read_text(encoding="utf-8"), {}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plan", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--run", action="store_true")
    mode.add_argument("--demo", action="store_true")
    parser.add_argument("--launcher", type=Path)
    parser.add_argument("--only", choices=ROUTES)
    args = parser.parse_args()
    if args.plan.stat().st_size > 131072:
        raise Problem("Plan is larger than 128 KiB.")
    plan = parse(args.plan.read_text(encoding="utf-8-sig"))
    jobs = prepare(plan, (ROOT / "PROMPT.md").read_text(encoding="utf-8"))
    if args.only:
        if args.only not in jobs:
            raise Problem("The plan does not include the selected worker.")
        jobs = {args.only: jobs[args.only]}
    if not args.run and not args.demo:
        print("Preview only. No models contacted. Local checks stay on this computer.")
        print(json.dumps({name: job["payload"] for name, job in jobs.items()}, indent=2, ensure_ascii=False))
        return 0
    if args.run and not args.launcher:
        raise Problem("Use team.ps1 -Run to select the installed launcher.")
    exe = ROOT / "aicode.exe"
    if any(j["kind"] == "aicode" for j in jobs.values()) and not exe.is_file():
        raise Problem("Build AICode before requesting a program.")
    run_id = dt.datetime.now().strftime("%Y%m%d-%H%M%S-") + uuid.uuid4().hex[:8]
    folder = ROOT / ".aicode-team" / run_id
    if args.demo:
        if args.plan.resolve() != (ROOT / "team" / "rolling.json").resolve():
            raise Problem("Offline demo uses only the bundled rolling plan.")
        print("OFFLINE DEMO. Using local examples. No model is running.", flush=True)
        connection = contextlib.nullcontext(offline_sample)
    else:
        print("Starting the cloud gateway.", flush=True)
        connection = transport(args.launcher, jobs)
    print(f"Staging in {folder}", flush=True)
    with connection as send:
        checks = plan.get("checks") if any(j["kind"] == "aicode" for j in jobs.values()) else None
        log = lambda s: print(("DEMO " if args.demo else "") + s, flush=True)
        report = execute(jobs, checks, send, folder, exe, log, demo=args.demo)
    print("Review the staged files and report.json. No project files were changed.")
    return 0 if report["ok"] else 1


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as error:
        # Provider exceptions sometimes embed request headers. Never print them.
        print(str(error) if isinstance(error, Problem) else f"Coordinator failed ({type(error).__name__}).",
              file=sys.stderr)
        sys.exit(1)
