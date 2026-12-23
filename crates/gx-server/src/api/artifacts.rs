//! Artifacts people see and share (see `runtime::artifacts` for the tool that makes
//! them).
//!
//! Who sees one: its owner (the person the session worked for), the organization's
//! admins, whoever may open its session, and, once it is shared, every member of the
//! organization. A public link (`/s/<token>`) opens it for anyone, without signing in.
//! Its owner and the admins change the sharing and delete it; with no owner, whoever
//! manages its agent does.
use crate::{
    api::sessions,
    audit,
    auth::Actor,
    error::{bad, forbidden, ApiResult, AppError},
    rbac::{org_access, Res},
    runtime::artifacts::{self as art, escape},
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Debug, Clone, sqlx::FromRow)]
struct Row {
    id: Uuid,
    org_id: Uuid,
    agent_id: Option<Uuid>,
    agent_name: String,
    session_id: Option<Uuid>,
    owner_id: Option<Uuid>,
    slug: String,
    title: String,
    kind: String,
    language: Option<String>,
    version: i32,
    share: String,
    share_token: Option<String>,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

const COLS: &str = "a.id, a.org_id, a.agent_id, a.agent_name, a.session_id, a.owner_id, a.slug, a.title, a.kind, a.language, a.version, a.share, a.share_token, a.created_at, a.updated_at";

fn share_url(st: &AppState, token: Option<&str>) -> Option<String> {
    token.map(|t| format!("{}/s/{t}", st.cfg.public_url.trim_end_matches('/')))
}

fn card(st: &AppState, r: &Row, owner: Option<&str>) -> Value {
    json!({
        "id": r.id, "slug": r.slug, "title": r.title, "kind": r.kind, "language": r.language, "version": r.version,
        "agent": { "id": r.agent_id, "name": r.agent_name }, "session_id": r.session_id,
        "owner": r.owner_id.map(|id| json!({ "id": id, "name": owner })),
        "share": r.share, "share_url": if r.share == "public" { share_url(st, r.share_token.as_deref()) } else { None },
        "created_at": r.created_at, "updated_at": r.updated_at,
    })
}

/// What the person may do with it: (see, manage).
async fn access(st: &AppState, actor: &Actor, r: &Row) -> ApiResult<(bool, bool)> {
    let acc = org_access(&st.db, actor, r.org_id).await?;
    let mine = r.owner_id == Some(actor.user_id);
    let manage = mine
        || acc.is_admin()
        || (r.owner_id.is_none() && {
            let agent: Option<(Option<Uuid>, Option<Uuid>)> = match r.agent_id {
                Some(a) => {
                    sqlx::query_as("SELECT team_id, created_by FROM agents WHERE id = $1")
                        .bind(a)
                        .fetch_optional(&st.db)
                        .await?
                }
                None => None,
            };
            agent.is_some_and(|(team, by)| acc.can_manage(Res::Agents, team, by))
        });
    if manage || r.share != "private" {
        return Ok((true, manage));
    }
    let in_session = match r.session_id {
        Some(s) => sessions::load(st, actor, s).await.is_ok(),
        None => false,
    };
    Ok((in_session, false))
}

async fn load(st: &AppState, actor: &Actor, id: Uuid) -> ApiResult<(Row, bool)> {
    let r: Row = sqlx::query_as(&format!("SELECT {COLS} FROM artifacts a WHERE a.id = $1"))
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("artifact".into()))?;
    let (see, manage) = access(st, actor, &r).await?;
    if !see {
        // Not there, as far as they can tell.
        return Err(AppError::NotFound("artifact".into()));
    }
    Ok((r, manage))
}

async fn owner_name(st: &AppState, id: Option<Uuid>) -> ApiResult<Option<String>> {
    Ok(match id {
        Some(id) => sqlx::query_scalar("SELECT name FROM users WHERE id = $1").bind(id).fetch_optional(&st.db).await?,
        None => None,
    })
}

#[derive(Deserialize)]
pub struct ListQuery {
    /// mine (default): the person's own; shared: shared with the organization by others.
    scope: Option<String>,
    q: Option<String>,
    kind: Option<String>,
}

pub async fn list(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let shared = match q.scope.as_deref().unwrap_or("mine") {
        "mine" => false,
        "shared" => true,
        _ => return Err(bad("scope is mine or shared")),
    };
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT {COLS} FROM artifacts a
         WHERE a.org_id = $1
           AND (CASE WHEN $2 THEN a.share <> 'private' AND a.owner_id IS DISTINCT FROM $3 ELSE a.owner_id = $3 END)
           AND ($4::text IS NULL OR a.title ILIKE '%' || $4 || '%' OR a.agent_name ILIKE '%' || $4 || '%')
           AND ($5::text IS NULL OR a.kind = $5)
         ORDER BY a.updated_at DESC LIMIT 300"
    ))
    .bind(org)
    .bind(shared)
    .bind(actor.user_id)
    .bind(q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(q.kind.as_deref().filter(|k| !k.is_empty()))
    .fetch_all(&st.db)
    .await?;
    let ids: Vec<Uuid> = rows.iter().filter_map(|r| r.owner_id).collect();
    let owners: std::collections::HashMap<Uuid, String> =
        sqlx::query_as("SELECT id, name FROM users WHERE id = ANY($1)")
            .bind(&ids)
            .fetch_all(&st.db)
            .await?
            .into_iter()
            .collect();
    Ok(Json(json!(rows
        .iter()
        .map(|r| card(&st, r, r.owner_id.and_then(|o| owners.get(&o)).map(String::as_str)))
        .collect::<Vec<_>>())))
}

/// The artifacts of one session, oldest first, for the chat.
pub async fn for_session(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    sessions::load(&st, &actor, id).await?;
    let rows: Vec<Row> =
        sqlx::query_as(&format!("SELECT {COLS} FROM artifacts a WHERE a.session_id = $1 ORDER BY a.created_at"))
            .bind(id)
            .fetch_all(&st.db)
            .await?;
    // Which call made which version, so the chat's cards open the version they made.
    let calls: Vec<(Uuid, String, i32)> = sqlx::query_as(
        "SELECT v.artifact_id, v.tool_call_id, v.version FROM artifact_versions v JOIN artifacts a ON a.id = v.artifact_id
         WHERE a.session_id = $1 AND v.tool_call_id IS NOT NULL",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .iter()
        .map(|r| {
            let mut v = card(&st, r, None);
            v["calls"] = json!(calls
                .iter()
                .filter(|c| c.0 == r.id)
                .map(|c| (c.1.clone(), c.2))
                .collect::<std::collections::HashMap<_, _>>());
            v
        })
        .collect::<Vec<_>>())))
}

pub async fn get(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (r, manage) = load(&st, &actor, id).await?;
    let owner = owner_name(&st, r.owner_id).await?;
    let versions: Vec<(i32, String, String, Option<String>, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT version, action, title, tool_call_id, created_at FROM artifact_versions WHERE artifact_id = $1 ORDER BY version",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let session_title: Option<String> = match r.session_id {
        Some(s) => {
            sqlx::query_scalar("SELECT title FROM sessions WHERE id = $1").bind(s).fetch_optional(&st.db).await?
        }
        None => None,
    };
    let mut v = card(&st, &r, owner.as_deref());
    v["can_manage"] = json!(manage);
    v["session_title"] = json!(session_title);
    // Members open the chat only when it is theirs to open.
    v["can_open_session"] = json!(match r.session_id {
        Some(s) => sessions::load(&st, &actor, s).await.is_ok(),
        None => false,
    });
    v["versions"] = json!(versions
        .into_iter()
        .map(|(n, action, title, call, at)| json!({ "version": n, "action": action, "title": title, "tool_call_id": call, "created_at": at }))
        .collect::<Vec<_>>());
    Ok(Json(v))
}

struct Version {
    version: i32,
    title: String,
    kind: String,
    language: Option<String>,
    content: String,
    action: String,
    created_at: chrono::DateTime<chrono::Utc>,
}

async fn version(st: &AppState, id: Uuid, v: Option<i32>) -> ApiResult<Version> {
    let row: Option<(i32, String, String, Option<String>, String, String, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as(
            "SELECT v.version, v.title, v.kind, v.language, v.content, v.action, v.created_at FROM artifact_versions v
         JOIN artifacts a ON a.id = v.artifact_id WHERE v.artifact_id = $1 AND v.version = COALESCE($2, a.version)",
        )
        .bind(id)
        .bind(v)
        .fetch_optional(&st.db)
        .await?;
    let (version, title, kind, language, content, action, created_at) =
        row.ok_or_else(|| AppError::NotFound("version".into()))?;
    Ok(Version { version, title, kind, language, content, action, created_at })
}

pub async fn get_version(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, v)): Path<(Uuid, i32)>,
) -> ApiResult<Json<Value>> {
    load(&st, &actor, id).await?;
    let x = version(&st, id, Some(v)).await?;
    Ok(Json(json!({
        "version": x.version, "title": x.title, "kind": x.kind, "language": x.language,
        "content": x.content, "action": x.action, "created_at": x.created_at,
    })))
}

#[derive(Deserialize)]
pub struct VersionQuery {
    v: Option<i32>,
}

/// The rendered document, in a sandbox: its scripts run in an opaque origin, with no
/// way to this server as the person, and no requests but to a few public CDNs.
fn document_response(x: &Version) -> Response {
    let mut res = Html(art::render(&x.kind, x.language.as_deref(), &x.title, &x.content)).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(art::DOCUMENT_CSP));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    res
}

fn download_response(x: &Version) -> Response {
    let (name, media) = art::file_name(&x.title, &x.kind, x.language.as_deref());
    let mut res = x.content.clone().into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(media));
    h.insert(header::CONTENT_DISPOSITION, crate::api::attachments::disposition(&name));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    res
}

pub async fn document(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Query(q): Query<VersionQuery>,
) -> ApiResult<Response> {
    load(&st, &actor, id).await?;
    Ok(document_response(&version(&st, id, q.v).await?))
}

pub async fn download(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Query(q): Query<VersionQuery>,
) -> ApiResult<Response> {
    load(&st, &actor, id).await?;
    Ok(download_response(&version(&st, id, q.v).await?))
}

#[derive(Deserialize)]
pub struct ShareBody {
    share: String,
    /// A new public link; the old one stops working.
    #[serde(default)]
    reset_link: bool,
}

pub async fn set_share(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<ShareBody>,
) -> ApiResult<Json<Value>> {
    let (r, manage) = load(&st, &actor, id).await?;
    if !manage {
        return Err(forbidden());
    }
    if !["private", "org", "public"].contains(&b.share.as_str()) {
        return Err(bad("share is private, org or public"));
    }
    // A link lasts while the artifact stays public: made public again, it gets a new one.
    let token = match (b.share.as_str(), &r.share_token) {
        ("public", Some(t)) if !b.reset_link => Some(t.clone()),
        ("public", _) => Some(crate::crypto::token("")),
        _ => None,
    };
    sqlx::query(
        "UPDATE artifacts SET share = $2, share_token = $3,
           shared_at = CASE WHEN $2 = 'private' THEN NULL WHEN share = $2 AND share_token IS NOT DISTINCT FROM $3 THEN shared_at ELSE now() END
         WHERE id = $1",
    )
    .bind(id)
    .bind(&b.share)
    .bind(&token)
    .execute(&st.db)
    .await?;
    if r.share != b.share || r.share_token != token {
        let what = match (b.share.as_str(), b.reset_link && r.share == "public") {
            ("public", true) => "new public link",
            ("public", false) => "anyone with the link",
            ("org", _) => "organization",
            _ => "private",
        };
        audit::record(
            &st.db,
            Some(r.org_id),
            audit::By::User(&actor),
            "artifact.share",
            &format!("{} · {what}", r.title),
        )
        .await;
    }
    Ok(Json(json!({ "share": b.share, "share_url": share_url(&st, token.as_deref()) })))
}

pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    let (r, manage) = load(&st, &actor, id).await?;
    if !manage {
        return Err(forbidden());
    }
    sqlx::query("DELETE FROM artifacts WHERE id = $1").bind(id).execute(&st.db).await?;
    audit::record(&st.db, Some(r.org_id), audit::By::User(&actor), "artifact.delete", &r.title).await;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ public links

async fn by_token(st: &AppState, token: &str) -> ApiResult<Option<(Row, String)>> {
    // Tokens are 32 URL-safe characters; anything else is not one.
    if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Ok(None);
    }
    let r: Option<Row> =
        sqlx::query_as(&format!("SELECT {COLS} FROM artifacts a WHERE a.share = 'public' AND a.share_token = $1"))
            .bind(token)
            .fetch_optional(&st.db)
            .await?;
    Ok(match r {
        Some(r) => {
            let org: String = sqlx::query_scalar("SELECT name FROM organizations WHERE id = $1")
                .bind(r.org_id)
                .fetch_one(&st.db)
                .await?;
            Some((r, org))
        }
        None => None,
    })
}

const PUBLIC_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:; frame-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

fn public_headers(res: &mut Response) {
    let h = res.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(PUBLIC_CSP));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
}

const LOGO: &str = r##"<svg width="22" height="22" viewBox="0 0 32 32" aria-hidden="true"><path fill="#FAFAFA" d="M10.969 17.933L3 28L10 28L14.469 22.354ZM29 4L22 4L17.531 9.646L21.031 14.067Z"/><path fill="#F5402C" d="M3 4L10 4L29 28L22 28Z"/></svg>"##;

const PUBLIC_STYLE: &str = "*{box-sizing:border-box}html,body{margin:0;height:100%}body{display:flex;flex-direction:column;background:#0a0a0a;color:#fafafa;font:14px/1.4 Geist,ui-sans-serif,system-ui,-apple-system,'Segoe UI',sans-serif}\
header{display:flex;align-items:center;gap:12px;height:56px;padding:0 20px;border-bottom:1px solid #262626;flex-shrink:0}\
.t{min-width:0;flex:1}.t b{display:block;font-size:13.5px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}.t span{display:block;font:11px/1.4 'Geist Mono',ui-monospace,Menlo,monospace;color:#6b6b6b;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
.seg{display:flex;gap:2px;padding:2px;border:1px solid #262626;border-radius:6px}.seg a{padding:4px 12px;border-radius:4px;color:#a3a3a3;text-decoration:none;font-size:12px}.seg a.on{background:#161616;color:#fafafa}\
.btn{display:flex;align-items:center;gap:8px;padding:5px 12px;border:1px solid #404040;border-radius:6px;color:#fafafa;text-decoration:none;font-size:12px;font-weight:500;white-space:nowrap}\
iframe{flex:1;width:100%;border:0;background:#fff}pre{flex:1;margin:0;overflow:auto;padding:20px;background:#0e0e0e;color:#e5e5e5;font:12.5px/1.6 'Geist Mono',ui-monospace,Menlo,monospace;white-space:pre}\
footer{height:28px;display:flex;align-items:center;justify-content:center;border-top:1px solid #262626;color:#6b6b6b;font:10.5px 'Geist Mono',ui-monospace,monospace;flex-shrink:0}\
.gone{flex:1;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:12px;text-align:center;padding:24px}.gone h1{font-size:18px;margin:0}.gone p{color:#a3a3a3;max-width:360px;margin:0;line-height:1.45}\
@media (max-width:640px){.t span{display:none}.btn span{display:none}}";

const DOWNLOAD_ICON: &str = r#"<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 15V3"/><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><path d="m7 10 5 5 5-5"/></svg>"#;

fn gone() -> Response {
    let html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"robots\" content=\"noindex\"><title>Link not found</title><style>{PUBLIC_STYLE}</style></head><body><div class=\"gone\"><h1>This link no longer works</h1><p>Whoever shared it stopped sharing it or made a new link. Ask them for the new one.</p></div><footer>Genesis X</footer></body></html>"
    );
    let mut res = (StatusCode::NOT_FOUND, Html(html)).into_response();
    public_headers(&mut res);
    res
}

#[derive(Deserialize)]
pub struct PublicQuery {
    view: Option<String>,
    /// `?no_header` (or `=1`/`=true`): only the artifact, without the bar above it
    /// (title, Preview/Code, Download) and the "Made with Genesis X" line below.
    no_header: Option<String>,
}

/// Whether a flag given in a query string is on: present, and not `0`, `false`, `no` or `off`.
fn flag_on(v: Option<&str>) -> bool {
    v.is_some_and(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "no" | "off"))
}

/// The style of a page that shows only the artifact.
const BARE_STYLE: &str = "*{box-sizing:border-box}html,body{margin:0;height:100%}body{display:flex;flex-direction:column;background:#fff}\
iframe{flex:1;width:100%;border:0;background:#fff}pre{flex:1;margin:0;overflow:auto;padding:20px;background:#0e0e0e;color:#e5e5e5;font:12.5px/1.6 'Geist Mono',ui-monospace,Menlo,monospace;white-space:pre}";

/// `/s/<token>`: the shared artifact's latest version, for anyone with the link.
/// `?no_header` shows the artifact alone.
pub async fn public_page(
    State(st): State<AppState>,
    Path(token): Path<String>,
    Query(q): Query<PublicQuery>,
) -> ApiResult<Response> {
    let Some((r, org)) = by_token(&st, &token).await? else { return Ok(gone()) };
    let x = version(&st, r.id, None).await?;
    let code = q.view.as_deref() == Some("code");
    let body = if code {
        format!("<pre>{}</pre>", escape(&x.content))
    } else {
        format!("<iframe src=\"/s/{token}/document\" title=\"{}\" sandbox=\"allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-modals allow-downloads\"></iframe>", escape(&x.title))
    };
    if flag_on(q.no_header.as_deref()) {
        let html = format!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"robots\" content=\"noindex\"><title>{title}</title><link rel=\"icon\" href=\"/favicon.svg\"><style>{BARE_STYLE}</style></head><body>{body}</body></html>",
            title = escape(&x.title),
        );
        let mut res = Html(html).into_response();
        public_headers(&mut res);
        return Ok(res);
    }
    let when = x.created_at.format("%b %-d, %Y");
    let html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"robots\" content=\"noindex\"><title>{title}</title><link rel=\"icon\" href=\"/favicon.svg\"><style>{PUBLIC_STYLE}</style></head><body>\
<header>{LOGO}<div class=\"t\"><b>{title}</b><span>Shared by {org} · made by {agent} · updated {when}</span></div>\
<nav class=\"seg\"><a href=\"/s/{token}\"{p}>Preview</a><a href=\"/s/{token}?view=code\"{c}>Code</a></nav>\
<a class=\"btn\" href=\"/s/{token}/download\">{DOWNLOAD_ICON}<span>Download</span></a></header>{body}<footer>Made with Genesis X</footer></body></html>",
        title = escape(&x.title),
        org = escape(&org),
        agent = escape(&r.agent_name),
        p = if code { "" } else { " class=\"on\"" },
        c = if code { " class=\"on\"" } else { "" },
    );
    let mut res = Html(html).into_response();
    public_headers(&mut res);
    Ok(res)
}

pub async fn public_document(State(st): State<AppState>, Path(token): Path<String>) -> ApiResult<Response> {
    let Some((r, _)) = by_token(&st, &token).await? else { return Ok(gone()) };
    Ok(document_response(&version(&st, r.id, None).await?))
}

pub async fn public_download(State(st): State<AppState>, Path(token): Path<String>) -> ApiResult<Response> {
    let Some((r, _)) = by_token(&st, &token).await? else { return Ok(gone()) };
    Ok(download_response(&version(&st, r.id, None).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_header_is_on_when_given_and_not_turned_off() {
        assert!(!flag_on(None));
        for v in ["", "1", "true", "yes", "TRUE"] {
            assert!(flag_on(Some(v)), "{v:?}");
        }
        for v in ["0", "false", "no", "off", " False "] {
            assert!(!flag_on(Some(v)), "{v:?}");
        }
    }
}
