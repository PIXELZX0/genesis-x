//! Google Cloud credentials: service-account keys (signed JWT grant) and gcloud
//! `authorized_user` files (refresh-token grant), with an in-process token cache.
use crate::LlmError;
use base64::Engine;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";
const TOKEN_URI: &str = "https://oauth2.googleapis.com/token";

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Credentials {
    #[serde(rename = "type")]
    pub kind: String,
    pub project_id: Option<String>,
    pub quota_project_id: Option<String>,
    pub client_email: Option<String>,
    pub private_key: Option<String>,
    pub token_uri: Option<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    pub refresh_token: Option<String>,
}

impl Credentials {
    pub(crate) fn parse(s: &str) -> Result<Self, LlmError> {
        let c: Self = serde_json::from_str(s)
            .map_err(|e| LlmError::Config(format!("Google credentials are not valid JSON: {e}")))?;
        match c.kind.as_str() {
            "service_account" if c.client_email.is_some() && c.private_key.is_some() => Ok(c),
            "authorized_user" if c.client_id.is_some() && c.client_secret.is_some() && c.refresh_token.is_some() => {
                Ok(c)
            }
            _ => Err(LlmError::Config("expected a service-account key or an authorized_user credentials file".into())),
        }
    }

    pub(crate) fn project(&self) -> Option<&str> {
        self.project_id.as_deref().or(self.quota_project_id.as_deref())
    }

    pub(crate) fn label(&self) -> String {
        self.client_email.clone().or_else(|| self.client_id.clone()).unwrap_or_default()
    }

    fn cache_key(&self) -> String {
        format!("{}:{}", self.kind, self.label())
    }
}

fn cache() -> &'static Mutex<HashMap<String, (String, Instant)>> {
    static C: OnceLock<Mutex<HashMap<String, (String, Instant)>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

fn b64url(data: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

/// RS256-sign a JWT with a PEM (PKCS#8) private key.
fn sign_jwt(claims: &Value, pem: &str) -> Result<String, LlmError> {
    let body: String = pem.lines().filter(|l| !l.starts_with("-----")).map(str::trim).collect();
    let der = base64::engine::general_purpose::STANDARD
        .decode(body)
        .map_err(|e| LlmError::Config(format!("service-account private key is not valid base64: {e}")))?;
    let key = ring::signature::RsaKeyPair::from_pkcs8(&der)
        .map_err(|e| LlmError::Config(format!("service-account private key rejected: {e}")))?;
    let msg = format!("{}.{}", b64url(br#"{"alg":"RS256","typ":"JWT"}"#), b64url(claims.to_string().as_bytes()));
    let mut sig = vec![0u8; key.public().modulus_len()];
    key.sign(&ring::signature::RSA_PKCS1_SHA256, &ring::rand::SystemRandom::new(), msg.as_bytes(), &mut sig)
        .map_err(|_| LlmError::Config("could not sign the token request".into()))?;
    Ok(format!("{msg}.{}", b64url(&sig)))
}

/// An OAuth access token for the cloud-platform scope, cached until shortly before expiry.
pub(crate) async fn access_token(http: &reqwest::Client, c: &Credentials) -> Result<String, LlmError> {
    let key = c.cache_key();
    if let Some((tok, until)) = cache().lock().expect("lock").get(&key) {
        if Instant::now() < *until {
            return Ok(tok.clone());
        }
    }
    let token_uri = c.token_uri.clone().unwrap_or_else(|| TOKEN_URI.into());
    let form: Vec<(&str, String)> = if c.kind == "service_account" {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let claims = json!({
            "iss": c.client_email, "scope": SCOPE, "aud": token_uri, "iat": now, "exp": now + 3600,
        });
        let jwt = sign_jwt(&claims, c.private_key.as_deref().unwrap_or_default())?;
        vec![("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer".into()), ("assertion", jwt)]
    } else {
        vec![
            ("grant_type", "refresh_token".into()),
            ("client_id", c.client_id.clone().unwrap_or_default()),
            ("client_secret", c.client_secret.clone().unwrap_or_default()),
            ("refresh_token", c.refresh_token.clone().unwrap_or_default()),
        ]
    };
    let resp = crate::send_with_retry(http.post(&token_uri).form(&form)).await.map_err(|e| match e {
        LlmError::Api { status, message } => {
            LlmError::Api { status, message: format!("Google token request failed: {message}") }
        }
        e => e,
    })?;
    let v = crate::json_body(resp).await?;
    let tok = v["access_token"]
        .as_str()
        .ok_or_else(|| LlmError::Protocol("Google token response had no access_token".into()))?
        .to_string();
    let ttl = v["expires_in"].as_u64().unwrap_or(3600).saturating_sub(300).max(60);
    cache().lock().expect("lock").insert(key, (tok.clone(), Instant::now() + Duration::from_secs(ttl)));
    Ok(tok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_credentials() {
        let sa = r#"{"type":"service_account","project_id":"p1","client_email":"a@p1.iam.gserviceaccount.com","private_key":"-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n"}"#;
        let c = Credentials::parse(sa).unwrap();
        assert_eq!(c.project(), Some("p1"));
        assert_eq!(c.label(), "a@p1.iam.gserviceaccount.com");
        assert!(Credentials::parse(r#"{"type":"service_account"}"#).is_err());
        assert!(Credentials::parse("AIza-not-json").is_err());
        // A bad key fails at signing, not at parse.
        assert!(sign_jwt(&json!({}), c.private_key.as_deref().unwrap()).is_err());
    }
}
