"""Offline, including real validation by the Rust interpreter. Never contact a provider."""
import io
import json
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch

import coordinator as c


class TestTeam(unittest.TestCase):
    def setUp(self):
        self.plan = c.parse((c.ROOT / "team" / "rolling.json").read_text(encoding="utf-8"))
        self.jobs = c.prepare(self.plan, "guide text")
        self.exe = c.ROOT / "aicode.exe"
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name) / "run"

    def run_jobs(self, send):
        return c.execute(self.jobs, self.plan["checks"], send, self.folder, self.exe, lambda _: None)

    def test_concurrent_independent_jobs_and_real_checks(self):
        barrier = threading.Barrier(2, timeout=5)

        def send(payload):
            barrier.wait()
            text = json.dumps(payload)
            self.assertNotIn("9223372036854775807", text)
            self.assertNotIn("tools", payload)
            if payload["model"] == "nvidia-550b":
                self.assertNotIn("8 to 10 independent cases", text)
                file = "rolling.ai"
            else:
                self.assertEqual(payload["model"], "nvidia-kimi-k3-1-pro")
                self.assertNotIn("guide text", text)
                self.assertNotIn("linear-time", text)
                file = "rolling.cases.json"
            return (c.ROOT / "examples" / file).read_text(), {"completion_tokens": 10}

        report = self.run_jobs(send)
        self.assertTrue(report["ok"], report)
        self.assertEqual([r["result"]["passed"] for r in report["verification"]], [4, 10])
        self.assertEqual(json.loads((self.folder / "report.json").read_text()), report)
        self.assertEqual(len(list(self.folder.glob("*.ai"))), 1)

    def test_failures_are_isolated_and_private(self):
        calls = []

        def send(payload):
            calls.append(payload["model"])
            if payload["model"] == "nvidia-550b":
                raise RuntimeError("sensitive provider detail")
            return '[{"input":{},"expect":1}]', {}

        result = self.run_jobs(send)
        self.assertFalse(result["ok"])
        self.assertNotIn("sensitive", json.dumps(result))
        self.assertTrue((self.folder / "kimi.cases.json").exists())
        self.assertCountEqual(calls, ["nvidia-550b", "nvidia-kimi-k3-1-pro"])

    def test_disagreement_rejects_candidate(self):
        def fake(payload):
            return ("return 2" if payload["model"] == "nvidia-550b" else '[{"input":{},"expect":1}]'), {}
        report = self.run_jobs(fake)
        self.assertFalse(report["ok"])
        self.assertFalse(report["verification"][-1]["result"]["ok"])

    def test_no_local_route_or_model_override(self):
        catalog = [dict(id=a, model="nvidia_nim/" + model, key_env=k,
                        api_base="https://integrate.api.nvidia.com/v1") for a, model, k in c.ROUTES.values()]
        catalog.append({"id": "local-mimo", "local": True})
        self.assertEqual(c.deployments(catalog, self.jobs), catalog[:2])
        for override in ({"local": True}, {"enabled": False}, {"model": "ollama_chat/anything"},
                         {"api_base": "https://example.invalid"}, {"key_env": "OTHER_KEY"}):
            with self.assertRaises(c.Problem):
                c.deployments([{**catalog[0], **override}, *catalog[1:]], self.jobs)
        for key in ("mimo", "local-mimo", "api_base", "command", "files"):
            with self.assertRaises(c.Problem):
                c.prepare({**self.plan, key: "surprise"}, "")

    def test_budgets_duplicate_keys_and_secrets(self):
        for cap in (0, True, 4097):
            self.plan["kimi"]["max_tokens"] = cap
            with self.assertRaises(c.Problem):
                c.prepare(self.plan, "")
        with self.assertRaises(c.Problem):
            c.parse('{"a":1,"a":2}')
        for content in ("nvapi-sample", "Authorization: sample", "Bearer test"):
            with self.assertRaises(c.Problem):
                c.artifact("review", content)
        with self.assertRaises(c.Problem):
            c.check_cases([{"input": {}, "expect": 2, "error": "overflow"}])

    def test_stream_accepts_only_finished_text_and_usage(self):
        def event(obj):
            return b"data: " + json.dumps(obj).encode() + b"\n\n"
        data = b": ping\n" + event({"choices": [{"delta": {"reasoning_content": "private"}}]})
        data += event({"choices": [{"delta": {"content": "Hi"}}]})
        data += event({"choices": [{"delta": {"content": "!"}, "finish_reason": "stop"}]})
        data += event({"choices": [], "usage": {"completion_tokens": 7, "other": 2}})
        self.assertEqual(c.read_stream(io.BytesIO(data + b"data: [DONE]\n")), ("Hi!", {"completion_tokens": 7}))
        for broken in (data, data.replace(b"stop", b"length") + b"data: [DONE]\n",
                       event({"choices": [{"delta": {"tool_calls": ["x"]}}]}),
                       event({"error": {"code": "sample"}})):
            with self.assertRaises(c.Problem):
                c.read_stream(io.BytesIO(broken))
        self.assertIn("404", str(c.provider_error(400, b"Error code: 404")))
        self.assertIn("quota", str(c.provider_error(400, b"HTTP 429")))

    def test_rust_and_review_are_never_executed(self):
        jobs = c.prepare({"goal": "example", "nemotron": {"kind": "rust", "task": "code"},
                          "kimi": {"kind": "review", "task": "notes"}}, "")
        with patch.object(c.subprocess, "run") as proc:
            report = c.execute(jobs, None, lambda _: ("plain text", {}), self.folder, self.exe, lambda _: None)
            proc.assert_not_called()
        self.assertEqual(report["verification"], [])
        self.assertEqual((self.folder / "nemotron.rs.txt").read_text(), "plain text\n")


if __name__ == "__main__":
    unittest.main()
