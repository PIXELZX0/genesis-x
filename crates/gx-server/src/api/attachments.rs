//! Files in chats, both ways. People attach files to messages: the panel uploads each
//! file to the session first (`POST /api/sessions/{id}/attachments`), then sends the
//! message with the attachment ids. Sending copies every file onto the agent's default
//! computer, under `~/Downloads` ([`DOWNLOADS`]), and the message's `file` block tells
//! the model where it is, to open with its tools. Pictures sent in the message itself
//! ([`save_images`]) are kept the same way: the chat shows them as sent, and the model
//! reads where they are instead of the picture. Agents send files with the `send_file` tool: [`from_computer`] reads the file off
//! the computer into this table, and the tool result's `file` part offers it in the chat.
//!
//! The bytes are kept in `attachment_pieces`, [`PIECE`] at a time. Earlier releases
//! let an organization keep its chat files in an S3 bucket instead; [`return_from_buckets`]
//! moves those back, and until it has, they are read from the bucket. Every path here
//! (upload, download, copying to and from computers) moves one piece at a time, so a
//! file of hundreds of MB never sits in memory whole. How large a file may be is a system setting ([`max_size`], 500 MB
//! unless changed).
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
/// Where files people send land on the agent's computer, under its home directory.
pub const DOWNLOADS: &str = "Downloads";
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

/// Removes an attachment that was not finished (its pieces go with it, and its object,
/// if any, to the bucket's trash).
async fn discard(st: &AppState, id: Uuid) {
    let _ = sqlx::query("DELETE FROM attachments WHERE id = $1").bind(id).execute(&st.db).await;
}

/// Where a new attachment's bytes go: pieces in the database.
struct Sink {
    id: Uuid,
    n: i32,
    buf: Vec<u8>,
}

impl Sink {
    /// Inserts the attachment's row (unsent, size 0) and opens where its bytes go.
    async fn create(st: &AppState, row: NewRow<'_>) -> ApiResult<Sink> {
        sqlx::query(
            "INSERT INTO attachments (id, org_id, session_id, user_id, name, media_type, size)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(row.id)
        .bind(row.org)
        .bind(row.session)
        .bind(row.user)
        .bind(row.name)
        .bind(row.media_type)
        .bind(row.size as i64)
        .execute(&st.db)
        .await?;
        Ok(Sink { id: row.id, n: 0, buf: Vec::with_capacity(PIECE) })
    }

    async fn write(&mut self, st: &AppState, mut data: &[u8]) -> anyhow::Result<()> {
        while !data.is_empty() {
            let take = (PIECE - self.buf.len()).min(data.len());
            self.buf.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.buf.len() == PIECE {
                put_piece(st, self.id, self.n, &self.buf).await?;
                self.buf.clear();
                self.n += 1;
            }
        }
        Ok(())
    }

    async fn finish(self, st: &AppState) -> anyhow::Result<()> {
        if !self.buf.is_empty() {
            put_piece(st, self.id, self.n, &self.buf).await?;
        }
        Ok(())
    }
}

struct NewRow<'a> {
    id: Uuid,
    org: Uuid,
    session: Uuid,
    user: Option<Uuid>,
    name: &'a str,
    media_type: &'a str,
    size: u64,
}

pub(crate) type ByteStream = futures::stream::BoxStream<'static, anyhow::Result<Bytes>>;

/// The bytes of an attachment, as they come: its pieces, or the body of the object it
/// still has in a bucket.
async fn source(st: &AppState, id: Uuid) -> anyhow::Result<ByteStream> {
    let (bucket, key): (Option<Uuid>, Option<String>) =
        sqlx::query_as("SELECT bucket_id, object_key FROM attachments WHERE id = $1")
            .bind(id)
            .fetch_one(&st.db)
            .await?;
    if let (Some(b), Some(key)) = (bucket, key) {
        let conn = crate::api::buckets::connection(st, b).await?;
        let res = conn.get_full(&key).await?;
        return Ok(res.bytes_stream().map(|r| r.map_err(anyhow::Error::from)).boxed());
    }
    let numbers = piece_numbers(st, id).await?;
    let st = st.clone();
    Ok(futures::stream::iter(numbers)
        .then(move |n| {
            let st = st.clone();
            async move { piece(&st, id, n).await.map(Bytes::from).map_err(anyhow::Error::from) }
        })
        .boxed())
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
    if let Some(why) = sessions::not_for_people(&s.kind) {
        return Err(bad(why));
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
    let row = NewRow {
        id: aid,
        org: s.org_id,
        session: id,
        user: Some(actor.user_id),
        name: &name,
        media_type: &media_type,
        size: 0,
    };
    let mut sink = Sink::create(&st, row).await?;
    let stored = async {
        let mut stream = body.into_data_stream();
        let mut size = 0u64;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| bad(format!("the upload broke off: {e}")))?;
            size += chunk.len() as u64;
            if size > max {
                return Err(too_large());
            }
            sink.write(&st, &chunk).await.map_err(store_error)?;
        }
        if size == 0 {
            return Err(bad("the file is empty"));
        }
        Ok(size)
    }
    .await;
    let stored = match stored {
        Ok(size) => sink.finish(&st).await.map(|_| size).map_err(store_error),
        Err(e) => Err(e),
    };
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

/// Storing failed.
fn store_error(e: anyhow::Error) -> AppError {
    match e.downcast::<sqlx::Error>() {
        Ok(db) => db.into(),
        Err(e) => AppError::Unavailable(format!("could not store the file: {e:#}")),
    }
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
    let stream = source(&st, id).await.map_err(|e| AppError::Unavailable(format!("{e:#}")))?;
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
pub(crate) fn disposition(name: &str) -> HeaderValue {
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
    let vm = main_computer(st, agent).await?;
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

/// The agent's main computer: its default one, else the first by name.
async fn main_computer(st: &AppState, agent: Uuid) -> ApiResult<Option<vmops::Vm>> {
    let vm: Option<Uuid> = sqlx::query_scalar(
        "SELECT av.vm_id FROM agent_vms av JOIN vms v ON v.id = av.vm_id
          WHERE av.agent_id = $1 ORDER BY av.is_default DESC, v.name LIMIT 1",
    )
    .bind(agent)
    .fetch_optional(&st.db)
    .await?;
    Ok(match vm {
        Some(v) => vmops::get(st, v).await.ok(),
        None => None,
    })
}

/// A picture sent in a message (base64), before it is kept.
pub struct InlineImage {
    pub media_type: String,
    pub data: String,
    pub name: Option<String>,
}

/// A name for a picture sent without one: `photo-20261220-181530.png`.
fn photo_name(media_type: &str, n: usize, at: chrono::DateTime<chrono::Utc>) -> String {
    let ext = match media_type {
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "png",
    };
    let more = if n > 0 { format!("-{}", n + 1) } else { String::new() };
    format!("photo-{}{more}.{ext}", at.format("%Y%m%d-%H%M%S"))
}

/// The `image` blocks for pictures sent in a message. Each is also kept as an
/// attachment of the session and copied to `~/Downloads` on the agent's main computer;
/// the block records where, so the model reads a note and opens the picture with its
/// tools. When there is no computer, or copying fails, the block has no copy and the
/// model sees the picture itself, as before.
pub async fn save_images(
    st: &AppState,
    session: Uuid,
    org: Uuid,
    user: Option<Uuid>,
    agent: Uuid,
    images: Vec<InlineImage>,
) -> ApiResult<Vec<ContentBlock>> {
    if images.is_empty() {
        return Ok(vec![]);
    }
    let vm = main_computer(st, agent).await?;
    let now = chrono::Utc::now();
    let mut out = Vec::new();
    for (n, i) in images.into_iter().enumerate() {
        let file = match &vm {
            Some(vm) => match keep_image(st, vm, session, org, user, &i, n, now).await {
                Ok(f) => Some(f),
                Err(e) => {
                    tracing::warn!(%session, "keeping a picture on the computer: {e}");
                    None
                }
            },
            None => None,
        };
        out.push(ContentBlock::Image { media_type: i.media_type, data: i.data, file });
    }
    Ok(out)
}

async fn keep_image(
    st: &AppState,
    vm: &vmops::Vm,
    session: Uuid,
    org: Uuid,
    user: Option<Uuid>,
    i: &InlineImage,
    n: usize,
    at: chrono::DateTime<chrono::Utc>,
) -> Result<gx_llm::SavedImage, String> {
    let bytes =
        base64::engine::general_purpose::STANDARD.decode(i.data.trim()).map_err(|e| format!("not base64: {e}"))?;
    let name = match i.name.as_deref().map(clean_name).filter(|s| !s.is_empty() && s != "file") {
        Some(s) => s,
        None => photo_name(&i.media_type, n, at),
    };
    let id = Uuid::new_v4();
    let row = NewRow { id, org, session, user, name: &name, media_type: &i.media_type, size: bytes.len() as u64 };
    let mut sink = Sink::create(st, row).await.map_err(|e| format!("{e:?}"))?;
    let stored = async {
        sink.write(st, &bytes).await?;
        sink.finish(st).await
    }
    .await;
    if let Err(e) = stored {
        discard(st, id).await;
        return Err(format!("{e:#}"));
    }
    sqlx::query("UPDATE attachments SET sent = true WHERE id = $1")
        .bind(id)
        .execute(&st.db)
        .await
        .map_err(|e| e.to_string())?;
    let path = place_bytes(st, vm, &bytes, DOWNLOADS, &name).await?;
    Ok(gx_llm::SavedImage { id: id.to_string(), name, size: bytes.len() as u64, path, computer: Some(vm.name.clone()) })
}

/// Single-quotes a string for bash.
pub(crate) fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Copies an attachment to `~/Downloads/<name>` on a computer (`<id8>-<name>` when that
/// name is taken) and returns the absolute path.
async fn place(st: &AppState, vm: &vmops::Vm, id: Uuid, name: &str) -> Result<String, String> {
    let stream = source(st, id).await.map_err(|e| format!("{e:#}"))?;
    let tmp = upload_dir();
    match write_stream(st, vm, &tmp, stream).await {
        Ok(_) => assemble(st, vm, &tmp, DOWNLOADS, name).await,
        Err(e) => {
            let _ = remove(st, vm, &tmp).await;
            Err(e)
        }
    }
}

/// Writes a stream under `tmp` on a computer as numbered base64 files, [`PIECE`] at a
/// time; returns how many bytes it wrote.
pub(crate) async fn write_stream(
    st: &AppState,
    vm: &vmops::Vm,
    tmp: &str,
    mut stream: ByteStream,
) -> Result<u64, String> {
    let (mut i, mut size) = (0, 0u64);
    let mut buf: Vec<u8> = Vec::with_capacity(PIECE);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("{e:#}"))?;
        size += chunk.len() as u64;
        buf.extend_from_slice(&chunk);
        if buf.len() >= PIECE {
            i = write_chunks(st, vm, tmp, i, &buf).await?;
            buf.clear();
        }
    }
    if !buf.is_empty() {
        write_chunks(st, vm, tmp, i, &buf).await?;
    }
    Ok(size)
}

/// Bash that sets `p` to `path` resolved like the file tools do: relative to the home
/// directory unless absolute, with `~/` for the home directory.
pub(crate) fn resolve_sh(path: &str) -> String {
    format!(
        "p={}\ncase \"$p\" in /*) ;; \"~\"/*) p=\"$HOME/${{p#\"~\"/}}\" ;; \"~\") p=\"$HOME\" ;; *) p=\"$HOME/$p\" ;; esac\n",
        sh_quote(path)
    )
}

/// Writes a stream to `path` on a computer (replacing a file that is there), and
/// returns its size and absolute path. For the `s3` tool, when the computer cannot
/// fetch the object itself.
pub(crate) async fn stream_to_path(
    st: &AppState,
    vm: &vmops::Vm,
    stream: ByteStream,
    path: &str,
) -> Result<(u64, String), String> {
    let tmp = upload_dir();
    if let Err(e) = write_stream(st, vm, &tmp, stream).await {
        let _ = remove(st, vm, &tmp).await;
        return Err(e);
    }
    let script = format!(
        "set -e\n{resolve}[ -d \"$p\" ] && {{ echo \"GXERR:$p is a directory\"; rm -rf {tmp}; exit 0; }}\n\
         mkdir -p \"$(dirname \"$p\")\"\n\
         if [ -d {tmp} ]; then cat {tmp}/* | base64 -d > \"$p.gxpart\"; else : > \"$p.gxpart\"; fi\n\
         mv -f \"$p.gxpart\" \"$p\"\nrm -rf {tmp}\nprintf 'GXPATH:%s:%s\\n' \"$(stat -c %s \"$p\")\" \"$(readlink -f \"$p\")\"",
        resolve = resolve_sh(path),
        tmp = sh_quote(&tmp),
    );
    let o = vmops::call(
        st,
        vm,
        VmRequest::Exec { command: script, cwd: None, timeout_ms: Some(900_000), env: Default::default() },
        Duration::from_secs(960),
    )
    .await?;
    if let Some(e) = o.text.lines().find_map(|l| l.strip_prefix("GXERR:")) {
        return Err(e.to_string());
    }
    match o.text.lines().find_map(|l| l.strip_prefix("GXPATH:")).and_then(|r| r.split_once(':')) {
        Some((size, p)) if !o.is_error => Ok((size.parse().unwrap_or(0), p.to_string())),
        _ => Err(o.text.trim().chars().take(300).collect()),
    }
}

pub(crate) fn upload_dir() -> String {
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

pub(crate) async fn remove(st: &AppState, vm: &vmops::Vm, tmp: &str) -> Result<(), String> {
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
pub(crate) const READ_CHUNK: u64 = 4 << 20;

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
/// path>` or `GXERR:<why>`; `what` names the limit in the message for a file over `max`.
fn split_script(path: &str, tmp: &str, max: u64, what: &str) -> String {
    format!(
        "{resolve}\
         if [ -d \"$p\" ]; then echo \"GXERR:$p is a directory; pack it into one file first (for example tar czf or zip)\"; exit 0; fi\n\
         if [ ! -f \"$p\" ]; then echo \"GXERR:$p does not exist\"; exit 0; fi\n\
         if [ ! -r \"$p\" ]; then echo \"GXERR:$p is not readable\"; exit 0; fi\n\
         s=$(stat -c %s \"$p\")\n\
         if [ \"$s\" -eq 0 ]; then echo \"GXERR:$p is empty\"; exit 0; fi\n\
         if [ \"$s\" -gt {max} ]; then echo \"GXERR:$p is $s bytes; {what} at most {mb} MB\"; exit 0; fi\n\
         rm -rf {tmp} && mkdir -p {tmp} && split -b {chunk} -d -a 5 --additional-suffix=.png \"$p\" {tmp}/ \
         || {{ echo \"GXERR:could not copy $p for sending\"; exit 0; }}\n\
         printf 'GXSEND:%s:%s\\n' \"$s\" \"$(readlink -f \"$p\")\"",
        resolve = resolve_sh(path),
        tmp = sh_quote(tmp),
        mb = max >> 20,
        chunk = READ_CHUNK,
    )
}

/// A file on a computer, split into pieces of [`READ_CHUNK`] bytes in a temporary
/// folder, to be read one at a time.
///
/// The bytes come back through the daemon's `read_file`, which returns a file whose name
/// ends in `.png` whole, as base64, on every version of the daemon. So the file is split
/// into pieces with that suffix and each piece is read.
pub(crate) struct Split {
    pub tmp: String,
    pub size: u64,
    /// The file's absolute path.
    pub real: String,
}

const EXEC_TIMEOUT: Duration = Duration::from_secs(150);

impl Split {
    /// Splits the file at `path`; files over `max` bytes are refused, with `what` saying
    /// whose limit it is ("files sent in a chat are").
    pub async fn new(st: &AppState, vm: &vmops::Vm, path: &str, max: u64, what: &str) -> Result<Split, String> {
        let tmp = format!("/tmp/.gx-send-{}", Uuid::new_v4().simple());
        // Splitting a file of hundreds of MB takes a while on a small computer.
        let split = VmRequest::Exec {
            command: split_script(path, &tmp, max, what),
            cwd: None,
            timeout_ms: Some(900_000),
            env: Default::default(),
        };
        let o = vmops::call(st, vm, split, Duration::from_secs(960)).await?;
        let line = o.text.lines().find(|l| l.starts_with("GXSEND:") || l.starts_with("GXERR:"));
        match line.and_then(|l| l.strip_prefix("GXSEND:")).and_then(|r| r.split_once(':')) {
            Some((s, p)) => {
                let size = s.trim().parse::<u64>().map_err(|_| format!("unexpected size {s:?}"))?;
                Ok(Split { tmp, size, real: p.to_string() })
            }
            None => Err(match line.and_then(|l| l.strip_prefix("GXERR:")) {
                Some(e) => e.to_string(),
                None => o.text.trim().chars().take(300).collect(),
            }),
        }
    }

    pub fn pieces(&self) -> u64 {
        self.size.div_ceil(READ_CHUNK)
    }

    pub async fn read(&self, st: &AppState, vm: &vmops::Vm, i: u64) -> Result<Vec<u8>, String> {
        let req = VmRequest::ReadFile { path: format!("{}/{i:05}.png", self.tmp), offset: None, limit: None };
        let o = vmops::call(st, vm, req, EXEC_TIMEOUT).await?;
        match o.images.first() {
            Some(img) if !o.is_error => {
                base64::engine::general_purpose::STANDARD.decode(img.data.as_str()).map_err(|e| e.to_string())
            }
            _ => Err(o.text),
        }
    }

    /// Removes the pieces from the computer.
    pub async fn remove(&self, st: &AppState, vm: &vmops::Vm) {
        let _ = remove(st, vm, &self.tmp).await;
    }
}

/// Reads the file at `path` off a computer and keeps it with the session, as a file the
/// agent sent. `name` overrides the file's own name.
pub async fn from_computer(
    st: &AppState,
    vm: &vmops::Vm,
    org: Uuid,
    session: Uuid,
    path: &str,
    name: Option<&str>,
) -> Result<Sent, String> {
    let max = max_size(st).await;
    let split = Split::new(st, vm, path, max, "files sent in a chat are").await?;
    let size = split.size;
    let id = Uuid::new_v4();
    let name = clean_name(name.filter(|n| !n.trim().is_empty()).unwrap_or(&split.real));
    let media_type = mime_guess::from_path(&name).first_or_octet_stream().essence_str().to_string();
    // Unsent until every piece is in, so a copy cut off half way is swept.
    let row = NewRow { id, org, session, user: None, name: &name, media_type: &media_type, size };
    let mut sink = match Sink::create(st, row).await {
        Ok(s) => s,
        Err(e) => {
            split.remove(st, vm).await;
            return Err(e.to_string());
        }
    };
    let read = async {
        let mut got = 0u64;
        for i in 0..split.pieces() {
            let bytes = split.read(st, vm, i).await?;
            got += bytes.len() as u64;
            sink.write(st, &bytes).await.map_err(|e| format!("{e:#}"))?;
        }
        if got != size {
            return Err(format!("read {got} of {size} bytes; the file may have changed while it was sent"));
        }
        Ok(())
    };
    let res = read.await;
    split.remove(st, vm).await;
    let res = match res {
        Ok(()) => sink.finish(st).await.map_err(|e| format!("{e:#}")),
        Err(e) => Err(e),
    };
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

/// Keep bytes the server made (speech) with the session, as a file sent in the chat.
pub async fn from_bytes(
    st: &AppState,
    org: Uuid,
    session: Uuid,
    name: &str,
    media_type: &str,
    data: &[u8],
) -> Result<Sent, String> {
    let id = Uuid::new_v4();
    let size = data.len() as u64;
    let row = NewRow { id, org, session, user: None, name, media_type, size };
    let mut sink = Sink::create(st, row).await.map_err(|e| e.to_string())?;
    let res = async {
        sink.write(st, data).await?;
        sink.finish(st).await?;
        sqlx::query("UPDATE attachments SET sent = true WHERE id = $1").bind(id).execute(&st.db).await?;
        anyhow::Ok(())
    }
    .await;
    if let Err(e) = res {
        discard(st, id).await;
        return Err(format!("could not store the file: {e:#}"));
    }
    Ok(Sent { id, name: name.into(), media_type: media_type.into(), size })
}

/// The bytes of a file in a session, for delivering it to a channel, when it is at most
/// `max` bytes (channels take smaller files than chats).
pub async fn bytes(st: &AppState, id: Uuid, max: u64) -> anyhow::Result<Vec<u8>> {
    let size: i64 = sqlx::query_scalar("SELECT size FROM attachments WHERE id = $1").bind(id).fetch_one(&st.db).await?;
    if size as u64 > max {
        anyhow::bail!("it is {}, and this channel takes files of at most {}", mb(size as u64), mb(max));
    }
    let mut data = Vec::with_capacity(size as usize);
    let mut stream = source(st, id).await?;
    while let Some(chunk) = stream.next().await {
        data.extend_from_slice(&chunk?);
    }
    Ok(data)
}

/// Whether [`return_from_buckets`] is running.
static RETURNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Starts moving the chat files still kept in buckets back into the database, unless
/// that is already under way. Housekeeping calls it on every round.
pub fn start_return(st: &AppState) {
    use std::sync::atomic::Ordering;
    if RETURNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let st = st.clone();
    tokio::spawn(async move {
        if let Err(e) = return_from_buckets(&st).await {
            tracing::warn!("moving chat files back from buckets: {e:#}");
        }
        RETURNING.store(false, Ordering::SeqCst);
    });
}

/// Chat files that failed to come back in this server's life, and how often: each is
/// tried again on later rounds, at most ten times.
static RETURN_FAILURES: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<Uuid, u32>>> =
    std::sync::LazyLock::new(Default::default);

/// Copies every chat file still kept in a bucket into `attachment_pieces`, one file at a
/// time, then points its row at the database and sends the object to the bucket's
/// trash. Downloads keep working throughout: a row reads from its bucket until the
/// moment it is switched.
pub async fn return_from_buckets(st: &AppState) -> anyhow::Result<()> {
    loop {
        let skip: Vec<Uuid> =
            RETURN_FAILURES.lock().unwrap().iter().filter(|(_, n)| **n >= 10).map(|(id, _)| *id).collect();
        let next: Option<(Uuid, Uuid, String)> = sqlx::query_as(
            "SELECT id, bucket_id, object_key FROM attachments
             WHERE bucket_id IS NOT NULL AND object_key IS NOT NULL AND NOT (id = ANY($1))
             ORDER BY created_at LIMIT 1",
        )
        .bind(&skip)
        .fetch_optional(&st.db)
        .await?;
        let Some((id, bucket, key)) = next else { return Ok(()) };
        match return_one(st, id, bucket, &key).await {
            Ok(()) => tracing::info!(%id, %bucket, "moved a chat file from its bucket into the database"),
            Err(e) => {
                *RETURN_FAILURES.lock().unwrap().entry(id).or_default() += 1;
                tracing::warn!(%id, %bucket, "moving a chat file into the database: {e:#}");
                // The bucket may be down: try the rest on a later round.
                return Ok(());
            }
        }
    }
}

async fn return_one(st: &AppState, id: Uuid, bucket: Uuid, key: &str) -> anyhow::Result<()> {
    let conn = crate::api::buckets::connection(st, bucket).await?;
    let mut body = conn.get_full(key).await?.bytes_stream();
    // Pieces left by an earlier try that broke off.
    sqlx::query("DELETE FROM attachment_pieces WHERE attachment_id = $1").bind(id).execute(&st.db).await?;
    let mut sink = Sink { id, n: 0, buf: Vec::with_capacity(PIECE) };
    let mut size = 0u64;
    while let Some(chunk) = body.next().await {
        let chunk = chunk?;
        size += chunk.len() as u64;
        sink.write(st, &chunk).await?;
    }
    sink.finish(st).await?;
    let mut tx = st.db.begin().await?;
    let switched = sqlx::query(
        "UPDATE attachments SET bucket_id = NULL, object_key = NULL, size = $3 WHERE id = $1 AND bucket_id = $2",
    )
    .bind(id)
    .bind(bucket)
    .bind(size as i64)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if switched == 1 {
        sqlx::query("INSERT INTO bucket_trash (bucket_id, object_key) VALUES ($1, $2)")
            .bind(bucket)
            .bind(key)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Deletes the objects of chat files that are gone from their buckets, a batch at a
/// time; an object that will not go is tried again later, up to ten times.
pub async fn sweep_buckets(st: &AppState) -> anyhow::Result<()> {
    let rows: Vec<(i64, Uuid, String)> = sqlx::query_as(
        "SELECT t.id, t.bucket_id, t.object_key FROM bucket_trash t WHERE t.attempts < 10 ORDER BY t.id LIMIT 200",
    )
    .fetch_all(&st.db)
    .await?;
    let mut conns: std::collections::HashMap<Uuid, Option<crate::s3::Bucket>> = Default::default();
    for (id, bucket, key) in rows {
        if let std::collections::hash_map::Entry::Vacant(e) = conns.entry(bucket) {
            e.insert(crate::api::buckets::connection(st, bucket).await.ok());
        }
        let done = match &conns[&bucket] {
            // The connection is gone, and with it the way to delete the object.
            None => true,
            Some(c) => match c.delete_full(&key).await {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!(%bucket, "deleting a chat file's object: {e:#}");
                    false
                }
            },
        };
        let q = if done {
            "DELETE FROM bucket_trash WHERE id = $1"
        } else {
            "UPDATE bucket_trash SET attempts = attempts + 1 WHERE id = $1"
        };
        sqlx::query(q).bind(id).execute(&st.db).await?;
    }
    Ok(())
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
    fn pictures_without_a_name_are_named_after_when_they_came() {
        use chrono::TimeZone;
        let at = chrono::Utc.with_ymd_and_hms(2026, 12, 20, 18, 15, 30).unwrap();
        assert_eq!(photo_name("image/png", 0, at), "photo-20261220-181530.png");
        assert_eq!(photo_name("image/jpeg", 1, at), "photo-20261220-181530-2.jpg");
        assert_eq!(photo_name("image/webp", 0, at), "photo-20261220-181530.webp");
    }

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
                .arg(split_script(path, tmp.to_str().unwrap(), 25 << 20, "files are"))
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
