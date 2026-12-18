//! Owner approvals are independent of messages and of the visual DSL.
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::{digest, rand::{SecureRandom, SystemRandom}, signature};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use crate::store::Result;

pub const PURPOSE: &str = "agent-chat/owner-approval/v1";
pub const RP_ID: &str = "agent-chat.local";
pub const ORIGIN: &str = "https://agent-chat.local";
pub const TTL: u64 = 120;
pub fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() }
pub fn hash(data: &[u8]) -> [u8;32] { digest::digest(&digest::SHA256,data).as_ref().try_into().unwrap() }
pub fn b64(data: &[u8]) -> String { B64.encode(data) }
pub fn decode(s: &str) -> Result<Vec<u8>> { B64.decode(s).map_err(|_| "Invalid base64url".into()) }
pub fn nonce() -> Result<String> { let mut n=[0;32]; SystemRandom::new().fill(&mut n).map_err(|_| "OS RNG unavailable")?; Ok(b64(&n)) }
pub fn session_id(token: &str) -> String { b64(&hash(format!("agent-chat/session/v1\0{token}").as_bytes())) }
fn valid_uuid(s: &str) -> bool { uuid::Uuid::parse_str(s).is_ok_and(|u|u.to_string()==s) }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag="kind", deny_unknown_fields)]
pub enum Action {
    #[serde(rename="agent_chat.close_gracefully")]
    CloseGracefully { app_instance_id: String },
}
impl Action { pub fn instance(&self) -> &str { match self { Self::CloseGracefully{app_instance_id} => app_instance_id } } }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub v: u32,
    pub purpose: String,
    pub request_id: String,
    pub audience: String,
    pub device_id: String,
    pub agent_session_id: String,
    pub action: Action,
    pub challenge_nonce: String,
    pub issued_at: u64,
    pub expires_at: u64,
}
impl Request {
    pub fn new(device: &str, session: &str, action: Action) -> Result<Self> {
        let t=now();
        Ok(Self{v:1,purpose:PURPOSE.into(),request_id:uuid::Uuid::new_v4().to_string(),audience:format!("local-broker:{device}"),device_id:device.into(),agent_session_id:session_id(session),action,challenge_nonce:nonce()?,issued_at:t,expires_at:t.checked_add(TTL).ok_or("Clock overflow")?})
    }
    pub fn validate(&self, t:u64) -> Result<()> {
        if self.v!=1 || self.purpose!=PURPOSE || !valid_uuid(&self.request_id) || !valid_uuid(&self.device_id) || !valid_uuid(self.action.instance()) || self.audience!=format!("local-broker:{}",self.device_id) || decode(&self.agent_session_id)?.len()!=32 || decode(&self.challenge_nonce)?.len()!=32 || self.issued_at>t || self.expires_at<=t || self.expires_at.checked_sub(self.issued_at)!=Some(TTL) {return Err("Invalid or expired approval request".into())} Ok(())
    }
    /// Canonical v1: compact JSON of this exact typed field order, ASCII IDs/base64url, unsigned integers, no optional fields.
    pub fn challenge(&self) -> Result<String> {
        let mut bytes=PURPOSE.as_bytes().to_vec(); bytes.push(0); bytes.extend(serde_json::to_vec(self).map_err(|e|e.to_string())?); Ok(b64(&hash(&bytes)))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Pin { pub device_id:String, pub credential_id:String, pub public_key:String }
impl Pin {
    pub fn validate(&self)->Result<()> {
        let id=decode(&self.credential_id)?;
        if !valid_uuid(&self.device_id)||id.is_empty()||id.len()>1024 {return Err("Invalid owner pin".into())}
        match self.public_key.strip_prefix("rsa:") {
            Some(raw)=>{rsa_components(raw)?;}
            None=>{let key=decode(&self.public_key)?; if key.len()!=65||key[0]!=4{return Err("Invalid ES256 pin".into())}}
        } Ok(())
    }
    pub fn fingerprint(&self)->String { b64(&hash(&serde_json::to_vec(self).expect("fixed pin schema"))) }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Assertion { pub credential_id:String, pub authenticator_data:String, pub client_data_json:String, pub signature:String }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Proof { pub request:Request, pub assertion:Assertion }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Approval { pub request:Request, pub status:String, pub proof:Option<Proof>, pub detail:String }
#[derive(Serialize)]
struct ClientData<'a> { #[serde(rename="type")] kind:&'a str, challenge:&'a str, origin:&'a str, #[serde(rename="crossOrigin")] cross_origin:bool }
pub fn client_data(kind:&str, challenge:&str)->Vec<u8> { serde_json::to_vec(&ClientData{kind,challenge,origin:ORIGIN,cross_origin:false}).expect("fixed client data") }
// A distinct pinned encoding; existing ES256 pins/fingerprints do not change.
fn rsa_components(raw:&str)->Result<(Vec<u8>,Vec<u8>)>{
    let (n,e)=raw.split_once('.').ok_or("Invalid RS256 key encoding")?;
    let (n,e)=(decode(n)?,decode(e)?);
    if !matches!(n.len(),256|384|512)||n[0]<128||n[n.len()-1]&1==0||e.as_slice()!=[1,0,1] {
        return Err("Unsupported RS256 key parameters".into())
    }
    Ok((n,e))
}
pub fn verify_assertion(pin:&Pin, challenge:&str, assertion:&Assertion)->Result<()> {
    pin.validate()?;
    if pin.credential_id!=assertion.credential_id {return Err("Credential differs from trusted pin".into())}
    let data=decode(&assertion.authenticator_data)?; let client=decode(&assertion.client_data_json)?;
    if client!=client_data("webauthn.get",challenge) {return Err("Client data mismatch (type/origin/challenge)".into())}
    // No attested data or extensions in this narrowly scoped assertion. UP and UV both required.
    if data.len()!=37 || data[..32]!=hash(RP_ID.as_bytes()) || data[32]&0x05!=0x05 || data[32]&0xc0!=0 || data[32]&0x18!=0 {return Err("Authenticator data/RP/UP/UV/device-bound flags invalid".into())}
    let mut signed=data; signed.extend(hash(&client));
    let sig=decode(&assertion.signature)?;
    let checked=if let Some(raw)=pin.public_key.strip_prefix("rsa:"){
        let (n,e)=rsa_components(raw)?;
        signature::RsaPublicKeyComponents{n:&n,e:&e}.verify(&signature::RSA_PKCS1_2048_8192_SHA256,&signed,&sig)
    }else{
        signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_ASN1,decode(&pin.public_key)?).verify(&signed,&sig)
    };
    checked.map_err(|_| "Invalid owner signature".into())
}
pub fn verify(pin:&Pin, expected:&Request, proof:&Proof,t:u64)->Result<()> {
    expected.validate(t)?;
    if &proof.request!=expected || pin.device_id!=expected.device_id {return Err("Approval request/device mismatch".into())}
    verify_assertion(pin,&expected.challenge()?,&proof.assertion)
}

// A narrow CBOR reader for COSE ES256 and RS256 keys. No cryptographic primitives here.
#[cfg(any(windows,test))]
pub fn registration_key(device:&str, auth:&[u8], credential:&[u8])->Result<Pin> {
    if auth.len()<55 || auth[..32]!=hash(RP_ID.as_bytes()) || auth[32]&0x45!=0x45 || auth[32]&0x98!=0 {return Err("Invalid device-bound registration data".into())}
    let len=u16::from_be_bytes([auth[53],auth[54]]) as usize;
    if len==0 || len>1024 || auth.get(55..55+len)!=Some(credential) {return Err("Registration credential ID mismatch".into())}
    let mut input=&auth[55+len..];
    fn byte(s:&mut &[u8])->Result<u8>{let (&a,tail)=s.split_first().ok_or("Truncated COSE key")?;*s=tail;Ok(a)}
    fn value(s:&mut &[u8],kind:u8)->Result<i32>{
        let b=byte(s)?; if b>>5!=kind{return Err("Unexpected COSE value".into())}
        match b&31 {n@0..=23=>Ok(n.into()),24=>{let n=byte(s)?;if n<24{return Err("Noncanonical COSE value".into())}Ok(n.into())},
            25=>{let n=u16::from_be_bytes([byte(s)?,byte(s)?]);if n<256{return Err("Noncanonical COSE value".into())}Ok(n.into())},
            _=>Err("Unsupported COSE value".into())}
    }
    fn integer(s:&mut &[u8])->Result<i32>{
        match s.first().map(|b|b>>5){Some(0)=>value(s,0),Some(1)=>Ok(-1-value(s,1)?),_=>Err("Expected COSE integer".into())}
    }
    fn bytes<'a>(s:&mut &'a [u8])->Result<&'a[u8]>{
        let len=value(s,2)? as usize;let v=s.get(..len).ok_or("Truncated COSE key material")?;*s=&s[len..];Ok(v)
    }
    let count=value(&mut input,5)?;
    if !matches!(count,4|5){return Err("Unsupported COSE key map".into())}
    let(mut kty,mut alg,mut curve,mut first,mut second,mut y)=(None,None,None,None,None,None);
    for _ in 0..count {
        match integer(&mut input)?{
            1 if kty.is_none()=>kty=Some(integer(&mut input)?),
            3 if alg.is_none()=>alg=Some(integer(&mut input)?),
            -1 if curve.is_none()&&first.is_none()=>{
                if input.first().map(|b|b>>5)==Some(2){first=Some(bytes(&mut input)?)}else{curve=Some(integer(&mut input)?)}
            },
            -2 if second.is_none()=>second=Some(bytes(&mut input)?),
            -3 if y.is_none()=>y=Some(bytes(&mut input)?),
            _=>return Err("Unknown or duplicate COSE key field".into())
        }
    }
    if !input.is_empty(){return Err("Trailing COSE key data".into())}
    let key=match(kty,alg,curve,first,second,y){
        (Some(2),Some(-7),Some(1),None,Some(x),Some(y)) if count==5&&x.len()==32&&y.len()==32=>{
            let mut key=vec![4];key.extend(x);key.extend(y);b64(&key)
        },
        (Some(3),Some(-257),None,Some(n),Some(e),None) if count==4=>format!("rsa:{}.{}",b64(n),b64(e)),
        _=>return Err("Unsupported COSE key".into())
    };
    let pin=Pin{device_id:device.into(),credential_id:b64(credential),public_key:key};pin.validate()?;Ok(pin)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
    pub fn test_key(device:&str)->(Pin,EcdsaKeyPair) {
        let rng=SystemRandom::new(); let pkcs=EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING,&rng).unwrap();let key=EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING,pkcs.as_ref(),&rng).unwrap();
        let pin=Pin{device_id:device.into(),credential_id:b64(b"test-credential"),public_key:b64(key.public_key().as_ref())};
        (pin,key)
    }
    pub fn sign_fixture(req:&Request,pin:&Pin,key:&EcdsaKeyPair)->Proof {
        let client=client_data("webauthn.get",&req.challenge().unwrap());let mut data=hash(RP_ID.as_bytes()).to_vec();data.extend([5,0,0,0,0]);let mut signed=data.clone();signed.extend(hash(&client));
        let sig=key.sign(&SystemRandom::new(),&signed).unwrap();
        Proof{request:req.clone(),assertion:Assertion{credential_id:pin.credential_id.clone(),authenticator_data:b64(&data),client_data_json:b64(&client),signature:b64(sig.as_ref())}}
    }
    pub fn fixture(req:&Request)->(Pin,Proof) {let(pin,key)=test_key(&req.device_id);let proof=sign_fixture(req,&pin,&key);(pin,proof)}
    #[test] fn rs256_cose_registration_preserves_algorithm_and_rejects_bad_keys() {
        let device=uuid::Uuid::new_v4().to_string();
        let credential=b"test-rsa";
        let mut data=hash(RP_ID.as_bytes()).to_vec();
        data.push(0x45);data.extend([0;20]);data.extend((credential.len() as u16).to_be_bytes());data.extend(credential);
        let cose=data.len();
        let mut modulus=vec![0xb7;256];modulus[3]=0x42;
        data.extend([0xa4,0x01,0x03,0x03,0x39,0x01,0x00,0x20,0x59,0x01,0x00]);
        data.extend(&modulus);data.extend([0x21,0x43,0x01,0x00,0x01]);
        let pin=registration_key(&device,&data,credential).unwrap();
        assert_eq!(pin.public_key,format!("rsa:{}.AQAB",b64(&modulus)));
        for len in cose..data.len(){assert!(registration_key(&device,&data[..len],credential).is_err());}
        let mut wrong=data.clone();wrong[cose+6]=1;
        assert!(registration_key(&device,&wrong,credential).is_err());
        let mut wrong=data.clone();*wrong.last_mut().unwrap()=3;
        assert!(registration_key(&device,&wrong,credential).is_err());
        data.push(0);assert!(registration_key(&device,&data,credential).is_err());
    }
    #[test] fn registration_cose_key_is_strict() {
        let device=uuid::Uuid::new_v4().to_string();let(pin,_)=test_key(&device);let id=decode(&pin.credential_id).unwrap();let key=decode(&pin.public_key).unwrap();
        let mut data=hash(RP_ID.as_bytes()).to_vec();data.push(0x45);data.extend([0;20]);data.extend((id.len() as u16).to_be_bytes());data.extend(&id);
        data.extend([0xa5,0x01,0x02,0x03,0x26,0x20,0x01,0x21,0x58,0x20]);data.extend(&key[1..33]);data.extend([0x22,0x58,0x20]);data.extend(&key[33..]);
        assert_eq!(registration_key(&device,&data,&id).unwrap(),pin);
        for n in 0..data.len(){assert!(registration_key(&device,&data[..n],&id).is_err());}
        let mut bad=data.clone();bad[32]=0x41;assert!(registration_key(&device,&bad,&id).is_err());
        data.push(0);assert!(registration_key(&device,&data,&id).is_err());
    }
    #[test] fn exact_proof_and_rejections(){
        let req=Request::new(&uuid::Uuid::new_v4().to_string(),"session",Action::CloseGracefully{app_instance_id:uuid::Uuid::new_v4().to_string()}).unwrap();let(pin,proof)=fixture(&req);assert!(verify(&pin,&req,&proof,now()).is_ok());
        for mutate in [0,1,2,3,4,5,6,7,8] {let mut p=proof.clone();match mutate {0=>p.request.agent_session_id=b64(&[0;32]),1=>p.request.action=Action::CloseGracefully{app_instance_id:uuid::Uuid::new_v4().to_string()},2=>p.request.expires_at+=1,3=>p.assertion.credential_id=b64(b"wrong"),4=>{let mut d=decode(&p.assertion.authenticator_data).unwrap();d[32]=1;p.assertion.authenticator_data=b64(&d)},5=>{let mut d=decode(&p.assertion.authenticator_data).unwrap();d[0]^=1;p.assertion.authenticator_data=b64(&d)},6=>p.assertion.client_data_json=b64(b"{\"origin\":\"https://evil.local\"}"),7=>p.assertion.signature=b64(b"fake"),_=>p.request.challenge_nonce=b64(&[1;32])};assert!(verify(&pin,&req,&p,now()).is_err(),"mutation {mutate}")}
        assert!(verify(&pin,&req,&proof,req.expires_at).is_err());let(other,_)=fixture(&req);assert!(verify(&other,&req,&proof,now()).is_err());
        let serialized=serde_json::to_string(&req).unwrap();assert!(serde_json::from_str::<Request>(&serialized.replacen("\"v\":1","\"v\":1,\"v\":1",1)).is_err());assert!(serde_json::from_str::<Request>(&serialized.replacen("\"v\":1","\"v\":1,\"approved\":true",1)).is_err());
    }
}
