"""Contract tests for the reusable, credential-free client flow."""
import unittest
from unittest.mock import Mock, call

from pathlib import Path as ClientPath
import sys as client_sys

client_sys.path.insert(0, str(ClientPath(__file__).resolve().parents[1] / "tools"))
from agent_chat_worker import (
    ConnectOutcomeUnknown, RouteContractError, assignment_id, connect_runtime, poll_worker_inbox,
)


def result(**payload):
    return {"structuredContent": payload}


class BootstrapContract(unittest.TestCase):
    def setUp(self):
        self.auth = {"run_id": "synthetic-run", "runtime_token": "fixture-only"}

    def test_explicit_null_and_nested_id_not_a_top_level_fallback(self):
        self.assertIsNone(assignment_id({"assignment": None}))
        self.assertEqual(assignment_id({"assignment": {"id": "a"}, "assignment_id": "other"}), "a")
        for invalid in ({"assignment_id": "a"}, {"assignment": {"chat_id": "b"}}, {"assignment": ""}):
            with self.assertRaises(RouteContractError):
                assignment_id(invalid)

    def test_disagreeing_status_does_not_repeat_free_poll(self):
        broker = Mock(side_effect=[
            result(assignment={"id": "a"}, next_action="poll_exact_assignment"),
            result(assignment={"id": "replacement"}, state="assigned"),
        ])
        with self.assertRaises(RouteContractError):
            poll_worker_inbox(broker, self.auth, None)
        self.assertEqual(broker.call_args_list, [
            call("managed_read_inbox", wait_ms=60_000, **self.auth),
            call("managed_status", **self.auth),
        ])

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
