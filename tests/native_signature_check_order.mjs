import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import vm from "node:vm";

const source=readFileSync(new URL("../tools/native_owner_verifier/live-probe.js",import.meta.url),"utf8");
const route={run_id:"run",assignment_id:"assignment",chat_id:"chat",device_id:"dev",app_instance_id:"app",recipient_role:"worker"};
for(const expected of ["verified","unavailable","failed"]){
  const calls=[];
  let release,entered;
  const pending=new Promise(resolve=>{release=resolve;});
  const preparing=new Promise(resolve=>{entered=resolve;});
  const reply=structuredContent=>({structuredContent});
  const context={tools:{
    mcp__agent_chat__managed_status:async()=>reply({device_id:"dev",app_instance_id:"app",assignment:{id:"assignment",chat_id:"chat"}}),
    mcp__agent_chat__managed_read_inbox:async()=>reply({assignment_id:"assignment",messages:[{
      id:8,revision:4,text:"Synthetic",attachments:[],question_answer:null,image:null,
      signature_present:true,owner_receipt_available:true
    }]}),
    mcp__agent_chat__managed_report_signature_check:async p=>{
      assert.equal(p.assignment_id,"assignment");
      assert.equal(p.run_id,"run");
      assert.equal(p.message_id,8);
      assert.equal(p.expected_revision,4);
      calls.push(p.signature_state);
      return reply({reported:true});
    },
    mcp__agent_chat__managed_verify_owner_message:async()=>{calls.push("proof");return reply({});},
    mcp__agent_chat__managed_ack_message:async()=>assert.fail("Verifier must not ACK"),
  }};
  const verify=vm.runInNewContext(source+"\nverifyLiveOwner",context);
  const auth={run_id:"run",runtime_token:"fixture-only"};
  const broken=await verify(async()=>assert.fail("invalid replay cursor reached preparation"),
    auth,route,{message_id:0});
  assert.equal(broken.checking,true);
  assert.equal(broken.reason,"invalid_replay_revision");
  assert.deepEqual(calls,["checking"]);
  const process=verify(async()=>{
    calls.push("prepare");
    entered();
    await pending;
    if(expected==="unavailable") throw Error("synthetic blocked pin source");
    return {pin:"synthetic",Verifier:{verifyOwnerResult(_pin,packet){
      calls.push("verifier");
      return expected==="verified"&&packet.payload.text==="Synthetic"?"verified":"failed";
    }}};
  },auth,route,{message_id:0,revision:0});
  await preparing;
  assert.deepEqual(calls,["checking","prepare"],"checking must be recorded while preparation is blocked");
  release();
  let outcome=await process;
  if(expected==="unavailable"){
    assert.equal(outcome.checking,true);
    assert.deepEqual(calls,["checking","prepare"],"recoverable prerequisite must not publish a terminal state");
    outcome=await verify(async()=>{throw Error("synthetic confirmed unavailable");},auth,route,
      {message_id:0,revision:0},{finalizeUnavailable:true});
  }
  assert.equal(outcome.origin_verified,expected==="verified");
  assert.equal(calls.at(-1),expected);
  assert.equal(calls.includes("proof"),expected!=="unavailable");
  assert.equal(calls.filter(s=>s==="checking").length,1);
}
console.log("Native reference: missing replay revision stays checking; corrected retry, mismatch and explicit unavailable; no ACK.");
