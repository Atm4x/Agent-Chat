/* Native functions.exec probe. Insert only independently handed off route
   metadata/pin and the existing runtime memory reference, not credential text. */
const liveOwnerChecks = new WeakMap();
async function verifyLiveOwner(prepare, auth, expected, replayAfter, page, {finalizeUnavailable=false}={}) {
  const shape = result => {
    if (result.isError || !result.structuredContent || typeof result.structuredContent !== 'object')
      throw Error('agent_chat_response');
    return result.structuredContent;
  };
  if(auth.run_id!==expected.run_id||page.assignment_id!==expected.assignment_id)
    return {origin_verified:false,reason:"unexpected_inbox_route"};
  if(!Number.isSafeInteger(replayAfter?.message_id)||replayAfter.message_id<0)
    return {origin_verified:false,reason:"missing_exact_replay_floor",checking:false};
  const messages=(page.messages??[]).filter(m=>m.id>replayAfter.message_id);
  if(messages.length!==1) return {origin_verified:false,reason:"expected_one_fresh_message"};
  const m=messages[0];
  const report=async signature_state=>{
    const r=shape(await tools.mcp__agent_chat__managed_report_signature_check({
      message_id:m.id,expected_revision:m.revision??0,signature_state
    }));
    if(r.reported!==true) throw Error("signature_status_not_recorded");
    return r;
  };
  const key=JSON.stringify([expected.assignment_id,m.id,m.revision]);
  let started=liveOwnerChecks.get(auth);
  if(!started){started=new Map();liveOwnerChecks.set(auth,started);}
  if(!started.has(key)||started.get(key)===null) {
    const begin=await report("checking");
    started.set(key,begin.proof);
  }
  let state=null, verdict={origin_verified:false,reason:"verification_preparation_pending",checking:true};
  try {
    if(m.signature_present===false) {
      state="unsigned"; verdict={origin_verified:false,reason:"unsigned"};
    } else if(m.owner_receipt_available===true) {
      if(!Number.isSafeInteger(replayAfter.revision)||replayAfter.revision<0||
         !Number.isSafeInteger(m.revision)||m.revision<=replayAfter.revision){
        return {...verdict,reason:"invalid_replay_revision"};
      }
      const {Verifier,pin}=await prepare();
      const scoped=started.get(key);
      if(scoped?.kind!=="owner") throw Error("owner_proof_unavailable");
      const proof=scoped.proof;
      const payload=Object.fromEntries(["text","attachments","question_answer","image"].map(k=>[k,m[k]]));
      const scope=m.owner_reservation_scope??{};
      if(Object.entries(scope).some(([k,v])=>Object.hasOwn(expected,k)&&expected[k]!==v))throw Error("reservation_scope_changed");
      const packet={route:{...scope,...expected},message_id:m.id,revision:m.revision,replay_after:replayAfter,payload,proof};
      const now=Math.floor(Date.now()/1000);
      const actual=Verifier.verifyOwnerResult(pin,packet,now);
      if(actual==="failed") {
        state="failed"; verdict={origin_verified:false,reason:"signature_or_payload_mismatch"};
      } else if(actual==="verified"&&
        Verifier.verifyOwnerResult(pin,{...packet,payload:{...payload,text:payload.text+"."}},now)==="failed") {
        state="verified"; verdict={origin_verified:true,message_id:m.id,revision:m.revision,negative_control_rejected:true,text:m.text};
      }
    }
  } catch {
    // Missing preparation/proof is not a cryptographic verdict. Never output the exception or packet.
  }
  if(state===null&&finalizeUnavailable){
    state="unavailable"; verdict={origin_verified:false,reason:"verification_unavailable"};
  }
  if(state!==null){
    const receipt=await report(state);
    if(state==="verified"&&receipt.acknowledged!==true) throw Error("acceptance_not_recorded");
    started.delete(key);
  }
  return verdict;
}
