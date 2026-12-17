//! The `s3` tool (tool group `storage`): the buckets an agent was given, or that go to
//! every agent, to list, move files between them and its computers, delete from, and
//! share with links.
//!
//! Buckets are storage agents share. Each file an agent uploads is recorded with the
//! agent and the note it gave (`bucket_objects`), and `list`, `info` and `recent` show
//! them, so another agent can tell what a file is and who made it.
//!
//! The keys never reach a computer. A download or upload gives the computer a presigned
//! URL for that one object, good for 15 minutes, in an environment variable of the
//! command that uses it. When the computer cannot reach the storage service (a MinIO
//! on the server's private network, a computer without curl), the server carries the
//! bytes itself.
use crate::{
    api::attachments,
    audit,
    s3::{self, Bucket},
    state::AppState,
    vmops,
};
use futures::StreamExt;
use gx_llm::ToolSpec;
use gx_proto::vm::{VmOutput, VmRequest};
use reqwest::Method;
use serde_json::{json, Value};
use std::{collections::HashMap, time::Duration};
use uuid::Uuid;

/// How long a presigned URL for a transfer lasts.
const TRANSFER_SECS: u64 = 900;
/// Share links: an hour unless the agent asks, a week at most (S3's limit).
const SHARE_SECS: u64 = 3600;
const MAX_SHARE_SECS: u64 = 604_800;
/// Entries one `list` call shows.
const LIST_MAX: u32 = 200;
/// Files `recent` shows.
const RECENT_MAX: i64 = 30;
/// The longest note kept with a file.
const NOTE_MAX: usize = 500;

/// A bucket the agent may use.
#[derive(Debug, Clone)]
pub struct Grant {
    pub id: Uuid,
    pub name: String,
    pub bucket: String,
    pub prefix: String,
    pub write: bool,
}

/// The buckets given to the agent, and those every agent of its organization (or team)
/// gets; the wider access wins when both apply.
pub async fn grants(st: &AppState, agent: Uuid) -> Vec<Grant> {
    let rows: Vec<(Uuid, String, String, String, String)> = sqlx::query_as(
        "SELECT b.id, b.name, b.bucket, b.prefix,
                CASE WHEN ab.access = 'write' OR b.agents_access = 'write' THEN 'write' ELSE 'read' END
         FROM agents a
         JOIN buckets b ON b.org_id = a.org_id
         LEFT JOIN agent_buckets ab ON ab.bucket_id = b.id AND ab.agent_id = a.id
         WHERE a.id = $1
           AND (ab.agent_id IS NOT NULL
                OR (b.agents_access <> 'none' AND (b.team_id IS NULL OR b.team_id IS NOT DISTINCT FROM a.team_id)))
         ORDER BY lower(b.name)",
    )
    .bind(agent)
    .fetch_all(&st.db)
    .await
    .unwrap_or_default();
    rows.into_iter()
        .map(|(id, name, bucket, prefix, access)| Grant { id, name, bucket, prefix, write: access == "write" })
        .collect()
}

pub fn spec(grants: &[Grant]) -> ToolSpec {
    let names: Vec<String> = grants
        .iter()
        .map(|g| format!("{} ({})", g.name, if g.write { "read and write" } else { "read only" }))
        .collect();
    ToolSpec {
        name: "s3".into(),
        description: format!(
            "Use the S3 buckets you were given: {}. They are shared storage: other agents use the same buckets, so what you save there they can find, and what they saved you can use. Actions:\n\
             - list: objects and folders under `prefix` (one level; `recursive` for every key below it), with who saved each file and their note. Pass `token` from the last page for the next.\n\
             - recent: the files agents saved most recently, in every bucket you have or in `bucket`; look here first for what other agents made.\n\
             - info: an object's size, type, date, who saved it and their note.\n\
             - download: copy an object to a computer (`path`, default ~/downloads/<file name>).\n\
             - upload: copy a file from a computer (`path`) to `key` (default: the file's name), up to 5 GB; an object already at that key is replaced. Give `note`: one line saying what the file is and how to use it, for the agents and people who find it later.\n\
             - delete: delete an object.\n\
             - share: a link anyone can use to download the object, for `expires_in` seconds (default 3600, at most 604800). Only share when the person asks for a link.\n\
             Keys are paths such as reports/2024/summary.csv, relative to the bucket's folder for you.",
            names.join(", ")
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["list", "recent", "info", "download", "upload", "delete", "share"] },
                "bucket": { "type": "string", "description": "Name of the bucket, as listed above (optional for recent)." },
                "note": { "type": "string", "description": "upload: what the file is, for the other agents (one line)." },
                "key": { "type": "string", "description": "The object's key (info, download, upload, delete, share)." },
                "prefix": { "type": "string", "description": "list: the folder to list, e.g. reports/ (default: the top)." },
                "recursive": { "type": "boolean", "description": "list: every key below the prefix instead of one level." },
                "token": { "type": "string", "description": "list: the next page's token." },
                "path": { "type": "string", "description": "download/upload: the file on the computer. Relative to the home directory unless absolute." },
                "expires_in": { "type": "integer", "description": "share: seconds the link works." },
                "computer": { "type": "string", "description": "download/upload: name of the attached computer. Omit for the default computer." }
            },
            "required": ["action"],
            "additionalProperties": false
        }),
    }
}

pub fn prompt(grants: &[Grant]) -> String {
    let list: Vec<String> = grants
        .iter()
        .map(|g| format!("{} ({}{})", g.name, if g.write { "read and write" } else { "read only" }, bucket_note(g)))
        .collect();
    format!(
        "S3 buckets, used through the `s3` tool (it moves files between a bucket and your computers): {}. Other agents share them: check `recent` for files they saved before making your own, and save results others may need there, with a note.\n",
        list.join(", ")
    )
}

fn bucket_note(g: &Grant) -> String {
    if g.prefix.is_empty() {
        format!(", bucket {}", g.bucket)
    } else {
        format!(", folder {} of bucket {}", g.prefix, g.bucket)
    }
}

/// Whether a call moves a file to or from a computer.
pub fn uses_computer(input: &Value) -> bool {
    matches!(input.get("action").and_then(Value::as_str), Some("download" | "upload"))
}

fn out(text: String) -> VmOutput {
    VmOutput::text(text)
}

fn str_arg<'a>(args: &'a Value, k: &str) -> Option<&'a str> {
    args.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn key_arg(args: &Value) -> Result<String, String> {
    let key = str_arg(args, "key").ok_or("key is required")?.trim_start_matches('/').to_string();
    s3::check_key(&key)?;
    Ok(key)
}

/// The last part of a key or path.
fn base_name(s: &str) -> &str {
    s.trim_end_matches('/').rsplit('/').next().unwrap_or(s)
}

pub async fn run(
    st: &AppState,
    agent: &super::tools::AgentRow,
    session: Uuid,
    grants: &[Grant],
    vm: Option<vmops::Vm>,
    args: &Value,
) -> Result<VmOutput, String> {
    let action = str_arg(args, "action").ok_or("action is required")?;
    if action == "recent" {
        return recent(st, grants, str_arg(args, "bucket")).await;
    }
    let name = str_arg(args, "bucket").ok_or("bucket is required")?;
    let g = grants.iter().find(|g| g.name.eq_ignore_ascii_case(name)).ok_or_else(|| {
        format!(
            "you were not given a bucket named {name:?}; you have {}",
            grants.iter().map(|g| g.name.as_str()).collect::<Vec<_>>().join(", ")
        )
    })?;
    let b = crate::api::buckets::connection(st, g.id).await.map_err(|e| format!("{e:#}"))?;
    let writes = matches!(action, "upload" | "delete");
    if writes && !g.write {
        return Err(format!("{} is read only for you", g.name));
    }
    let res = match action {
        "list" => list(st, &b, g, args).await,
        "info" => info(st, &b, g, &key_arg(args)?).await,
        "download" => download(st, &b, g, vm.ok_or("no computer")?, args).await,
        "upload" => {
            let (res, key, size) = upload(st, &b, g, vm.ok_or("no computer")?, args).await?;
            let note: String = str_arg(args, "note").unwrap_or("").chars().take(NOTE_MAX).collect();
            let _ = sqlx::query(
                "INSERT INTO bucket_objects (bucket_id, key, agent_id, agent_name, note, size, session_id)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)
                 ON CONFLICT (bucket_id, key) DO UPDATE SET agent_id = $3, agent_name = $4, note = $5, size = $6,
                     session_id = $7, saved_at = now()",
            )
            .bind(g.id)
            .bind(&key)
            .bind(agent.id)
            .bind(&agent.name)
            .bind(&note)
            .bind(size as i64)
            .bind(session)
            .execute(&st.db)
            .await
            .map_err(|e| tracing::warn!("recording an upload: {e}"));
            Ok(res)
        }
        "delete" => {
            let key = key_arg(args)?;
            match b.head(&key).await.map_err(|e| format!("{e:#}"))? {
                None => Err(format!("there is no object {key} in {}", g.name)),
                Some(_) => {
                    b.delete(&key).await.map_err(|e| format!("{e:#}"))?;
                    let _ = sqlx::query("DELETE FROM bucket_objects WHERE bucket_id = $1 AND key = $2")
                        .bind(g.id)
                        .bind(&key)
                        .execute(&st.db)
                        .await;
                    Ok(out(format!("Deleted {key} from {}.", g.name)))
                }
            }
        }
        "share" => share(&b, g, args).await,
        a => Err(format!("unknown action {a:?}; use list, recent, info, download, upload, delete or share")),
    }?;
    if writes || action == "share" {
        let what = format!("{} · {}/{}", action, g.name, str_arg(args, "key").unwrap_or(""));
        audit::record(
            &st.db,
            Some(agent.org_id),
            audit::By::Agent { id: agent.id, name: &agent.name },
            "bucket.use",
            &what,
        )
        .await;
    }
    Ok(res)
}

/// " · saved by researcher: Market scan for Q1", for a file an agent saved.
fn saved_note(s: Option<&(String, String)>) -> String {
    match s {
        Some((who, note)) if note.is_empty() => format!(" · saved by {who}"),
        Some((who, note)) => format!(" · saved by {who}: {note}"),
        None => String::new(),
    }
}

/// The files agents saved most recently in the buckets the agent has (or in `only`).
async fn recent(st: &AppState, grants: &[Grant], only: Option<&str>) -> Result<VmOutput, String> {
    let ids: Vec<Uuid> =
        grants.iter().filter(|g| only.is_none_or(|n| g.name.eq_ignore_ascii_case(n))).map(|g| g.id).collect();
    if ids.is_empty() {
        return Err(format!("you were not given a bucket named {:?}", only.unwrap_or("")));
    }
    let rows: Vec<(Uuid, String, String, String, i64, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT bucket_id, key, agent_name, note, size, saved_at FROM bucket_objects
         WHERE bucket_id = ANY($1) ORDER BY saved_at DESC LIMIT $2",
    )
    .bind(&ids)
    .bind(RECENT_MAX)
    .fetch_all(&st.db)
    .await
    .map_err(|e| e.to_string())?;
    if rows.is_empty() {
        return Ok(out("No agent has saved a file there yet. `list` shows everything in a bucket.".into()));
    }
    let mut text = String::from("Saved by agents, newest first (bucket/key, size, when, who: note):\n");
    for (bid, key, who, note, size, at) in rows {
        let bucket = grants.iter().find(|g| g.id == bid).map(|g| g.name.as_str()).unwrap_or("?");
        text.push_str(&format!(
            "{bucket}/{key}  {}  {}  {who}{}\n",
            gx_llm::human_size(size.max(0) as u64),
            at.format("%Y-%m-%d %H:%M"),
            if note.is_empty() { String::new() } else { format!(": {note}") }
        ));
    }
    Ok(out(text))
}

async fn list(st: &AppState, b: &Bucket, g: &Grant, args: &Value) -> Result<VmOutput, String> {
    let mut prefix = str_arg(args, "prefix").unwrap_or("").trim_start_matches('/').to_string();
    if !prefix.is_empty() {
        s3::check_key(&prefix)?;
    }
    let recursive = args.get("recursive").and_then(Value::as_bool).unwrap_or(false);
    // A folder named without its slash still lists its contents.
    if !recursive && !prefix.is_empty() && !prefix.ends_with('/') {
        let l = b.list(&prefix, true, None, 2).await.map_err(|e| format!("{e:#}"))?;
        if l.objects.is_empty() && l.folders == [format!("{prefix}/")] {
            prefix.push('/');
        }
    }
    let l = b.list(&prefix, !recursive, str_arg(args, "token"), LIST_MAX).await.map_err(|e| format!("{e:#}"))?;
    let at = if prefix.is_empty() { g.name.clone() } else { format!("{}/{prefix}", g.name) };
    if l.objects.is_empty() && l.folders.is_empty() {
        return Ok(out(format!("{at}: nothing here.")));
    }
    let mut text = format!("{at}:\n");
    for f in &l.folders {
        text.push_str(&format!("{f}\n"));
    }
    let keys: Vec<String> = l.objects.iter().map(|o| o.key.clone()).collect();
    let saved = crate::api::buckets::saved_by(st, g.id, &keys).await.unwrap_or_default();
    for o in &l.objects {
        let when = o.modified.get(..16).unwrap_or(&o.modified).replace('T', " ");
        text.push_str(&format!("{}  {}  {when}{}\n", o.key, gx_llm::human_size(o.size), saved_note(saved.get(&o.key))));
    }
    if let Some(t) = &l.next {
        text.push_str(&format!("More entries follow: call list again with token {t:?}.\n"));
    }
    Ok(out(text))
}

async fn info(st: &AppState, b: &Bucket, g: &Grant, key: &str) -> Result<VmOutput, String> {
    match b.head(key).await.map_err(|e| format!("{e:#}"))? {
        None => Err(format!("there is no object {key}; list the folder to see what is there")),
        Some(h) => {
            let saved = crate::api::buckets::saved_by(st, g.id, &[key.to_string()]).await.unwrap_or_default();
            Ok(out(format!(
                "{key}: {} ({} bytes){}{}{}",
                gx_llm::human_size(h.size),
                h.size,
                h.content_type.map(|t| format!(", {t}")).unwrap_or_default(),
                h.modified.map(|m| format!(", modified {m}")).unwrap_or_default(),
                saved_note(saved.get(key)),
            )))
        }
    }
}

async fn share(b: &Bucket, g: &Grant, args: &Value) -> Result<VmOutput, String> {
    let key = key_arg(args)?;
    if b.head(&key).await.map_err(|e| format!("{e:#}"))?.is_none() {
        return Err(format!("there is no object {key} in {}", g.name));
    }
    let secs = args.get("expires_in").and_then(Value::as_u64).unwrap_or(SHARE_SECS).clamp(60, MAX_SHARE_SECS);
    let url = b.presign(Method::GET, &key, secs).map_err(|e| format!("{e:#}"))?;
    let until = chrono::Utc::now() + chrono::Duration::seconds(secs as i64);
    Ok(out(format!("Link to {key}, working until {} UTC:\n{url}", until.format("%Y-%m-%d %H:%M"))))
}

fn exec(command: String, env: HashMap<String, String>, timeout_ms: u64) -> VmRequest {
    VmRequest::Exec { command, cwd: None, timeout_ms: Some(timeout_ms), env }
}

/// Bash that sets `p` to `path` resolved like the file tools do.
fn resolve_sh(path: &str) -> String {
    format!(
        "p='{}'\ncase \"$p\" in /*) ;; \"~\"/*) p=\"$HOME/${{p#\"~\"/}}\" ;; \"~\") p=\"$HOME\" ;; *) p=\"$HOME/$p\" ;; esac\ne=$(mktemp 2>/dev/null || echo /tmp/.gx-s3-err.$$)\ntrap 'rm -f \"$e\"' EXIT\n",
        path.replace('\'', r"'\''")
    )
}

/// The computer fetches `$GX_S3_URL` into the file itself. Prints `GXOK:<size>:<path>`,
/// `GXERR:<why>` (nothing to retry), or `GXFAIL:<why>` (the server may carry it).
fn download_script(path: &str) -> String {
    format!(
        "{resolve}if [ -d \"$p\" ]; then echo \"GXERR:$p is a directory; give the file's path\"; exit 0; fi\n\
         mkdir -p \"$(dirname \"$p\")\" || {{ echo \"GXERR:cannot make the folder for $p\"; exit 0; }}\n\
         if command -v curl >/dev/null 2>&1; then curl -fsS --retry 2 --connect-timeout 10 -o \"$p.gxpart\" \"$GX_S3_URL\" 2>\"$e\"; rc=$?\n\
         elif command -v wget >/dev/null 2>&1; then wget -q -T 10 -O \"$p.gxpart\" \"$GX_S3_URL\" 2>\"$e\"; rc=$?\n\
         else echo \"GXFAIL:no curl or wget\"; exit 0; fi\n\
         if [ $rc -ne 0 ]; then rm -f \"$p.gxpart\"; echo \"GXFAIL:$(head -c 300 \"$e\") (exit $rc)\"; rm -f \"$e\"; exit 0; fi\n\
         rm -f \"$e\"; mv -f \"$p.gxpart\" \"$p\" && printf 'GXOK:%s:%s\\n' \"$(stat -c %s \"$p\")\" \"$(readlink -f \"$p\")\"",
        resolve = resolve_sh(path)
    )
}

/// The computer sends the file to `$GX_S3_URL` itself.
fn upload_script(path: &str) -> String {
    format!(
        "{resolve}if [ -d \"$p\" ]; then echo \"GXERR:$p is a directory; pack it into one file first (for example tar czf)\"; exit 0; fi\n\
         if [ ! -f \"$p\" ]; then echo \"GXERR:$p does not exist\"; exit 0; fi\n\
         if [ ! -r \"$p\" ]; then echo \"GXERR:$p is not readable\"; exit 0; fi\n\
         s=$(stat -c %s \"$p\")\n\
         if [ \"$s\" -gt {max} ]; then echo \"GXERR:$p is $s bytes; uploads are at most 5 GB\"; exit 0; fi\n\
         if ! command -v curl >/dev/null 2>&1; then echo \"GXFAIL:no curl\"; exit 0; fi\n\
         curl -fsS --retry 2 --connect-timeout 10 -X PUT -H \"Content-Type: $GX_S3_TYPE\" -T \"$p\" -o /dev/null \"$GX_S3_URL\" 2>\"$e\"; rc=$?\n\
         if [ $rc -ne 0 ]; then echo \"GXFAIL:$(head -c 300 \"$e\") (exit $rc)\"; rm -f \"$e\"; exit 0; fi\n\
         rm -f \"$e\"; printf 'GXOK:%s:%s\\n' \"$s\" \"$(readlink -f \"$p\")\"",
        resolve = resolve_sh(path),
        max = s3::MAX_PUT,
    )
}

enum Direct {
    Done(u64, String),
    /// The call cannot work: tell the agent.
    Refused(String),
    /// The computer could not do it: the server tries.
    Failed(String),
}

fn direct_result(o: &VmOutput) -> Direct {
    let line = |p: &str| o.text.lines().find_map(|l| l.strip_prefix(p).map(str::to_string));
    if let Some(ok) = line("GXOK:") {
        if let Some((size, path)) = ok.split_once(':') {
            return Direct::Done(size.parse().unwrap_or(0), path.to_string());
        }
    }
    if let Some(e) = line("GXERR:") {
        return Direct::Refused(e);
    }
    Direct::Failed(line("GXFAIL:").unwrap_or_else(|| o.text.trim().chars().take(300).collect()))
}

async fn download(st: &AppState, b: &Bucket, g: &Grant, vm: vmops::Vm, args: &Value) -> Result<VmOutput, String> {
    let key = key_arg(args)?;
    let head = b.head(&key).await.map_err(|e| format!("{e:#}"))?;
    let head =
        head.ok_or_else(|| format!("there is no object {key} in {}; list the folder to see what is there", g.name))?;
    let path = str_arg(args, "path").map(str::to_string).unwrap_or_else(|| format!("downloads/{}", base_name(&key)));
    let url = b.presign(Method::GET, &key, TRANSFER_SECS).map_err(|e| format!("{e:#}"))?;
    let env = HashMap::from([("GX_S3_URL".to_string(), url)]);
    // A minute plus a minute per 100 MB.
    let ms = 60_000 + head.size / 100_000 * 60;
    let o = vmops::call(st, &vm, exec(download_script(&path), env, ms), Duration::from_millis(ms + 30_000)).await?;
    let (size, at, how) = match direct_result(&o) {
        Direct::Done(size, at) => (size, at, ""),
        Direct::Refused(e) => return Err(e),
        Direct::Failed(why) => {
            tracing::info!(bucket = %g.name, "the computer could not download ({why}); the server carries it");
            let res = b.get(&key).await.map_err(|e| format!("{e:#}"))?;
            let stream = res.bytes_stream().map(|r| r.map_err(anyhow::Error::from)).boxed();
            let (size, at) = attachments::stream_to_path(st, &vm, stream, &path)
                .await
                .map_err(|e| format!("could not download {key}: the computer could not fetch it ({why}), and copying it through the server failed: {e}"))?;
            (size, at, " (through the server, as the computer could not reach the storage service)")
        }
    };
    Ok(out(format!("Downloaded {}/{key} to {at} on {} ({}){how}.", g.name, vm.name, gx_llm::human_size(size))))
}

/// Uploads a file; returns the result, the key and the size.
async fn upload(
    st: &AppState,
    b: &Bucket,
    g: &Grant,
    vm: vmops::Vm,
    args: &Value,
) -> Result<(VmOutput, String, u64), String> {
    let path = str_arg(args, "path").ok_or("path is required")?;
    let key = match str_arg(args, "key") {
        Some(_) => key_arg(args)?,
        None => base_name(path).to_string(),
    };
    s3::check_key(&key)?;
    if key.ends_with('/') {
        return Err("the key names a folder; add the file's name, such as reports/summary.csv".into());
    }
    let media_type = mime_guess::from_path(&key).first_or_octet_stream().essence_str().to_string();
    let url = b.presign(Method::PUT, &key, TRANSFER_SECS).map_err(|e| format!("{e:#}"))?;
    let env = HashMap::from([("GX_S3_URL".to_string(), url), ("GX_S3_TYPE".to_string(), media_type.clone())]);
    let ms = 900_000;
    let o = vmops::call(st, &vm, exec(upload_script(path), env, ms), Duration::from_millis(ms + 30_000)).await?;
    let (size, from, how) = match direct_result(&o) {
        Direct::Done(size, from) => (size, from, ""),
        Direct::Refused(e) => return Err(e),
        Direct::Failed(why) => {
            tracing::info!(bucket = %g.name, "the computer could not upload ({why}); the server carries it");
            let (size, from) = relay_upload(st, b, &vm, path, &key, &media_type)
                .await
                .map_err(|e| format!("could not upload {path}: the computer could not send it ({why}), and copying it through the server failed: {e}"))?;
            (size, from, " (through the server, as the computer could not reach the storage service)")
        }
    };
    let text = format!("Uploaded {from} ({}) to {}/{key}{how}.", gx_llm::human_size(size), g.name);
    Ok((out(text), key, size))
}

/// Reads the file off the computer a piece at a time and writes it to the bucket.
async fn relay_upload(
    st: &AppState,
    b: &Bucket,
    vm: &vmops::Vm,
    path: &str,
    key: &str,
    media_type: &str,
) -> Result<(u64, String), String> {
    let split = attachments::Split::new(st, vm, path, s3::MAX_PUT, "uploads are").await?;
    let mut w = b.writer(b.full_key(key), media_type);
    let res = async {
        for i in 0..split.pieces() {
            let data = split.read(st, vm, i).await?;
            w.write(&data).await.map_err(|e| format!("{e:#}"))?;
        }
        Ok::<(), String>(())
    }
    .await;
    split.remove(st, vm).await;
    match res {
        Ok(()) => {
            let size = w.finish().await.map_err(|e| format!("{e:#}"))?;
            Ok((size, split.real))
        }
        Err(e) => {
            w.abort().await;
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_script(script: &str, home: &std::path::Path, env: &[(&str, &str)]) -> String {
        let mut c = std::process::Command::new("bash");
        c.arg("-c").arg(script).env("HOME", home);
        for (k, v) in env {
            c.env(k, v);
        }
        String::from_utf8_lossy(&c.output().unwrap().stdout).to_string()
    }

    #[test]
    fn scripts_check_paths_before_moving_anything() {
        let home = std::env::temp_dir().join(format!("gx-s3-{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(home.join("dir")).unwrap();
        let o = run_script(&upload_script("nope.txt"), &home, &[]);
        assert!(o.starts_with("GXERR:") && o.contains("does not exist"), "{o}");
        let o = run_script(&upload_script("dir"), &home, &[]);
        assert!(o.contains("is a directory"), "{o}");
        let o = run_script(&download_script("~/dir"), &home, &[]);
        assert!(o.contains("is a directory"), "{o}");
        // An unreachable URL fails in a way the server can take over.
        let o = run_script(&download_script("it's here/a.txt"), &home, &[("GX_S3_URL", "http://127.0.0.1:9/x")]);
        assert!(o.starts_with("GXFAIL:"), "{o}");
        assert!(!home.join("it's here/a.txt").exists() && !home.join("it's here/a.txt.gxpart").exists());
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn results_and_names() {
        let o = |t: &str| VmOutput::text(t.to_string());
        assert!(matches!(direct_result(&o("GXOK:12:/root/a b.txt\n")), Direct::Done(12, p) if p == "/root/a b.txt"));
        assert!(matches!(direct_result(&o("GXERR:nope")), Direct::Refused(e) if e == "nope"));
        assert!(matches!(direct_result(&o("bash: oops")), Direct::Failed(e) if e == "bash: oops"));
        assert_eq!(base_name("a/b/c.txt"), "c.txt");
        assert_eq!(base_name("c.txt"), "c.txt");
        assert!(uses_computer(&json!({"action": "upload"})) && !uses_computer(&json!({"action": "list"})));
    }
}
