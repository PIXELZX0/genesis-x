//! Artifacts (tool group `artifacts`): pages, documents, diagrams and code an agent
//! makes with the `artifact` tool. People see them beside the chat, step through their
//! versions, and share them with the organization or with anyone who has the link
//! (`api::artifacts`).
//!
//! Every kind is shown as an HTML document of its own (`render`), served with a
//! `sandbox` content security policy, so its scripts run in an opaque origin that
//! cannot reach the panel, its API or anyone's sign-in.
use crate::state::AppState;
use gx_llm::ToolSpec;
use gx_proto::vm::VmOutput;
use serde_json::{json, Value};
use uuid::Uuid;

pub const TOOL: &str = "artifact";
pub const KINDS: &[&str] = &["html", "markdown", "svg", "mermaid", "react", "code"];
/// The most one version may hold.
pub const MAX_CONTENT: usize = 1 << 20;
const MAX_TITLE: usize = 120;
const MAX_SLUG: usize = 64;
const MAX_LANGUAGE: usize = 32;
/// Artifacts one session may make, and versions one artifact may have.
const MAX_PER_SESSION: i64 = 50;
const MAX_VERSIONS: i32 = 300;

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: TOOL.into(),
        description: "Make a page, document, diagram or program the person sees beside the chat, as an artifact they can keep, download and share. Use it for substantial, self-contained work they will look at or reuse: an HTML page, dashboard or small app; a React component; a Markdown document longer than a few paragraphs (a report, a plan, a guide); an SVG picture; a Mermaid diagram; a whole program or script. Do not use it for short answers, explanations or small snippets: those belong in your reply.\n\nActions:\n- create: id (a short name of your own, like `q3-dashboard`), type, title and content.\n- update: id, old_str and new_str. Replaces one exact string, which must occur exactly once. Use it for small changes.\n- rewrite: id and the whole new content (title and type may change too). Use it when much changes.\n- view: id. Returns the current content, for instance after the conversation was compacted.\n\nEvery create, update and rewrite makes a new version; the person can go back to earlier ones. Change an artifact instead of making a new one when they ask for changes. After making one, say in a sentence or two what it is; do not repeat its content in your reply.\n\nTypes:\n- html: a whole page (HTML, CSS and JavaScript in one file).\n- react: one component as the default export, in JSX or TSX. `import { useState } from 'react'`; other packages import by bare name and load from esm.sh (lucide-react, recharts, d3, ...). Tailwind classes work.\n- markdown, svg (one <svg> element), mermaid (the diagram source only), code (with language).\n\nPages run in a sandbox: they cannot reach this platform, your computers or the internet, except scripts, styles and fonts from cdnjs.cloudflare.com, cdn.jsdelivr.net, unpkg.com, esm.sh, cdn.tailwindcss.com and Google Fonts. Put the data in the page itself. Images may come from https URLs or data: URLs.".into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["create", "update", "rewrite", "view"] },
                "id": { "type": "string", "description": "Your name for the artifact in this conversation: lowercase letters, digits and '-'." },
                "type": { "type": "string", "enum": KINDS },
                "title": { "type": "string", "description": "A short title the person sees." },
                "language": { "type": "string", "description": "For type code: the language, such as python or rust." },
                "content": { "type": "string", "description": "create, rewrite: the whole content." },
                "old_str": { "type": "string", "description": "update: the exact text to replace." },
                "new_str": { "type": "string", "description": "update: what replaces it." }
            },
            "required": ["action", "id"],
            "additionalProperties": false
        }),
    }
}

fn arg<'a>(args: &'a Value, k: &str) -> Option<&'a str> {
    args.get(k).and_then(Value::as_str)
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max - 1).collect::<String>() + "…"
    }
}

pub fn check_slug(s: &str) -> Result<String, String> {
    let s = s.trim().to_ascii_lowercase();
    if s.is_empty() || s.len() > MAX_SLUG || !s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(format!(
            "id {s:?} is not valid: use up to {MAX_SLUG} lowercase letters, digits and '-', like q3-dashboard"
        ));
    }
    Ok(s)
}

fn check_kind(k: Option<&str>) -> Result<String, String> {
    let k = k.map(str::trim).unwrap_or("");
    if k.is_empty() {
        return Err(format!("type is required: one of {}", KINDS.join(", ")));
    }
    // A few names models reach for.
    let k = match k.to_ascii_lowercase().as_str() {
        "md" | "text/markdown" => "markdown".to_string(),
        "jsx" | "tsx" | "application/vnd.ant.react" => "react".into(),
        "text/html" => "html".into(),
        "image/svg+xml" => "svg".into(),
        "application/vnd.ant.mermaid" => "mermaid".into(),
        "application/vnd.ant.code" => "code".into(),
        other => other.to_string(),
    };
    if !KINDS.contains(&k.as_str()) {
        return Err(format!("type {k:?} is not one of {}", KINDS.join(", ")));
    }
    Ok(k)
}

fn check_content(kind: &str, content: &str) -> Result<(), String> {
    if content.trim().is_empty() {
        return Err("content is empty".into());
    }
    if content.len() > MAX_CONTENT {
        return Err(format!(
            "content is {} KB; an artifact holds at most {} KB. Make it smaller, or send a file instead",
            content.len() / 1024,
            MAX_CONTENT / 1024
        ));
    }
    if kind == "svg" && !content.contains("<svg") {
        return Err("an svg artifact is one <svg> element".into());
    }
    Ok(())
}

/// Replace `old` once in `text`; it must occur exactly once.
pub fn replace_once(text: &str, old: &str, new: &str) -> Result<String, String> {
    if old.is_empty() {
        return Err("old_str is empty: give the exact text to replace".into());
    }
    match text.matches(old).count() {
        0 => Err("old_str was not found in the artifact. View it to see its current content, then try again".into()),
        1 => Ok(text.replacen(old, new, 1)),
        n => Err(format!("old_str occurs {n} times; include more of the text around it so it occurs once")),
    }
}

struct Current {
    id: Uuid,
    version: i32,
    title: String,
    kind: String,
    language: Option<String>,
    content: String,
}

async fn current(st: &AppState, session: Uuid, slug: &str) -> Result<Option<Current>, String> {
    let row: Option<(Uuid, i32, String, String, Option<String>, String)> = sqlx::query_as(
        "SELECT a.id, a.version, a.title, a.kind, a.language, v.content FROM artifacts a
         JOIN artifact_versions v ON v.artifact_id = a.id AND v.version = a.version
         WHERE a.session_id = $1 AND a.slug = $2",
    )
    .bind(session)
    .bind(slug)
    .fetch_optional(&st.db)
    .await
    .map_err(|e| format!("could not read the artifact: {e}"))?;
    Ok(row.map(|(id, version, title, kind, language, content)| Current { id, version, title, kind, language, content }))
}

fn out(text: String, data: Value) -> VmOutput {
    VmOutput { text, images: vec![], is_error: false, data: Some(data) }
}

pub fn label(kind: &str, language: Option<&str>) -> String {
    match kind {
        "html" => "HTML".into(),
        "markdown" => "Markdown".into(),
        "svg" => "SVG".into(),
        "mermaid" => "Mermaid".into(),
        "react" => "React".into(),
        _ => language.filter(|l| !l.is_empty()).map(str::to_string).unwrap_or_else(|| "Code".into()),
    }
}

/// Run one `artifact` call.
pub async fn run(
    st: &AppState,
    agent: (Uuid, Uuid, &str),
    session: Uuid,
    call: &str,
    args: &Value,
) -> Result<VmOutput, String> {
    let (org, agent_id, agent_name) = agent;
    let action = arg(args, "action").unwrap_or("");
    let slug = check_slug(arg(args, "id").unwrap_or(""))?;
    let cur = current(st, session, &slug).await?;
    let (title, kind, language, content) = match action {
        "view" => {
            let c = cur.ok_or_else(|| format!("there is no artifact {slug:?} in this conversation"))?;
            let text = format!(
                "{} · {} · version {}\n\n{}",
                c.title,
                label(&c.kind, c.language.as_deref()),
                c.version,
                c.content
            );
            return Ok(out(text, json!({ "artifact_id": c.id, "version": c.version })));
        }
        "create" => {
            if cur.is_some() {
                return Err(format!(
                    "there is already an artifact {slug:?} here: change it with update or rewrite, or pick another id"
                ));
            }
            let kind = check_kind(arg(args, "type"))?;
            let title = clip(arg(args, "title").unwrap_or(""), MAX_TITLE);
            if title.is_empty() {
                return Err("title is required".into());
            }
            let content = arg(args, "content").unwrap_or("").to_string();
            (title, kind, arg(args, "language"), content)
        }
        "update" | "rewrite" => {
            let c = cur
                .as_ref()
                .ok_or_else(|| format!("there is no artifact {slug:?} in this conversation; create it first"))?;
            let kind = match arg(args, "type") {
                Some(k) if action == "rewrite" => check_kind(Some(k))?,
                _ => c.kind.clone(),
            };
            let title =
                arg(args, "title").map(|t| clip(t, MAX_TITLE)).filter(|t| !t.is_empty()).unwrap_or(c.title.clone());
            let content = if action == "update" {
                replace_once(&c.content, arg(args, "old_str").unwrap_or(""), arg(args, "new_str").unwrap_or(""))?
            } else {
                arg(args, "content").unwrap_or("").to_string()
            };
            (title, kind, arg(args, "language").or(c.language.as_deref()), content)
        }
        "" => return Err("action is required: create, update, rewrite or view".into()),
        a => return Err(format!("unknown action {a:?}: create, update, rewrite or view")),
    };
    check_content(&kind, &content)?;
    let language = if kind == "code" {
        language.map(|l| clip(&l.to_ascii_lowercase(), MAX_LANGUAGE)).filter(|l| !l.is_empty())
    } else {
        None
    };
    let db = |e: sqlx::Error| format!("could not save the artifact: {e}");
    let mut tx = st.db.begin().await.map_err(db)?;
    let (id, version) = match &cur {
        None => {
            let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM artifacts WHERE session_id = $1")
                .bind(session)
                .fetch_one(&mut *tx)
                .await
                .map_err(db)?;
            if n >= MAX_PER_SESSION {
                return Err(format!(
                    "this conversation has {n} artifacts, the most it may have; change one of them instead"
                ));
            }
            let id = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO artifacts (id, org_id, agent_id, agent_name, session_id, owner_id, slug, title, kind, language)
                 SELECT $1, $2, $3, $4, $5, s.created_by, $6, $7, $8, $9 FROM sessions s WHERE s.id = $5",
            )
            .bind(id)
            .bind(org)
            .bind(agent_id)
            .bind(agent_name)
            .bind(session)
            .bind(&slug)
            .bind(&title)
            .bind(&kind)
            .bind(&language)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            (id, 1)
        }
        Some(c) => {
            if c.version >= MAX_VERSIONS {
                return Err(format!(
                    "{slug:?} has {MAX_VERSIONS} versions, the most one may have; create a new artifact"
                ));
            }
            if c.content == content && c.title == title && c.kind == kind && c.language == language {
                return Ok(out(
                    format!("Nothing changed: {slug:?} is still version {}.", c.version),
                    json!({ "artifact_id": c.id, "version": c.version }),
                ));
            }
            let v = c.version + 1;
            sqlx::query("UPDATE artifacts SET version = $2, title = $3, kind = $4, language = $5, updated_at = now() WHERE id = $1")
                .bind(c.id)
                .bind(v)
                .bind(&title)
                .bind(&kind)
                .bind(&language)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            (c.id, v)
        }
    };
    sqlx::query(
        "INSERT INTO artifact_versions (artifact_id, version, title, kind, language, content, action, tool_call_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(version)
    .bind(&title)
    .bind(&kind)
    .bind(&language)
    .bind(super::pg_text(&content))
    .bind(action)
    .bind(call)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    let card =
        json!({ "id": id, "slug": slug, "title": title, "kind": kind, "language": language, "version": version });
    st.runtime.emit(session, json!({ "type": "artifact", "artifact": card }));
    let what = if version == 1 { "Created" } else { "Saved" };
    let link = format!("{}/artifacts/{id}", st.cfg.public_url.trim_end_matches('/'));
    Ok(out(
        format!(
            "{what} {slug:?} ({}), version {version}. The person sees it beside the chat; do not repeat its content in your reply. Its page in Genesis X, for a reply outside the panel: {link}",
            label(&kind, language.as_deref())
        ),
        json!({ "artifact_id": id, "version": version, "title": title, "kind": kind }),
    ))
}

// ------------------------------------------------------------------ rendering

/// The content security policy of a rendered artifact: a sandbox (an opaque origin, so
/// nothing it runs reaches this server as the person), scripts and styles only from a
/// few public CDNs, and no requests anywhere else.
pub const DOCUMENT_CSP: &str = "sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-modals allow-downloads; \
default-src 'none'; \
script-src 'unsafe-inline' 'unsafe-eval' blob: https://cdnjs.cloudflare.com https://cdn.jsdelivr.net https://unpkg.com https://esm.sh https://cdn.tailwindcss.com; \
style-src 'unsafe-inline' https://cdnjs.cloudflare.com https://cdn.jsdelivr.net https://unpkg.com https://esm.sh https://fonts.googleapis.com; \
font-src data: https://fonts.gstatic.com https://cdnjs.cloudflare.com https://cdn.jsdelivr.net https://unpkg.com; \
img-src data: blob: https:; media-src data: blob: https:; \
connect-src https://esm.sh https://cdn.jsdelivr.net https://unpkg.com https://cdnjs.cloudflare.com; \
worker-src blob:; frame-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'";

pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 16);
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

/// A JSON string that is safe inside a `<script>` element.
fn script_json(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default().replace("</", "<\\/").replace("<!--", "<\\!--")
}

const BASE_STYLE: &str = "*,*::before,*::after{box-sizing:border-box}html{color-scheme:light}body{margin:0;font:15px/1.6 ui-sans-serif,system-ui,-apple-system,'Segoe UI',sans-serif;color:#171717;background:#fff}";

fn page(title: &str, head: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"robots\" content=\"noindex\"><title>{}</title><style>{BASE_STYLE}</style>{head}</head><body>{body}</body></html>",
        escape(title)
    )
}

fn markdown_html(src: &str) -> String {
    use pulldown_cmark::{html, Options, Parser};
    let opts =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_FOOTNOTES;
    let mut out = String::new();
    html::push_html(&mut out, Parser::new_ext(src, opts));
    out
}

/// Documents and pictures run no code: raw HTML in Markdown or a script in an SVG
/// stays inert. Added to the served policy, so it only narrows it.
const NO_SCRIPT: &str = "<meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'none'\">";

const MARKDOWN_STYLE: &str = "<style>main{max-width:760px;margin:0 auto;padding:40px 28px 64px}h1,h2,h3,h4{line-height:1.25;margin:1.6em 0 .6em}h1{font-size:2em;margin-top:0}h2{font-size:1.45em;padding-bottom:.3em;border-bottom:1px solid #e5e5e5}h3{font-size:1.2em}p,ul,ol,table,pre,blockquote{margin:0 0 1em}a{color:#2563eb}code{font:13px/1.5 ui-monospace,SFMono-Regular,Menlo,monospace;background:#f4f4f5;padding:.15em .35em;border-radius:4px}pre{background:#f4f4f5;padding:14px 16px;border-radius:8px;overflow:auto}pre code{background:none;padding:0}blockquote{border-left:3px solid #d4d4d4;padding-left:14px;color:#525252}table{border-collapse:collapse;display:block;overflow:auto}th,td{border:1px solid #e5e5e5;padding:6px 12px;text-align:left}th{background:#fafafa}img{max-width:100%}hr{border:0;border-top:1px solid #e5e5e5;margin:2em 0}li input{margin-right:.5em}</style>";

const CODE_STYLE: &str = "<style>body{background:#fafafa}pre{margin:0;padding:20px 0;font:13px/1.6 ui-monospace,SFMono-Regular,Menlo,monospace;counter-reset:l;overflow:auto}pre span{display:block;padding:0 20px 0 0;white-space:pre}pre span::before{counter-increment:l;content:counter(l);display:inline-block;width:3.2em;padding-right:1.2em;text-align:right;color:#a3a3a3;user-select:none}</style>";

/// Babel turns the component into a module; bare imports other than React load from
/// esm.sh, built against the same React.
const REACT_RUNNER: &str = r#"<script type="importmap">{"imports":{"react":"https://esm.sh/react@18.3.1","react/":"https://esm.sh/react@18.3.1/","react-dom":"https://esm.sh/react-dom@18.3.1","react-dom/":"https://esm.sh/react-dom@18.3.1/"}}</script>
<script src="https://cdn.tailwindcss.com"></script>
<script src="https://unpkg.com/@babel/standalone@7.26.4/babel.min.js"></script>
<style>#gx-error{white-space:pre-wrap;font:13px/1.5 ui-monospace,Menlo,monospace;color:#b91c1c;padding:20px;margin:0}</style>"#;

const REACT_BOOT: &str = r#"<script type="module">
const fail = (e) => { const p = document.getElementById('gx-error'); p.textContent = String(e && e.stack || e); p.hidden = false };
try {
  const out = Babel.transform(SOURCE, { filename: 'artifact.tsx', presets: [['typescript', { isTSX: true, allExtensions: true }], ['react', { runtime: 'automatic' }]] }).code;
  const bare = (s) => !/^(react|react-dom)(\/|$)/.test(s) && !/^(\.|\/|https?:)/.test(s);
  const code = out.replace(/(\bfrom\s*|\bimport\s*\(\s*|\bimport\s+)(['"])([^'"]+)\2/g, (m, a, q, s) => bare(s) ? a + q + 'https://esm.sh/' + s + (s.includes('?') ? '&' : '?') + 'external=react,react-dom' + q : m);
  const mod = await import(URL.createObjectURL(new Blob([code], { type: 'text/javascript' })));
  const App = mod.default || Object.values(mod).find((v) => typeof v === 'function');
  if (!App) throw new Error('The component has no default export.');
  const [{ createElement }, { createRoot }] = await Promise.all([import('react'), import('react-dom/client')]);
  createRoot(document.getElementById('root')).render(createElement(App));
} catch (e) { fail(e) }
window.addEventListener('error', (e) => fail(e.error || e.message));
</script>"#;

/// The artifact as a document of its own.
pub fn render(kind: &str, language: Option<&str>, title: &str, content: &str) -> String {
    match kind {
        "html" => {
            let head = content.trim_start().get(..15).unwrap_or("").to_ascii_lowercase();
            if head.starts_with("<!doctype") || head.starts_with("<html") {
                content.to_string()
            } else {
                // A fragment gets the room a page would give itself.
                page(title, "<style>body{padding:24px 28px}</style>", content)
            }
        }
        "markdown" => {
            page(title, &format!("{NO_SCRIPT}{MARKDOWN_STYLE}"), &format!("<main>{}</main>", markdown_html(content)))
        }
        "svg" => page(
            title,
            &format!("{NO_SCRIPT}<style>body{{min-height:100vh;display:flex;align-items:center;justify-content:center;padding:16px}}body>svg{{max-width:100%;height:auto}}</style>"),
            content,
        ),
        "mermaid" => page(
            title,
            "<style>body{min-height:100vh;display:flex;align-items:center;justify-content:center;padding:24px}.mermaid{margin:0;width:100%;display:flex;justify-content:center}</style>",
            &format!(
                "<pre class=\"mermaid\">{}</pre><script type=\"module\">import mermaid from 'https://cdn.jsdelivr.net/npm/mermaid@11.4.1/dist/mermaid.esm.min.mjs';mermaid.initialize({{startOnLoad:true,theme:'neutral',securityLevel:'strict'}});</script>",
                escape(content)
            ),
        ),
        "react" => page(
            title,
            REACT_RUNNER,
            &format!(
                "<div id=\"root\"></div><pre id=\"gx-error\" hidden></pre><script>window.SOURCE = {};</script>{}",
                script_json(content),
                REACT_BOOT.replace("SOURCE", "window.SOURCE")
            ),
        ),
        _ => {
            let lines: String = content.lines().map(|l| format!("<span>{}</span>", escape(l))).collect();
            let lang = language.map(|l| format!(" data-language=\"{}\"", escape(l))).unwrap_or_default();
            page(title, &format!("{NO_SCRIPT}{CODE_STYLE}"), &format!("<pre{lang}>{lines}</pre>"))
        }
    }
}

/// The file name and type a download of the source gets.
pub fn file_name(title: &str, kind: &str, language: Option<&str>) -> (String, &'static str) {
    let ext = match kind {
        "html" => "html",
        "markdown" => "md",
        "svg" => "svg",
        "mermaid" => "mmd",
        "react" => "jsx",
        _ => match language.unwrap_or("") {
            "python" | "py" => "py",
            "rust" | "rs" => "rs",
            "javascript" | "js" => "js",
            "typescript" | "ts" => "ts",
            "tsx" => "tsx",
            "go" | "golang" => "go",
            "java" => "java",
            "kotlin" => "kt",
            "swift" => "swift",
            "c" => "c",
            "cpp" | "c++" => "cpp",
            "csharp" | "c#" | "cs" => "cs",
            "ruby" | "rb" => "rb",
            "php" => "php",
            "shell" | "bash" | "sh" | "zsh" => "sh",
            "sql" => "sql",
            "json" => "json",
            "yaml" | "yml" => "yaml",
            "toml" => "toml",
            "css" => "css",
            "html" => "html",
            "r" => "r",
            "lua" => "lua",
            "dart" => "dart",
            _ => "txt",
        },
    };
    let media = match ext {
        "html" => "text/html; charset=utf-8",
        "svg" => "image/svg+xml",
        "md" => "text/markdown; charset=utf-8",
        "json" => "application/json",
        _ => "text/plain; charset=utf-8",
    };
    let stem: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-");
    let stem = if stem.is_empty() { "artifact".to_string() } else { stem.chars().take(80).collect() };
    (format!("{stem}.{ext}"), media)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(check_slug(" Q3-Dashboard ").unwrap(), "q3-dashboard");
        assert!(check_slug("").is_err());
        assert!(check_slug("a b").is_err());
        assert!(check_slug("../x").is_err());
        assert!(check_slug(&"a".repeat(65)).is_err());
    }

    #[test]
    fn kinds() {
        assert_eq!(check_kind(Some("MD")).unwrap(), "markdown");
        assert_eq!(check_kind(Some("application/vnd.ant.react")).unwrap(), "react");
        assert_eq!(check_kind(Some("html")).unwrap(), "html");
        assert!(check_kind(Some("pdf")).is_err());
        assert!(check_kind(None).is_err());
    }

    #[test]
    fn replaces_exactly_once() {
        assert_eq!(replace_once("a b c", "b", "x").unwrap(), "a x c");
        assert!(replace_once("a b b", "b", "x").unwrap_err().contains("2 times"));
        assert!(replace_once("a", "z", "x").is_err());
        assert!(replace_once("a", "", "x").is_err());
    }

    #[test]
    fn content_limits() {
        assert!(check_content("html", " ").is_err());
        assert!(check_content("svg", "<div/>").is_err());
        assert!(check_content("svg", "<svg viewBox='0 0 1 1'/>").is_ok());
        assert!(check_content("code", &"x".repeat(MAX_CONTENT + 1)).is_err());
    }

    #[test]
    fn renders_each_kind() {
        let full = "<!DOCTYPE html><html><body>hi</body></html>";
        assert_eq!(render("html", None, "t", full), full);
        let frag = render("html", None, "A <b>", "<p>hi</p>");
        assert!(frag.contains("<title>A &lt;b&gt;</title>") && frag.contains("<p>hi</p>"));
        let md = render("markdown", None, "t", "# Hi\n\n| a | b |\n|---|---|\n| 1 | 2 |");
        assert!(md.contains("<h1>Hi</h1>") && md.contains("<table>"));
        for kind in ["markdown", "svg", "code"] {
            assert!(render(kind, None, "t", "<svg></svg>").contains(NO_SCRIPT), "{kind} runs no script");
        }
        assert!(!render("html", None, "t", "<p>x</p>").contains(NO_SCRIPT));
        let mm = render("mermaid", None, "t", "graph TD; A-->B</pre><script>x</script>");
        assert!(mm.contains("A--&gt;B&lt;/pre&gt;&lt;script&gt;"));
        let code = render("code", Some("python"), "t", "print('<x>')\nx = 1");
        assert!(code.contains("<span>print(&#39;&lt;x&gt;&#39;)</span><span>x = 1</span>"));
        let react = render("react", None, "t", "export default () => <p>a</p></script><script>alert(1)</script>");
        assert!(!react.contains("</script><script>alert(1)"), "the source cannot end its script element");
        assert!(react.contains("<\\/script>"));
    }

    #[test]
    fn file_names() {
        assert_eq!(
            file_name("Q3 revenue: by region", "html", None),
            ("Q3-revenue-by-region.html".into(), "text/html; charset=utf-8")
        );
        assert_eq!(file_name("churn", "code", Some("python")).0, "churn.py");
        assert_eq!(file_name("???", "markdown", None).0, "artifact.md");
    }
}
