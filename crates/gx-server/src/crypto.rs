//! Secrets at rest (provider API keys, MCP env) are sealed with AES-256-GCM under the
//! master key. Tokens we hand out (sessions, API keys, node tokens) are stored as SHA-256.
use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit, Nonce};
use base64::Engine;
use rand::RngCore;
use sha2::{Digest, Sha256};

#[derive(Clone)]
pub struct Crypto {
    cipher: Aes256Gcm,
}

impl Crypto {
    pub fn new(key: &[u8; 32]) -> Self {
        Self { cipher: Aes256Gcm::new(key.into()) }
    }

    /// Load the master key from base64 text, or from a file it creates on first run.
    pub fn load(b64: Option<&str>, file: &std::path::Path) -> anyhow::Result<Self> {
        let raw = match b64 {
            Some(k) => base64::engine::general_purpose::STANDARD.decode(k.trim())?,
            None => match std::fs::read_to_string(file) {
                Ok(s) => base64::engine::general_purpose::STANDARD.decode(s.trim())?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    let mut k = [0u8; 32];
                    rand::thread_rng().fill_bytes(&mut k);
                    if let Some(dir) = file.parent() {
                        std::fs::create_dir_all(dir)?;
                    }
                    std::fs::write(file, base64::engine::general_purpose::STANDARD.encode(k))?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))?;
                    }
                    tracing::warn!(
                        "generated a new master key at {}; back it up, losing it makes stored secrets unreadable",
                        file.display()
                    );
                    k.to_vec()
                }
                Err(e) => return Err(e.into()),
            },
        };
        let key: [u8; 32] = raw.try_into().map_err(|_| anyhow::anyhow!("master key must be 32 bytes (base64)"))?;
        Ok(Self::new(&key))
    }

    pub fn seal(&self, plain: &[u8]) -> Vec<u8> {
        let mut nonce = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce);
        let mut out = nonce.to_vec();
        out.extend(self.cipher.encrypt(Nonce::from_slice(&nonce), plain).expect("encrypt"));
        out
    }

    pub fn open(&self, sealed: &[u8]) -> anyhow::Result<Vec<u8>> {
        if sealed.len() < 12 {
            anyhow::bail!("ciphertext too short");
        }
        let (nonce, ct) = sealed.split_at(12);
        self.cipher
            .decrypt(Nonce::from_slice(nonce), ct)
            .map_err(|_| anyhow::anyhow!("cannot decrypt secret (wrong master key?)"))
    }

    pub fn open_string(&self, sealed: &[u8]) -> anyhow::Result<String> {
        Ok(String::from_utf8(self.open(sealed)?)?)
    }
}

pub fn sha256_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

/// A random URL-safe token with a readable prefix, e.g. `gx_live_...`.
pub fn token(prefix: &str) -> String {
    let mut b = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut b);
    format!("{prefix}{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b))
}

pub fn hash_password(pw: &str) -> anyhow::Result<String> {
    use argon2::password_hash::{rand_core::OsRng, PasswordHasher, SaltString};
    let salt = SaltString::generate(&mut OsRng);
    Ok(argon2::Argon2::default().hash_password(pw.as_bytes(), &salt).map_err(|e| anyhow::anyhow!("{e}"))?.to_string())
}

pub fn verify_password(pw: &str, hash: &str) -> bool {
    use argon2::password_hash::{PasswordHash, PasswordVerifier};
    PasswordHash::new(hash).is_ok_and(|h| argon2::Argon2::default().verify_password(pw.as_bytes(), &h).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_roundtrip_and_tamper() {
        let c = Crypto::new(&[7u8; 32]);
        let s = c.seal(b"sk-secret");
        assert_eq!(c.open_string(&s).unwrap(), "sk-secret");
        let mut bad = s.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(c.open(&bad).is_err());
        assert!(Crypto::new(&[8u8; 32]).open(&s).is_err());
    }

    #[test]
    fn passwords() {
        let h = hash_password("correct horse").unwrap();
        assert!(verify_password("correct horse", &h));
        assert!(!verify_password("wrong", &h));
    }
}
