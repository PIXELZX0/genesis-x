//! Passkeys: the checks a WebAuthn relying party makes on what the browser returns.
//!
//! Registration asks for no attestation, so the attestation statement is not verified:
//! the user proves who they are with their session, and the authenticator only hands us
//! its public key. Sign-in verifies the assertion signature with that key. The
//! algorithms are the ones authenticators use: ES256 (P-256), EdDSA (Ed25519) and RS256.
use base64::Engine;
use ciborium::Value;
use sha2::{Digest, Sha256};

pub const ES256: i64 = -7;
pub const EDDSA: i64 = -8;
pub const RS256: i64 = -257;
/// What the browser may pick from, in order of preference.
pub const ALGORITHMS: [i64; 3] = [ES256, EDDSA, RS256];

const FLAG_UP: u8 = 0x01;
const FLAG_UV: u8 = 0x04;
const FLAG_BS: u8 = 0x10;
const FLAG_AT: u8 = 0x40;

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Error(String);

fn err(m: impl Into<String>) -> Error {
    Error(m.into())
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn b64url(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

/// Decodes base64url, padded or not (browsers and libraries differ).
pub fn from_b64url(s: &str) -> Result<Vec<u8>> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s.trim_end_matches('='))
        .map_err(|_| err("malformed base64url"))
}

/// The browser's account of the ceremony (`clientDataJSON`).
#[derive(Debug)]
pub struct ClientData {
    pub ty: String,
    pub challenge: Vec<u8>,
    pub origin: String,
    pub cross_origin: bool,
}

impl ClientData {
    pub fn parse(json: &[u8]) -> Result<Self> {
        #[derive(serde::Deserialize)]
        struct Raw {
            #[serde(rename = "type")]
            ty: String,
            challenge: String,
            origin: String,
            #[serde(default, rename = "crossOrigin")]
            cross_origin: bool,
        }
        let r: Raw = serde_json::from_slice(json).map_err(|_| err("malformed client data"))?;
        Ok(Self { ty: r.ty, challenge: from_b64url(&r.challenge)?, origin: r.origin, cross_origin: r.cross_origin })
    }

    /// Checks the ceremony type and that the page that ran it is ours.
    fn check(&self, ty: &str, origin: &str) -> Result<()> {
        if self.ty != ty {
            return Err(err(format!("expected a {ty} ceremony, got {}", self.ty)));
        }
        if self.origin != origin {
            return Err(err(format!("the passkey was used from {}, not {origin}", self.origin)));
        }
        if self.cross_origin {
            return Err(err("the passkey was used from an embedded page of another site"));
        }
        Ok(())
    }
}

/// A newly made credential, as the authenticator reported it.
#[derive(Debug)]
pub struct NewCredential {
    pub id: Vec<u8>,
    /// The COSE_Key, exactly as the authenticator encoded it.
    pub public_key: Vec<u8>,
    pub algorithm: i64,
    pub sign_count: u32,
    pub aaguid: [u8; 16],
    /// Synced to the user's other devices (a passkey manager), not bound to one device.
    pub backed_up: bool,
}

struct AuthData {
    rp_id_hash: [u8; 32],
    flags: u8,
    sign_count: u32,
    credential: Option<NewCredential>,
}

fn parse_auth_data(b: &[u8]) -> Result<AuthData> {
    if b.len() < 37 {
        return Err(err("authenticator data is too short"));
    }
    let rp_id_hash: [u8; 32] = b[..32].try_into().expect("32 bytes");
    let flags = b[32];
    let sign_count = u32::from_be_bytes(b[33..37].try_into().expect("4 bytes"));
    let credential = if flags & FLAG_AT != 0 {
        let rest = &b[37..];
        if rest.len() < 18 {
            return Err(err("attested credential data is too short"));
        }
        let aaguid: [u8; 16] = rest[..16].try_into().expect("16 bytes");
        let len = u16::from_be_bytes([rest[16], rest[17]]) as usize;
        let rest = &rest[18..];
        if rest.len() < len || len == 0 || len > 1023 {
            return Err(err("bad credential id length"));
        }
        let id = rest[..len].to_vec();
        // The COSE key is one CBOR item; extensions may follow it, so read just that item.
        let key_bytes = &rest[len..];
        let mut reader = key_bytes;
        let key: Value = ciborium::de::from_reader(&mut reader).map_err(|_| err("malformed public key"))?;
        let public_key = key_bytes[..key_bytes.len() - reader.len()].to_vec();
        let algorithm = PublicKey::from_cose(&key)?.algorithm();
        Some(NewCredential { id, public_key, algorithm, sign_count, aaguid, backed_up: flags & FLAG_BS != 0 })
    } else {
        None
    };
    Ok(AuthData { rp_id_hash, flags, sign_count, credential })
}

impl AuthData {
    /// The credential is for our site, and the user was present and verified (PIN or
    /// biometrics): a passkey stands in for both password and second factor.
    fn check(&self, rp_id: &str) -> Result<()> {
        if self.rp_id_hash[..] != Sha256::digest(rp_id.as_bytes())[..] {
            return Err(err(format!("the passkey belongs to another site, not {rp_id}")));
        }
        if self.flags & FLAG_UP == 0 {
            return Err(err("the authenticator did not confirm user presence"));
        }
        if self.flags & FLAG_UV == 0 {
            return Err(err("the authenticator did not verify the user (PIN or biometrics)"));
        }
        Ok(())
    }
}

fn map_get(m: &[(Value, Value)], key: i64) -> Option<&Value> {
    m.iter().find(|(k, _)| k.as_integer().is_some_and(|i| i128::from(i) == key as i128)).map(|(_, v)| v)
}

fn int(v: Option<&Value>) -> Option<i64> {
    v?.as_integer().and_then(|i| i64::try_from(i).ok())
}

fn bytes(v: Option<&Value>) -> Result<&[u8]> {
    v.and_then(Value::as_bytes).map(Vec::as_slice).ok_or_else(|| err("public key is missing a coordinate"))
}

enum PublicKey {
    Es256(p256::ecdsa::VerifyingKey),
    EdDsa(ed25519_dalek::VerifyingKey),
    Rs256(rsa::RsaPublicKey),
}

impl PublicKey {
    fn from_cose(v: &Value) -> Result<Self> {
        let m = v.as_map().ok_or_else(|| err("public key is not a COSE key"))?;
        let kty = int(map_get(m, 1));
        let alg = int(map_get(m, 3));
        match (kty, alg) {
            // EC2, P-256
            (Some(2), Some(ES256)) => {
                if int(map_get(m, -1)) != Some(1) {
                    return Err(err("unsupported elliptic curve"));
                }
                let (x, y) = (bytes(map_get(m, -2))?, bytes(map_get(m, -3))?);
                if x.len() != 32 || y.len() != 32 {
                    return Err(err("bad P-256 coordinates"));
                }
                let point = p256::EncodedPoint::from_affine_coordinates(x.into(), y.into(), false);
                Ok(Self::Es256(
                    p256::ecdsa::VerifyingKey::from_encoded_point(&point).map_err(|_| err("bad P-256 key"))?,
                ))
            }
            // OKP, Ed25519
            (Some(1), Some(EDDSA)) => {
                if int(map_get(m, -1)) != Some(6) {
                    return Err(err("unsupported curve"));
                }
                let x: [u8; 32] = bytes(map_get(m, -2))?.try_into().map_err(|_| err("bad Ed25519 key"))?;
                Ok(Self::EdDsa(ed25519_dalek::VerifyingKey::from_bytes(&x).map_err(|_| err("bad Ed25519 key"))?))
            }
            // RSA
            (Some(3), Some(RS256)) => {
                let n = rsa::BigUint::from_bytes_be(bytes(map_get(m, -1))?);
                let e = rsa::BigUint::from_bytes_be(bytes(map_get(m, -2))?);
                let key = rsa::RsaPublicKey::new(n, e).map_err(|_| err("bad RSA key"))?;
                if rsa::traits::PublicKeyParts::size(&key) < 256 {
                    return Err(err("RSA keys need at least 2048 bits"));
                }
                Ok(Self::Rs256(key))
            }
            _ => Err(err(format!("unsupported key type {kty:?} / algorithm {alg:?}"))),
        }
    }

    fn algorithm(&self) -> i64 {
        match self {
            Self::Es256(_) => ES256,
            Self::EdDsa(_) => EDDSA,
            Self::Rs256(_) => RS256,
        }
    }

    fn verify(&self, msg: &[u8], sig: &[u8]) -> Result<()> {
        use p256::ecdsa::signature::Verifier;
        let ok = match self {
            Self::Es256(k) => p256::ecdsa::Signature::from_der(sig)
                // Some authenticators produce high-S signatures; both forms are valid ECDSA.
                .map(|s| s.normalize_s().unwrap_or(s))
                .is_ok_and(|s| k.verify(msg, &s).is_ok()),
            Self::EdDsa(k) => ed25519_dalek::Signature::from_slice(sig).is_ok_and(|s| k.verify_strict(msg, &s).is_ok()),
            Self::Rs256(k) => {
                let k = rsa::pkcs1v15::VerifyingKey::<Sha256>::new(k.clone());
                rsa::pkcs1v15::Signature::try_from(sig).is_ok_and(|s| k.verify(msg, &s).is_ok())
            }
        };
        if ok {
            Ok(())
        } else {
            Err(err("the passkey's signature is not valid"))
        }
    }
}

/// Where a ceremony must have happened: the page origin and the relying party ID (the
/// host name passkeys are scoped to), both fixed when its challenge was issued.
pub struct Expect<'a> {
    pub origin: &'a str,
    pub rp_id: &'a str,
}

/// Checks a `navigator.credentials.create()` response whose challenge the caller has
/// already matched (`ClientData::challenge`) and returns the new credential.
pub fn verify_registration(
    exp: &Expect,
    client_data: &ClientData,
    attestation_object: &[u8],
    raw_id: &[u8],
) -> Result<NewCredential> {
    client_data.check("webauthn.create", exp.origin)?;
    let att: Value = ciborium::de::from_reader(attestation_object).map_err(|_| err("malformed attestation object"))?;
    let auth_data = att
        .as_map()
        .and_then(|m| m.iter().find(|(k, _)| k.as_text() == Some("authData")))
        .and_then(|(_, v)| v.as_bytes())
        .ok_or_else(|| err("attestation object has no authenticator data"))?;
    let ad = parse_auth_data(auth_data)?;
    ad.check(exp.rp_id)?;
    let cred = ad.credential.ok_or_else(|| err("the authenticator returned no credential"))?;
    if cred.id != raw_id {
        return Err(err("credential id does not match the authenticator data"));
    }
    Ok(cred)
}

/// What a successful sign-in reports back about the credential.
#[derive(Debug)]
pub struct Assertion {
    pub sign_count: u32,
    pub backed_up: bool,
}

/// Checks a `navigator.credentials.get()` response against the stored credential.
pub fn verify_assertion(
    exp: &Expect,
    client_data: &ClientData,
    client_data_json: &[u8],
    authenticator_data: &[u8],
    signature: &[u8],
    public_key: &[u8],
    stored_sign_count: u32,
) -> Result<Assertion> {
    client_data.check("webauthn.get", exp.origin)?;
    let ad = parse_auth_data(authenticator_data)?;
    ad.check(exp.rp_id)?;
    let cose: Value = ciborium::de::from_reader(public_key).map_err(|_| err("stored public key is unreadable"))?;
    let key = PublicKey::from_cose(&cose)?;
    let mut msg = authenticator_data.to_vec();
    msg.extend_from_slice(&Sha256::digest(client_data_json));
    key.verify(&msg, signature)?;
    // Authenticators that count must count up; a counter that does not suggests a cloned
    // key. Synced passkeys always report 0.
    if (ad.sign_count != 0 || stored_sign_count != 0) && ad.sign_count <= stored_sign_count {
        return Err(err("the passkey's signature counter went backwards; it may have been cloned"));
    }
    Ok(Assertion { sign_count: ad.sign_count, backed_up: ad.flags & FLAG_BS != 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::{signature::Signer, SigningKey};

    const ORIGIN: &str = "https://gx.example.com";
    const RP: &str = "gx.example.com";

    fn cbor(v: &Value) -> Vec<u8> {
        let mut out = Vec::new();
        ciborium::ser::into_writer(v, &mut out).unwrap();
        out
    }

    fn cose_es256(k: &SigningKey) -> Vec<u8> {
        let p = k.verifying_key().to_encoded_point(false);
        cbor(&Value::Map(vec![
            (1.into(), 2.into()),
            (3.into(), ES256.into()),
            ((-1).into(), 1.into()),
            ((-2).into(), Value::Bytes(p.x().unwrap().to_vec())),
            ((-3).into(), Value::Bytes(p.y().unwrap().to_vec())),
        ]))
    }

    fn auth_data(rp: &str, flags: u8, count: u32, cred: Option<(&[u8], &[u8])>) -> Vec<u8> {
        let mut b = Sha256::digest(rp.as_bytes()).to_vec();
        b.push(flags | if cred.is_some() { FLAG_AT } else { 0 });
        b.extend(count.to_be_bytes());
        if let Some((id, key)) = cred {
            b.extend([0u8; 16]);
            b.extend((id.len() as u16).to_be_bytes());
            b.extend(id);
            b.extend(key);
        }
        b
    }

    fn client_json(ty: &str, challenge: &[u8], origin: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({ "type": ty, "challenge": b64url(challenge), "origin": origin }))
            .unwrap()
    }

    fn attestation(auth: Vec<u8>) -> Vec<u8> {
        cbor(&Value::Map(vec![
            ("fmt".into(), "none".into()),
            ("attStmt".into(), Value::Map(vec![])),
            ("authData".into(), Value::Bytes(auth)),
        ]))
    }

    fn exp() -> Expect<'static> {
        Expect { origin: ORIGIN, rp_id: RP }
    }

    #[test]
    fn register_then_sign_in() {
        let sk = SigningKey::from_slice(&[9u8; 32]).unwrap();
        let cose = cose_es256(&sk);
        let id = b"credential-1".to_vec();

        let cd = client_json("webauthn.create", b"chal-1", ORIGIN);
        let att = attestation(auth_data(RP, FLAG_UP | FLAG_UV | FLAG_BS, 0, Some((&id, &cose))));
        let cred = verify_registration(&exp(), &ClientData::parse(&cd).unwrap(), &att, &id).unwrap();
        assert_eq!(cred.id, id);
        assert_eq!(cred.public_key, cose);
        assert_eq!(cred.algorithm, ES256);
        assert!(cred.backed_up);

        let cd = client_json("webauthn.get", b"chal-2", ORIGIN);
        let ad = auth_data(RP, FLAG_UP | FLAG_UV, 5, None);
        let mut msg = ad.clone();
        msg.extend(Sha256::digest(&cd));
        let sig: p256::ecdsa::Signature = sk.sign(&msg);
        let sig = sig.to_der();
        let parsed = ClientData::parse(&cd).unwrap();
        assert_eq!(parsed.challenge, b"chal-2");
        let a = verify_assertion(&exp(), &parsed, &cd, &ad, sig.as_bytes(), &cred.public_key, 4).unwrap();
        assert_eq!(a.sign_count, 5);

        // Replayed or cloned: the counter did not go up.
        assert!(verify_assertion(&exp(), &parsed, &cd, &ad, sig.as_bytes(), &cred.public_key, 5).is_err());
        // Another key's signature.
        let other = cose_es256(&SigningKey::from_slice(&[3u8; 32]).unwrap());
        assert!(verify_assertion(&exp(), &parsed, &cd, &ad, sig.as_bytes(), &other, 0).is_err());
        // Signed data changed after signing.
        let mut tampered = ad.clone();
        tampered[36] ^= 1;
        assert!(verify_assertion(&exp(), &parsed, &cd, &tampered, sig.as_bytes(), &cred.public_key, 0).is_err());
    }

    #[test]
    fn rejects_wrong_site_type_and_unverified_users() {
        let sk = SigningKey::from_slice(&[9u8; 32]).unwrap();
        let cose = cose_es256(&sk);
        let id = b"c".to_vec();
        let reg = |cd: &[u8], ad: Vec<u8>| {
            verify_registration(&exp(), &ClientData::parse(cd).unwrap(), &attestation(ad), &id)
        };
        let good_cd = client_json("webauthn.create", b"x", ORIGIN);
        let flags = FLAG_UP | FLAG_UV;
        assert!(reg(&good_cd, auth_data(RP, flags, 0, Some((&id, &cose)))).is_ok());
        assert!(reg(
            &client_json("webauthn.create", b"x", "https://evil.example"),
            auth_data(RP, flags, 0, Some((&id, &cose)))
        )
        .is_err());
        assert!(reg(&client_json("webauthn.get", b"x", ORIGIN), auth_data(RP, flags, 0, Some((&id, &cose)))).is_err());
        assert!(reg(&good_cd, auth_data("evil.example", flags, 0, Some((&id, &cose)))).is_err());
        assert!(reg(&good_cd, auth_data(RP, FLAG_UP, 0, Some((&id, &cose)))).is_err());
        assert!(reg(&good_cd, auth_data(RP, flags, 0, None)).is_err());
        // The credential id the browser reports must be the attested one.
        let other_id = b"d".to_vec();
        assert!(verify_registration(
            &exp(),
            &ClientData::parse(&good_cd).unwrap(),
            &attestation(auth_data(RP, flags, 0, Some((&id, &cose)))),
            &other_id
        )
        .is_err());
    }

    #[test]
    fn cose_key_is_read_exactly_when_extensions_follow() {
        let sk = SigningKey::from_slice(&[9u8; 32]).unwrap();
        let cose = cose_es256(&sk);
        let id = b"c".to_vec();
        let mut ad = auth_data(RP, FLAG_UP | FLAG_UV | 0x80, 0, Some((&id, &cose)));
        ad.extend(cbor(&Value::Map(vec![("credProtect".into(), 2.into())])));
        let cred = parse_auth_data(&ad).unwrap().credential.unwrap();
        assert_eq!(cred.public_key, cose);
    }

    #[test]
    fn ed25519_signatures() {
        use ed25519_dalek::Signer as _;
        let sk = ed25519_dalek::SigningKey::from_bytes(&[5u8; 32]);
        let cose = cbor(&Value::Map(vec![
            (1.into(), 1.into()),
            (3.into(), EDDSA.into()),
            ((-1).into(), 6.into()),
            ((-2).into(), Value::Bytes(sk.verifying_key().to_bytes().to_vec())),
        ]));
        let cd = client_json("webauthn.get", b"x", ORIGIN);
        let ad = auth_data(RP, FLAG_UP | FLAG_UV, 0, None);
        let mut msg = ad.clone();
        msg.extend(Sha256::digest(&cd));
        let sig = sk.sign(&msg).to_bytes();
        let parsed = ClientData::parse(&cd).unwrap();
        assert!(verify_assertion(&exp(), &parsed, &cd, &ad, &sig, &cose, 0).is_ok());
        let mut bad = sig;
        bad[0] ^= 1;
        assert!(verify_assertion(&exp(), &parsed, &cd, &ad, &bad, &cose, 0).is_err());
    }

    #[test]
    fn base64url_accepts_padding() {
        assert_eq!(from_b64url("YQ").unwrap(), b"a");
        assert_eq!(from_b64url("YQ==").unwrap(), b"a");
    }
}
