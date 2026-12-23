//! Tool result compression. Long command output, pages and API replies are what fills a
//! context window first, so the model is sent a compressed copy of them. The stored
//! message keeps the whole result: people see it in the chat, and the agent can read the
//! parts left out with `tool_output`.
//!
//! Two steps, for results of [`MIN`] bytes or more:
//! 1. [`clean`] removes what carries no information: terminal colours, progress bars
//!    drawn over themselves, trailing spaces, repeated lines and the layout of JSON.
//! 2. [`shorten`] cuts the middle out of what is still over [`MAX`] bytes, keeping the
//!    lines in it that report errors.
//!
//! Only output that is read once is compressed (see [`compressible`]). Files the agent
//! opens to edit, skills, mail and answers of other agents always arrive whole.
//!
//! The compressed copy depends on nothing but the message itself, so a result reads the
//! same in every request and the provider's prompt cache keeps matching.
use super::compact;
use crate::state::AppState;
use gx_llm::{ContentBlock, Message, ToolResultPart, ToolSpec};
use gx_proto::vm::VmOutput;
use regex::Regex;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::OnceLock,
};
use uuid::Uuid;

pub const TOOL: &str = "tool_output";

/// Results shorter than this are sent as they are.
const MIN: usize = 2_000;
/// Results that are longer than this once cleaned lose their middle (about 4k tokens).
const MAX: usize = 16_000;
/// Bytes kept at the start and at the end, and of error lines from the part between.
const HEAD: usize = 5_000;
const TAIL: usize = 6_000;
const ERRORS: usize = 2_000;
/// Bytes shown of one error line or match.
const LINE: usize = 300;
/// Bytes one `tool_output` call returns.
const PAGE: usize = 12_000;

/// Turns the messages of a run into what the model sees, one after the other, and
/// remembers how much that saved.
#[derive(Default)]
pub struct Squeezer {
    on: bool,
    /// Calls seen whose results may be compressed.
    calls: HashSet<String>,
    /// Tokens saved, by message.
    saved: HashMap<i64, u64>,
}

impl Squeezer {
    pub fn new(on: bool) -> Self {
        Self { on, ..Self::default() }
    }

    /// Compress the tool results of message `id`. Messages must come in order, so the
    /// calls are known before their results.
    pub fn apply(&mut self, id: i64, m: &mut Message) {
        if !self.on {
            return;
        }
        for (i, b) in m.content.iter_mut().enumerate() {
            match b {
                ContentBlock::ToolUse { id, name, input } => {
                    // Some providers number calls per reply, so an id may come again.
                    if compressible(name, input) {
                        self.calls.insert(id.clone());
                    } else {
                        self.calls.remove(id);
                    }
                }
                ContentBlock::ToolResult { tool_use_id, content, .. } if self.calls.contains(tool_use_id) => {
                    let text = text_of(content);
                    if let Some(short) = squeeze(&text, &format!("{id}.{i}")) {
                        let saved = compact::text_tokens(&text) - compact::text_tokens(&short);
                        *self.saved.entry(id).or_default() += saved;
                        content.retain(|p| !matches!(p, ToolResultPart::Text { .. }));
                        content.insert(0, ToolResultPart::Text { text: short });
                    }
                }
                _ => {}
            }
        }
    }

    /// Tokens saved in the messages the model still sees.
    pub fn saved(&self, history: &[(i64, Message)]) -> u64 {
        history.iter().filter_map(|(id, _)| self.saved.get(id)).sum()
    }
}

/// Whether a call's result is output to look through rather than text to work from.
fn compressible(tool: &str, input: &Value) -> bool {
    match tool {
        "bash" | "script" | "grep" | "glob" => true,
        // Snapshots and what an action changed name the controls to act on next, and are
        // kept short where they are made.
        "browser" => matches!(input["action"].as_str(), Some("get_text" | "eval" | "console" | "network")),
        // Tool lists and schemas are needed whole to write the call.
        "mcp" => {
            let mut words = input["command"].as_str().unwrap_or("").split_whitespace();
            words.find(|w| *w != "mcp").is_some_and(|verb| verb == "call" || verb == "run")
        }
        _ => tool.starts_with("mcp__"),
    }
}

fn text_of(parts: &[ToolResultPart]) -> String {
    let texts: Vec<&str> = parts
        .iter()
        .filter_map(|p| match p {
            ToolResultPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    texts.join("\n")
}

/// The compressed text, or None when there is nothing to gain. `id` is what
/// `tool_output` takes to read the whole result.
fn squeeze(text: &str, id: &str) -> Option<String> {
    if text.len() < MIN {
        return None;
    }
    let out = shorten(clean(text), id);
    (out.len() < text.len()).then_some(out)
}

/// The text without what carries no information.
fn clean(text: &str) -> String {
    if let Some(json) = minify_json(text) {
        return json;
    }
    static ANSI: OnceLock<Regex> = OnceLock::new();
    let ansi = ANSI.get_or_init(|| {
        Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-Z\\-_]").expect("valid")
    });
    let text = ansi.replace_all(text, "");
    let mut out = String::with_capacity(text.len());
    let mut push = |line: &str, times: usize| {
        // Two blank lines still separate; more say nothing.
        let again = format!("[last line repeated {} more times]", times - 1);
        if line.is_empty() {
            out.push_str(&"\n".repeat(times.min(2)));
        } else if line.len().saturating_mul(times - 1) > again.len() + 1 {
            out.push_str(&format!("{line}\n{again}\n"));
        } else {
            out.push_str(&format!("{line}\n").repeat(times));
        }
    };
    let mut run: Option<(&str, usize)> = None;
    for line in text.split('\n') {
        // A carriage return goes back to the start of the line: only what was drawn
        // last is left on a terminal.
        let line = line.trim_end();
        let line = line.rsplit('\r').next().unwrap_or(line);
        run = match run {
            Some((last, n)) if last == line => Some((last, n + 1)),
            Some((last, n)) => {
                push(last, n);
                Some((line, 1))
            }
            None => Some((line, 1)),
        };
    }
    if let Some((last, n)) = run {
        push(last, n);
    }
    out.truncate(out.trim_end().len());
    out
}

/// A JSON document without the spaces and line breaks between its tokens. The text is
/// copied, not written anew, so keys keep their order and numbers their digits.
fn minify_json(text: &str) -> Option<String> {
    let t = text.trim();
    if !t.starts_with(['{', '[']) || serde_json::from_str::<serde::de::IgnoredAny>(t).is_err() {
        return None;
    }
    let mut out = String::from("[JSON, layout removed]\n");
    let (mut quoted, mut escaped) = (false, false);
    for c in t.chars() {
        if quoted {
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
        } else if c.is_ascii_whitespace() {
            continue;
        } else {
            quoted = c == '"';
        }
        out.push(c);
    }
    (out.len() < text.len()).then_some(out)
}

fn floor(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn ceil(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

/// `line`, cut to `max` bytes.
fn clip(line: &str, max: usize) -> String {
    if line.len() <= max {
        return line.to_string();
    }
    format!("{}…", &line[..floor(line, max)])
}

/// Each line with the offset it starts at.
fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.split_inclusive('\n').scan(0, |at, l| {
        let start = *at;
        *at += l.len();
        Some((start, l.trim_end_matches('\n')))
    })
}

/// Cut the middle out of a long text, at line breaks where there are any nearby.
fn shorten(text: String, id: &str) -> String {
    if text.len() <= MAX {
        return text;
    }
    let head = floor(&text, HEAD);
    let head = text[..head].rfind('\n').map(|i| i + 1).filter(|i| *i > HEAD / 2).unwrap_or(head);
    let tail = ceil(&text, text.len() - TAIL);
    let tail = text[tail..].find('\n').map(|i| tail + i + 1).filter(|i| text.len() - i > TAIL / 2).unwrap_or(tail);

    static ERROR: OnceLock<Regex> = OnceLock::new();
    let error = ERROR.get_or_init(|| {
        Regex::new(r"(?i)\b(?:\w*error|failed|failure|fatal|panic|panicked|\w*exception|traceback)\b").expect("valid")
    });
    let mut errors = String::new();
    for (at, line) in lines(&text[head..tail]).filter(|(_, l)| error.is_match(l)) {
        let entry = format!("@{} {}\n", head + at, clip(line.trim_start(), LINE));
        if errors.len() + entry.len() > ERRORS {
            errors.push_str("…\n");
            break;
        }
        errors.push_str(&entry);
    }
    if !errors.is_empty() {
        errors.insert_str(0, "Lines about errors in that part, each with its offset:\n");
    }
    format!(
        "{}\n[… {} of {} bytes left out here to save context. Read on with {TOOL} (id \"{id}\", offset {head}), or give it a pattern to find lines.]\n{errors}\n{}",
        text[..head].trim_end_matches('\n'),
        tail - head,
        text.len(),
        &text[tail..]
    )
}

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: TOOL.into(),
        description: "Read a part of an earlier tool result that was left out to save context; the note in the shortened result says which id and offset to use. \
                      With pattern, returns the lines that match instead, each with its offset. Use it rather than running the command again."
            .into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "The id from the note." },
                "offset": { "type": "integer", "description": "Where to start, in bytes; default 0." },
                "pattern": { "type": "string", "description": "Regular expression, case-insensitive." }
            },
            "required": ["id"],
            "additionalProperties": false
        }),
    }
}

/// `tool_output`: read a result of this session.
pub async fn run(st: &AppState, session: Uuid, args: &Value) -> Result<VmOutput, String> {
    let id = args["id"].as_str().map(str::trim).unwrap_or("");
    let missing = || format!("no tool result {id:?} in this session; use the id from the note in the shortened result");
    let (message, block) = parse_id(id).ok_or_else(missing)?;
    let content: Option<Value> =
        sqlx::query_scalar("SELECT content -> $3::int FROM messages WHERE id = $1 AND session_id = $2")
            .bind(message)
            .bind(session)
            .bind(block)
            .fetch_optional(&st.db)
            .await
            .map_err(|e| e.to_string())?
            .flatten();
    let Some(ContentBlock::ToolResult { content, .. }) = content.and_then(|v| serde_json::from_value(v).ok()) else {
        return Err(missing());
    };
    // Offsets count in the cleaned text, as in the note.
    let text = clean(&text_of(&content));
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    match args["pattern"].as_str().filter(|p| !p.is_empty()) {
        Some(p) => find(&text, p, offset),
        None => page(&text, offset),
    }
    .map(VmOutput::text)
}

fn parse_id(id: &str) -> Option<(i64, i32)> {
    let (message, block) = id.split_once('.')?;
    Some((message.parse().ok()?, block.parse().ok().filter(|b| *b >= 0)?))
}

fn page(text: &str, offset: usize) -> Result<String, String> {
    if offset >= text.len() {
        return Err(format!("the result ends at byte {}", text.len()));
    }
    let start = floor(text, offset);
    let end = floor(text, start + PAGE);
    if end == text.len() {
        return Ok(format!("{}\n[end of the result]", &text[start..]));
    }
    let end = text[start..end].rfind('\n').map(|i| start + i + 1).filter(|e| *e > start + PAGE / 2).unwrap_or(end);
    Ok(format!("{}\n[… {} more bytes; read on with offset {end}]", &text[start..end], text.len() - end))
}

fn find(text: &str, pattern: &str, offset: usize) -> Result<String, String> {
    let re = regex::RegexBuilder::new(pattern)
        .case_insensitive(true)
        .build()
        .map_err(|e| format!("invalid pattern: {e}"))?;
    let mut out = String::new();
    for (at, line) in lines(text) {
        // A long line (JSON is one line) may match many times: show what is around each.
        let mut shown = 0;
        for m in re.find_iter(line) {
            if m.start() < shown || at + m.start() < offset {
                continue;
            }
            let from = if line.len() <= LINE { 0 } else { floor(line, m.start().saturating_sub(LINE / 3)) };
            let part = clip(&line[from..], LINE);
            shown = from + part.len().max(1);
            let entry = format!("@{} {}{part}\n", at + from, if from > 0 { "…" } else { "" });
            if out.len() + entry.len() > PAGE {
                out.push_str(&format!("[… more matches; go on with offset {}, or a narrower pattern]", at + m.start()));
                return Ok(out);
            }
            out.push_str(&entry);
        }
    }
    if out.is_empty() {
        out.push_str("No line matches.");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gx_llm::Role;

    fn call(id: &str, name: &str, input: Value) -> Message {
        Message {
            role: Role::Assistant,
            content: vec![ContentBlock::ToolUse { id: id.into(), name: name.into(), input }],
        }
    }
    fn result(id: &str, text: &str) -> Message {
        Message {
            role: Role::User,
            content: vec![ContentBlock::ToolResult {
                tool_use_id: id.into(),
                content: vec![
                    ToolResultPart::Text { text: text.into() },
                    ToolResultPart::Image { media_type: "image/png".into(), data: "AA".into() },
                ],
                is_error: false,
            }],
        }
    }
    #[test]
    fn what_names_the_controls_to_act_on_stays_whole() {
        for (action, squeezed) in [("get_text", true), ("network", true), ("snapshot", false), ("click", false)] {
            assert_eq!(compressible("browser", &json!({ "action": action })), squeezed, "{action}");
        }
    }

    fn first_text(m: &Message) -> String {
        match &m.content[0] {
            ContentBlock::ToolResult { content, .. } => text_of(content),
            _ => panic!("not a result"),
        }
    }
    fn log(lines: usize) -> String {
        (0..lines).map(|i| format!("step {i}: compiled a module of the program\n")).collect()
    }

    #[test]
    fn clean_removes_noise_and_keeps_the_rest() {
        let t = "\x1b[32mok\x1b[0m\x1b]0;title\x07 done   \r\n 10%\r 50%\r100%\r\n\n\n\n\n  indented\n";
        assert_eq!(clean(t), "ok done\n100%\n\n\n  indented");
        let same = format!("start\n{}end", "waiting for the server\n".repeat(50));
        assert_eq!(clean(&same), "start\nwaiting for the server\n[last line repeated 49 more times]\nend");
        // Not worth a note.
        assert_eq!(clean("}\n}\n}\nx"), "}\n}\n}\nx");
    }

    #[test]
    fn json_loses_its_layout_only() {
        let t = "{\n  \"b\": 1.50,\n  \"a\": \"x  \\\" y \\\\\",\n  \"n\": [ 1, 12345678901234567890123 ]\n                              }\n";
        let out = clean(t);
        assert_eq!(out.split_once('\n').unwrap().1, r#"{"b":1.50,"a":"x  \" y \\","n":[1,12345678901234567890123]}"#);
        assert!(minify_json("[not json]").is_none());
        assert!(minify_json("{}").is_none(), "nothing to gain");
    }

    #[test]
    fn long_output_keeps_both_ends_and_the_errors_between() {
        let t = format!("{}error[E0308]: mismatched types\n{}last line", log(400), log(400));
        let out = squeeze(&t, "7.0").unwrap();
        assert!(out.len() < MAX, "{}", out.len());
        assert!(out.starts_with("step 0:") && out.ends_with("last line"));
        assert!(out.contains("error[E0308]: mismatched types") && out.contains("id \"7.0\""));
        // The offset in the note goes on where the head stopped, and the error's finds it.
        let num = |after: &str| -> usize {
            let rest = &out[out.find(after).unwrap() + after.len()..];
            rest.split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap()
        };
        let whole = clean(&t);
        assert!(whole[num("offset ")..].starts_with("step "));
        assert!(whole[num("\n@")..].starts_with("error[E0308]"));
        assert_eq!(squeeze(&t, "7.0").unwrap(), out, "the same bytes every time");
    }

    #[test]
    fn multibyte_text_without_line_breaks_is_cut_safely() {
        let t = "가나다".repeat(5_000);
        let out = squeeze(&t, "1.0").unwrap();
        assert!(out.len() < MAX);
        let whole = clean(&t);
        for offset in [0, 1, 4_999, whole.len() - 1] {
            page(&whole, offset).unwrap();
        }
        assert!(find(&whole, "나", 0).unwrap().contains("more matches"));
    }

    #[test]
    fn only_output_is_compressed() {
        let long = log(1_000);
        let mut s = Squeezer::new(true);
        let mut h = vec![
            (1, call("a", "bash", json!({ "command": "make" }))),
            (2, result("a", &long)),
            (3, call("b", "read_file", json!({ "path": "x" }))),
            (4, result("b", &long)),
            (5, call("c", "mcp", json!({ "command": "info github create_issue" }))),
            (6, result("c", &long)),
            (7, call("d", "mcp", json!({ "command": "call github list_issues {}" }))),
            (8, result("d", &long)),
            // The same id again, for a tool whose result stays whole.
            (9, call("a", TOOL, json!({ "id": "2.0" }))),
            (10, result("a", &long)),
            (11, call("e", "bash", json!({ "command": "ls" }))),
            (12, result("e", "short")),
        ];
        for (id, m) in &mut h {
            s.apply(*id, m);
        }
        let squeezed: Vec<i64> =
            h.iter().filter(|(id, m)| id % 2 == 0 && first_text(m).contains("left out")).map(|(id, _)| *id).collect();
        assert_eq!(squeezed, [2, 8]);
        assert_eq!(first_text(&h[11].1), "short");
        // The picture stays with its result.
        assert!(matches!(&h[1].1.content[0], ContentBlock::ToolResult { content, .. } if content.len() == 2));
        assert!(s.saved(&h) > 10_000);
        assert_eq!(s.saved(&h[2..]) * 2, s.saved(&h), "compacted messages no longer count");

        let mut off = Squeezer::new(false);
        let mut m = result("a", &long);
        off.apply(1, &mut call("a", "bash", json!({})));
        off.apply(2, &mut m);
        assert_eq!(first_text(&m), long);
    }

    #[test]
    fn pages_cover_the_whole_result() {
        let text = clean(&log(2_000));
        let (mut at, mut got) = (0, String::new());
        loop {
            let p = page(&text, at).unwrap();
            let (body, note) = p.rsplit_once("\n[").unwrap();
            got.push_str(body);
            if note.starts_with("end") {
                break;
            }
            at = note.rsplit(' ').next().unwrap().trim_end_matches(']').parse().unwrap();
        }
        assert_eq!(got, text);
        assert!(page(&text, text.len()).is_err());
    }

    #[test]
    fn finds_lines_and_places_in_long_lines() {
        let text = log(100);
        assert_eq!(
            find(&text, "STEP 42:", 0).unwrap(),
            format!("@{} step 42: compiled a module of the program\n", text.find("step 42:").unwrap())
        );
        assert_eq!(find(&text, "nothing", 0).unwrap(), "No line matches.");
        assert!(find(&text, "(", 0).is_err());
        let json = format!("[{}{{\"needle\":1}}]", "{\"hay\":0},".repeat(2_000));
        let hit = find(&json, "needle", 0).unwrap();
        assert!(hit.contains("needle") && hit.len() < LINE * 2);
        // More matches in one line than fit: the offset goes on inside the line.
        let hits = find(&json, "hay", 0).unwrap();
        assert!(hits.contains("more matches"));
        let short = find(&json, "hay", json.rfind("hay").unwrap()).unwrap();
        assert_eq!(short.lines().count(), 1);
    }

    #[test]
    fn ids() {
        assert_eq!(parse_id("12.3"), Some((12, 3)));
        assert_eq!(parse_id("12"), None);
        assert_eq!(parse_id("1.-1"), None, "counts from the end in Postgres");
    }
}
