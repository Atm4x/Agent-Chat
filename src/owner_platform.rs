//! Only explicit trusted desktop callbacks may invoke this adapter.
use crate::{approval::{Pin, Assertion}, store::Result};
/// HWND captured on the GUI thread; only the numeric handle crosses threads.
#[derive(Clone,Copy)]
pub struct Parent(pub usize);
#[cfg(not(windows))]
pub fn capture_parent()->Result<Parent>{Err("Windows Hello is unavailable on this platform".into())}
#[cfg(not(windows))]
pub fn create_credential(_parent:Parent,_device:&str)->Result<Pin>{Err("Windows Hello is unavailable on this platform".into())}
#[cfg(not(windows))]
pub fn enroll(_parent:Parent,_device:&str)->Result<Pin>{Err("Windows Hello is unavailable on this platform".into())}
#[cfg(not(windows))]
pub fn assertion(_parent:Parent,_pin:&Pin,_challenge:&str)->Result<Assertion>{Err("Windows Hello is unavailable on this platform".into())}
#[cfg(windows)]
pub use win::{capture_parent,create_credential,enroll,assertion};
#[cfg(windows)]
mod win {
    use super::*;
    use crate::approval;
    use windows::{Win32::{Foundation::HWND, Networking::WindowsWebServices::*, UI::{Input::KeyboardAndMouse::GetActiveWindow, WindowsAndMessaging::{GetWindowThreadProcessId,IsWindow}}}, core::w};
    pub fn capture_parent()->Result<Parent>{unsafe{let h=GetActiveWindow();let mut pid=0;if h.0.is_null() || GetWindowThreadProcessId(h,Some(&mut pid))==0 || pid!=std::process::id(){return Err("No active Agent Chat window".into())}Ok(Parent(h.0 as usize))}}
    fn hwnd(parent:Parent)->Result<HWND>{unsafe{let h=HWND(parent.0 as *mut std::ffi::c_void);let mut pid=0;if h.0.is_null() || !IsWindow(Some(h)).as_bool() || GetWindowThreadProcessId(h,Some(&mut pid))==0 || pid!=std::process::id(){return Err("Agent Chat window no longer available".into())}let available=WebAuthNIsUserVerifyingPlatformAuthenticatorAvailable().map_err(|e|e.to_string())?;if !available.as_bool(){return Err("Windows Hello platform authenticator unavailable".into())}Ok(h)}}
    fn data(bytes:&mut [u8])->WEBAUTHN_CLIENT_DATA{WEBAUTHN_CLIENT_DATA{dwVersion:1,cbClientDataJSON:bytes.len() as u32,pbClientDataJSON:bytes.as_mut_ptr(),pwszHashAlgId:WEBAUTHN_HASH_ALGORITHM_SHA_256}}
    unsafe fn copy(ptr:*const u8,len:u32,max:usize)->Result<Vec<u8>>{if ptr.is_null()||len==0||len as usize>max{return Err("Invalid Windows authenticator output".into())}Ok(unsafe{std::slice::from_raw_parts(ptr,len as usize)}.to_vec())}
    struct Registration(*mut WEBAUTHN_CREDENTIAL_ATTESTATION); impl Drop for Registration{fn drop(&mut self){unsafe{WebAuthNFreeCredentialAttestation(Some(self.0))}}}
    struct Signed(*mut WEBAUTHN_ASSERTION); impl Drop for Signed{fn drop(&mut self){unsafe{WebAuthNFreeAssertion(self.0)}}}
    pub fn create_credential(parent:Parent,device:&str)->Result<Pin>{
        let h=hwnd(parent)?;let mut uid=uuid::Uuid::parse_str(device).map_err(|_|"Invalid device ID")?.into_bytes();let mut bytes=approval::client_data("webauthn.create",&approval::nonce()?);let cd=data(&mut bytes);
        let rp=WEBAUTHN_RP_ENTITY_INFORMATION{dwVersion:1,pwszId:w!("agent-chat.local"),pwszName:w!("Agent Chat"),..Default::default()};
        let user=WEBAUTHN_USER_ENTITY_INFORMATION{dwVersion:1,cbId:uid.len() as u32,pbId:uid.as_mut_ptr(),pwszName:w!("Agent Chat owner"),pwszDisplayName:w!("Agent Chat owner"),..Default::default()};
        // Prefer ES256 where available; Windows 10's platform authenticator
        // requires RS256. Negotiate once, without retrying a user prompt.
        let mut alg = [WEBAUTHN_COSE_ALGORITHM_ECDSA_P256_WITH_SHA256,
                       WEBAUTHN_COSE_ALGORITHM_RSASSA_PKCS1_V1_5_WITH_SHA256]
            .map(|algorithm| WEBAUTHN_COSE_CREDENTIAL_PARAMETER {
                dwVersion: 1, pwszCredentialType: WEBAUTHN_CREDENTIAL_TYPE_PUBLIC_KEY, lAlg: algorithm,
            });
        let algs=WEBAUTHN_COSE_CREDENTIAL_PARAMETERS{cCredentialParameters:alg.len() as u32,pCredentialParameters:alg.as_mut_ptr()};
        let options=WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS{dwVersion:1,dwTimeoutMilliseconds:60000,dwAuthenticatorAttachment:WEBAUTHN_AUTHENTICATOR_ATTACHMENT_PLATFORM,dwUserVerificationRequirement:WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,dwAttestationConveyancePreference:WEBAUTHN_ATTESTATION_CONVEYANCE_PREFERENCE_NONE,..Default::default()};
        let ptr=unsafe{WebAuthNAuthenticatorMakeCredential(h,&rp,&user,&algs,&cd,Some(&options))}.map_err(|e|format!("Windows Hello enrollment not completed: {e}"))?;if ptr.is_null(){return Err("Empty registration".into())}let out=Registration(ptr);
        let a=unsafe{&*out.0};let raw=unsafe{copy(a.pbAuthenticatorData,a.cbAuthenticatorData,4096)?};let id=unsafe{copy(a.pbCredentialId,a.cbCredentialId,1024)?};approval::registration_key(device,&raw,&id)
    }
    pub fn enroll(parent:Parent,device:&str)->Result<Pin>{
        let pin=create_credential(parent,device)?;
        let challenge=approval::nonce()?;let signed=assertion(parent,&pin,&challenge)?;approval::verify_assertion(&pin,&challenge,&signed)?;Ok(pin)
    }
    pub fn assertion(parent:Parent,pin:&Pin,challenge:&str)->Result<Assertion>{
        pin.validate()?;let h=hwnd(parent)?;let mut id=approval::decode(&pin.credential_id)?;let mut bytes=approval::client_data("webauthn.get",challenge);let cd=data(&mut bytes);
        let mut credential=WEBAUTHN_CREDENTIAL{dwVersion:1,cbId:id.len() as u32,pbId:id.as_mut_ptr(),pwszCredentialType:WEBAUTHN_CREDENTIAL_TYPE_PUBLIC_KEY};
        let options=WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS{dwVersion:1,dwTimeoutMilliseconds:60000,CredentialList:WEBAUTHN_CREDENTIALS{cCredentials:1,pCredentials:&mut credential},dwAuthenticatorAttachment:WEBAUTHN_AUTHENTICATOR_ATTACHMENT_PLATFORM,dwUserVerificationRequirement:WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,..Default::default()};
        let ptr=unsafe{WebAuthNAuthenticatorGetAssertion(h,w!("agent-chat.local"),&cd,Some(&options))}.map_err(|e|format!("Windows Hello not completed: {e}"))?;if ptr.is_null(){return Err("Empty assertion".into())}let out=Signed(ptr);let a=unsafe{&*out.0};
        Ok(Assertion{credential_id:approval::b64(&unsafe{copy(a.Credential.pbId,a.Credential.cbId,1024)?}),authenticator_data:approval::b64(&unsafe{copy(a.pbAuthenticatorData,a.cbAuthenticatorData,4096)?}),client_data_json:approval::b64(&bytes),signature:approval::b64(&unsafe{copy(a.pbSignature,a.cbSignature,512)?})})
    }
}
