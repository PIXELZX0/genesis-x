//! Who is calling: a signed-in user (session cookie) or an API key (Bearer token).
use crate::{crypto::sha256_hex, error::AppError, state::AppState};
use axum::{extract::FromRequestParts, http::request::Parts};
use uuid::Uuid;

pub const SESSION_COOKIE: &str = "gx_session";
pub const SESSION_DAYS: i64 = 14;
/// The WebSocket subprotocol the browser extension speaks. A browser cannot set headers on
/// a WebSocket, so the extension offers its token as another one, `gx-token.<token>`.
pub const WS_PROTOCOL: &str = "genesis-x";
const WS_TOKEN: &str = "gx-token.";

#[derive(Debug, Clone)]
pub struct ApiKeyCtx {
    /// API keys are bound to one organization.
    pub org_id: Uuid,
}

#[derive(Debug, Clone)]
pub struct Actor {
    pub user_id: Uuid,
    pub name: String,
    pub email: String,
    pub is_superadmin: bool,
    pub key: Option<ApiKeyCtx>,
    /// Which sign-in this is: `s:` and the session's token hash, or `k:` and the API
    /// key's id. The vault stays open per sign-in (see `vault::require_unlocked`).
    pub credential: String,
}

impl Actor {
    pub fn source(&self) -> &'static str {
        if self.key.is_some() {
            "api"
        } else {
            "panel"
        }
    }
}

/// A person's sign-in sent in the request itself, not as a cookie: the browser extension's.
/// Other sites cannot make a browser send one, so it needs no Origin check.
pub fn sent_session(headers: &axum::http::HeaderMap) -> Option<&str> {
    let bearer = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let socket = || {
        headers
            .get_all(axum::http::header::SEC_WEBSOCKET_PROTOCOL)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .find_map(|p| p.trim().strip_prefix(WS_TOKEN))
    };
    bearer.or_else(socket).map(str::trim).filter(|t| t.starts_with("gxs_"))
}

#[derive(sqlx::FromRow)]
struct UserRow {
    id: Uuid,
    name: String,
    email: String,
    is_superadmin: bool,
}

fn cookie_value<'a>(parts: &'a Parts, name: &str) -> Option<&'a str> {
    parts.headers.get_all(axum::http::header::COOKIE).iter().filter_map(|v| v.to_str().ok()).find_map(|v| {
        v.split(';').find_map(|kv| {
            let (k, val) = kv.trim().split_once('=')?;
            (k == name).then_some(val)
        })
    })
}

/// The Origin of a browser request, checked to be this panel: its host must be the Host
/// the request came to, or the host of the public URL. `None` when there is no Origin
/// header (not a browser, or a same-origin GET).
pub fn own_origin<'a>(st: &AppState, headers: &'a axum::http::HeaderMap) -> Result<Option<&'a str>, AppError> {
    let Some(origin) = headers.get(axum::http::header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return Ok(None);
    };
    let host = headers.get(axum::http::header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    let origin_host = origin.split_once("://").map_or(origin, |(_, h)| h);
    let public = st.cfg.public_url.split_once("://").map_or(st.cfg.public_url.as_str(), |(_, h)| h);
    let public_host = public.split('/').next().unwrap_or("");
    if origin_host.is_empty()
        || (!origin_host.eq_ignore_ascii_case(host) && !origin_host.eq_ignore_ascii_case(public_host))
    {
        return Err(AppError::Forbidden("cross-origin request rejected".into()));
    }
    Ok(Some(origin))
}

/// What an API key's scopes allow. `*` = everything the user can do, `read` = GET only,
/// `run` = read + start tasks / send messages (with attachments) / cancel, `apis` = call
/// the APIs plugins add, and nothing else.
fn scope_allows(scopes: &[String], method: &axum::http::Method, path: &str) -> bool {
    if scopes.iter().any(|s| s == "*") {
        return true;
    }
    let plugin_api = crate::plugin_api::is_path(path);
    if plugin_api && scopes.iter().any(|s| s == "apis") {
        return true;
    }
    let read = method == axum::http::Method::GET;
    if read && scopes.iter().any(|s| s == "read" || s == "run") {
        return true;
    }
    let run_path = path.ends_with("/tasks")
        || path.ends_with("/messages")
        || path.ends_with("/attachments")
        || path.ends_with("/cancel");
    method == axum::http::Method::POST && run_path && !plugin_api && scopes.iter().any(|s| s == "run")
}

impl FromRequestParts<AppState> for Actor {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, Self::Rejection> {
        if let Some(cached) = parts.extensions.get::<Actor>() {
            return Ok(cached.clone());
        }
        let bearer = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim);
        let sent = sent_session(&parts.headers).map(String::from);
        let actor = if let Some(tok) = bearer.filter(|_| sent.is_none()) {
            let row: Option<(Uuid, Uuid, Vec<String>, Uuid, String, String, bool)> = sqlx::query_as(
                "UPDATE api_keys k SET last_used_at = now() FROM users u
                 WHERE k.key_hash = $1 AND u.id = k.user_id AND (k.expires_at IS NULL OR k.expires_at > now())
                 RETURNING k.id, k.org_id, k.scopes, u.id, u.name, u.email, u.is_superadmin",
            )
            .bind(sha256_hex(tok))
            .fetch_optional(&st.db)
            .await?;
            let (kid, org_id, scopes, user_id, name, email, su) = row.ok_or(AppError::Unauthorized)?;
            if !scope_allows(&scopes, &parts.method, parts.uri.path()) {
                return Err(AppError::Forbidden("this API key's scopes do not allow this request".into()));
            }
            Actor {
                user_id,
                name,
                email,
                is_superadmin: su,
                key: Some(ApiKeyCtx { org_id }),
                credential: format!("k:{kid}"),
            }
        } else {
            let tok = match &sent {
                Some(t) => t,
                None => cookie_value(parts, SESSION_COOKIE).ok_or(AppError::Unauthorized)?,
            };
            let token_hash = sha256_hex(tok);
            let u: UserRow = sqlx::query_as(
                "SELECT u.id, u.name, u.email, u.is_superadmin FROM user_sessions s JOIN users u ON u.id = s.user_id
                 WHERE s.token_hash = $1 AND s.expires_at > now()",
            )
            .bind(&token_hash)
            .fetch_optional(&st.db)
            .await?
            .ok_or(AppError::Unauthorized)?;
            // Cross-site request protection for cookie auth: state-changing requests must
            // come from our own origin (browsers always send Origin on such requests).
            // WebSocket upgrades are GETs but act like writes, so check them too.
            let is_ws = parts
                .headers
                .get(axum::http::header::UPGRADE)
                .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"));
            if sent.is_none() && (parts.method != axum::http::Method::GET || is_ws) {
                own_origin(st, &parts.headers)?;
            }
            Actor {
                user_id: u.id,
                name: u.name,
                email: u.email,
                is_superadmin: u.is_superadmin,
                key: None,
                credential: format!("s:{token_hash}"),
            }
        };
        parts.extensions.insert(actor.clone());
        Ok(actor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Method;

    #[test]
    fn sessions_sent_by_the_extension() {
        let h = |k: axum::http::HeaderName, v: &str| axum::http::HeaderMap::from_iter([(k, v.parse().unwrap())]);
        use axum::http::header::{AUTHORIZATION, SEC_WEBSOCKET_PROTOCOL};
        assert_eq!(sent_session(&h(AUTHORIZATION, "Bearer gxs_a")), Some("gxs_a"));
        assert_eq!(sent_session(&h(AUTHORIZATION, "Bearer gx_live_a")), None);
        assert_eq!(sent_session(&h(SEC_WEBSOCKET_PROTOCOL, "genesis-x, gx-token.gxs_b")), Some("gxs_b"));
        assert_eq!(sent_session(&h(SEC_WEBSOCKET_PROTOCOL, "binary")), None);
    }

    #[test]
    fn api_key_scopes() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(scope_allows(&s(&["*"]), &Method::DELETE, "/api/vms/x"));
        assert!(scope_allows(&s(&["read"]), &Method::GET, "/api/vms"));
        assert!(!scope_allows(&s(&["read"]), &Method::POST, "/api/agents/x/tasks"));
        assert!(scope_allows(&s(&["run"]), &Method::POST, "/api/agents/x/tasks"));
        assert!(scope_allows(&s(&["run"]), &Method::POST, "/api/sessions/x/attachments"));
        assert!(!scope_allows(&s(&["run"]), &Method::POST, "/api/orgs/x/vms"));
        assert!(scope_allows(&s(&["apis"]), &Method::POST, "/api/orgs/x/plugin-api/crm/contacts"));
        assert!(!scope_allows(&s(&["apis"]), &Method::GET, "/api/orgs/x/agents"));
        assert!(!scope_allows(&s(&["run"]), &Method::POST, "/api/orgs/x/plugin-api/crm/tasks"));
    }
}
