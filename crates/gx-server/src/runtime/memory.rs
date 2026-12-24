//! What an agent keeps across sessions:
//!
//! * Long-term memory: one short document, placed whole in the system prompt
//!   (`long_term_memory` tool).
//! * Memos: named notes. The system prompt lists the most recently updated by name and
//!   description; the agent finds the rest with `memory search`/`list` and reads content
//!   with `read`. When the organization has an embedding model, memos are embedded
//!   (pgvector), `search` is semantic, and the memos closest to each new user message
//!   are recalled into that message automatically.
//!
//! The memory section of the system prompt is built when a session's first run starts
//! and stored with the session, so changes apply from the next session.
use super::tools::AgentRow;
use crate::state::AppState;
use gx_llm::{EmbedTask, Provider, ToolSpec};
use gx_proto::vm::VmOutput;
use serde_json::{json, Value};
use uuid::Uuid;

/// Characters of the long-term memory document.
pub const MAX_LONG_TERM: usize = 10_000;
pub const MAX_CONTENT: usize = 20_000;
pub const MAX_DESCRIPTION: usize = 200;
const MAX_NAME: usize = 64;
/// Memories named in the system prompt, most recently updated first.
const PROMPT_LIST: i64 = 30;
/// Entries per `list` page.
const LIST_PAGE: i64 = 200;
/// Characters of a memory or message that are embedded.
const EMBED_CHARS: usize = 4_000;
/// Stale memories embedded per batch, and at most per search.
const INDEX_BATCH: i64 = 64;
const INDEX_PER_SEARCH: usize = 512;
/// Memories recalled into a user message, and the least cosine similarity to count.
const RECALL_TOP: i64 = 3;
const RECALL_MIN_SCORE: f64 = 0.3;
/// Characters of each recalled memory shown in the recall block.
const RECALL_CHARS: usize = 2_000;

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: "memory".into(),
        description: format!(
            "Your memos, kept across sessions. Each memo is a named note with a one-line description.\n\
             Actions: search(query, limit?) finds memories by meaning (or by keywords when no embedding model is set); \
             list(offset?) lists names and descriptions, newest first, {LIST_PAGE} at a time; read(name); \
             write(name, description, content) creates or replaces a memory; delete(name).\n\
             Names use lowercase letters, digits, '-' or '_' (at most {MAX_NAME}). Descriptions are one line of at most {MAX_DESCRIPTION} characters, content at most {MAX_CONTENT}."
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["search", "list", "read", "write", "delete"] },
                "name": { "type": "string" },
                "description": { "type": "string", "description": "One line: what this memory holds, used to decide when to read it." },
                "content": { "type": "string" },
                "query": { "type": "string" },
                "limit": { "type": "integer", "description": "search: results to return, default 5, max 20." },
                "offset": { "type": "integer", "description": "list: entries to skip." }
            },
            "required": ["action"],
            "additionalProperties": false
        }),
    }
}

// ---- Embeddings ----

/// Longest an embedding waits for room at its provider. Not long: a search then goes by
/// keywords, and memories left without a vector get one later.
const EMBED_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The organization's embedding model.
pub struct Embedder {
    st: AppState,
    credential: Uuid,
    provider: Provider,
    model: String,
    /// "<provider kind>:<model>", stored with each vector.
    pub key: String,
}

impl Embedder {
    async fn embed(&self, task: EmbedTask, texts: Vec<String>) -> Result<Vec<Vec<f32>>, String> {
        // About four characters per token.
        let tokens = texts.iter().map(|t| t.len() as u64).sum::<u64>() / 4;
        let _permit = super::throttle::enter(&self.st, self.credential, tokens, Some(EMBED_WAIT))
            .await
            .map_err(|b| b.to_string())?;
        self.provider.embed(&self.model, task, &texts).await.map_err(|e| e.to_string())
    }
}

pub fn embedding_key(kind: gx_llm::ProviderKind, model: &str) -> String {
    format!("{}:{model}", kind.as_str())
}

/// Whether the organization has an embedding model set (no provider call).
async fn configured(st: &AppState, org: Uuid) -> bool {
    sqlx::query_scalar::<_, bool>(
        "SELECT embedding_credential_id IS NOT NULL AND embedding_model IS NOT NULL FROM organizations WHERE id = $1",
    )
    .bind(org)
    .fetch_optional(&st.db)
    .await
    .ok()
    .flatten()
    .unwrap_or(false)
}

pub async fn embedder(st: &AppState, org: Uuid) -> Result<Option<Embedder>, String> {
    let row: Option<(Option<Uuid>, Option<String>)> =
        sqlx::query_as("SELECT embedding_credential_id, embedding_model FROM organizations WHERE id = $1")
            .bind(org)
            .fetch_optional(&st.db)
            .await
            .map_err(|e| e.to_string())?;
    let Some((Some(cred), Some(model))) = row else { return Ok(None) };
    let provider = super::provider_for(st, Some(cred)).await.map_err(|e| e.to_string())?;
    Ok(Some(Embedder { st: st.clone(), credential: cred, key: embedding_key(provider.kind, &model), provider, model }))
}

fn clip(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map(|(i, _)| &s[..i]).unwrap_or(s)
}

fn doc_text(name: &str, desc: &str, content: &str) -> String {
    clip(&format!("{name}: {desc}\n\n{content}"), EMBED_CHARS).to_string()
}

fn vector_literal(v: &[f32]) -> String {
    let parts: Vec<String> = v.iter().map(|x| x.to_string()).collect();
    format!("[{}]", parts.join(","))
}

/// Store a vector, unless the memory changed since it was read.
async fn store_vector(
    st: &AppState,
    agent: Uuid,
    name: &str,
    at: chrono::DateTime<chrono::Utc>,
    v: &[f32],
    key: &str,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE agent_memories SET embedding = $4::vector, embedding_key = $5
         WHERE agent_id = $1 AND name = $2 AND updated_at = $3",
    )
    .bind(agent)
    .bind(name)
    .bind(at)
    .bind(vector_literal(v))
    .bind(key)
    .execute(&st.db)
    .await
    .map(|_| ())
}

/// Embed up to `limit` memories that have no vector from the current model: new ones,
/// ones written before an embedding model was set, or ones from a previous model.
/// Returns how many were embedded.
pub async fn index_stale(st: &AppState, agent: Uuid, emb: &Embedder, limit: i64) -> Result<usize, String> {
    let rows: Vec<(String, String, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT name, description, content, updated_at FROM agent_memories
         WHERE agent_id = $1 AND embedding_key IS DISTINCT FROM $2 ORDER BY updated_at DESC LIMIT $3",
    )
    .bind(agent)
    .bind(&emb.key)
    .bind(limit)
    .fetch_all(&st.db)
    .await
    .map_err(|e| e.to_string())?;
    if rows.is_empty() {
        return Ok(0);
    }
    let vectors = emb.embed(EmbedTask::Document, rows.iter().map(|(n, d, c, _)| doc_text(n, d, c)).collect()).await?;
    for ((name, _, _, at), v) in rows.iter().zip(&vectors) {
        store_vector(st, agent, name, *at, v, &emb.key).await.map_err(|e| e.to_string())?;
    }
    Ok(rows.len())
}

async fn index_all(st: &AppState, agent: Uuid, emb: &Embedder) -> Result<(), String> {
    let mut done = 0;
    while done < INDEX_PER_SEARCH {
        let n = index_stale(st, agent, emb, INDEX_BATCH).await?;
        if n == 0 {
            break;
        }
        done += n;
    }
    Ok(())
}

// ---- Search ----

pub struct Hit {
    pub name: String,
    pub description: String,
    pub content: String,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    /// Cosine similarity (semantic) or the share of query words found (keyword).
    pub score: f64,
}

type HitRow = (String, String, String, chrono::DateTime<chrono::Utc>, f64);

fn hits(rows: Vec<HitRow>) -> Vec<Hit> {
    rows.into_iter()
        .map(|(name, description, content, updated_at, score)| Hit { name, description, content, updated_at, score })
        .collect()
}

pub struct SearchResult {
    pub hits: Vec<Hit>,
    pub semantic: bool,
    /// Why a semantic search fell back to keywords.
    pub note: Option<String>,
}

async fn semantic(st: &AppState, agent: Uuid, emb: &Embedder, query: &str, limit: i64) -> Result<Vec<Hit>, String> {
    index_all(st, agent, emb).await?;
    nearest(st, agent, emb, query, limit).await
}

/// The memories already embedded by the current model that are closest to `text`.
async fn nearest(st: &AppState, agent: Uuid, emb: &Embedder, text: &str, limit: i64) -> Result<Vec<Hit>, String> {
    let q = emb.embed(EmbedTask::Query, vec![clip(text, EMBED_CHARS).to_string()]).await?;
    let rows: Vec<HitRow> = sqlx::query_as(
        "SELECT name, description, content, updated_at, 1 - (embedding <=> $2::vector) FROM agent_memories
         WHERE agent_id = $1 AND embedding_key = $3 ORDER BY embedding <=> $2::vector LIMIT $4",
    )
    .bind(agent)
    .bind(vector_literal(&q[0]))
    .bind(&emb.key)
    .bind(limit)
    .fetch_all(&st.db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(hits(rows))
}

async fn keyword(st: &AppState, agent: Uuid, query: &str, limit: i64) -> Result<Vec<Hit>, String> {
    let words: Vec<String> =
        query.split_whitespace().map(|w| w.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")).collect();
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<HitRow> = sqlx::query_as(
        "SELECT name, description, content, updated_at, s FROM (
            SELECT name, description, content, updated_at,
                   (SELECT COUNT(*) FROM unnest($2::text[]) w
                    WHERE name || ' ' || description || ' ' || content ILIKE '%' || w || '%')::float8 / $3 AS s
            FROM agent_memories WHERE agent_id = $1
         ) t WHERE s > 0 ORDER BY s DESC, updated_at DESC LIMIT $4",
    )
    .bind(agent)
    .bind(&words)
    .bind(words.len() as f64)
    .bind(limit)
    .fetch_all(&st.db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(hits(rows))
}

/// Search an agent's memories: by meaning when the organization has an embedding
/// model, otherwise (or if embedding fails) by keywords.
pub async fn search(st: &AppState, agent: Uuid, org: Uuid, query: &str, limit: i64) -> Result<SearchResult, String> {
    let note = match embedder(st, org).await {
        Ok(Some(emb)) => match semantic(st, agent, &emb, query, limit).await {
            Ok(hits) => return Ok(SearchResult { hits, semantic: true, note: None }),
            Err(e) => Some(format!("semantic search failed ({e}); matched keywords instead")),
        },
        Ok(None) => None,
        Err(e) => Some(format!("the embedding provider is unavailable ({e}); matched keywords instead")),
    };
    Ok(SearchResult { hits: keyword(st, agent, query, limit).await?, semantic: false, note })
}

// ---- Prompt and recall ----

/// The memory section of the system prompt.
/// The memory section of this session's system prompt: built when the session's first
/// run starts, then reused for every later run of the session.
pub async fn session_prompt(st: &AppState, agent: &AgentRow, session: Uuid) -> String {
    let stored: Option<Option<String>> = sqlx::query_scalar("SELECT memory_snapshot FROM sessions WHERE id = $1")
        .bind(session)
        .fetch_optional(&st.db)
        .await
        .unwrap_or_default();
    if let Some(Some(s)) = stored {
        return s;
    }
    let built = format!("{}{}{}", long_term_prompt(st, agent).await, memos_prompt(st, agent).await, HISTORY_PROMPT);
    // Two runs of one session never overlap, but keep whichever snapshot landed first.
    sqlx::query_scalar(
        "UPDATE sessions SET memory_snapshot = COALESCE(memory_snapshot, $2) WHERE id = $1 RETURNING memory_snapshot",
    )
    .bind(session)
    .bind(&built)
    .fetch_optional(&st.db)
    .await
    .ok()
    .flatten()
    .flatten()
    .unwrap_or(built)
}

const HISTORY_PROMPT: &str = "\n\n# Past sessions\nYour earlier sessions are kept. When the user refers to earlier work, or you need context from before, \
    find it with `session_history` (keyword search) and read the session before you ask them to repeat themselves.";

async fn long_term_prompt(st: &AppState, agent: &AgentRow) -> String {
    let (doc, at): (String, Option<chrono::DateTime<chrono::Utc>>) =
        sqlx::query_as("SELECT long_term_memory, long_term_memory_updated_at FROM agents WHERE id = $1")
            .bind(agent.id)
            .fetch_optional(&st.db)
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
    let mut s = String::from(
        "\n\n# Long-term memory\nYour long-term memory, loaded when this session started. Keep it short: who the user is, \
         lasting preferences and corrections, and the facts every session needs. Put details in memos instead, and \
         leave out what will be stale within a week (that stays in past sessions). Write facts (\"Mina prefers short replies\"), not commands (\"Always reply briefly\"), so they do not override what someone asks later. When it grows long, \
         merge or drop old entries rather than skip a save. Edit it with `long_term_memory`; edits apply from the next session, not this one.\n",
    );
    if doc.trim().is_empty() {
        s.push_str("It is empty.");
    } else {
        let at = at.map(|a| format!(" updated=\"{}\"", a.format("%Y-%m-%d"))).unwrap_or_default();
        s.push_str(&format!("<long-term-memory{at}>\n{}\n</long-term-memory>", doc.trim_end()));
    }
    s
}

async fn memos_prompt(st: &AppState, agent: &AgentRow) -> String {
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM agent_memories WHERE agent_id = $1")
        .bind(agent.id)
        .fetch_one(&st.db)
        .await
        .unwrap_or(0);
    let recent: Vec<(String, String)> = sqlx::query_as(
        "SELECT name, description FROM agent_memories WHERE agent_id = $1 ORDER BY updated_at DESC LIMIT $2",
    )
    .bind(agent.id)
    .bind(PROMPT_LIST)
    .fetch_all(&st.db)
    .await
    .unwrap_or_default();
    let mut s = String::from(
        "\n\n# Memos\nMemos are named notes kept across sessions; use the `memory` tool. \
         Save details that will help in future sessions: decisions and their reasons, how recurring work is done, \
         facts that are not obvious from the computers' files. Save them when you learn them. Do not save what only matters to this session. \
         Before adding a memo, search for one that already covers it and update that instead; delete memos that turn out to be wrong. \
         Before a task, read the memos on similar work, and check a memo against the current state before you rely on it.\n",
    );
    if configured(st, agent.org_id).await {
        s.push_str(
            "Memos related to each new user message are recalled automatically and attached to it in a <memory-recall> block; \
             search for others when the task needs them.\n",
        );
    }
    if total == 0 {
        s.push_str("No memos saved yet.");
        return s;
    }
    if total > recent.len() as i64 {
        s.push_str(&format!(
            "You have {total} memos; the {} most recently updated are listed. Find the rest with search or list.\n",
            recent.len()
        ));
    } else {
        s.push_str("Saved memos:\n");
    }
    for (name, desc) in recent {
        s.push_str(&format!("- {name}: {desc}\n"));
    }
    s
}

/// Memories related to a user message, as a text block to attach to it, and their names.
/// `None` when there is no embedding model, nothing related, or the provider fails.
pub async fn recall(st: &AppState, agent: &AgentRow, text: &str) -> Option<(String, Vec<String>)> {
    if text.trim().is_empty() {
        return None;
    }
    let emb = match embedder(st, agent.org_id).await {
        Ok(e) => e?,
        Err(e) => {
            tracing::warn!(agent = %agent.id, "memory recall skipped: {e}");
            return None;
        }
    };
    if let Err(e) = index_stale(st, agent.id, &emb, INDEX_BATCH).await {
        tracing::warn!(agent = %agent.id, "memory indexing failed: {e}");
    }
    let hits = match nearest(st, agent.id, &emb, text, RECALL_TOP).await {
        Ok(h) => h,
        Err(e) => {
            tracing::warn!(agent = %agent.id, "memory recall failed: {e}");
            return None;
        }
    };
    let hits: Vec<Hit> = hits.into_iter().filter(|h| h.score >= RECALL_MIN_SCORE).collect();
    if hits.is_empty() {
        return None;
    }
    let mut block = String::from(
        "<memory-recall>\nMemories recalled automatically because they may relate to this message. \
         They were written in earlier sessions and may be out of date.\n",
    );
    for h in &hits {
        let body = clip(&h.content, RECALL_CHARS);
        let more = if body.len() < h.content.len() { "\n… (truncated; read the memory for the rest)" } else { "" };
        block.push_str(&format!("\n## {} — {}\n{body}{more}\n", h.name, h.description));
    }
    block.push_str("</memory-recall>");
    Some((block, hits.into_iter().map(|h| h.name).collect()))
}

// ---- The tool ----

fn check_name(v: &Value) -> Result<&str, String> {
    let name = v["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("name is required")?;
    if name.len() > MAX_NAME
        || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(format!("invalid name {name:?}: use lowercase letters, digits, '-' or '_' (at most {MAX_NAME})"));
    }
    Ok(name)
}

pub async fn run(st: &AppState, agent: &AgentRow, session: Uuid, args: &Value) -> Result<VmOutput, String> {
    let db = |e: sqlx::Error| e.to_string();
    match args["action"].as_str().unwrap_or("") {
        "search" => {
            let query = args["query"].as_str().map(str::trim).filter(|q| !q.is_empty()).ok_or("query is required")?;
            let limit = args["limit"].as_i64().unwrap_or(5).clamp(1, 20);
            let r = search(st, agent.id, agent.org_id, query, limit).await?;
            let mut out = String::new();
            if let Some(n) = &r.note {
                out.push_str(&format!("Note: {n}\n"));
            }
            if r.hits.is_empty() {
                out.push_str("No matching memories.");
            }
            for h in &r.hits {
                out.push_str(&format!(
                    "{}: {} (score {:.2}, updated {})\n",
                    h.name,
                    h.description,
                    h.score,
                    h.updated_at.format("%Y-%m-%d")
                ));
            }
            Ok(VmOutput::text(out.trim_end().to_string()))
        }
        "list" => {
            let offset = args["offset"].as_i64().unwrap_or(0).max(0);
            let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM agent_memories WHERE agent_id = $1")
                .bind(agent.id)
                .fetch_one(&st.db)
                .await
                .map_err(db)?;
            let rows: Vec<(String, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
                "SELECT name, description, updated_at FROM agent_memories WHERE agent_id = $1
                 ORDER BY updated_at DESC, name LIMIT $2 OFFSET $3",
            )
            .bind(agent.id)
            .bind(LIST_PAGE)
            .bind(offset)
            .fetch_all(&st.db)
            .await
            .map_err(db)?;
            if total == 0 {
                return Ok(VmOutput::text("No memories saved yet."));
            }
            let mut out: Vec<String> =
                rows.iter().map(|(n, d, at)| format!("{n}: {d} (updated {})", at.format("%Y-%m-%d"))).collect();
            let shown = offset + rows.len() as i64;
            if shown < total {
                out.push(format!("… {} more; list with offset {shown}", total - shown));
            }
            Ok(VmOutput::text(out.join("\n")))
        }
        "read" => {
            let name = check_name(args)?;
            let row: Option<(String, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
                "SELECT description, content, updated_at FROM agent_memories WHERE agent_id = $1 AND name = $2",
            )
            .bind(agent.id)
            .bind(name)
            .fetch_optional(&st.db)
            .await
            .map_err(db)?;
            let (desc, content, at) = row.ok_or_else(|| format!("no memory named {name:?}"))?;
            Ok(VmOutput::text(format!("# {name}\n{desc}\nUpdated {}\n\n{content}", at.format("%Y-%m-%d %H:%M UTC"))))
        }
        "write" => {
            let name = check_name(args)?;
            let desc = args["description"]
                .as_str()
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .ok_or("description is required")?;
            let content = args["content"].as_str().ok_or("content is required")?;
            if desc.contains('\n') || desc.chars().count() > MAX_DESCRIPTION {
                return Err(format!("description must be one line of at most {MAX_DESCRIPTION} characters"));
            }
            if content.chars().count() > MAX_CONTENT {
                return Err(format!("content is over {MAX_CONTENT} characters; split it or shorten it"));
            }
            let (created, at): (bool, chrono::DateTime<chrono::Utc>) = sqlx::query_as(
                "INSERT INTO agent_memories (agent_id, name, description, content, session_id) VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (agent_id, name) DO UPDATE SET description = EXCLUDED.description,
                    content = EXCLUDED.content, session_id = EXCLUDED.session_id, updated_at = now(),
                    embedding = NULL, embedding_key = NULL
                 RETURNING (xmax = 0), updated_at",
            )
            .bind(agent.id)
            .bind(name)
            .bind(desc)
            .bind(content)
            .bind(session)
            .fetch_one(&st.db)
            .await
            .map_err(db)?;
            let verb = if created { "Saved" } else { "Updated" };
            // Embed now so the memory is searchable at once; if this fails the next
            // search or recall retries.
            let indexed = match embedder(st, agent.org_id).await {
                Ok(Some(emb)) => match emb.embed(EmbedTask::Document, vec![doc_text(name, desc, content)]).await {
                    Ok(v) => store_vector(st, agent.id, name, at, &v[0], &emb.key).await.map_err(db),
                    Err(e) => Err(e),
                },
                Ok(None) => Ok(()),
                Err(e) => Err(e),
            };
            Ok(VmOutput::text(match indexed {
                Ok(()) => format!("{verb} memory {name}"),
                Err(e) => format!("{verb} memory {name} (not yet indexed for search: {e})"),
            }))
        }
        "delete" => {
            let name = check_name(args)?;
            let r = sqlx::query("DELETE FROM agent_memories WHERE agent_id = $1 AND name = $2")
                .bind(agent.id)
                .bind(name)
                .execute(&st.db)
                .await
                .map_err(db)?;
            if r.rows_affected() == 0 {
                return Err(format!("no memory named {name:?}"));
            }
            Ok(VmOutput::text(format!("Deleted memory {name}")))
        }
        o => Err(format!("unknown memory action {o:?}; use search, list, read, write or delete")),
    }
}

// ---- Long-term memory ----

pub fn long_term_spec() -> ToolSpec {
    ToolSpec {
        name: "long_term_memory".into(),
        description: format!(
            "Edit your long-term memory: one document of at most {MAX_LONG_TERM} characters that is placed whole in the system prompt \
             of every session. Changes apply from the next session. Keep it to what every session needs; put details in memos.\n\
             Actions: view shows the current document (it may be newer than the copy in this session's prompt); \
             write(content) replaces it; edit(old_string, new_string) replaces text that occurs exactly once; append(text) adds a line at the end."
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["view", "write", "edit", "append"] },
                "content": { "type": "string" },
                "old_string": { "type": "string" },
                "new_string": { "type": "string" },
                "text": { "type": "string" }
            },
            "required": ["action"],
            "additionalProperties": false
        }),
    }
}

/// Store a new long-term memory document, unless another write changed it since `prev` was read.
pub async fn set_long_term(st: &AppState, agent: Uuid, prev: Option<&str>, doc: &str) -> Result<bool, String> {
    let n = doc.chars().count();
    if n > MAX_LONG_TERM {
        return Err(format!(
            "the long-term memory would be {n} characters, over the limit of {MAX_LONG_TERM}; shorten it or move details into memos"
        ));
    }
    let r = sqlx::query(
        "UPDATE agents SET long_term_memory = $2, long_term_memory_updated_at = now()
         WHERE id = $1 AND ($3::text IS NULL OR long_term_memory = $3)",
    )
    .bind(agent)
    .bind(doc)
    .bind(prev)
    .execute(&st.db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(r.rows_affected() == 1)
}

pub async fn get_long_term(
    st: &AppState,
    agent: Uuid,
) -> Result<(String, Option<chrono::DateTime<chrono::Utc>>), String> {
    sqlx::query_as("SELECT long_term_memory, long_term_memory_updated_at FROM agents WHERE id = $1")
        .bind(agent)
        .fetch_one(&st.db)
        .await
        .map_err(|e| e.to_string())
}

pub async fn long_term_run(st: &AppState, agent: &AgentRow, args: &Value) -> Result<VmOutput, String> {
    let s = |k: &str| args[k].as_str().ok_or_else(|| format!("{k} is required"));
    let action = args["action"].as_str().unwrap_or("");
    let (cur, _) = get_long_term(st, agent.id).await?;
    let next = match action {
        "view" => {
            let n = cur.chars().count();
            return Ok(VmOutput::text(if cur.trim().is_empty() {
                format!("Your long-term memory is empty (limit {MAX_LONG_TERM} characters).")
            } else {
                format!("{cur}\n\n({n} of {MAX_LONG_TERM} characters)")
            }));
        }
        "write" => s("content")?.to_string(),
        "edit" => {
            let (old, new) = (s("old_string")?, s("new_string")?);
            match cur.matches(old).count() {
                0 => return Err("old_string does not occur in your long-term memory; view it first".into()),
                1 => cur.replacen(old, new, 1),
                n => return Err(format!("old_string occurs {n} times; include more text to make it unique")),
            }
        }
        "append" => {
            let text = s("text")?.trim_end();
            if cur.trim().is_empty() {
                text.to_string()
            } else {
                format!("{}\n{text}", cur.trim_end())
            }
        }
        o => return Err(format!("unknown action {o:?}; use view, write, edit or append")),
    };
    if !set_long_term(st, agent.id, Some(&cur), &next).await? {
        return Err("the long-term memory changed while you were editing it; view it and try again".into());
    }
    Ok(VmOutput::text(format!(
        "Long-term memory saved ({} of {MAX_LONG_TERM} characters). It applies from the next session.",
        next.chars().count()
    )))
}
