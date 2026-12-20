"""Contract tests for the reusable, credential-free client flow."""
import unittest
from unittest.mock import Mock, call

from pathlib import Path as ClientPath
import sys as client_sys

client_sys.path.insert(0, str(ClientPath(__file__).resolve().parents[1] / "tools"))
from agent_chat_worker import (
    ConnectOutcomeUnknown, OwnerVerifier, RouteContractError, assignment_id, connect_runtime, poll_worker_inbox,
)


def result(**payload):
    return {"structuredContent": payload}


class SignaturePreparationOrder(unittest.TestCase):
    def test_malformed_runner_result_is_pending_and_retry_publishes_only_real_verdict(self):
        from unittest.mock import patch
        from subprocess import CompletedProcess
        verifier=OwnerVerifier("prepared-fixture","synthetic","public-pin-fixture")
        verifier.delivered({"messages":[{"id":8,"revision":4,
            "signature_present":True,"owner_receipt_available":True,
            "text":"Fixture","attachments":[],"question_answer":None,"image":None}]}, "a")
        verifier.prepare=Mock(return_value=ClientPath("prepared-fixture"))
        link=Mock()
        def respond(method,**_):
            if method=="managed_status":
                return result(assignment={"id":"a","chat_id":"chat"},device_id="device",app_instance_id="app")
            return result(reported=True)
        link.call.side_effect=respond
        auth={"run_id":"run","runtime_token":"fixture-only"}
        with patch("subprocess.run",side_effect=[
            CompletedProcess([],0,b'{"origin_verified":true,"message_id":8}',b''),
            CompletedProcess([],0,b'{"origin_verified":true,"message_id":8,"revision":4}',b''),
        ]):
            self.assertTrue(verifier.verify(link,auth,"a",8)["checking"])
            self.assertEqual(verifier.frontiers,{})
            self.assertTrue(verifier.verify(link,auth,"a",8)["origin_verified"])
        states=[c.kwargs["signature_state"] for c in link.call.call_args_list
                if c.args==( "managed_report_signature_check",)]
        self.assertEqual(states,["checking","verified"])
        self.assertFalse(any(c.args==("managed_ack_message",) for c in link.call.call_args_list))

    def test_checking_is_visible_while_preparation_is_blocked_then_reports_unavailable(self):
        from threading import Event, Thread
        prepared, release = Event(), Event()
        verifier = OwnerVerifier("unprepared-fixture", "synthetic", "public-pin-fixture")
        verifier.delivered({"messages": [{"id": 8, "revision": 4,
                                         "signature_present": True, "owner_receipt_available": True}]}, "a")
        def prepare():
            prepared.set()
            if not release.wait(2):
                raise TimeoutError("test release timeout")
            raise OSError("synthetic pin/provider unavailable")
        verifier.prepare = Mock(side_effect=prepare)
        link = Mock()
        link.call.return_value = result(reported=True)
        auth = {"run_id": "run", "runtime_token": "fixture-only"}
        output = []
        worker = Thread(target=lambda: output.append(verifier.verify(link, auth, "a", 8)))
        worker.start()
        try:
            self.assertTrue(prepared.wait(2))
            self.assertEqual(link.call.call_args_list, [call("managed_report_signature_check",
                **auth, assignment_id="a", message_id=8, expected_revision=4, signature_state="checking")])
        finally:
            release.set()
            worker.join(2)
        self.assertEqual(output, [{"origin_verified": False,"checking":True,"reason":"verification_preparation_pending"}])
        self.assertEqual(link.call.call_count, 1)
        self.assertEqual(verifier.verify(link,auth,"a",8,True),{"origin_verified":False})
        self.assertEqual(link.call.call_args_list[-1], call("managed_report_signature_check",
            **auth, assignment_id="a", message_id=8, expected_revision=4, signature_state="unavailable"))
        self.assertEqual(link.call.call_count, 2)


class BootstrapContract(unittest.TestCase):
    def setUp(self):
        self.auth = {"run_id": "synthetic-run", "runtime_token": "fixture-only"}

    def test_explicit_null_and_nested_id_not_a_top_level_fallback(self):
        self.assertIsNone(assignment_id({"assignment": None}))
        self.assertEqual(assignment_id({"assignment": {"id": "a"}, "assignment_id": "other"}), "a")
        for invalid in ({"assignment_id": "a"}, {"assignment": {"chat_id": "b"}}, {"assignment": ""}):
            with self.assertRaises(RouteContractError):
                assignment_id(invalid)

    def test_inconsistent_route_is_not_replayed(self):
        broker=Mock(return_value=result(assignment={"id":"a"},assignment_id="replacement",
            messages=[],next_action="continue_inbox_while_host_permits"))
        with self.assertRaises(RouteContractError):
            poll_worker_inbox(broker,self.auth,None)
        broker.assert_called_once_with("managed_read_inbox",wait_ms=60_000,bind_on_assignment=True,**self.auth)

    def test_unassigned_worker_receives_exact_task_in_one_call(self):
        broker=Mock(return_value=result(assignment={"id":"a"},assignment_id="a",
            messages=[{"id":1}],next_action="continue_inbox_while_host_permits"))
        aid,page=poll_worker_inbox(broker,self.auth,None)
        self.assertEqual(aid,"a")
        self.assertEqual(page["messages"],[{"id":1}])
        broker.assert_called_once_with("managed_read_inbox",wait_ms=60_000,bind_on_assignment=True,**self.auth)

    def test_exact_poll_rejects_wrong_assignment(self):
        broker = Mock(return_value=result(assignment_id="other", messages=[],
            next_action="continue_inbox_while_host_permits"))
        with self.assertRaises(RouteContractError):
            poll_worker_inbox(broker, self.auth, "exact")
        broker.assert_called_once_with("managed_read_inbox", assignment_id="exact", wait_ms=60_000, **self.auth)

    def test_typed_shutdown_is_not_a_reconnect(self):
        broker = Mock(return_value=result(next_action="stop_local_wait",
            server_event={"kind": "app_closing", "retry_same_instance": False}, messages=[]))
        aid, page = poll_worker_inbox(broker, self.auth, None)
        self.assertIsNone(aid)
        self.assertEqual(page["next_action"], "stop_local_wait")
        broker.assert_called_once()

    def test_worker_self_accept_is_one_exact_call(self):
        broker = Mock(return_value=result(run_id="r", runtime_token="fixture-token", role="worker",
                                           slot=4, assignment=None))
        proof, auth, aid = connect_runtime(broker, "r", "fixture-invitation")
        broker.assert_called_once_with("managed_connect", run_id="r", invitation="fixture-invitation",
                                       accept_role="worker")
        self.assertEqual(proof["slot"], 4)
        self.assertIsNone(aid)
        self.assertEqual(auth["run_id"], "r")

    def test_worker_checks_returned_role_slot_and_initial_privacy(self):
        for other in ({"role":"leader"}, {"slot":0}, {"slot":True}, {"assignment":{"id":"foreign"}}):
            packet = dict(run_id="r", runtime_token="fixture-token", role="worker", slot=2, assignment=None)
            packet.update(other)
            broker = Mock(return_value=result(**packet))
            with self.assertRaises(RouteContractError):
                connect_runtime(broker, "r", "fixture-invitation")
            broker.assert_called_once()

    def test_legacy_client_can_omit_role_for_an_already_accepted_invite(self):
        broker = Mock(return_value=result(run_id="r",runtime_token="fixture-token",assignment={"id":"a"}))
        _, _, aid = connect_runtime(broker, "r", "fixture-invitation", accept_role=None)
        self.assertEqual(aid, "a")
        broker.assert_called_once_with("managed_connect", run_id="r", invitation="fixture-invitation")

    def test_connect_transport_failure_is_unknown_and_never_replayed(self):
        broker = Mock(side_effect=ConnectionResetError("should not appear in client report"))
        with self.assertRaisesRegex(ConnectOutcomeUnknown, "do not replay") as fault:
            connect_runtime(broker, "synthetic-run", "fixture-only")
        self.assertNotIn("fixture-only", str(fault.exception))
        broker.assert_called_once()


if __name__ == "__main__":
    unittest.main()
