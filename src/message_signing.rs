use crate::{approval, pool::DeviceChallenge, identity::{Evidence, Kind, Request}, store::Result};
use ring::{rand::SystemRandom, signature::{Ed25519KeyPair, KeyPair}};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};

pub const GRANT_SECONDS: u64 = 3600;
const RETAINED_MESSAGES: usize = 200;
const MAX_AGENTS: usize = 32;
const DOMAIN: &[u8] = b"agent-chat/owner-message/v2\0";

/// Canonical origin payload. Path references are signed as strings, not as
/// file contents; delivery flags and execution authorization are not part of it.
#[derive(Serialize)]
pub(crate) struct MessagePayload<'a> {
    pub text: &'a str,
    pub attachments: &'a [String],
    pub question_answer: Option<&'a crate::store::QuestionAnswer>,
    pub image: Option<&'a crate::attachments::ImageInfo>,
}
impl<'a> MessagePayload<'a> {
    #[cfg(test)]
    fn text(text:&'a str)->Self{Self{text,attachments:&[],question_answer:None,image:None}}
}

pub struct PendingKey {
    key: Ed25519KeyPair,
}
impl PendingKey {
    pub fn new() -> Result<Self> {
        let doc=Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_|"Cannot generate temporary message key")?;
        let key=Ed25519KeyPair::from_pkcs8(doc.as_ref()).map_err(|_|"Cannot initialize temporary message key")?;
        Ok(Self{key})
    }
    pub fn public_key(&self)->String {approval::b64(self.key.public_key().as_ref())}
}

#[derive(Clone, Debug, Serialize)]
pub struct SignedBody {
    version: u8,
    pub delegation_id: String,
    agent: String,
    session: String,
    device: String,
    app_instance: String,
    audience: String,
    role: &'static str,
    pub message_id: i64,
    message_sha256: String,
    pub sequence: u32,
    signed_at: u64,
    expires_at: u64,
}
#[derive(Clone, Debug, Serialize)]
pub struct Receipt {
    pub body: SignedBody,
    pub signature: String,
}

// One genuine owner presence, one process-local signing key. Neither the key
// nor a particular message can grant an execution capability.
const DEVICE_DOMAIN: &[u8] = b"agent-chat/managed-owner-message/v1\0";
const RESERVATION_DOMAIN: &[u8] = b"agent-chat/managed-owner-message/v2\0";
const DEVICE_RECEIPTS: usize = 6 * RETAINED_MESSAGES;

#[derive(Clone, Debug, Serialize)]
pub(crate) struct DeviceSigningProof {
    pub authorization: DeviceChallenge,
    pub pin: approval::Pin,
    pub assertion: approval::Assertion,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub(crate) struct DeviceMessageScope {
    pub chat_id: String,
    #[serde(default,skip_serializing_if="String::is_empty")]
    pub run_id: String,
    pub recipient_role: String,
    #[serde(default,skip_serializing_if="String::is_empty")]
    pub assignment_id: String,
    pub message_id: i64,
    pub revision: i64,
    pub project_sha256: Option<String>,
    pub execution_epoch: i64,
    pub project_write_epoch: i64,
    #[serde(skip_serializing_if="Option::is_none")]
    pub reservation_id: Option<String>,
    #[serde(skip_serializing_if="Option::is_none")]
    pub slot: Option<i64>,
    #[serde(skip_serializing_if="Option::is_none")]
    pub profile_sha256: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct DeviceSignedBody {
    pub(crate) version: u8,
    owner: &'static str,
    device_id: String,
    app_instance_id: String,
    authorization_id: String,
    pub scope: DeviceMessageScope,
    message_sha256: String,
    signed_at: u64,
    pub(crate) expires_at: i64,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct DeviceReceipt {
    pub body: DeviceSignedBody,
    pub signature: String,
}

impl DeviceReceipt {
    pub(crate) fn verify_payload(&self, public_key: &str, payload: &MessagePayload<'_>) -> Result<()> {
        let wire=serde_json::to_vec(payload).map_err(|e|e.to_string())?;
        if self.body.message_sha256!=approval::b64(&approval::hash(&wire)) {
            return Err("Signed owner message payload changed".into());
        }
        let mut signed=if self.body.version==2 {RESERVATION_DOMAIN}else{DEVICE_DOMAIN}.to_vec();
        signed.extend(serde_json::to_vec(&self.body).map_err(|e|e.to_string())?);
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519,approval::decode(public_key)?)
            .verify(&signed,&approval::decode(&self.signature)?)
            .map_err(|_|"Invalid signed owner message receipt".into())
    }
}

struct PendingDevice {
    challenge: DeviceChallenge,
    key: PendingKey,
}

struct DeviceGrant {
    proof: DeviceSigningProof,
    key: PendingKey,
    receipts: VecDeque<DeviceReceipt>,
}

struct Pending {
    request: Request,
    key: PendingKey,
}
struct Grant {
    evidence: Evidence,
    key: PendingKey,
    sequence: u32,
    receipts: VecDeque<Receipt>,
}
#[derive(Default)]
pub struct Signing {
    pending: HashMap<String, Pending>,
    active: HashMap<String, Grant>,
    pending_device: Option<PendingDevice>,
    active_device: Option<DeviceGrant>,
}
impl Signing {
    pub fn prune(&mut self, now:u64) {
        self.pending.retain(|_,p|p.request.expires_at>now);
        self.active.retain(|_,g|g.evidence.request.issued_at.saturating_add(GRANT_SECONDS)>now);
        if self.pending_device.as_ref().is_some_and(|p| p.challenge.expires_at <= now as i64) {
            self.pending_device = None;
        }
        if self.active_device.as_ref().is_some_and(|g| g.proof.authorization.lease_expires_at <= now as i64) {
            self.active_device = None;
        }
    }

    pub(crate) fn stage_device(&mut self, challenge: DeviceChallenge, key: PendingKey) {
        self.pending_device = Some(PendingDevice { challenge, key });
    }

    pub(crate) fn authorize_device(&mut self, proof: DeviceSigningProof) -> Result<()> {
        let p = self.pending_device.take().ok_or("Device signing challenge no longer pending")?;
        if p.challenge != proof.authorization || p.key.public_key() != proof.authorization.message_public_key {
            self.pending_device = Some(p);
            return Err("Device signing challenge changed".into());
        }
        self.active_device = Some(DeviceGrant { proof, key: p.key, receipts: VecDeque::new() });
        Ok(())
    }

    pub(crate) fn revoke_device(&mut self) {
        self.pending_device = None;
        self.active_device = None;
    }

    pub(crate) fn device_proof(&self, epoch: &str, now: u64) -> Option<&DeviceSigningProof> {
        self.active_device.as_ref()
            .filter(|g| g.proof.authorization.challenge_nonce == epoch
                && g.proof.authorization.lease_expires_at > now as i64)
            .map(|g| &g.proof)
    }

    pub(crate) fn device_receipt(&self, epoch: &str, assignment: &str, id: i64, now: u64) -> Option<&DeviceReceipt> {
        self.device_proof(epoch, now)?;
        self.active_device.as_ref()?.receipts.iter().rev()
            .find(|r| r.body.scope.message_id == id && (r.body.scope.assignment_id == assignment || r.body.version==2))
    }

    pub(crate) fn sign_device(
        &mut self, epoch: &str, scope: DeviceMessageScope, payload: &MessagePayload<'_>, now: u64,
    ) -> Result<DeviceReceipt> {
        self.device_proof(epoch, now).ok_or("Device signing key is not active")?;
        let g = self.active_device.as_mut().expect("proof checked");
        let p = &g.proof.authorization;
        let payload = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
        let body = DeviceSignedBody {
            version: if scope.reservation_id.is_some(){2}else{1}, owner: "owner", device_id: p.device_id.clone(),
            app_instance_id: p.instance_id.clone(), authorization_id: epoch.into(),
            scope, message_sha256: approval::b64(&approval::hash(&payload)), signed_at: now,
            expires_at: p.lease_expires_at,
        };
        let mut signed = if body.version==2 {RESERVATION_DOMAIN}else{DEVICE_DOMAIN}.to_vec();
        signed.extend(serde_json::to_vec(&body).map_err(|e| e.to_string())?);
        Ok(DeviceReceipt { signature: approval::b64(g.key.key.sign(&signed).as_ref()), body })
    }

    pub(crate) fn record_device_receipt(&mut self, receipt: DeviceReceipt) {
        let Some(g) = self.active_device.as_mut() else { return; };
        if g.receipts.len() >= DEVICE_RECEIPTS { g.receipts.pop_front(); }
        g.receipts.push_back(receipt);
    }
    pub fn stage(&mut self, request:&Request, key:PendingKey, now:u64) -> Result<()> {
        self.prune(now);
        if self.pending.len()>=MAX_AGENTS {return Err("Too many pending message-signing requests".into())}
        self.pending.insert(request.request_id.clone(),Pending{request:request.clone(),key});
        Ok(())
    }
    pub fn cancel(&mut self,id:&str){self.pending.remove(id);self.active.retain(|_,g|g.evidence.request.request_id!=id);}
    pub fn stop_agent(&mut self,agent:&str){
        self.pending.retain(|_,p|p.request.agent_id!=agent);
        self.active.remove(agent);
    }
    pub fn clear(&mut self){self.pending.clear();self.active.clear();self.revoke_device();}
    pub fn authorize(&mut self, evidence:&Evidence, now:u64) -> Result<()> {
        self.prune(now);
        let r=&evidence.request;
        let pending=self.pending.remove(&r.request_id).ok_or("Temporary message key unavailable")?;
        let Kind::DelegateMessages{public_key}= &r.kind else {return Err("Not a signing delegation".into())};
        if pending.request!=*r || pending.key.public_key()!=*public_key || (!self.active.contains_key(&r.agent_id) && self.active.len()>=MAX_AGENTS) {
            return Err("Signing delegation no longer matches an available key".into());
        }
        self.active.insert(r.agent_id.clone(),Grant{evidence:evidence.clone(),key:pending.key,sequence:0,receipts:VecDeque::new()});
        Ok(())
    }
    pub fn evidence(&mut self,agent:&str,session:&str,now:u64)->Option<Evidence>{
        self.prune(now);
        self.active.get(agent).filter(|g|g.evidence.request.agent_session_id==session).map(|g|g.evidence.clone())
    }
    pub fn remaining(&mut self,agent:&str,session:&str,now:u64)->u64{
        self.evidence(agent,session,now).map(|g|g.request.issued_at.saturating_add(GRANT_SECONDS).saturating_sub(now)).unwrap_or(0)
    }
    pub fn receipt(&mut self,agent:&str,session:&str,id:i64,now:u64)->Option<Receipt>{
        self.prune(now);
        self.active.get(agent).filter(|g|g.evidence.request.agent_session_id==session)?
            .receipts.iter().find(|r|r.body.message_id==id).cloned()
    }
    pub fn sign(&mut self,agent:&str,session:&str,id:i64,payload:&MessagePayload<'_>,now:u64)->Result<()> {
        self.prune(now);
        let Some(g)=self.active.get_mut(agent) else {return Ok(())};
        let r=&g.evidence.request;
        if r.agent_session_id!=session || now<r.issued_at || id<=0 {return Err("Message signing scope changed".into())}
        let seq=g.sequence.checked_add(1).ok_or("Message signer sequence exhausted")?;
        let payload_bytes=serde_json::to_vec(payload).map_err(|e|e.to_string())?;
        let body=SignedBody{version:2,delegation_id:r.request_id.clone(),agent:agent.into(),session:session.into(),
            device:r.device_id.clone(),app_instance:r.app_instance_id.clone(),audience:r.audience.clone(),role:"user",
            message_id:id,message_sha256:approval::b64(&approval::hash(&payload_bytes)),sequence:seq,signed_at:now,
            expires_at:r.issued_at.saturating_add(GRANT_SECONDS)};
        let bytes=serde_json::to_vec(&body).map_err(|e|e.to_string())?;
        let mut signed=DOMAIN.to_vec();signed.extend(bytes);
        let signature=approval::b64(g.key.key.sign(&signed).as_ref());
        g.sequence=seq;
        if g.receipts.len()>=RETAINED_MESSAGES {g.receipts.pop_front();}
        g.receipts.push_back(Receipt{body,signature});
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_hour_grant_has_fixed_deadline_and_revokes() {
        let mut signer=Signing::default();
        let device=uuid::Uuid::new_v4().to_string();let app=uuid::Uuid::new_v4().to_string();
        let (pin,key)=approval::tests::test_key(&device);
        let ephemeral=PendingKey::new().unwrap();
        let r=Request::new("verifier",&approval::nonce().unwrap(),&device,&app,"agent","session",Kind::DelegateMessages{public_key:ephemeral.public_key()}).unwrap();
        let now=r.issued_at;let session=r.agent_session_id.clone();
        signer.stage(&r,ephemeral,now).unwrap();
        signer.authorize(&crate::identity::fixture(&r,&pin,&key),now).unwrap();
        assert_eq!(signer.remaining("agent",&session,now),3600);
        signer.sign("agent",&session,1,&MessagePayload::text("one"),now+3599).unwrap();
        assert_eq!(signer.receipt("agent",&session,1,now+3599).unwrap().body.expires_at,now+3600);
        assert_eq!(signer.remaining("agent",&session,now+3600),0);
        assert!(signer.receipt("agent",&session,1,now+3600).is_none());
        signer.sign("agent",&session,2,&MessagePayload::text("two"),now+3600).unwrap();
        assert!(signer.receipt("agent",&session,2,now+3600).is_none());
    }
}
