//! Proof of a Dot message; not an owner signature or access grant.
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

const DOMAIN: &[u8] = b"agent-chat/dot-message/v1\0";

/// Field order forms part of the v1 signature format. Incoming objects may
/// use any field order; verification re-encodes this typed structure.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Envelope {
    pub device_id: String,
    pub chat_id: String,
    pub run_id: String,
    pub claim_id: String,
    pub request_id: String,
    pub revision: i64,
    pub nonce: String,
    pub expires_at: i64,
    pub payload_sha256: String,
}

fn decode_fixed<const N: usize>(encoded: &str, message: &'static str) -> Result<[u8; N], String> {
    if encoded.len() != (4*N).div_ceil(3) {
        return Err(message.into());
    }
    let bytes: [u8; N] = URL_SAFE_NO_PAD.decode(encoded).map_err(|_| message)?
        .try_into().map_err(|_| message)?;
    if URL_SAFE_NO_PAD.encode(bytes) != encoded {
        return Err(message.into());
    }
    Ok(bytes)
}

impl Envelope {
    /// ASCII domain, NUL byte, then ordered compact UTF-8 JSON.
    /// No trimming, normalization, BOM or newline is added.
    pub(crate) fn signing_bytes(&self) -> Result<Vec<u8>, String> {
        for id in [&self.device_id, &self.chat_id, &self.run_id, &self.claim_id, &self.request_id] {
            if id.is_empty() || id.len() > 128 || id.trim() != id || id.chars().any(char::is_control) {
                return Err("Invalid Dot message scope identifier".into());
            }
        }
        if self.revision < 0 || self.expires_at <= 0 {
            return Err("Invalid Dot message revision or expiry".into());
        }
        decode_fixed::<32>(&self.nonce, "Invalid Dot message nonce")?;
        decode_fixed::<32>(&self.payload_sha256, "Invalid Dot message payload digest")?;
        let mut bytes = DOMAIN.to_vec();
        serde_json::to_writer(&mut bytes, self).map_err(|_| "Could not encode Dot message envelope")?;
        Ok(bytes)
    }
}

pub(crate) fn payload_sha256(text: &str) -> String {
    URL_SAFE_NO_PAD.encode(crate::approval::hash(text.as_bytes()))
}

/// Verifies Ed25519 over the typed v1 envelope and matches the exact text.
/// Callers still bind the key and scope to the trusted active claim and check
/// expiry, nonce/replay, expected revision, and all operation permissions.
pub(crate) fn verify(
    public_key: &str,
    signature: &str,
    envelope: &Envelope,
    text: &str,
) -> Result<(), String> {
    let key = decode_fixed::<32>(public_key, "Invalid Dot Ed25519 public key")?;
    let signature = decode_fixed::<64>(signature, "Invalid Dot Ed25519 signature")?;
    let bytes = envelope.signing_bytes()?;
    if envelope.payload_sha256 != payload_sha256(text) {
        return Err("Dot message payload does not match the signed digest".into());
    }
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&bytes, &signature)
        .map_err(|_| "Invalid Dot Ed25519 signature".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{rand::SystemRandom, signature::{Ed25519KeyPair, KeyPair}};

    fn new_pair() -> Ed25519KeyPair {
        let der = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Ed25519KeyPair::from_pkcs8(der.as_ref()).unwrap()
    }

    fn envelope(text: &str) -> Envelope {
        Envelope {
            device_id: "device".into(),
            chat_id: "chat".into(),
            run_id: "run".into(),
            claim_id: "claim".into(),
            request_id: "Request".into(),
            revision: 3,
            nonce: URL_SAFE_NO_PAD.encode([7u8; 32]),
            expires_at: 4_102_444_800,
            payload_sha256: payload_sha256(text),
        }
    }

    #[test]
    fn dot_signature_v1_canonical_bytes_match_independent_signer() {
        let text = " \u{0430}\n";
        let e = envelope(text);
        // Independent, literal canonical layout, including domain and NUL.
        let canonical = format!(
            "agent-chat/dot-message/v1\0{{\"device_id\":\"device\",\"chat_id\":\"chat\",\"run_id\":\"run\",\"claim_id\":\"claim\",\"request_id\":\"Request\",\"revision\":3,\"nonce\":\"{}\",\"expires_at\":4102444800,\"payload_sha256\":\"{}\"}}",
            e.nonce, e.payload_sha256
        );
        assert_eq!(e.signing_bytes().unwrap(), canonical.as_bytes());
        let pair = new_pair();
        let other = new_pair();
        let key = URL_SAFE_NO_PAD.encode(pair.public_key().as_ref());
        let sig = URL_SAFE_NO_PAD.encode(pair.sign(canonical.as_bytes()).as_ref());
        assert!(verify(&key, &sig, &e, text).is_ok());
        assert!(verify(&key, &sig, &e, text.trim()).is_err());
        assert!(verify(&URL_SAFE_NO_PAD.encode(other.public_key().as_ref()), &sig, &e, text).is_err());
        assert!(verify(&format!("{key}="), &sig, &e, text).is_err());
        assert!(verify(&key, &format!("{sig}="), &e, text).is_err());
        let alternate = canonical.replacen("dot-message/v1", "dot-message/v2", 1);
        assert!(verify(&key, &URL_SAFE_NO_PAD.encode(pair.sign(alternate.as_bytes()).as_ref()), &e, text).is_err());
        assert!(verify(&key, &URL_SAFE_NO_PAD.encode([0u8;64]), &e, text).is_err());

        let changes: &[fn(&mut Envelope)] = &[
            |v| v.device_id = "different-device".into(),
            |v| v.chat_id = "different-chat".into(),
            |v| v.run_id = "different-run".into(),
            |v| v.claim_id = "different-claim".into(),
            |v| v.request_id = v.request_id.to_lowercase(),
            |v| v.revision += 1,
            |v| v.nonce = URL_SAFE_NO_PAD.encode([8u8;32]),
            |v| v.expires_at += 1,
            |v| v.payload_sha256 = payload_sha256("replacement"),
        ];
        for mutate in changes {
            let mut changed = e.clone();
            mutate(&mut changed);
            assert!(verify(&key, &sig, &changed, text).is_err());
        }
    }

    #[test]
    fn dot_signature_v1_rejects_bad_envelope_shape() {
        let mut e = envelope("message");
        for bad in ["", " spaced", "a\r\nb", " trailing "] {
            e.claim_id = bad.into();
            assert!(e.signing_bytes().is_err());
        }
        e.claim_id = "x".repeat(129);
        assert!(e.signing_bytes().is_err());
        e.claim_id = "claim".into();
        e.nonce.push('=');
        assert!(e.signing_bytes().is_err());
        let mut wire = serde_json::to_value(envelope("message")).unwrap();
        wire["unknown"] = serde_json::json!(true);
        assert!(serde_json::from_value::<Envelope>(wire).is_err());
    }
}
