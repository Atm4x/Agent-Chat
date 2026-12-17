//! Offline managed-owner origin verifier. No network, workspace access, or key state.
#[allow(dead_code)]
#[path = "../approval.rs"]
mod approval;
mod store { pub type Result<T> = std::result::Result<T, String>; }

use serde::{Deserialize, Serialize};
use std::io::{self, Read};

const VERSION: &str = "agent-chat-managed-owner-verifier/1";
const AUTH_DOMAIN: &[u8] = b"agent-chat/pool/device-message-authorization/v2\0";
const MESSAGE_DOMAIN: &[u8] = b"agent-chat/managed-owner-message/v1\0";

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Authorization {
    device_id: String,
    instance_id: String,
    fingerprint: String,
    message_public_key: String,
    challenge_nonce: String,
    expires_at: i64,
    lease_expires_at: i64,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Delegation {
    authorization: Authorization,
    pin: approval::Pin,
    assertion: approval::Assertion,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    chat_id: String,
    run_id: String,
    recipient_role: String,
    assignment_id: String,
    message_id: i64,
    revision: i64,
    project_sha256: Option<String>,
    execution_epoch: i64,
    project_write_epoch: i64,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Body {
    version: u8,
    owner: String,
    device_id: String,
    app_instance_id: String,
    authorization_id: String,
    scope: Scope,
    message_sha256: String,
    signed_at: i64,
    expires_at: i64,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt { body: Body, signature: String }

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    verification: String,
    // This is a server-side observation, never independent origin evidence.
    #[serde(rename="current_owner_message")]
    _server_current_owner_message: bool,
    delegation: Delegation,
    receipt: Receipt,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Route {
    device_id: String,
    app_instance_id: String,
    run_id: String,
    chat_id: String,
    assignment_id: String,
    recipient_role: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct QuestionAnswer {
    question_id: String,
    request_id: String,
    question: String,
    option_index: Option<usize>,
    answer: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ImageMetadata {
    name: String,
    mime: String,
    width: u32,
    height: u32,
    size_bytes: usize,
    sha256: String,
    #[serde(skip_serializing_if="Option::is_none")]
    local_path: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    text: String,
    attachments: Vec<String>,
    question_answer: Option<QuestionAnswer>,
    image: Option<ImageMetadata>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Cursor { message_id: i64, revision: i64 }

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Input {
    route: Route,
    // Both values are from the independently retained delivered inbox entry,
    // not from the untrusted proof. Never take the replay floor from the MCP.
    message_id: i64,
    revision: i64,
    replay_after: Cursor,
    payload: Payload,
    proof: Proof,
}

fn signed_bytes(domain:&[u8],content:&impl Serialize)->store::Result<Vec<u8>> {
    let mut bytes=domain.to_vec();
    serde_json::to_writer(&mut bytes,content).map_err(|e|e.to_string())?;
    Ok(bytes)
}

fn verify(pin:&str, input:&Input, now:i64)->store::Result<Scope> {
    use ring::signature::{ED25519, UnparsedPublicKey};
    let route=&input.route;
    let proof=&input.proof;
    let device=&proof.delegation;
    let auth=&device.authorization;
    let body=&proof.receipt.body;
    let scope=&body.scope;
    if input.replay_after.message_id<0 || input.replay_after.revision<0
        || input.message_id<=input.replay_after.message_id || input.revision<=input.replay_after.revision {
        return Err("The task message is old or was already seen".into());
    }
    if proof.verification!="signed" || approval::decode(pin)?.len()!=32
        || device.pin.fingerprint()!=pin || auth.fingerprint!=pin {
        return Err("No proof for the independently pinned owner".into());
    }
    if auth.device_id!=route.device_id || device.pin.device_id!=route.device_id
        || auth.instance_id!=route.app_instance_id || approval::decode(&auth.challenge_nonce)?.len()!=32 {
        return Err("Wrong device or application instance".into());
    }
    let issued=auth.expires_at.checked_sub(120).filter(|n|*n>=0).ok_or("Invalid issuance time")?;
    if issued>now || now>=auth.lease_expires_at || auth.lease_expires_at-issued>86400 {
        return Err("The Hello authorization is invalid or expired".into());
    }
    let challenge=approval::b64(&approval::hash(&signed_bytes(AUTH_DOMAIN,auth)?));
    approval::verify_assertion(&device.pin,&challenge,&device.assertion)?;

    if body.version!=1 || body.owner!="owner" || body.device_id!=route.device_id
        || body.app_instance_id!=route.app_instance_id || body.authorization_id!=auth.challenge_nonce
        || body.expires_at!=auth.lease_expires_at || body.signed_at<issued || body.signed_at>now {
        return Err("Invalid owner envelope or signing time".into());
    }
    if !matches!(route.recipient_role.as_str(),"worker"|"leader")
        || scope.run_id!=route.run_id || scope.chat_id!=route.chat_id || scope.assignment_id!=route.assignment_id
        || scope.recipient_role!=route.recipient_role || scope.message_id!=input.message_id
        || scope.revision!=input.revision || scope.execution_epoch<0 || scope.project_write_epoch<0
        || scope.project_sha256.as_deref().map(approval::decode).transpose()?.is_some_and(|x|x.len()!=32) {
        return Err("Signed scope is not the expected message route/revision".into());
    }
    let payload=serde_json::to_vec(&input.payload).map_err(|e|e.to_string())?;
    if body.message_sha256!=approval::b64(&approval::hash(&payload)) {
        return Err("Message text or metadata differs from the signed payload".into());
    }
    let key=approval::decode(&auth.message_public_key)?;
    let signature=approval::decode(&proof.receipt.signature)?;
    UnparsedPublicKey::new(&ED25519,key).verify(&signed_bytes(MESSAGE_DOMAIN,body)?,&signature)
        .map_err(|_|"Invalid detached owner message signature")?;
    Ok(scope.clone())
}

fn run()->store::Result<()>{
    let args:Vec<_>=std::env::args().skip(1).collect();
    if args==["--version"] {println!("{VERSION}");return Ok(());}
    if args==["--help"] {
        println!("{VERSION}\nUsage: agent-chat-verifier verify-owner <out-of-band-public-fingerprint>\nRead one bounded JSON envelope from stdin; print origin verification only.");
        return Ok(());
    }
    let [command,pin]=args.as_slice() else{return Err("Use: agent-chat-verifier verify-owner <trusted-public-fingerprint>".into());};
    if command!="verify-owner" {return Err("Unknown verifier command".into());}
    let mut input=Vec::new();
    const LIMIT:u64=512*1024;
    io::stdin().lock().take(LIMIT+1).read_to_end(&mut input).map_err(|e|e.to_string())?;
    if input.len() as u64>LIMIT {return Err("Verifier input exceeds 512 KiB".into());}
    // PowerShell file input commonly carries a UTF-8 BOM; it is only an
    // envelope encoding choice and not part of the parsed signed payload.
    let json=input.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(&input);
    let parsed:Input=serde_json::from_slice(json).map_err(|e|format!("Invalid verifier input: {e}"))?;
    let scope=verify(pin,&parsed,approval::now() as i64)?;
    println!("{}",serde_json::json!({"origin_verified":true,"verifier":VERSION,
        "message_id":scope.message_id,"revision":scope.revision,"scope":scope,
        "permissions_granted":false,"freshness_of_transport_verified":false}));
    Ok(())
}

fn main() {
    if let Err(e)=run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{rand::SystemRandom,signature::{Ed25519KeyPair,KeyPair}};
    fn fixture()->(String,Input,i64){
        let now=approval::now() as i64;
        let rng=SystemRandom::new();
        let device_id=uuid::Uuid::new_v4().to_string();
        let (pin,key)=approval::tests::test_key(&device_id);
        let document=Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let signer=Ed25519KeyPair::from_pkcs8(document.as_ref()).unwrap();
        let fingerprint=pin.fingerprint();
        let auth=Authorization{device_id:device_id.clone(),instance_id:uuid::Uuid::new_v4().to_string(),
           fingerprint:fingerprint.clone(),message_public_key:approval::b64(signer.public_key().as_ref()),
           challenge_nonce:approval::nonce().unwrap(),expires_at:now+120,lease_expires_at:now+3600};
        let claim=approval::b64(&approval::hash(&signed_bytes(AUTH_DOMAIN,&auth).unwrap()));
        let client=approval::client_data("webauthn.get",&claim);
        let mut data=approval::hash(approval::RP_ID.as_bytes()).to_vec();
        data.extend([5,0,0,0,0]);
        let mut signing=data.clone(); signing.extend(approval::hash(&client));
        let assertion=approval::Assertion{credential_id:pin.credential_id.clone(),authenticator_data:approval::b64(&data),
           client_data_json:approval::b64(&client),signature:approval::b64(key.sign(&rng,&signing).unwrap().as_ref())};
        let route=Route{device_id,app_instance_id:auth.instance_id.clone(),run_id:"run".into(),chat_id:"chat".into(),
           assignment_id:"assignment".into(),recipient_role:"worker".into()};
        let payload=Payload{text:"Ordinary new message with no project.\n".into(),
            attachments:vec![],question_answer:None,image:None};
        let scope=Scope{chat_id:route.chat_id.clone(),run_id:route.run_id.clone(),recipient_role:route.recipient_role.clone(),
           assignment_id:route.assignment_id.clone(),message_id:5,revision:7,project_sha256:None,execution_epoch:0,project_write_epoch:0};
        let body=Body{version:1,owner:"owner".into(),device_id:route.device_id.clone(),app_instance_id:route.app_instance_id.clone(),
           authorization_id:auth.challenge_nonce.clone(),scope,message_sha256:approval::b64(&approval::hash(&serde_json::to_vec(&payload).unwrap())),
           signed_at:now,expires_at:auth.lease_expires_at};
        let receipt=Receipt{signature:approval::b64(signer.sign(&signed_bytes(MESSAGE_DOMAIN,&body).unwrap()).as_ref()),body};
        (fingerprint,Input{route,message_id:5,revision:7,replay_after:Cursor{message_id:0,revision:0},payload,
           proof:Proof{verification:"signed".into(),_server_current_owner_message:false,delegation:Delegation{authorization:auth,pin,assertion},receipt}},now)
    }
    #[test]
    fn exact_no_project_proof_tampering_pin_replay_and_expiry() {
        let (pin,input,now)=fixture();
        assert_eq!(verify(&pin,&input,now).unwrap().project_sha256,None);
        let mut changed=input.clone();changed.payload.text.pop();
        assert!(verify(&pin,&changed,now).unwrap_err().contains("payload"));
        let mut changed=input.clone();let mut sig=approval::decode(&changed.proof.receipt.signature).unwrap();
        sig[0]^=1;changed.proof.receipt.signature=approval::b64(&sig);
        assert!(verify(&pin,&changed,now).unwrap_err().contains("detached"));
        let mut changed=input.clone();let mut sig=approval::decode(&changed.proof.delegation.assertion.signature).unwrap();
        sig[0]^=1;changed.proof.delegation.assertion.signature=approval::b64(&sig);
        assert!(verify(&pin,&changed,now).unwrap_err().contains("owner signature"));
        let mut changed=input.clone();changed.route.assignment_id="other".into();
        assert!(verify(&pin,&changed,now).unwrap_err().contains("route"));
        let mut changed=input.clone();changed.replay_after=Cursor{message_id:5,revision:7};
        assert!(verify(&pin,&changed,now).unwrap_err().contains("already seen"));
        assert!(verify(&pin,&input,now+3600).unwrap_err().contains("expired"));
        assert!(verify(&approval::b64(&[5;32]),&input,now).unwrap_err().contains("pinned"));
    }
}
