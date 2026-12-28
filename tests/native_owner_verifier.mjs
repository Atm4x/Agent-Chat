import { readFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import assert from 'node:assert/strict';
import vm from 'node:vm';

const [bundle = 'target/native-owner-verifier.js', python = 'python'] = process.argv.slice(2);
const ctx = vm.createContext({});
assert.equal(vm.runInContext('typeof crypto + "," + typeof TextEncoder', ctx), 'undefined,undefined');
vm.runInContext(readFileSync(bundle, 'utf8'), ctx);
const verifyOwner = vm.runInContext('Verifier.verifyOwner', ctx);
const fixture = (rsa, device = '') => JSON.parse(execFileSync(python, ['-B','-c',
    'import sys,json,time;sys.path.insert(0,"tests");from managed_verifier_cli import fixture;p,i=fixture(sys.argv[1]=="rsa",sys.argv[2] or None);print(json.dumps([p,i,int(time.time())]))',
    rsa?'rsa':'es256', device], {encoding:'utf8'}));
const [pin, original, now] = fixture(false);
assert.equal(verifyOwner(pin, original, now), true);
for (const modify of [
    x => { x.payload.text += '.'; },
    x => { x.revision++; },
    x => { delete x.route.recipient_role; },
    x => { x.route.recipient_role = 'leader'; },
    x => { x.route.assignment_id += '-different'; },
    x => { x.replay_after = {message_id: x.message_id, revision: x.revision}; },
    x => { delete x.proof; },
    x => { x.replay_after = {}; },
    x => { x.replay_after.message_id = -1; },
]) {
    const changed = structuredClone(original);
    modify(changed);
    assert.equal(verifyOwner(pin, changed, now), false);
}
assert.equal(verifyOwner('A'.repeat(43), original, now), false);
assert.equal(verifyOwner(pin, original, now + 3600), false);
// Fresh signatures and matching fingerprints are not enough when the owner
// credential carries a noncanonical device ID.
for (const malformed of ['ABCDEFAB-1234-4567-8123-ABCDEF012345','not-a-device-uuid']) {
    const [badPin, badInput, badNow] = fixture(false, malformed);
    assert.equal(verifyOwner(badPin,badInput,badNow),false);
}
const [rsaPin, rsaInput, rsaNow] = fixture(true);
assert.equal(verifyOwner(rsaPin, rsaInput, rsaNow), true);
for(const mutate of [
    x=>{x.payload.text+='.';},
    x=>{x.proof.delegation.assertion.signature=original.proof.delegation.assertion.signature;},
    x=>{x.proof.delegation.pin.public_key=original.proof.delegation.pin.public_key;},
]) {
    const changed=structuredClone(rsaInput);mutate(changed);
    assert.equal(verifyOwner(rsaPin,changed,rsaNow),false);
}
const cross=structuredClone(original);
cross.proof.delegation.assertion.signature=rsaInput.proof.delegation.assertion.signature;
assert.equal(verifyOwner(pin,cross,now),false);
console.log('Native V8 owner verifier: valid ES256 and RS256 accepted; alteration, missing/wrong role, revision, binding, replay, missing proof, wrong pin, expiry and cross-algorithm attempts rejected.');

const [v2pin,v2,now2]=JSON.parse(execFileSync(python,['-B','-c','import sys,json,time;sys.path.insert(0,"tests");from managed_verifier_cli import fixture;p,i=fixture(stable=True);print(json.dumps([p,i,int(time.time())]))'],{encoding:'utf8'}));
assert.equal(verifyOwner(v2pin,v2,now2),true);
const replacement=structuredClone(v2);replacement.route.run_id='new-generation';replacement.route.assignment_id='new-assignment';
assert.equal(verifyOwner(v2pin,replacement,now2),true);
for(const key of ['chat_id','reservation_id','slot','profile_sha256','project_sha256','execution_epoch','project_write_epoch','recipient_role']) {
 const wrong=structuredClone(v2);wrong.route[key]='changed';assert.equal(verifyOwner(v2pin,wrong,now2),false,key);
}
const bad=structuredClone(v2);bad.payload.text+='tampered';assert.equal(verifyOwner(v2pin,bad,now2),false);
assert.equal(verifyOwner(v2pin,v2,now2+3600),false);
console.log('Stable v2 receipt: replacement route accepted only with the same reservation, scope, revision and grant; wrong scope/tamper/expiry rejected.');
