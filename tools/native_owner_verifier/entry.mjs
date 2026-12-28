import { p256 } from '@noble/curves/p256';
import { ed25519 } from '@noble/curves/ed25519';
import { sha256 } from '@noble/hashes/sha256';
import jsbn from 'node-forge/lib/jsbn.js';

const ABC='ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_';
function encode(a) {
  let n=0,v=0,s='';
  for(const x of a){v=(v<<8)|x;n+=8;while(n>=6){n-=6;s+=ABC[(v>>n)&63];}}
  return n ? s+ABC[(v<<(6-n))&63] : s;
}
function decode(s) {
  if(typeof s!=='string'||s.length>524288||s.length%4===1) throw Error();
  let n=0,v=0,a=[];
  for(const c of s){const i=ABC.indexOf(c);if(i<0) throw Error();v=(v<<6)|i;n+=6;if(n>=8){n-=8;a.push((v>>n)&255);}}
  const out=Uint8Array.from(a);
  if(encode(out)!==s) throw Error();
  return out;
}
const utf8=s=>Uint8Array.from(encodeURIComponent(s).replace(/%([a-fA-F0-9]{2})|./g,(x,h)=>h?String.fromCharCode(parseInt(h,16)):x), c=>c.charCodeAt(0));
const concat=(...a)=>Uint8Array.from(a.flatMap(x=>Array.from(x)));
const hash=s=>encode(sha256(s));
const json=x=>utf8(JSON.stringify(x));
function ordered(v,k){
  if(v===null||typeof v!=='object'||Object.keys(v).length!==k.length||!k.every(x=>Object.hasOwn(v,x))) throw Error();
  return Object.fromEntries(k.map(x=>[x,v[x]]));
}
function optional(v,k){return v===null?null:ordered(v,k)}
const hex = a => Array.from(a, n => n.toString(16).padStart(2,'0')).join('');

// RSA public operation from node-forge; compare the entire RFC 8017 encoded
// block so that only canonical SHA-256 DigestInfo / PKCS1 v1.5 is accepted.
function verifyHello(encoded, signature, digest) {
  if (!encoded.startsWith('rsa:')) {
    const key = decode(encoded);
    if(key.length!==65||key[0]!==4) throw Error();
    p256.Signature.fromDER(signature); // Reject malformed DER before reaching a verdict.
    return p256.verify(signature,digest,key,{format:'der',lowS:false});
  }
  const parts=encoded.slice(4).split('.');
  if(parts.length!==2) throw Error();
  const n=decode(parts[0]),e=decode(parts[1]);
  if(![256,384,512].includes(n.length)||n[0]<128||!(n[n.length-1]&1)||
     encode(e)!=='AQAB'||signature.length!==n.length) throw Error();
  const modulus=new jsbn.BigInteger(hex(n),16), representative=new jsbn.BigInteger(hex(signature),16);
  if(representative.compareTo(modulus)>=0) return false;
  const digestInfo='3031300d060960864801650304020105000420'+hex(digest);
  const em='0001'+'ff'.repeat(n.length-3-digestInfo.length/2)+'00'+digestInfo;
  return representative.modPowInt(65537,modulus).toString(16).padStart(n.length*2,'0')===em;
}
export function verifyOwnerResult(pin,i,now) {
  try {
    if(!Number.isSafeInteger(i.message_id)||!Number.isSafeInteger(i.revision)||
       !Number.isSafeInteger(i.replay_after.message_id)||i.replay_after.message_id<0||
       !Number.isSafeInteger(i.replay_after.revision)||i.replay_after.revision<0||
       i.message_id<=i.replay_after.message_id||i.revision<=i.replay_after.revision) return "retry";
    const r=i.route,d=i.proof.delegation;
    if(i.proof.verification!=='signed'||!['worker','leader'].includes(r.recipient_role)||decode(pin).length!==32) return "retry";
    const k=ordered(d.pin,['device_id','credential_id','public_key']);
    const credential=decode(k.credential_id);
    if(!/^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/.test(k.device_id)||
       credential.length===0||credential.length>1024) return "retry";
    const a=ordered(d.authorization,['device_id','instance_id','fingerprint','message_public_key','challenge_nonce','expires_at','lease_expires_at']);
    if(hash(json(k))!==pin||a.fingerprint!==pin||k.device_id!==r.device_id||a.device_id!==r.device_id||a.instance_id!==r.app_instance_id||decode(a.challenge_nonce).length!==32) return "retry";
    const issued=a.expires_at-120;
    if(!Number.isSafeInteger(a.expires_at)||!Number.isSafeInteger(a.lease_expires_at)||issued<0||issued>now||now>=a.lease_expires_at||a.lease_expires_at-issued>86400) return "retry";
    const challenge=hash(concat(utf8('agent-chat/pool/device-message-authorization/v2\0'),json(a)));
    const client=json({type:'webauthn.get',challenge,origin:'https://agent-chat.local',crossOrigin:false});
    const ad=decode(d.assertion.authenticator_data);
    if(k.credential_id!==d.assertion.credential_id||encode(client)!==d.assertion.client_data_json||ad.length!==37||
       encode(ad.slice(0,32))!==hash(utf8('agent-chat.local'))||(ad[32]&5)!==5||(ad[32]&0xd8)!==0) return "retry";
    const helloSignature=decode(d.assertion.signature);
    if(helloSignature.length===0) return "retry";
    const b=ordered(i.proof.receipt.body,['version','owner','device_id','app_instance_id','authorization_id','scope','message_sha256','signed_at','expires_at']);
    if(![1,2].includes(b.version))return "retry";
    const stable=b.version===2;
    const s=b.scope=ordered(b.scope,stable?['chat_id','recipient_role','message_id','revision','project_sha256','execution_epoch','project_write_epoch','reservation_id','slot','profile_sha256']:['chat_id','run_id','recipient_role','assignment_id','message_id','revision','project_sha256','execution_epoch','project_write_epoch']);
    if(stable && (r.recipient_role!=='worker'||!/^([a-f0-9]{32}|[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12})$/.test(s.reservation_id)||!Number.isSafeInteger(s.slot)||s.slot<1||s.slot>33||decode(s.profile_sha256).length!==32||['reservation_id','slot','profile_sha256','project_sha256','execution_epoch','project_write_epoch'].some(k=>r[k]!==s[k]))) return "retry";
    if(b.owner!=='owner'||b.device_id!==r.device_id||b.app_instance_id!==r.app_instance_id||b.authorization_id!==a.challenge_nonce||
       !Number.isSafeInteger(b.signed_at)||b.signed_at<issued||b.signed_at>now||b.expires_at!==a.lease_expires_at||
       (stable?['chat_id','recipient_role']:['chat_id','run_id','recipient_role','assignment_id']).some(k=>r[k]!==s[k])||s.message_id!==i.message_id||s.revision!==i.revision||
       !Number.isSafeInteger(s.execution_epoch)||s.execution_epoch<0||!Number.isSafeInteger(s.project_write_epoch)||s.project_write_epoch<0||
       (s.project_sha256!==null&&decode(s.project_sha256).length!==32))return "retry";
    const p=ordered(i.payload,['text','attachments','question_answer','image']);
    p.question_answer=optional(p.question_answer,['question_id','request_id','question','option_index','answer']);
    p.image=optional(p.image,['name','mime','width','height','size_bytes','sha256',...(p.image&&Object.hasOwn(p.image,'local_path')?['local_path']:[])]);
    if(typeof p.text!=='string'||!Array.isArray(p.attachments)||!p.attachments.every(x=>typeof x==='string')||decode(b.message_sha256).length!==32) return "retry";
    const signature=decode(i.proof.receipt.signature),key=decode(a.message_public_key);
    if(signature.length!==64||key.length!==32) return "retry";
    if(!verifyHello(k.public_key,helloSignature,sha256(concat(ad,sha256(client))))) return "failed";
    if(hash(json(p))!==b.message_sha256) return "failed";
    return ed25519.verify(signature,concat(utf8(stable?'agent-chat/managed-owner-message/v2\0':'agent-chat/managed-owner-message/v1\0'),json(b)),key,{zip215:false}) ? 'verified' : 'failed';
  } catch {return "retry";}
}

export function verifyOwner(pin,input,now) {
  return verifyOwnerResult(pin,input,now)==="verified";
}
