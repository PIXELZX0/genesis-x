//! Files in chats, both ways. People attach files to messages: the panel uploads each
//! file to the session first (`POST /api/sessions/{id}/attachments`), then sends the
//! message with the attachment ids. Sending copies every file onto the agent's default
//! computer, under `~/uploads`, and the message's `file` block tells the model where it
//! is. Agents send files with the `send_file` tool: [`from_computer`] reads the file off
//! the computer into this table, and the tool result's `file` part offers it in the chat.
//!
//! The bytes are kept in `attachment_pieces`, [`PIECE`] at a time, and every path here
//! (upload, download, copying to and from computers) moves one piece at a time, so a
//! file of hundreds of MB never sits in memory whole. How large a file may be is a
//! system setting ([`max_size`], 500 MB unless changed).
use crate::{
    api::sessions,
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    state::AppState,
    vmops,
};
use axum::{
    body::{Body, Bytes},
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue},
    response::{IntoResponse, Response},
    Json,
};
use base64::Engine;
use futures::StreamExt;
use gx_llm::ContentBlock;
use gx_proto::vm::VmRequest;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

/// The largest file unless a system administrator set another limit.
pub const DEFAULT_MAX_MB: i32 = 500;
/// The most a system administrator may allow.
pub const LIMIT_MB: i32 = 10 * 1024;
/// Bytes per stored piece.
pub const PIECE: usize = 4 << 20;
/// Files one message carries at most.
pub const MAX_PER_MESSAGE: usize = 10;
/// Raw bytes per chunk written to the computer. Base64 makes each a third larger, and
/// the computer's daemon takes requests of at most 2 MiB.
const CHUNK: usize = 1 << 20;

/// The largest file a chat takes, in bytes (Admin › Settings › Files).
pub async fn max_size(st: &AppState) -> u64 {
    let mb: Option<i32> = sqlx::query_scalar("SELECT max_attachment_mb FROM system_settings WHERE id")
        .fetch_optional(&st.db)
        .await
        .ok()
        .flatten();
    (mb.unwrap_or(DEFAULT_MAX_MB).clamp(1, LIMIT_MB) as u64) << 20
}

/// "500 MB", for messages.
fn mb(bytes: u64) -> String {
    format!("{} MB", bytes >> 20)
}

/// `GET /api/system/files`: the limits uploads must keep to (anyone signed in).
pub async fn get_limits(State(st): State<AppState>, _actor: Actor) -> ApiResult<Json<Value>> {
    let max = max_size(&st).await;
    Ok(Json(json!({
        "max_attachment_mb": max >> 20, "max_attachment_bytes": max,
        "default_mb": DEFAULT_MAX_MB, "limit_mb": LIMIT_MB, "max_per_message": MAX_PER_MESSAGE,
    })))
}

#[derive(Deserialize)]
pub struct LimitsInput {
    max_attachment_mb: i32,
}

/// `PUT /api/system/files` (system administrators): `{ max_attachment_mb }`.
pub async fn put_limits(
    State(st): State<AppState>,
    actor: Actor,
    Json(b): Json<LimitsInput>,
) -> ApiResult<Json<Value>> {
    if !actor.is_superadmin || actor.key.is_some() {
        return Err(AppError::Forbidden("only system administrators change the file size limit".into()));
    }
    if !(1..=LIMIT_MB).contains(&b.max_attachment_mb) {
        return Err(bad(format!("the limit is between 1 and {LIMIT_MB} MB")));
    }
    sqlx::query(
        "INSERT INTO system_settings (id, max_attachment_mb, updated_by) VALUES (true, $1, $2)
         ON CONFLICT (id) DO UPDATE SET max_attachment_mb = $1, updated_by = $2, updated_at = now()",
    )
    .bind(b.max_attachment_mb)
    .bind(actor.user_id)
    .execute(&st.db)
    .await?;
    audit::record(&st.db, None, By::User(&actor), "system.files", &format!("{} MB", b.max_attachment_mb)).await;
    get_limits(State(st), actor).await
}

/// Stores the next piece of an attachment.
async fn put_piece(st: &AppState, id: Uuid, n: i32, data: &[u8]) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO attachment_pieces (attachment_id, n, data) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(n)
        .bind(data)
        .execute(&st.db)
        .await
        .map(|_| ())
}

/// The piece numbers of an attachment, in order.
async fn piece_numbers(st: &AppState, id: Uuid) -> Result<Vec<i32>, sqlx::Error> {
    sqlx::query_scalar("SELECT n FROM attachment_pieces WHERE attachment_id = $1 ORDER BY n")
        .bind(id)
        .fetch_all(&st.db)
        .await
}

async fn piece(st: &AppState, id: Uuid, n: i32) -> Result<Vec<u8>, sqlx::Error> {
    sqlx::query_scalar("SELECT data FROM attachment_pieces WHERE attachment_id = $1 AND n = $2")
        .bind(id)
        .bind(n)
        .fetch_one(&st.db)
        .await
}

/// Removes an attachment that was not finished (its pieces go with it).
async fn discard(st: &AppState, id: Uuid) {
    let _ = sqlx::query("DELETE FROM attachments WHERE id = $1").bind(id).execute(&st.db).await;
}

#[derive(Deserialize)]
pub struct UploadQuery {
    name: String,
}

/// A file name that is safe as one path component: no slashes, control characters or
/// leading dots, at most 120 characters.
pub fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let s: String = base.chars().map(|c| if c.is_control() { '_' } else { c }).collect();
    let s = s.trim().trim_start_matches('.').trim();
    let s: String = s.chars().take(120).collect();
    if s.is_empty() {
        "file".into()
    } else {
        s
    }
}

/// The upload's type from its Content-Type, or `application/octet-stream`.
fn media_type(headers: &HeaderMap) -> String {
    let t = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|v| v.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let ok = t.len() <= 100
        && t.split_once('/').is_some_and(|(a, b)| {
            !a.is_empty() && !b.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || "/.+-_".contains(c))
        });
    if ok {
        t
    } else {
        "application/octet-stream".into()
    }
}

/// `POST /api/sessions/{id}/attachments?name=report.pdf`: the file's bytes as the
/// body, its type as Content-Type. Returns `{ id, name, media_type, size }`. The body
/// is stored as it arrives, a piece at a time.
pub async fn upload(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Query(q): Query<UploadQuery>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<Json<Value>> {
    let (s, _, _) = sessions::load(&st, &actor, id).await?;
    if s.kind == "delegate" {
        return Err(bad("this is a subagent's session; reply in the session that started it"));
    }
    let max = max_size(&st).await;
    let too_large = || bad(format!("files are at most {}", mb(max)));
    let announced =
        headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
    if announced.is_some_and(|n| n > max) {
        return Err(too_large());
    }
    let name = clean_name(&q.name);
    let media_type = media_type(&headers);
    let aid = Uuid::new_v4();
    // The row comes first, unsent, so an upload cut off half way is swept with the rest.
    sqlx::query(
        "INSERT INTO attachments (id, org_id, session_id, user_id, name, media_type, size)
         VALUES ($1, $2, $3, $4, $5, $6, 0)",
    )
    .bind(aid)
    .bind(s.org_id)
    .bind(id)
    .bind(actor.user_id)
    .bind(&name)
    .bind(&media_type)
    .execute(&st.db)
    .await?;
    let stored = async {
        let mut stream = body.into_data_stream();
        let mut buf: Vec<u8> = Vec::with_capacity(PIECE);
        let (mut size, mut n) = (0u64, 0i32);
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| bad(format!("the upload broke off: {e}")))?;
            size += chunk.len() as u64;
            if size > max {
                return Err(too_large());
            }
            let mut rest: &[u8] = &chunk;
            while !rest.is_empty() {
                let take = (PIECE - buf.len()).min(rest.len());
                buf.extend_from_slice(&rest[..take]);
                rest = &rest[take..];
                if buf.len() == PIECE {
                    put_piece(&st, aid, n, &buf).await?;
                    buf.clear();
                    n += 1;
                }
            }
        }
        if !buf.is_empty() {
            put_piece(&st, aid, n, &buf).await?;
        }
        if size == 0 {
            return Err(bad("the file is empty"));
        }
        Ok(size)
    }
    .await;
    let size = match stored {
        Ok(size) => size,
        Err(e) => {
            discard(&st, aid).await;
            return Err(e);
        }
    };
    sqlx::query("UPDATE attachments SET size = $2 WHERE id = $1").bind(aid).bind(size as i64).execute(&st.db).await?;
    Ok(Json(json!({ "id": aid, "name": name, "media_type": media_type, "size": size })))
}

/// `GET /api/attachments/{id}`: downloads a file, for anyone who can open its chat.
/// The file streams out a piece at a time.
pub async fn download(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Response> {
    let row: Option<(Uuid, String, String, i64)> =
        sqlx::query_as("SELECT session_id, name, media_type, size FROM attachments WHERE id = $1")
            .bind(id)
            .fetch_optional(&st.db)
            .await?;
    let (session, name, media_type, size) = row.ok_or_else(|| AppError::NotFound("attachment".into()))?;
    sessions::load(&st, &actor, session).await?;
    let numbers = piece_numbers(&st, id).await?;
    let stream = futures::stream::iter(numbers).then(move |n| {
        let st = st.clone();
        async move { piece(&st, id, n).await.map(Bytes::from) }
    });
    let mut res = Body::from_stream(stream).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(size.max(0) as u64));
    // Always a download, never rendered by the panel's origin.
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&media_type).unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    h.insert(header::CONTENT_DISPOSITION, disposition(&name));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
    Ok(res)
}

/// `attachment; filename="…"; filename*=UTF-8''…`, with an ASCII fallback.
fn disposition(name: &str) -> HeaderValue {
    let ascii: String =
        name.chars().map(|c| if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' { c } else { '_' }).collect();
    let mut enc = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            enc.push(b as char);
        } else {
            enc.push_str(&format!("%{b:02X}"));
        }
    }
    HeaderValue::from_str(&format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{enc}"))
        .unwrap_or(HeaderValue::from_static("attachment"))
}

/// The `file` blocks for a message's attachments, in the order given. Each file is
/// copied onto the agent's default computer; when that fails the block says why, and
/// the message still goes.
pub async fn blocks(st: &AppState, session: Uuid, agent: Uuid, ids: &[Uuid]) -> ApiResult<Vec<ContentBlock>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    if ids.len() > MAX_PER_MESSAGE {
        return Err(bad(format!("a message carries at most {MAX_PER_MESSAGE} files")));
    }
    let rows: Vec<(Uuid, String, String, i64)> =
        sqlx::query_as("SELECT id, name, media_type, size FROM attachments WHERE session_id = $1 AND id = ANY($2)")
            .bind(session)
            .bind(ids)
            .fetch_all(&st.db)
            .await?;
    if rows.len() != ids.iter().collect::<std::collections::HashSet<_>>().len() {
        return Err(bad("an attachment was not found; upload it to this chat again"));
    }
    let vm: Option<Uuid> = sqlx::query_scalar(
        "SELECT av.vm_id FROM agent_vms av JOIN vms v ON v.id = av.vm_id
          WHERE av.agent_id = $1 ORDER BY av.is_default DESC, v.name LIMIT 1",
    )
    .bind(agent)
    .fetch_optional(&st.db)
    .await?;
    let vm = match vm {
        Some(v) => vmops::get(st, v).await.ok(),
        None => None,
    };
    let mut out = Vec::new();
    for id in ids {
        let Some((aid, name, media_type, size)) = rows.iter().find(|r| r.0 == *id).cloned() else { continue };
        let placed = match &vm {
            Some(vm) => place(st, vm, aid, &name).await.map(|p| (p, vm.name.clone())),
            None => Err("the agent has no computer".to_string()),
        };
        let (path, computer, error) = match placed {
            Ok((p, c)) => (Some(p), Some(c), None),
            Err(e) => {
                tracing::warn!(%session, attachment = %aid, "placing an attachment: {e}");
                (None, None, Some(e))
            }
        };
        out.push(ContentBlock::File {
            id: aid.to_string(),
            name,
            media_type,
            size: size as u64,
            path,
            computer,
            error,
        });
    }
    sqlx::query("UPDATE attachments SET sent = true WHERE id = ANY($1)").bind(ids).execute(&st.db).await?;
    Ok(out)
}

/// Single-quotes a string for bash.
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Copies an attachment to `~/uploads/<name>` on a computer (`<id8>-<name>` when that
/// name is taken) and returns the absolute path.
async fn place(st: &AppState, vm: &vmops::Vm, id: Uuid, name: &str) -> Result<String, String> {
    let numbers = piece_numbers(st, id).await.map_err(|e| e.to_string())?;
    let tmp = upload_dir();
    let mut i = 0;
    let written = async {
        for n in numbers {
            let data = piece(st, id, n).await.map_err(|e| e.to_string())?;
            i = write_chunks(st, vm, &tmp, i, &data).await?;
        }
        Ok(())
    }
    .await;
    match written {
        Ok(()) => assemble(st, vm, &tmp, "uploads", name).await,
        Err(e) => {
            let _ = remove(st, vm, &tmp).await;
            Err(e)
        }
    }
}

fn upload_dir() -> String {
    format!("/tmp/.gx-upload-{}", Uuid::new_v4().simple())
}

/// Writes `data` under `tmp` on a computer as numbered base64 files, starting at `first`;
/// returns the next number.
async fn write_chunks(st: &AppState, vm: &vmops::Vm, tmp: &str, first: usize, data: &[u8]) -> Result<usize, String> {
    let timeout = Duration::from_secs(120);
    let mut i = first;
    for chunk in data.chunks(CHUNK) {
        let content = base64::engine::general_purpose::STANDARD.encode(chunk);
        let o = vmops::call(st, vm, VmRequest::WriteFile { path: format!("{tmp}/{i:06}"), content }, timeout).await?;
        if o.is_error {
            return Err(o.text);
        }
        i += 1;
    }
    Ok(i)
}

async fn remove(st: &AppState, vm: &vmops::Vm, tmp: &str) -> Result<(), String> {
    let command = format!("rm -rf {}", sh_quote(tmp));
    let req = VmRequest::Exec { command, cwd: None, timeout_ms: Some(60_000), env: Default::default() };
    vmops::call(st, vm, req, Duration::from_secs(90)).await.map(|_| ())
}

/// Writes `data` to `~/<dir>/<name>` on a computer (`<random8>-<name>` when that name is
/// taken) and returns the absolute path. The bytes go over in base64 chunks, which every
/// computer's daemon can write, and are decoded there.
pub async fn place_bytes(st: &AppState, vm: &vmops::Vm, data: &[u8], dir: &str, name: &str) -> Result<String, String> {
    let tmp = upload_dir();
    if let Err(e) = write_chunks(st, vm, &tmp, 0, data).await {
        let _ = remove(st, vm, &tmp).await;
        return Err(e);
    }
    assemble(st, vm, &tmp, dir, name).await
}

/// Decodes the chunks under `tmp` into `~/<dir>/<name>` and returns the absolute path.
async fn assemble(st: &AppState, vm: &vmops::Vm, tmp: &str, dir: &str, name: &str) -> Result<String, String> {
    let short = &Uuid::new_v4().simple().to_string()[..8];
    let script = format!(
        "set -e\nd=\"$HOME\"/{dir}; mkdir -p \"$d\"\nt=\"$d\"/{name}\n[ -e \"$t\" ] && t=\"$d\"/{alt}\n\
         cat {tmp}/* | base64 -d > \"$t\"\nrm -rf {tmp}\nprintf 'GXPATH:%s\\n' \"$t\"",
        dir = sh_quote(dir),
        name = sh_quote(name),
        alt = sh_quote(&format!("{short}-{name}")),
        tmp = sh_quote(tmp),
    );
    // Decoding hundreds of MB takes a while on a small computer.
    let o = vmops::call(
        st,
        vm,
        VmRequest::Exec { command: script, cwd: None, timeout_ms: Some(900_000), env: Default::default() },
        Duration::from_secs(960),
    )
    .await?;
    match o.text.lines().find_map(|l| l.strip_prefix("GXPATH:")) {
        Some(p) if !o.is_error => Ok(p.to_string()),
        _ => Err(o.text.trim().chars().take(300).collect()),
    }
}

/// Raw bytes per piece read back from a computer: the daemon's responses have no size
/// limit, so this only bounds what one call holds in memory.
const READ_CHUNK: u64 = 4 << 20;

/// A file an agent sent, as its tool result's `file` part describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    pub id: Uuid,
    pub name: String,
    pub media_type: String,
    pub size: u64,
}

/// The script that checks the file at `path` (relative to the home directory unless
/// absolute) and splits it into pieces under `tmp`. It prints `GXSEND:<size>:<real
/// path>` or `GXERR:<why>`.
fn split_script(path: &str, tmp: &str, max: u64) -> String {
    format!(
        "p={path}\ncase \"$p\" in /*) ;; \"~\"/*) p=\"$HOME/${{p#\"~\"/}}\" ;; *) p=\"$HOME/$p\" ;; esac\n\
         if [ -d \"$p\" ]; then echo \"GXERR:$p is a directory; pack it into one file first (for example tar czf or zip)\"; exit 0; fi\n\
         if [ ! -f \"$p\" ]; then echo \"GXERR:$p does not exist\"; exit 0; fi\n\
         if [ ! -r \"$p\" ]; then echo \"GXERR:$p is not readable\"; exit 0; fi\n\
         s=$(stat -c %s \"$p\")\n\
         if [ \"$s\" -eq 0 ]; then echo \"GXERR:$p is empty\"; exit 0; fi\n\
         if [ \"$s\" -gt {max} ]; then echo \"GXERR:$p is $s bytes; files sent in a chat are at most {mb} MB\"; exit 0; fi\n\
         rm -rf {tmp} && mkdir -p {tmp} && split -b {chunk} -d -a 5 --additional-suffix=.png \"$p\" {tmp}/ \
         || {{ echo \"GXERR:could not copy $p for sending\"; exit 0; }}\n\
         printf 'GXSEND:%s:%s\\n' \"$s\" \"$(readlink -f \"$p\")\"",
        path = sh_quote(path),
        tmp = sh_quote(tmp),
        mb = max >> 20,
        chunk = READ_CHUNK,
    )
}

/// Reads the file at `path` off a computer and keeps it with the session, as a file the
/// agent sent. `name` overrides the file's own name.
///
/// The bytes come back through the daemon's `read_file`, which returns a file whose name
/// ends in `.png` whole, as base64, on every version of the daemon. So the file is split
/// into pieces with that suffix in a temporary folder and each piece is read.
pub async fn from_computer(
    st: &AppState,
    vm: &vmops::Vm,
    org: Uuid,
    session: Uuid,
    path: &str,
    name: Option<&str>,
) -> Result<Sent, String> {
    let id = Uuid::new_v4();
    let tmp = format!("/tmp/.gx-send-{}", id.simple());
    let exec =
        |command: String| VmRequest::Exec { command, cwd: None, timeout_ms: Some(120_000), env: Default::default() };
    let timeout = Duration::from_secs(150);
    let max = max_size(st).await;
    // Splitting a file of hundreds of MB takes a while on a small computer.
    let split = VmRequest::Exec {
        command: split_script(path, &tmp, max),
        cwd: None,
        timeout_ms: Some(900_000),
        env: Default::default(),
    };
    let o = vmops::call(st, vm, split, Duration::from_secs(960)).await?;
    let line = o.text.lines().find(|l| l.starts_with("GXSEND:") || l.starts_with("GXERR:"));
    let (size, real) = match line.and_then(|l| l.strip_prefix("GXSEND:")).and_then(|r| r.split_once(':')) {
        Some((s, p)) => (s.trim().parse::<u64>().map_err(|_| format!("unexpected size {s:?}"))?, p.to_string()),
        None => {
            return Err(match line.and_then(|l| l.strip_prefix("GXERR:")) {
                Some(e) => e.to_string(),
                None => o.text.trim().chars().take(300).collect(),
            })
        }
    };
    let name = clean_name(name.filter(|n| !n.trim().is_empty()).unwrap_or(&real));
    let media_type = mime_guess::from_path(&name).first_or_octet_stream().essence_str().to_string();
    // Unsent until every piece is in, so a copy cut off half way is swept.
    if let Err(e) = sqlx::query(
        "INSERT INTO attachments (id, org_id, session_id, user_id, name, media_type, size)
         VALUES ($1, $2, $3, NULL, $4, $5, $6)",
    )
    .bind(id)
    .bind(org)
    .bind(session)
    .bind(&name)
    .bind(&media_type)
    .bind(size as i64)
    .execute(&st.db)
    .await
    {
        let _ = vmops::call(st, vm, exec(format!("rm -rf {}", sh_quote(&tmp))), timeout).await;
        return Err(e.to_string());
    }
    let pieces = size.div_ceil(READ_CHUNK);
    let read = async {
        let mut got = 0u64;
        for i in 0..pieces {
            let o = vmops::call(
                st,
                vm,
                VmRequest::ReadFile { path: format!("{tmp}/{i:05}.png"), offset: None, limit: None },
                timeout,
            )
            .await?;
            let piece = match o.images.first() {
                Some(img) if !o.is_error => img.data.as_str(),
                _ => return Err(o.text),
            };
            let bytes = base64::engine::general_purpose::STANDARD.decode(piece).map_err(|e| e.to_string())?;
            got += bytes.len() as u64;
            put_piece(st, id, i as i32, &bytes).await.map_err(|e| e.to_string())?;
        }
        if got != size {
            return Err(format!("read {got} of {size} bytes; the file may have changed while it was sent"));
        }
        Ok(())
    };
    let res = read.await;
    let _ = vmops::call(st, vm, exec(format!("rm -rf {}", sh_quote(&tmp))), timeout).await;
    if let Err(e) = res {
        discard(st, id).await;
        return Err(e);
    }
    sqlx::query("UPDATE attachments SET sent = true WHERE id = $1")
        .bind(id)
        .execute(&st.db)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Sent { id, name, media_type, size })
}

/// The bytes of a file in a session, for delivering it to a channel, when it is at most
/// `max` bytes (channels take smaller files than chats).
pub async fn bytes(st: &AppState, id: Uuid, max: u64) -> anyhow::Result<Vec<u8>> {
    let size: i64 = sqlx::query_scalar("SELECT size FROM attachments WHERE id = $1").bind(id).fetch_one(&st.db).await?;
    if size as u64 > max {
        anyhow::bail!("it is {}, and this channel takes files of at most {}", mb(size as u64), mb(max));
    }
    let mut data = Vec::with_capacity(size as usize);
    for n in piece_numbers(st, id).await? {
        data.extend_from_slice(&piece(st, id, n).await?);
    }
    Ok(data)
}

/// Drops uploads that no message carried within a day.
pub async fn sweep(st: &AppState) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM attachments WHERE NOT sent AND created_at < now() - interval '1 day'")
        .execute(&st.db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_one_safe_component() {
        assert_eq!(clean_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_name("C:\\Users\\me\\보고서.pdf"), "보고서.pdf");
        assert_eq!(clean_name(".bashrc"), "bashrc");
        assert_eq!(clean_name("a\nb.txt"), "a_b.txt");
        assert_eq!(clean_name("  "), "file");
        assert_eq!(clean_name(&"x".repeat(300)).len(), 120);
    }

    #[test]
    fn media_types_are_checked() {
        let h = |v: &str| {
            let mut m = HeaderMap::new();
            m.insert(header::CONTENT_TYPE, HeaderValue::from_str(v).unwrap());
            media_type(&m)
        };
        assert_eq!(h("application/pdf"), "application/pdf");
        assert_eq!(h("Text/Plain; charset=utf-8"), "text/plain");
        assert_eq!(h("text/html\"><script>"), "application/octet-stream");
        assert_eq!(media_type(&HeaderMap::new()), "application/octet-stream");
    }

    #[test]
    fn the_split_script_runs_in_bash() {
        let dir = std::env::temp_dir().join(format!("gx-split-{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("it's a file.bin");
        let data: Vec<u8> = (0..(READ_CHUNK + 10)).map(|i| (i % 251) as u8).collect();
        std::fs::write(&file, &data).unwrap();
        let tmp = dir.join("pieces");
        let run = |path: &str| {
            let o = std::process::Command::new("bash")
                .arg("-c")
                .arg(split_script(path, tmp.to_str().unwrap(), 25 << 20))
                .env("HOME", &dir)
                .output()
                .unwrap();
            String::from_utf8_lossy(&o.stdout).to_string()
        };
        // Relative to the home directory, and a name that needs quoting.
        let out = run("it's a file.bin");
        assert_eq!(out.trim(), format!("GXSEND:{}:{}", data.len(), file.display()));
        let a = std::fs::read(tmp.join("00000.png")).unwrap();
        let b = std::fs::read(tmp.join("00001.png")).unwrap();
        assert_eq!((a.len() as u64, b.len()), (READ_CHUNK, 10));
        assert_eq!([a, b].concat(), data);
        assert!(run(dir.to_str().unwrap()).starts_with("GXERR:") && run("nope").contains("does not exist"));
        std::fs::write(dir.join("empty"), b"").unwrap();
        assert!(run("~/empty").contains("is empty"), "{}", run("~/empty"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn quoting_and_disposition() {
        assert_eq!(sh_quote("it's"), r"'it'\''s'");
        let d = disposition("보고서 \"v2\".pdf");
        let d = d.to_str().unwrap();
        assert!(d.starts_with("attachment; filename=\"___ _v2_.pdf\""), "{d}");
        assert!(d.contains("filename*=UTF-8''%EB%B3%B4"), "{d}");
    }
}
