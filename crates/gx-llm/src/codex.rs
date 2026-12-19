//! ChatGPT subscription access through the Codex backend.
//!
//! The provider secret is a JSON [`Tokens`] object from the OpenAI device-code login
//! (or pasted from a Codex CLI `~/.codex/auth.json`). Access tokens are refreshed by the
//! server (which persists the rotated refresh token) before a provider is used.
//!
//! This is the backend the Codex clients use, not a documented public API.
use crate::*;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const BASE: &str = "https://chatgpt.com/backend-api/codex";
const ISSUER: &str = "https://auth.openai.com";
const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
/// Page the user opens to enter the device code.
pub const VERIFICATION_URL: &str = "https://auth.openai.com/codex/device";
/// Identifies this client to the backend (we do not impersonate the Codex CLI).
const ORIGINATOR: &str = "genesis_x";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

fn jwt_claims(jwt: &str) -> Option<Value> {
    let payload = jwt.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl Tokens {
    /// Accept our own format, a Codex CLI `auth.json` (`{"tokens": {...}}`) or its `tokens` object.
    pub fn parse(s: &str) -> Result<Self, LlmError> {
        let v: Value = serde_json::from_str(s.trim()).map_err(|_| {
            LlmError::Config("expected ChatGPT tokens JSON (e.g. the contents of ~/.codex/auth.json)".into())
        })?;
        let t = if v["tokens"].is_object() { v["tokens"].clone() } else { v };
        let mut tokens: Tokens = serde_json::from_value(t)
            .map_err(|_| LlmError::Config("the JSON has no access_token and refresh_token".into()))?;
        if tokens.account_id.is_none() {
            tokens.account_id = tokens.claim_account_id();
        }
        Ok(tokens)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("serializable")
    }

    fn claim_account_id(&self) -> Option<String> {
        [self.id_token.as_deref(), Some(self.access_token.as_str())].into_iter().flatten().find_map(|t| {
            let c = jwt_claims(t)?;
            c["https://api.openai.com/auth"]["chatgpt_account_id"]
                .as_str()
                .or(c["chatgpt_account_id"].as_str())
                .map(String::from)
        })
    }

    /// The signed-in account's e-mail, for display.
    pub fn email(&self) -> Option<String> {
        let c = jwt_claims(self.id_token.as_deref()?)?;
        c["email"].as_str().or(c["https://api.openai.com/profile"]["email"].as_str()).map(String::from)
    }

    /// Whether the access token expires within five minutes (or cannot be read).
    pub fn needs_refresh(&self) -> bool {
        match jwt_claims(&self.access_token).and_then(|c| c["exp"].as_i64()) {
            Some(exp) => exp - now_secs() < 300,
            None => false,
        }
    }

    /// Exchange the refresh token for new tokens. The refresh token rotates: persist the result.
    pub async fn refresh(&self) -> Result<Tokens, LlmError> {
        let http = Provider::http();
        let b = http.post(format!("{ISSUER}/oauth/token")).json(&json!({
            "client_id": CLIENT_ID,
            "grant_type": "refresh_token",
            "refresh_token": self.refresh_token,
            "scope": "openid profile email",
        }));
        let v = crate::json_body(crate::send_with_retry(b).await.map_err(|e| match e {
            LlmError::Api { status, message } => LlmError::Api {
                status,
                message: format!("ChatGPT sign-in expired or was revoked; sign in again ({message})"),
            },
            e => e,
        })?)
        .await?;
        let mut t = Tokens {
            access_token: v["access_token"]
                .as_str()
                .ok_or_else(|| LlmError::Protocol("token refresh returned no access_token".into()))?
                .into(),
            refresh_token: v["refresh_token"].as_str().unwrap_or(&self.refresh_token).into(),
            id_token: v["id_token"].as_str().map(String::from).or_else(|| self.id_token.clone()),
            account_id: self.account_id.clone(),
        };
        if let Some(id) = t.claim_account_id() {
            t.account_id = Some(id);
        }
        Ok(t)
    }
}

/// A pending device-code sign-in.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceCode {
    pub device_auth_id: String,
    pub user_code: String,
    pub interval: u64,
    pub verification_url: String,
}

/// Start a device-code sign-in: the user enters `user_code` at `verification_url`.
pub async fn device_start() -> Result<DeviceCode, LlmError> {
    let http = Provider::http();
    let b = http.post(format!("{ISSUER}/api/accounts/deviceauth/usercode")).json(&json!({ "client_id": CLIENT_ID }));
    let v = crate::json_body(crate::send_with_retry(b).await?).await?;
    let s = |k: &str| v[k].as_str().map(String::from);
    Ok(DeviceCode {
        device_auth_id: s("device_auth_id").ok_or_else(|| LlmError::Protocol("no device_auth_id".into()))?,
        user_code: s("user_code").or_else(|| s("usercode")).ok_or_else(|| LlmError::Protocol("no user_code".into()))?,
        interval: v["interval"].as_u64().or_else(|| v["interval"].as_str().and_then(|i| i.parse().ok())).unwrap_or(5),
        verification_url: VERIFICATION_URL.into(),
    })
}

/// Check a device-code sign-in once: `Ok(None)` while the user has not finished.
pub async fn device_poll(device_auth_id: &str, user_code: &str) -> Result<Option<Tokens>, LlmError> {
    let http = Provider::http();
    let resp = http
        .post(format!("{ISSUER}/api/accounts/deviceauth/token"))
        .json(&json!({ "device_auth_id": device_auth_id, "user_code": user_code }))
        .send()
        .await
        .map_err(|e| LlmError::Http(e.to_string()))?;
    let status = resp.status().as_u16();
    if status == 403 || status == 404 {
        return Ok(None);
    }
    if !resp.status().is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(LlmError::Api { status, message: crate::api_error_message(&body) });
    }
    let v = crate::json_body(resp).await?;
    let code = v["authorization_code"].as_str().ok_or_else(|| LlmError::Protocol("no authorization_code".into()))?;
    let verifier = v["code_verifier"].as_str().ok_or_else(|| LlmError::Protocol("no code_verifier".into()))?;
    let redirect = format!("{ISSUER}/deviceauth/callback");
    let form = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", redirect.as_str()),
        ("client_id", CLIENT_ID),
        ("code_verifier", verifier),
    ];
    let v =
        crate::json_body(crate::send_with_retry(http.post(format!("{ISSUER}/oauth/token")).form(&form)).await?).await?;
    let mut t = Tokens {
        access_token: v["access_token"].as_str().ok_or_else(|| LlmError::Protocol("no access_token".into()))?.into(),
        refresh_token: v["refresh_token"].as_str().ok_or_else(|| LlmError::Protocol("no refresh_token".into()))?.into(),
        id_token: v["id_token"].as_str().map(String::from),
        account_id: None,
    };
    t.account_id = t.claim_account_id();
    Ok(Some(t))
}

fn endpoint(p: &Provider, path: &str, session: Option<&str>) -> Result<Endpoint, LlmError> {
    let t = Tokens::parse(p.key().ok_or_else(|| LlmError::Config("not signed in to ChatGPT".into()))?)?;
    let base = p.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()).unwrap_or(BASE);
    let mut ep = Endpoint::new(format!("{}{path}", base.trim_end_matches('/')))
        .bearer(Some(&t.access_token))
        .header("originator", ORIGINATOR)
        .header("openai-beta", "responses=experimental");
    if let Some(a) = &t.account_id {
        ep = ep.header("chatgpt-account-id", a.clone());
    }
    if let Some(s) = session {
        ep = ep.header("session_id", s);
    }
    Ok(ep)
}

/// The plan's usage windows: `backend-api/wham/usage`, next to the Codex root.
pub(crate) fn usage_endpoint(p: &Provider) -> Result<Endpoint, LlmError> {
    let base = p.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()).unwrap_or(BASE);
    let root = base.trim_end_matches('/').trim_end_matches("/codex");
    let mut ep = endpoint(p, "", None)?;
    ep.url = format!("{root}/wham/usage");
    Ok(ep)
}

pub(crate) async fn stream(http: &reqwest::Client, p: &Provider, req: ChatRequest) -> Result<EventStream, LlmError> {
    let ep = endpoint(p, "/responses", req.session_id.as_deref())?;
    let body = responses::request_body(&req, responses::Flavor::Codex);
    responses::stream(http, &ep, body).await
}

pub(crate) async fn list_models(http: &reqwest::Client, p: &Provider) -> Result<Vec<crate::ModelInfo>, LlmError> {
    let ep = endpoint(p, "/models?client_version=1.0.0", None)?;
    let v = crate::json_body(crate::send_with_retry(ep.get(http)).await?).await?;
    let models = v["models"]
        .as_array()
        .or(v["data"].as_array())
        .map(|a| {
            a.iter()
                .filter_map(|m| Some(crate::ModelInfo::from_entry(m["slug"].as_str().or(m["id"].as_str())?, m)))
                .collect()
        })
        .unwrap_or_default();
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt(claims: Value) -> String {
        let e = |b: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b);
        format!("{}.{}.sig", e(br#"{"alg":"none"}"#), e(claims.to_string().as_bytes()))
    }

    #[test]
    fn parses_codex_auth_json() {
        let id = jwt(json!({"email":"a@b.c","https://api.openai.com/auth":{"chatgpt_account_id":"acc-1"}}));
        let access = jwt(json!({"exp": now_secs() + 3600}));
        let auth = json!({"OPENAI_API_KEY": null, "tokens": {"id_token": id, "access_token": access, "refresh_token": "r1"}, "last_refresh": "2026-01-01T00:00:00Z"});
        let t = Tokens::parse(&auth.to_string()).unwrap();
        assert_eq!(t.account_id.as_deref(), Some("acc-1"));
        assert_eq!(t.email().as_deref(), Some("a@b.c"));
        assert!(!t.needs_refresh());
        assert_eq!(Tokens::parse(&t.to_json()).unwrap(), t);
        let stale = Tokens { access_token: jwt(json!({"exp": now_secs() + 10})), ..t };
        assert!(stale.needs_refresh());
        assert!(Tokens::parse("sk-not-json").is_err());
    }
}
