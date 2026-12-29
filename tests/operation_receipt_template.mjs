import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import test from "node:test";

const skill = readFileSync(new URL("../skill_sections/managed_pool.md", import.meta.url), "utf8");
const match = skill.match(/<!-- direct-operation-receipt-template -->\s*```js\s*([\s\S]*?)```\s*<!-- \/direct-operation-receipt-template -->/);
assert.ok(match, "the emitted skill must carry the runnable canonical template");
const retain = new Function(match[1] + "\nreturn retainCodingReceipt;")();

function run(raw, failStore = false) {
  const calls = [];
  const result = retain(raw, "req-42", "receipt",
    value => calls.push(["emit", value]),
    (key, value) => {
      calls.push(["save", key, value]);
      assert.deepEqual(JSON.parse(JSON.stringify(value)), value);
      if (failStore) throw new Error("synthetic host serialization failure");
    });
  assert.deepEqual(calls[0], ["emit", result]);
  assert.deepEqual(calls[1], ["save", "receipt", result]);
  assert.equal(result.request_id, "req-42");
  return {result, calls};
}
test("ordinary success retains exact receipt and emits before store", () => {
  const {result} = run({isError:false, structuredContent:{
    operation_id:123, status:"succeeded", finished:true, exit_code:0, next_action:"done",
    owner_signature:"private-proof", steering_inbox:{messages:[{proof:"private-proof"}]},
    output_delta:{stdout:{data:"private-output"}}
  }});
  assert.equal(result.operation_id,123);
  assert.equal(result.finished,true);
  assert.equal(result.exit_code,0);
  assert.equal(result.outcome,"receipt_observed");
  assert.equal(result.steering_present,true);
  assert.ok(!JSON.stringify(result).includes("private-proof"));
  assert.ok(!JSON.stringify(result).includes("private-output"));
});
test("missing structuredContent plain coding error is not lost", () => {
  const {result,calls} = run({isError:true,content:[{type:"text",text:"Workspace path does not exist"}]}, true);
  assert.equal(result.source,"content_text");
  assert.equal(result.fallback,"Workspace path does not exist");
  assert.equal(result.operation_id,null);
  assert.equal(result.outcome,"unknown");
  assert.deepEqual(calls[2],["emit",{request_id:"req-42",receipt_storage_failed:true}]);
});
test("plain text fallback without isError is retained but unknown", () => {
  const {result}=run({content:[{type:"text",text:"Host returned a diagnostic only"}]});
  assert.equal(result.fallback,"Host returned a diagnostic only");
  assert.equal(result.isError,null);
  assert.equal(result.outcome,"unknown");
});
test("content-only structured receipt survives projection and can be reconciled", () => {
  const {result} = run({isError:false,content:[{type:"text",text:JSON.stringify({
    operation_id:42,status:"running",finished:false,next_action:"wait",runtime_token:"hidden"
  })}]});
  assert.equal(result.source,"content_json");
  assert.equal(result.operation_id,42);
  assert.equal(result.finished,false);
  assert.equal(result.next_action,"wait");
  assert.ok(!JSON.stringify(result).includes("hidden"));
});
test("explicit managed refusal preserves code without treating error as terminal receipt", () => {
  const {result}=run({isError:true,structuredContent:{error:{code:"request_refused",message:"Path refused"}}});
  assert.equal(result.outcome,"explicit_refusal");
  assert.deepEqual(result.error,{code:"request_refused",message:"Path refused"});
  assert.equal(result.operation_id,null);
});
test("null, undefined, missing ID and non-text response remain JSON-safe unknown", () => {
  for (const raw of [null,undefined,{}, {isError:false,structuredContent: {}},
    {content:[{type:"image",data:"private-image"}]}]) {
    const {result}=run(raw);
    assert.equal(result.outcome,"unknown");
    assert.equal(result.operation_id,null);
    assert.ok(!JSON.stringify(result).includes("private-image"));
  }
});
test("private diagnostic and malformed JSON are not retained", () => {
  const {result}=run({isError:true,content:[{type:"text",text:"Error: authorization: Bearer private-token"}]});
  assert.ok(!JSON.stringify(result).includes("private-token"));
  const broken=run({isError:true,content:[{type:"text",text:'{"proof":"private-proof"'}]}).result;
  assert.ok(!JSON.stringify(broken).includes("private-proof"));
});
