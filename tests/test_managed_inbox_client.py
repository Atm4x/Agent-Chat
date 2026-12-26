"""Contract tests for the reusable, credential-free client flow."""
import unittest
from unittest.mock import Mock, call

from pathlib import Path as ClientPath
import sys as client_sys

client_sys.path.insert(0, str(ClientPath(__file__).resolve().parents[1] / "tools"))
from agent_chat_worker import (
    ConnectOutcomeUnknown, ConnectTargetBlocked, OwnerVerifier, RouteContractError, assignment_id, connect_runtime, poll_worker_inbox, public_fields, steering_inbox, status_delivery,
)


def result(**payload):
    return {"structuredContent": payload}

class SteeringSidecar(unittest.TestCase):
    def test_exact_delivery_survives_tool_error_without_changing_original_result(self):
        response=result(error={"code":"steering_required"},
                        steering_inbox={"assignment_id":"task","messages":[{"id":7,"revision":3}]})
        response["isError"]=True
        self.assertIsNone(steering_inbox(response,"other"))
        self.assertEqual(steering_inbox(response,"task")["messages"],[{"id":7,"revision":3}])
        self.assertTrue(response["isError"])
        self.assertEqual(response["structuredContent"]["error"]["code"],"steering_required")
        response["structuredContent"]["steering_inbox"]["messages"][0]["revision"]=None
        self.assertIsNone(steering_inbox(response,"task"))


    def test_idle_status_admits_only_exact_sidecar_and_keeps_verifier_route(self):
        verifier=OwnerVerifier("fixture","digest","pin")
        response=result(assignment={"id":"a","chat_id":"chat"},
                        steering_inbox={"assignment_id":"a","messages":[{"id":7,"revision":3}]})
        aid,page=status_delivery(response,None,verifier)
        self.assertEqual(aid,"a")
        self.assertEqual(verifier.route["chat_id"],"chat")
        self.assertEqual(page["steering_inbox"]["messages"],[{"id":7,"revision":3}])
        bad=result(assignment={"id":"b","chat_id":"foreign"},
                   steering_inbox={"assignment_id":"b","messages":[{"id":8,"revision":4}]})
        aid,page=status_delivery(bad,"a",verifier)
        self.assertEqual(aid,"a"); self.assertNotIn("steering_inbox",page)
        self.assertEqual(list(verifier.messages),[7])

    def test_verifier_combines_checking_and_terminal_sidecars_without_replacing_current(self):
        verifier=OwnerVerifier("fixture","digest","pin")
        first={"id":7,"revision":3,"signature_present":True,"owner_receipt_available":True}
        verifier.delivered({"messages":[first]},"a")
        verifier.prepare=Mock(return_value=ClientPath("fixture"))
        verifier._verify_prepared=Mock(return_value=({"origin_verified":True},"verified"))
        link=Mock()
        link.call.side_effect=[
            result(reported=True,proof={"kind":"owner","proof":{}},steering_inbox={"assignment_id":"a","messages":[{"id":8,"revision":4}]}),
            result(reported=True,acknowledged=True,steering_inbox={"assignment_id":"a","messages":[{"id":9,"revision":5}]})]
        receipt=verifier.verify(link,{"run_id":"run"},"a",7)
        self.assertTrue(receipt["origin_verified"])
        self.assertEqual([x["id"] for x in receipt["steering_inbox"]["messages"]],[8,9])
        self.assertEqual(sorted(verifier.messages),[7,8,9])
        self.assertNotIn("proof",receipt)
        self.assertEqual(verifier.frontiers["a"],{"message_id":7,"revision":3})
        self.assertEqual([c.kwargs["signature_state"] for c in link.call.call_args_list],["checking","verified"])


    def test_recovery_disposition_removes_old_sidecar_and_verifier_cache_without_accepting_it(self):
        verifier=OwnerVerifier("fixture","digest","pin")
        current={"id":9,"revision":5,"signature_present":True,"owner_receipt_available":True}
        old={"id":7,"revision":3,"signature_present":True,"owner_receipt_available":False}
        verifier.delivered({"messages":[old,current]},"a")
        verifier.prepare=Mock(return_value=ClientPath("fixture"))
        verifier._verify_prepared=Mock(return_value=({"origin_verified":True},"verified"))
        link=Mock()
        link.call.side_effect=[
            result(reported=True,proof={"kind":"owner","proof":{}},steering_inbox={"assignment_id":"a","messages":[old]}),
            result(reported=True,acknowledged=True,recovery_superseded_messages=[7],steering_inbox={"assignment_id":"a","messages":[{"id":10,"revision":6}]})]
        receipt=verifier.verify(link,{"run_id":"run"},"a",9)
        self.assertEqual(receipt["recovery_superseded_messages"],[7])
        self.assertEqual([m["id"] for m in receipt["steering_inbox"]["messages"]],[10])
        self.assertNotIn(7,verifier.messages)
        self.assertEqual(verifier.frontiers["a"],{"message_id":9,"revision":5})


class SignaturePreparationOrder(unittest.TestCase):
    def test_malformed_runner_result_is_pending_and_retry_publishes_only_real_verdict(self):
        from unittest.mock import patch
        from subprocess import CompletedProcess
        verifier=OwnerVerifier("prepared-fixture","synthetic","public-pin-fixture")
        verifier.delivered({"messages":[{"id":8,"revision":4,
            "signature_present":True,"owner_receipt_available":True,
            "text":"Fixture","attachments":[],"question_answer":None,"image":None}]}, "a")
        verifier.route={"chat_id":"chat","device_id":"device","app_instance_id":"app","recipient_role":"worker"}
        verifier.prepare=Mock(return_value=ClientPath("prepared-fixture"))
        link=Mock()
        def respond(method,**_):
            if method=="managed_status":
                return result(assignment={"id":"a","chat_id":"chat"},device_id="device",app_instance_id="app")
            return result(reported=True,acknowledged=True,proof={"kind":"owner","proof":{}})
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
        link.call.return_value = result(reported=True,proof={"kind":"owner","proof":{}})
        auth = {"run_id": "run", "runtime_token": "fixture-only"}
        output = []
        worker = Thread(target=lambda: output.append(verifier.verify(link, auth, "a", 8)))
        worker.start()
        try:
            self.assertTrue(prepared.wait(2))
            self.assertEqual(link.call.call_args_list, [call("managed_report_signature_check",
                message_id=8, expected_revision=4, signature_state="checking")])
        finally:
            release.set()
            worker.join(2)
        self.assertEqual(output, [{"origin_verified": False,"checking":True,"reason":"verification_preparation_pending"}])
        self.assertEqual(link.call.call_count, 1)
        self.assertEqual(verifier.verify(link,auth,"a",8,True),{"origin_verified":False})
        self.assertEqual(link.call.call_args_list[-1], call("managed_report_signature_check",
            message_id=8, expected_revision=4, signature_state="unavailable"))
        self.assertEqual(link.call.call_count, 2)


class BootstrapContract(unittest.TestCase):
    def test_retired_assignment_resumes_on_same_transport_without_delivering_new_content(self):
        event = {"kind": "assignment_changed"}
        link = Mock(side_effect=[
            result(assignment_id=None, messages=[], server_event=event,
                   next_action="continue_inbox_while_host_permits"),
            result(assignment_id="new", assignment={"id":"new"}, messages=[],
                   next_action="continue_inbox_while_host_permits"),
        ])
        aid, _ = poll_worker_inbox(link, {}, "old")
        self.assertIsNone(aid)
        aid, _ = poll_worker_inbox(link, {}, aid)
        self.assertEqual(aid, "new")
        self.assertEqual(link.call_args_list, [call("managed_read_inbox", wait_ms=60_000)] * 2)

    def test_assignment_transition_cannot_smuggle_new_delivery(self):
        response = result(assignment_id=None, messages=[{"id": 8}],
                          server_event={"kind":"assignment_changed"},
                          next_action="continue_inbox_while_host_permits")
        with self.assertRaises(RouteContractError):
            poll_worker_inbox(Mock(return_value=response), {}, "old")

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
        broker.assert_called_once_with("managed_read_inbox",wait_ms=60_000)

    def test_unassigned_worker_receives_exact_task_in_one_call(self):
        broker=Mock(return_value=result(assignment={"id":"a"},assignment_id="a",
            messages=[{"id":1}],next_action="continue_inbox_while_host_permits"))
        aid,page=poll_worker_inbox(broker,self.auth,None)
        self.assertEqual(aid,"a")
        self.assertEqual(page["messages"],[{"id":1}])
        broker.assert_called_once_with("managed_read_inbox",wait_ms=60_000)

    def test_inbox_preserves_typed_content_on_the_exact_first_delivery(self):
        message = {"id": 31, "revision": 4, "text": "Signed source stays exactly the same",
                   "signature_present": True, "artifacts": [{"id": a} for a in
                       ("pic", "notes", "sound", "document", "budget-only")]}
        kinds = ("image", "text", "audio", "resource_link", "resource_link")
        refs = [{"message_id": 31, "revision": 4, "artifact_id": artifact["id"],
                 "type": kind, "content_index": i+1 if i < 4 else None}
                for i, (artifact, kind) in enumerate(zip(message["artifacts"], kinds))]
        packet = result(assignment={"id":"a"}, assignment_id="a", messages=[message],
                        artifact_content=refs, next_action="continue_inbox_while_host_permits")
        packet["content"] = [{"type":"text", "text":"serialized envelope"},
            {"type":"image", "mimeType":"image/png", "data":"iVBORw0=", "_meta":{"private":"removed"}},
            {"type":"text", "text":"inert excerpt"},
            {"type":"audio", "mimeType":"audio/wav", "data":"UklGRg=="},
            {"type":"resource_link", "uri":"agent-chat-artifact://document",
             "name":"report.pdf", "size":123}]
        broker = Mock(return_value=packet)
        aid, page = poll_worker_inbox(broker, self.auth, None)
        self.assertEqual(aid, "a")
        self.assertEqual(page["messages"], [message])
        self.assertEqual(page["artifact_content"], refs)
        self.assertNotIn("artifact_blocks", packet["structuredContent"])
        blocks = page["artifact_blocks"]
        self.assertEqual([(x["artifact_id"], x["content_index"], x["block"]["type"])
                          for x in blocks], list(zip(("pic","notes","sound","document"), range(1,5), kinds)))
        self.assertEqual(blocks[0]["block"], {"type":"image", "mimeType":"image/png", "data":"iVBORw0="})
        self.assertEqual(blocks[2]["block"]["mimeType"], "audio/wav")
        self.assertEqual(blocks[3]["block"]["uri"], "agent-chat-artifact://document")
        broker.assert_called_once_with("managed_read_inbox",wait_ms=60_000)

    def test_inbox_drops_mismatched_typed_content_without_discarding_message_or_acking(self):
        message = {"id": 8, "revision": 3, "text": "unchanged",
                   "artifacts": [{"id": x} for x in ("a", "b", "c", "d", "e")]}
        def ref(artifact_id, content_index, **override):
            return dict({"message_id":8, "revision":3, "artifact_id":artifact_id,
                         "type":"image", "content_index":content_index}, **override)
        refs = [ref("a",1,revision=2), ref("b",2, message_id=9), ref("c",3,type="resource_link"),
                ref("d",0,type="text"),ref("foreign",4),ref("a",5,mime_type="image/jpeg"),
                ref("e",6),ref("e",7)]  # ambiguous duplicate must not substitute a different block.
        packet = result(assignment_id="a",messages=[message],artifact_content=refs,
                        next_action="continue_inbox_while_host_permits")
        pic = {"type":"image","mimeType":"image/png","data":"AA=="}
        packet["structuredContent"]["artifact_blocks"] = [{"block": pic}]  # not trusted wire content
        packet["content"] = [{"type":"text","text":"envelope"},pic,pic,
            {"type":"resource_link","uri":"file:///local/private.txt","name":"wrong"},pic,pic,pic,pic]
        broker = Mock(return_value=packet)
        aid, page = poll_worker_inbox(broker,self.auth,"a")
        self.assertEqual(aid,"a")
        self.assertEqual(page["messages"],[message])
        self.assertNotIn("artifact_blocks",page)
        broker.assert_called_once_with("managed_read_inbox",wait_ms=60_000)

    def test_legacy_revision_and_missing_content_remain_usable(self):
        packet = result(assignment_id="a",messages=[{"id":8,"revision":None,
            "artifacts":[{"id":"message-image:123"}]}],next_action="continue_inbox_while_host_permits",
            artifact_content=[{"message_id":8,"revision":None,"artifact_id":"message-image:123",
                "type":"resource_link","content_index":1}])
        broker=Mock(return_value=packet)
        _,page=poll_worker_inbox(broker,self.auth,"a")
        self.assertNotIn("artifact_blocks",page)
        packet["content"]=[{"type":"text","text":"envelope"},{"type":"resource_link",
            "uri":"agent-chat-artifact://message-image:123","name":"image.png"}]
        _,page=poll_worker_inbox(broker,self.auth,"a")
        self.assertEqual(page["artifact_blocks"][0]["artifact_id"],"message-image:123")

    def test_private_cli_publishes_matched_blocks_and_reads_fallback_via_same_assignment(self):
        from unittest.mock import patch
        from agent_chat_worker import serve_commands
        inbox = result(assignment_id="a",next_action="continue_inbox_while_host_permits",
            messages=[{"id":10,"revision":0,"artifacts":[{"id":"fixture-png"},{"id":"fixture-bin"}]}],
            artifact_content=[{"message_id":10,"revision":0,"artifact_id":"fixture-png",
                "type":"image","content_index":1},{"message_id":10,"revision":0,"artifact_id":"fixture-bin",
                "type":"resource_link","content_index":None}])
        inbox["content"] = [{"type":"text","text":"envelope"},
                           {"type":"image","mimeType":"image/png","data":"iVBORw0="}]
        link = Mock()
        link.call.side_effect = [inbox,result(artifact={"id":"fixture-bin"},content_base64="AQ==")]
        with patch("agent_chat_worker.receive_frame",side_effect=[
            {"op":"inbox","wait_ms":0},{"op":"read_artifact","artifact_id":"fixture-bin","mode":"original"},None,
        ]), patch("agent_chat_worker.emit") as emit:
            serve_commands(link,self.auth,"a")
        self.assertEqual(link.call.call_args_list,[
            call("managed_read_inbox",wait_ms=0),
            call("managed_read_artifact",artifact_id="fixture-bin",mode="original")])
        self.assertEqual(emit.call_args_list[0].args[0]["result"]["artifact_blocks"][0]["block"]["mimeType"],"image/png")
        self.assertEqual(emit.call_args_list[1].args[0]["result"]["content_base64"],"AQ==")

    def test_exact_poll_rejects_wrong_assignment(self):
        broker = Mock(return_value=result(assignment_id="other", messages=[],
            next_action="continue_inbox_while_host_permits"))
        with self.assertRaises(RouteContractError):
            poll_worker_inbox(broker, self.auth, "exact")
        broker.assert_called_once_with("managed_read_inbox", wait_ms=60_000)

    def test_typed_shutdown_is_not_a_reconnect(self):
        broker = Mock(return_value=result(next_action="stop_local_wait",
            server_event={"kind": "app_closing", "retry_same_instance": False}, messages=[]))
        aid, page = poll_worker_inbox(broker, self.auth, None)
        self.assertIsNone(aid)
        self.assertEqual(page["next_action"], "stop_local_wait")
        broker.assert_called_once()

    def test_worker_fresh_preference_cannot_reuse_old_identity(self):
        broker=Mock(return_value=result(run_id="r",agent_ref="new-ref",role="worker",
                                        slot=33,assignment=None,assignment_id=None))
        page,auth,aid=connect_runtime(broker,agent_ref="old-ref",accept_role="worker")
        broker.assert_called_once_with("managed_connect",agent_ref="old-ref",wait_ms=0)
        self.assertEqual(page["agent_ref"],"new-ref")
        self.assertEqual(page["slot"],33)
        self.assertIsNone(aid)
        self.assertEqual(auth,{"run_id":"r"})
        broker.return_value=result(run_id="r",agent_ref="old-ref",role="worker",
                                   slot=33,assignment=None,assignment_id=None)
        with self.assertRaises(RouteContractError):
            connect_runtime(broker,agent_ref="old-ref")

    def test_fresh_connect_model_optional(self):
        call=Mock(return_value=result(run_id="r",agent_ref="fresh",role="worker",
                                      slot=1,assignment=None,assignment_id=None,messages=[]))
        packet,auth,assignment=connect_runtime(call)
        call.assert_called_once_with("managed_connect",wait_ms=0)
        self.assertIsNone(assignment)
        self.assertEqual(packet["agent_ref"],"fresh")
        self.assertEqual(auth,{"run_id":"r"})
        call.reset_mock()
        connect_runtime(call,model="gpt-6.2-sol")
        call.assert_called_once_with("managed_connect",model="gpt-6.2-sol",wait_ms=0)

    def test_fresh_host_address_is_passthrough_metadata_only(self):
        label="/root/synthetic-worker"
        request=Mock(return_value=result(run_id="r",agent_ref="local-id",
            role="worker",slot=1,assignment=None,assignment_id=None,messages=[],agent_name=label))
        page,_,_=connect_runtime(request,model="gpt-6.2-sol",agent_name=label)
        request.assert_called_once_with("managed_connect",model="gpt-6.2-sol",wait_ms=0,agent_name=label)
        self.assertEqual(page["agent_ref"],"local-id")

    def test_worker_reenter_keeps_live_transport_or_resumes_exact_binding(self):
        from unittest.mock import patch
        from agent_chat_worker import serve_commands, LocalTransportError
        link=Mock()
        link.ready=False;link.session="old-transport";link.connect_unknown=False
        link.connect_hints={"agent_ref":"old-ref","slot_id":2,"agent_name":"/root/example","model":"test"}
        link.rpc.side_effect=[result(run_id="old-run"),LocalTransportError("http_error",404)]
        link.call.return_value=result(run_id="old-run",agent_ref="old-ref",role="worker",slot=2,recovery={"transport_authenticated":True},
            agent_name="/root/example",assignment=None,assignment_id=None,messages=[])
        with patch("agent_chat_worker.receive_frame",side_effect=[{"op":"reenter"},{"op":"reenter"},{"op":"quit"}]),patch("agent_chat_worker.emit") as emit:
            serve_commands(link,{"run_id":"old-run"},"old-assignment")
        self.assertEqual(link.rpc.call_count,2)
        link.initialize.assert_called_once()
        link.call.assert_called_once_with("managed_connect",wait_ms=0,agent_ref="old-ref",slot_id=2,agent_name="/root/example",model="test")
        self.assertEqual(link.connect_hints["slot_id"],2)
        self.assertEqual(link.connect_hints["agent_ref"],"old-ref")
        self.assertEqual(emit.call_args_list[1].args[0]["result"]["run_id"],"old-run")

    def test_worker_reenter_retired_binding_uses_same_transport(self):
        from unittest.mock import patch
        from agent_chat_worker import serve_commands
        for message in ("Invalid, expired or closed managed runtime session",
                        "This MCP session is not connected; call managed_connect"):
            link=Mock();link.ready=True;link.session="same";link.connect_unknown=False
            link.connect_hints={"agent_ref":"old","slot_id":2}
            link.rpc.return_value={"isError":True,**result(error={"code":"request_refused","message":message})}
            link.call.return_value=result(run_id="old",agent_ref="old",role="worker",slot=2,recovery={"transport_authenticated":True},
                assignment=None,assignment_id=None,messages=[])
            verifier=Mock()
            with patch("agent_chat_worker.receive_frame",side_effect=[{"op":"reenter"},{"op":"quit"}]),patch("agent_chat_worker.emit") as emit:
                serve_commands(link,{"run_id":"old"},"old-assignment",verifier)
            link.initialize.assert_not_called()
            link.call.assert_called_once_with("managed_connect",wait_ms=0,agent_ref="old",slot_id=2)
            self.assertEqual(link.connect_hints["slot_id"],2)
            verifier.frontiers.clear.assert_called_once()
            verifier.checking.clear.assert_called_once()
            self.assertEqual(emit.call_args_list[0].args[0]["result"]["run_id"],"old")

    def test_exact_connect_refusal_preserves_reason_without_unknown_or_fallback(self):
        from unittest.mock import patch
        from agent_chat_worker import serve_commands
        blocked="Cannot connect to slot 02: Previous assignment has unfinished owner messages. No other slot was selected."
        refusal={"isError":True,**result(error={"code":"request_refused","message":blocked})}
        with self.assertRaisesRegex(ConnectTargetBlocked,"unfinished owner messages"):
            connect_runtime(Mock(return_value=refusal),slot_id=2)
        with self.assertRaisesRegex(ConnectOutcomeUnknown,"Returned slot differs"):
            connect_runtime(Mock(return_value=result(run_id="wrong",agent_ref="fresh",role="worker",slot=3,assignment=None,assignment_id=None,messages=[])),slot_id=2)
        link=Mock();link.ready=True;link.session="same";link.connect_unknown=False
        link.connect_hints={"agent_ref":"old","slot_id":2}
        link.rpc.return_value={"isError":True,**result(error={"code":"request_refused","message":"This MCP session is not connected; call managed_connect"})}
        link.call.return_value=refusal
        with patch("agent_chat_worker.receive_frame",side_effect=[{"op":"reenter"},{"op":"quit"}]),patch("agent_chat_worker.emit") as emit:
            serve_commands(link,{"run_id":"old"},None)
        link.call.assert_called_once_with("managed_connect",wait_ms=0,agent_ref="old",slot_id=2)
        self.assertFalse(link.connect_unknown)
        self.assertEqual(emit.call_args_list[0].args[0]["error"],{"code":"connect_target_blocked","message":blocked})

    def test_worker_reenter_rejects_other_errors_and_unknown_connect(self):
        from unittest.mock import patch
        from agent_chat_worker import serve_commands
        exact="This MCP session is not connected; call managed_connect"
        for code,message,unknown in [("request_refused",exact+" (unknown)",False),
                                     ("steering_required",exact,False),
                                     ("request_refused",exact,True)]:
            link=Mock();link.ready=True;link.session="same";link.connect_unknown=unknown
            link.rpc.return_value={"isError":True,**result(error={"code":code,"message":message})}
            with patch("agent_chat_worker.receive_frame",side_effect=[{"op":"reenter"},{"op":"quit"}]),patch("agent_chat_worker.emit"):
                serve_commands(link,{"run_id":"old"},"a")
            link.initialize.assert_not_called();link.call.assert_not_called()

    def test_worker_reenter_timeout_is_not_proof_of_loss(self):
        from unittest.mock import patch
        from agent_chat_worker import serve_commands, LocalTransportError
        link=Mock();link.ready=False;link.session="old";link.connect_unknown=False
        link.rpc.side_effect=LocalTransportError("transport_or_frame_error")
        with patch("agent_chat_worker.receive_frame",side_effect=[{"op":"reenter"},{"op":"quit"}]),patch("agent_chat_worker.emit"):
            serve_commands(link,{"run_id":"old"},"a")
        link.initialize.assert_not_called();link.call.assert_not_called()

    def test_designated_leader_separate_approval(self):
        broker=Mock(side_effect=[
            result(state="pending_owner",recovery_request_id="rr",agent_ref="ref"),
            result(state="connected",recovery_request_id="rr",run_id="new-run",agent_ref="ref",role="leader",slot=2,assignment={"id":"a"},assignment_id="a")])
        args=dict(accept_role="leader",agent_ref="ref",restore=True)
        page,auth,aid=connect_runtime(broker,**args)
        self.assertEqual(page["state"],"pending_owner");self.assertIsNone(auth)
        page,auth,aid=connect_runtime(broker,**args)
        self.assertEqual(auth,{"run_id":"new-run"});self.assertEqual(aid,"a")
        self.assertEqual(broker.call_args_list[0],broker.call_args_list[1])

    def test_obsolete_secret_response_is_refused_not_used_for_reentry(self):
        broker=Mock(return_value=result(run_id="r",agent_ref="ref",agent_credential="obsolete-fixture",
            role="worker",slot=1,assignment=None,assignment_id=None))
        with self.assertRaisesRegex(RouteContractError,"Obsolete identity-secret"):
            connect_runtime(broker)
        broker.assert_called_once()

    def test_leader_decline_terminal_and_worker_cannot_request_approval(self):
        declined=result(state="declined",recovery_request_id="rr",agent_ref="ref")
        page,auth,aid=connect_runtime(Mock(return_value=declined),accept_role="leader",agent_ref="ref",restore=True)
        self.assertEqual(page["state"],"declined");self.assertIsNone(auth);self.assertIsNone(aid)
        broker=Mock()
        with self.assertRaises(RouteContractError):
            connect_runtime(broker,agent_ref="ref",restore=True)
        broker.assert_not_called()

    def test_unknown_model_is_optional_metadata_not_role(self):
        broker=Mock(return_value=result(run_id="r",agent_ref="fresh",role="worker",slot=1,assignment=None,assignment_id=None,model="unknown"))
        page,auth,aid=connect_runtime(broker,model="unknown")
        broker.assert_called_once_with("managed_connect",model="unknown",wait_ms=0)
        self.assertEqual(page["model"],"unknown")
        self.assertEqual(auth,{"run_id":"r"});self.assertIsNone(aid)

    def test_pending_owner_never_grants_runtime(self):
        for other in ({"run_id":"forged"},{"assignment":{"id":"foreign"}},{"messages":[{"id":1}]},{"agent_ref":"foreign"}):
            packet=dict(state="pending_owner",recovery_request_id="rr",agent_ref="ref");packet.update(other)
            broker=Mock(return_value=result(**packet))
            with self.assertRaises(RouteContractError):
                connect_runtime(broker,accept_role="leader",agent_ref="ref",restore=True)
        with self.assertRaises(RouteContractError):
            connect_runtime(Mock(return_value=result(state="pending_owner",recovery_request_id="rr")))

    def test_connect_returns_first_exact_typed_page_without_poll_or_secret(self):
        from agent_chat_worker import public_fields
        msg={"id":9,"revision":3,"signature_present":True,"artifacts":[{"id":"png"}]}
        packet=result(run_id="r",agent_ref="fresh",runtime_token="fixture-token",role="worker",
            slot=2,assignment={"id":"a","chat_id":"chat"},assignment_id="a",messages=[msg],
            artifact_content=[{"message_id":9,"revision":3,"artifact_id":"png","type":"image","content_index":1}])
        packet["content"]=[{"type":"text","text":"fixture"},{"type":"image","mimeType":"image/png","data":"AA=="}]
        broker=Mock(return_value=packet)
        page,auth,aid=connect_runtime(broker,agent_ref="ref")
        self.assertEqual(aid,"a")
        self.assertEqual(page["messages"],[msg])
        self.assertEqual(page["artifact_blocks"][0]["block"]["type"],"image")
        self.assertNotIn("runtime_token",public_fields(page))
        self.assertEqual(auth,{"run_id":"r"})
        broker.assert_called_once()

    def test_worker_checks_returned_role_slot_and_initial_privacy(self):
        for other in ({"role":"leader"}, {"slot":0}, {"slot":34}, {"slot":True}, {"assignment":{"id":"foreign"}}):
            packet = dict(run_id="r", agent_ref="ref", runtime_token="fixture-token", role="worker", slot=2, assignment=None,assignment_id=None)
            packet.update(other)
            broker = Mock(return_value=result(**packet))
            with self.assertRaises(RouteContractError):
                connect_runtime(broker,accept_role="worker")
            broker.assert_called_once()

    def test_invalid_or_unset_role_and_restore_errors_do_not_call(self):
        for args in ({"accept_role":None},{"accept_role":"unknown"},{"restore":True},
                     {"accept_role":"leader"},{"slot_id":True},{"restore":"true"}):
            broker=Mock()
            with self.assertRaises(RouteContractError):
                connect_runtime(broker,**args)
            broker.assert_not_called()

    def test_connect_transport_failure_is_unknown_and_never_replayed(self):
        broker = Mock(side_effect=ConnectionResetError("should not appear in client report"))
        with self.assertRaisesRegex(ConnectOutcomeUnknown, "do not replay") as fault:
            connect_runtime(broker,agent_ref="synthetic-run")
        self.assertNotIn("should not appear",str(fault.exception))
        broker.assert_called_once()


if __name__ == "__main__":
    unittest.main()
