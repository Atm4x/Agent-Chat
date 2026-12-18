"""Timing output is separate from application stdout and never prints credentials."""
import contextlib
import importlib.util
import io
import json
from pathlib import Path
import unittest
import uuid

spec = importlib.util.spec_from_file_location(
    "agent_chat_worker", Path(__file__).resolve().parents[1] / "tools" / "agent_chat_worker.py"
)
worker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(worker)

class Reply(io.BytesIO):
    headers = {"Content-Type": "application/json", "Mcp-Session-Id": "sensitive-private-session"}
    status = 200

class Transport:
    def __init__(self, fail=False):
        self.fail = fail
        self.request = None
    def open(self, request, timeout):
        self.request = request
        if self.fail:
            raise TimeoutError("sensitive exception text")
        return Reply(json.dumps({"jsonrpc":"2.0","id":1,"result":{
            "structuredContent":{"payload":"sensitive-private-body"}}}).encode())

class ClientTrace(unittest.TestCase):
    def run_call(self, enabled, fail=False):
        client = worker.LocalMcp("http://127.0.0.1:8765/mcp", trace_status=enabled)
        client.session = "sensitive-private-session"
        client.ready = True
        client.opener = Transport(fail)
        err = io.StringIO()
        out = io.StringIO()
        with contextlib.redirect_stderr(err), contextlib.redirect_stdout(out):
            if fail:
                with self.assertRaises(worker.LocalTransportError):
                    client.call("managed_status",run_id="sensitive-run",runtime_token="sensitive-token")
            else:
                result=client.call("managed_status",run_id="sensitive-run",runtime_token="sensitive-token")
                self.assertEqual(result["structuredContent"]["payload"], "sensitive-private-body")
        self.assertEqual(out.getvalue(),"")
        self.assertNotIn("sensitive",err.getvalue())
        headers = {k.lower():v for k,v in client.opener.request.header_items()}
        return err.getvalue(), headers

    def test_on_correlates_and_has_ordered_boundaries(self):
        line,headers=self.run_call(True)
        trace=json.loads(line)
        self.assertEqual(trace["trace_id"],headers["x-agent-chat-status-trace"])
        self.assertEqual(uuid.UUID(trace["trace_id"]).version,4)
        self.assertLessEqual(trace["headers_observed_us"],trace["matching_result_decoded_us"])
        self.assertLessEqual(trace["matching_result_decoded_us"],trace["elapsed_us"])
        self.assertEqual(trace["outcome"],"ok")

    def test_timeout_logs_no_reply_or_exception_text(self):
        line,_=self.run_call(True,True)
        trace=json.loads(line)
        self.assertEqual(trace["outcome"],"timeout")
        self.assertIsNone(trace["headers_observed_us"])
        self.assertIsNone(trace["matching_result_decoded_us"])

    def test_default_is_silent_and_sends_no_diagnostic_header(self):
        line,headers=self.run_call(False)
        self.assertEqual(line,"")
        self.assertNotIn("x-agent-chat-status-trace",headers)

if __name__ == "__main__":
    unittest.main()
