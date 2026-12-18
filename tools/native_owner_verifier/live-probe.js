/* Native functions.exec probe. Insert only independently handed off route
   metadata/pin and the existing runtime memory reference, not credential text. */
async function verifyLiveOwner(Verifier, auth, expected, pin, replayAfter) {
  const shape = result => {
    if (result.isError || !result.structuredContent || typeof result.structuredContent !== 'object')
      throw Error('agent_chat_response');
    return result.structuredContent;
  };
  const status=shape(await tools.mcp__agent_chat__managed_status(auth));
  if (status.assignment?.id!==expected.assignment_id || status.assignment?.chat_id!==expected.chat_id ||
      status.device_id!==expected.device_id || status.app_instance_id!==expected.app_instance_id ||
      auth.run_id!==expected.run_id) return {origin_verified:false,reason:"unexpected_route"};
  const exact={...auth,assignment_id:expected.assignment_id};
  const page=shape(await tools.mcp__agent_chat__managed_read_inbox({...exact,wait_ms:0}));
  if(page.assignment_id!==expected.assignment_id) return {origin_verified:false,reason:"unexpected_inbox_route"};
  const messages=(page.messages??[]).filter(m=>m.id>replayAfter.message_id);
  if(messages.length!==1) return {origin_verified:false,reason:"expected_one_fresh_message"};
  const m=messages[0];
  if(!m.owner_receipt_available)return {origin_verified:false,reason:"missing_owner_proof"};
  const proof=shape(await tools.mcp__agent_chat__managed_verify_owner_message({...exact,message_id:m.id}));
  const payload=Object.fromEntries(["text","attachments","question_answer","image"].map(k=>[k,m[k]]));
  const packet={route:expected,message_id:m.id,revision:m.revision,replay_after:replayAfter,payload,proof};
  const now=Math.floor(Date.now()/1000);
  if(!Verifier.verifyOwner(pin,packet,now)) return {origin_verified:false,reason:"invalid_expired_or_pin_mismatch"};
  if(Verifier.verifyOwner(pin,{...packet,payload:{...payload,text:payload.text+"."}},now))
    return {origin_verified:false,reason:"negative_control_failed"};
  // Only here may the fresh model see the exact validated instruction.
  return {origin_verified:true,message_id:m.id,revision:m.revision,negative_control_rejected:true,text:m.text};
}
