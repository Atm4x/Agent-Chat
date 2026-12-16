//! External identity evidence. It never grants execution permission.
use crate::{approval::{self, Pin, Assertion}, store::Result};
use serde::{Deserialize, Serialize};
pub const PURPOSE: &str = "agent-chat/external-owner/v1";
pub const TTL: u64 = 120;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag="kind", deny_unknown_fields)]
pub enum Kind {
    #[serde(rename="delegate_messages")]
    DelegateMessages { public_key: String },
    #[serde(rename="approve_proposal")]
    ApproveProposal { message_id: i64, text_sha256: String, proposal: Proposal, args_sha256: String },
    #[serde(rename="approve_action")]
    ApproveAction { message_id: i64, text_sha256: String, action: LocalAction },
    #[serde(rename="register")]
    Register,
    #[serde(rename="confirm_message")]
    ConfirmMessage { message_id: i64, text_sha256: String },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub v: u32,
    pub purpose: String,
    pub request_id: String,
    pub audience: String,
    pub verifier_challenge: String,
    pub device_id: String,
    pub app_instance_id: String,
    pub agent_id: String,
    pub agent_session_id: String,
    pub kind: Kind,
    pub issued_at: u64,
    pub expires_at: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag="kind", deny_unknown_fields)]
pub enum LocalAction {
    #[serde(rename="agent_chat.read_connection_status")]
    ReadConnectionStatus { scope: StatusScope },
    #[serde(rename="agent_chat.close_gracefully")]
    CloseGracefully { app_instance_id: String },
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all="snake_case")]
pub enum StatusScope { ThisAgentSession }

/// Evidence-only descriptor. This type has no conversion to an executor.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub tool: String,
    pub target: String,
    pub effect: String,
    pub args: std::collections::BTreeMap<String, ProposalArg>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum ProposalArg { Text(String), Integer(i64), Flag(bool) }

fn plain(s: &str, max: usize) -> bool {
    !s.is_empty() && s.trim()==s && s.len()<=max && !s.chars().any(|c| {
        c.is_control() || matches!(u32::from(c),0x00ad|0x061c|0x200b..=0x200f|0x2028..=0x202e|0x2060..=0x206f|0xfeff)
    })
}
impl Proposal {
    pub fn args_hash(&self) -> Result<String> {
        if !identifier(&self.tool) || !plain(&self.target,160) || !plain(&self.effect,320)
            || self.args.len()>6 || self.args.iter().any(|(key,arg)| {
                key.len()>40 || !identifier(key) || match arg {
                    ProposalArg::Text(s)=>!s.is_empty() && !plain(s,128),
                    ProposalArg::Integer(n)=>!(-9_007_199_254_740_991..=9_007_199_254_740_991).contains(n),
                    ProposalArg::Flag(_)=>false,
                }
            }) {return Err("Invalid proposal: use bounded visible text and scalar arguments".into())}
        let args=serde_json::to_vec(&self.args).map_err(|e|e.to_string())?;
        if args.len()>640 {return Err("Proposal arguments are too large".into())}
        Ok(approval::b64(&approval::hash(&args)))
    }
}

fn identifier(s:&str)->bool { !s.is_empty() && s.len()<=160 && s.bytes().all(|c|c.is_ascii_alphanumeric()||b"-_.:".contains(&c)) }
fn uuid(s:&str)->bool { uuid::Uuid::parse_str(s).is_ok_and(|v|v.to_string()==s) }
fn digest(s:&str)->bool { approval::decode(s).is_ok_and(|v|v.len()==32 && approval::b64(&v)==s) }
impl Request {
    pub fn new(audience:&str,challenge:&str,device:&str,instance:&str,agent:&str,session:&str,kind:Kind)->Result<Self>{
        let t=approval::now();let r=Self{v:1,purpose:PURPOSE.into(),request_id:uuid::Uuid::new_v4().to_string(),audience:audience.into(),verifier_challenge:challenge.into(),device_id:device.into(),app_instance_id:instance.into(),agent_id:agent.into(),agent_session_id:approval::session_id(session),kind,issued_at:t,expires_at:t.checked_add(TTL).ok_or("Clock overflow")?};r.validate(t)?;Ok(r)
    }
    pub fn validate(&self,t:u64)->Result<()> {
        if self.v!=1||self.purpose!=PURPOSE||!uuid(&self.request_id)||!uuid(&self.device_id)||!uuid(&self.app_instance_id)||!identifier(&self.audience)||!identifier(&self.agent_id)||!digest(&self.agent_session_id)||!digest(&self.verifier_challenge)||self.issued_at>t||self.expires_at<=t||self.expires_at.checked_sub(self.issued_at)!=Some(TTL){return Err("Invalid or expired identity request".into())}
        if let Kind::ConfirmMessage{message_id,text_sha256} | Kind::ApproveAction{message_id,text_sha256,..} | Kind::ApproveProposal{message_id,text_sha256,..}=&self.kind {if *message_id<=0||!digest(text_sha256){return Err("Invalid message binding".into())}}
        if let Kind::ApproveAction { action: LocalAction::CloseGracefully { app_instance_id }, .. } = &self.kind {
            if app_instance_id != &self.app_instance_id { return Err("Close must target this Agent Chat instance".into()); }
        }
        if let Kind::ApproveProposal { proposal, args_sha256, .. } = &self.kind {
            if proposal.args_hash()? != *args_sha256 {return Err("Proposal argument digest mismatch".into())}
        }
        if let Kind::DelegateMessages { public_key } = &self.kind {
            if !digest(public_key) {return Err("Invalid Ed25519 public key".into());}
        }
        Ok(())
    }
    pub fn challenge(&self,pin:&Pin)->Result<String>{
        let mut bytes=PURPOSE.as_bytes().to_vec();bytes.push(0);bytes.extend(serde_json::to_vec(self).map_err(|e|e.to_string())?);bytes.push(0);bytes.extend(pin.fingerprint().as_bytes());Ok(approval::b64(&approval::hash(&bytes)))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Evidence {pub request:Request,pub pin:Pin,pub assertion:Assertion}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Record {pub request:Request,pub status:String,pub evidence:Option<Evidence>,#[serde(skip_serializing)] pub message:Option<String>}
/// Registration proves possession only. The verifier must separately pin the key
/// after trusted user confirmation. Later checks MUST supply that already pinned key.
pub fn verify(expected:&Request,evidence:&Evidence,trusted:Option<&Pin>,t:u64)->Result<()> {
    expected.validate(t)?;
    if &evidence.request!=expected || evidence.pin.device_id!=expected.device_id {return Err("Identity request or device mismatch".into())}
    match (&expected.kind,trusted) {
        (Kind::Register,None)=>{},
        (_,Some(pin)) if pin==&evidence.pin=>{},
        _=>return Err("External verifier has not pinned this credential".into()),
    }
    approval::verify_assertion(&evidence.pin,&expected.challenge(&evidence.pin)?,&evidence.assertion)
}
#[cfg(test)]
pub fn fixture(request:&Request,pin:&Pin,key:&ring::signature::EcdsaKeyPair)->Evidence{
    let client=approval::client_data("webauthn.get",&request.challenge(pin).unwrap());let mut data=approval::hash(approval::RP_ID.as_bytes()).to_vec();data.extend([5,0,0,0,0]);let mut signed=data.clone();signed.extend(approval::hash(&client));let signature=key.sign(&ring::rand::SystemRandom::new(),&signed).unwrap();
    Evidence{request:request.clone(),pin:pin.clone(),assertion:Assertion{credential_id:pin.credential_id.clone(),authenticator_data:approval::b64(&data),client_data_json:approval::b64(&client),signature:approval::b64(signature.as_ref())}}
}
