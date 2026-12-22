//! Past sessions: an agent's earlier sessions are kept, and the `session_history`
//! tool finds them by keyword (pg_trgm over `messages.search_text`) and reads them.
use super::tools::AgentRow;
use crate::state::AppState;
use gx_llm::ToolSpec;
use gx_proto::vm::VmOutput;
use serde_json::{json, Value};
use uuid::Uuid;

/// Words of a query that are matched.
const MAX_WORDS: usize = 8;
/// Matching messages looked at per search.
const SCAN: i64 = 300;
/// Snippets shown per session, and characters around each match.
const SNIPPETS: usize = 3;
const SNIPPET_CHARS: usize = 160;
/// Messages per `read` page, and caps on what one page shows.
const READ_PAGE: i64 = 40;
const MESSAGE_CHARS: usize = 2_000;
const RESULT_CHARS: usize = 500;
const PAGE_CHARS: usize = 40_000;
const LIST_PAGE: i64 = 50;

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: "session_history".into(),
        description: format!(
            "Your earlier sessions, which are kept. Actions: search(query, limit?) finds sessions whose messages contain the query's words \
             (keyword match, case-insensitive; try other wordings if nothing matches) and shows where; list(offset?) lists sessions, newest first, \
             {LIST_PAGE} at a time; read(session_id, offset?) shows a session's conversation, {READ_PAGE} messages at a time. \
             read without session_id shows this session from its start, including what was summarized to save context. \
             Tool results are shortened; search and list leave this session out."
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["search", "list", "read"] },
                "query": { "type": "string" },
                "limit": { "type": "integer", "description": "search: sessions to return, default 5, max 20." },
                "session_id": { "type": "string", "description": "read: the session, from search or list; omit for this session." },
                "offset": { "type": "integer", "description": "list: sessions to skip; read: messages to skip." }
            },
            "required": ["action"],
            "additionalProperties": false
        }),
    }
}

fn clip(s: &str, n: usize) -> (&str, bool) {
    match s.char_indices().nth(n) {
        Some((i, _)) => (&s[..i], true),
        None => (s, false),
    }
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The readable text of a stored message: its text, and its tool calls and results
/// shortened when `full` is false.
fn message_text(content: &Value, full: bool) -> String {
    let mut out = Vec::new();
    for b in content.as_array().into_iter().flatten() {
        match b["type"].as_str().unwrap_or("") {
            "text" => out.push(b["text"].as_str().unwrap_or("").to_string()),
            "image" => out.push("[image]".into()),
            "tool_use" => {
                let input = b["input"].to_string();
                let (input, cut) = clip(&input, if full { 600 } else { 200 });
                out.push(format!("[tool {}] {input}{}", b["name"].as_str().unwrap_or("?"), if cut { "…" } else { "" }));
            }
            "tool_result" => {
                let text: Vec<&str> =
                    b["content"].as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()).collect();
                let text = text.join("\n");
                let (text, cut) = clip(&text, RESULT_CHARS);
                let err = if b["is_error"].as_bool().unwrap_or(false) { " error" } else { "" };
                out.push(format!("[result{err}] {text}{}", if cut { "…" } else { "" }));
            }
            _ => {}
        }
    }
    out.join("\n")
}

/// A window of `text` around the first query word it contains.
fn snippet(text: &str, words: &[String]) -> String {
    let flat = one_line(text);
    let lower = flat.to_lowercase();
    let chars: Vec<char> = flat.chars().collect();
    let at = words
        .iter()
        .filter_map(|w| lower.find(&w.to_lowercase()))
        .min()
        .map(|byte| lower[..byte].chars().count())
        .unwrap_or(0)
        .min(chars.len());
    let start = at.saturating_sub(SNIPPET_CHARS / 3);
    let end = (start + SNIPPET_CHARS).min(chars.len());
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        chars[start..end].iter().collect::<String>(),
        if end < chars.len() { "…" } else { "" }
    )
}

pub struct Snippet {
    pub message_id: i64,
    pub role: String,
    pub text: String,
}

pub struct SessionHit {
    pub id: Uuid,
    pub title: String,
    pub kind: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    /// Matching messages seen, and the most query words any of them contains.
    pub matches: usize,
    pub best: i64,
    pub snippets: Vec<Snippet>,
}

pub fn query_words(query: &str) -> Vec<String> {
    query.split_whitespace().take(MAX_WORDS).map(str::to_string).collect()
}

/// Sessions of `agent` whose messages contain the query's words, best first.
pub async fn search(
    st: &AppState,
    agent: Uuid,
    query: &str,
    exclude: Option<Uuid>,
    limit: usize,
) -> Result<Vec<SessionHit>, String> {
    let words = query_words(query);
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let patterns: Vec<String> = words
        .iter()
        .map(|w| format!("%{}%", w.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")))
        .collect();
    // One ILIKE per word, ORed, so the trigram index can serve each.
    let any = (0..patterns.len()).map(|i| format!("m.search_text ILIKE ${}", i + 5)).collect::<Vec<_>>().join(" OR ");
    let sql = format!(
        "SELECT m.session_id, m.id, m.role, m.content, s.title, s.kind, s.created_at, score FROM (
            SELECT m.*, (SELECT COUNT(*) FROM unnest($2::text[]) p WHERE m.search_text ILIKE p) AS score
            FROM messages m JOIN sessions s ON s.id = m.session_id
            WHERE s.agent_id = $1 AND ($3::uuid IS NULL OR s.id <> $3) AND ({any})
         ) m JOIN sessions s ON s.id = m.session_id
         ORDER BY score DESC, m.id DESC LIMIT $4"
    );
    let mut q =
        sqlx::query_as::<_, (Uuid, i64, String, Value, String, String, chrono::DateTime<chrono::Utc>, i64)>(&sql)
            .bind(agent)
            .bind(&patterns)
            .bind(exclude)
            .bind(SCAN);
    for p in &patterns {
        q = q.bind(p);
    }
    let rows = q.fetch_all(&st.db).await.map_err(|e| e.to_string())?;
    let mut hits: Vec<SessionHit> = Vec::new();
    for (sid, mid, role, content, title, kind, created_at, score) in rows {
        let i = match hits.iter().position(|h| h.id == sid) {
            Some(i) => i,
            None => {
                hits.push(SessionHit {
                    id: sid,
                    title,
                    kind,
                    created_at,
                    matches: 0,
                    best: score,
                    snippets: Vec::new(),
                });
                hits.len() - 1
            }
        };
        let h = &mut hits[i];
        h.matches += 1;
        if h.snippets.len() < SNIPPETS {
            h.snippets.push(Snippet { message_id: mid, role, text: snippet(&message_text(&content, false), &words) });
        }
    }
    // Rows came best message first; rank sessions by their best message, then by how many matched.
    hits.sort_by(|a, b| b.best.cmp(&a.best).then(b.matches.cmp(&a.matches)));
    hits.truncate(limit);
    Ok(hits)
}

async fn list(st: &AppState, agent: Uuid, current: Uuid, offset: i64) -> Result<String, String> {
    let rows: Vec<(Uuid, String, String, String, chrono::DateTime<chrono::Utc>, i64)> = sqlx::query_as(
        "SELECT s.id, s.title, s.kind, s.status, s.created_at, (SELECT COUNT(*) FROM messages m WHERE m.session_id = s.id)
         FROM sessions s WHERE s.agent_id = $1 AND s.id <> $2 ORDER BY s.created_at DESC LIMIT $3 OFFSET $4",
    )
    .bind(agent)
    .bind(current)
    .bind(LIST_PAGE)
    .bind(offset)
    .fetch_all(&st.db)
    .await
    .map_err(|e| e.to_string())?;
    if rows.is_empty() {
        return Ok(if offset == 0 { "No earlier sessions.".into() } else { "No more sessions.".into() });
    }
    let mut out: Vec<String> = rows
        .iter()
        .map(|(id, title, kind, status, at, n)| {
            let title = if title.is_empty() { "(untitled)" } else { title.as_str() };
            format!("{id} · {} · {kind} · {status} · {n} messages · {title}", at.format("%Y-%m-%d %H:%M"))
        })
        .collect();
    if rows.len() as i64 == LIST_PAGE {
        out.push(format!("… list with offset {} for older sessions", offset + LIST_PAGE));
    }
    Ok(out.join("\n"))
}

async fn read(st: &AppState, agent: Uuid, session: Uuid, offset: i64) -> Result<String, String> {
    let meta: Option<(String, String, String, chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>, i64)> =
        sqlx::query_as(
            "SELECT title, kind, status, created_at, updated_at, (SELECT COUNT(*) FROM messages m WHERE m.session_id = s.id)
             FROM sessions s WHERE id = $1 AND agent_id = $2",
        )
        .bind(session)
        .bind(agent)
        .fetch_optional(&st.db)
        .await
        .map_err(|e| e.to_string())?;
    let (title, kind, status, created, updated, total) = meta.ok_or("no session of yours has that id")?;
    let rows: Vec<(i64, String, Value, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT id, role, content, created_at FROM messages WHERE session_id = $1 ORDER BY id LIMIT $2 OFFSET $3",
    )
    .bind(session)
    .bind(READ_PAGE)
    .bind(offset)
    .fetch_all(&st.db)
    .await
    .map_err(|e| e.to_string())?;
    let mut out = format!(
        "# {} · {kind} · {status}\n{} – {} · {total} messages\n",
        if title.is_empty() { "(untitled)" } else { title.as_str() },
        created.format("%Y-%m-%d %H:%M"),
        updated.format("%Y-%m-%d %H:%M"),
    );
    let mut shown = 0;
    for (id, role, content, at) in &rows {
        let text = message_text(content, true);
        let (text, cut) = clip(&text, MESSAGE_CHARS);
        let entry = format!("\n[{role} #{id} {}]\n{text}{}\n", at.format("%H:%M"), if cut { "…" } else { "" });
        if out.len() + entry.len() > PAGE_CHARS && shown > 0 {
            break;
        }
        out.push_str(&entry);
        shown += 1;
    }
    let next = offset + shown;
    if next < total {
        out.push_str(&format!("\n… {} more messages; read with offset {next}", total - next));
    }
    Ok(out)
}

pub async fn run(st: &AppState, agent: &AgentRow, session: Uuid, args: &Value) -> Result<VmOutput, String> {
    match args["action"].as_str().unwrap_or("") {
        "search" => {
            let query = args["query"].as_str().map(str::trim).filter(|q| !q.is_empty()).ok_or("query is required")?;
            let limit = args["limit"].as_u64().unwrap_or(5).clamp(1, 20) as usize;
            let hits = search(st, agent.id, query, Some(session), limit).await?;
            if hits.is_empty() {
                return Ok(VmOutput::text(
                    "No earlier session contains those words. Try other words, or list sessions.",
                ));
            }
            let mut out = String::new();
            for h in hits {
                out.push_str(&format!(
                    "{} · {} · {} · {} matching messages · {}\n",
                    h.id,
                    h.created_at.format("%Y-%m-%d"),
                    h.kind,
                    h.matches,
                    if h.title.is_empty() { "(untitled)" } else { h.title.as_str() }
                ));
                for s in h.snippets {
                    out.push_str(&format!("  [{} #{}] {}\n", s.role, s.message_id, s.text));
                }
            }
            Ok(VmOutput::text(out.trim_end().to_string()))
        }
        "list" => Ok(VmOutput::text(list(st, agent.id, session, args["offset"].as_i64().unwrap_or(0).max(0)).await?)),
        "read" => {
            let id = match args["session_id"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                Some(id) => Uuid::parse_str(id).map_err(|_| format!("{id:?} is not a session id"))?,
                None => session,
            };
            Ok(VmOutput::text(read(st, agent.id, id, args["offset"].as_i64().unwrap_or(0).max(0)).await?))
        }
        o => Err(format!("unknown action {o:?}; use search, list or read")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_center_on_the_first_match() {
        let text = format!("{} deploy to Railway {}", "a ".repeat(200), "b ".repeat(200));
        let s = snippet(&text, &["railway".into()]);
        assert!(s.contains("Railway"));
        assert!(s.starts_with('…') && s.ends_with('…'));
        assert_eq!(snippet("짧은 한국어 배포 메시지", &["배포".into()]), "짧은 한국어 배포 메시지");
    }

    #[test]
    fn message_text_shortens_tool_results() {
        let content = json!([
            { "type": "text", "text": "hi" },
            { "type": "tool_use", "id": "1", "name": "bash", "input": { "command": "ls" } },
            { "type": "tool_result", "tool_use_id": "1", "is_error": true, "content": [{ "type": "text", "text": "x".repeat(900) }] }
        ]);
        let t = message_text(&content, true);
        assert!(t.starts_with("hi\n[tool bash] {\"command\":\"ls\"}\n[result error] "));
        assert!(t.ends_with('…'));
    }
}
