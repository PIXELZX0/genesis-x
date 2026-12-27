//! The organization's models over HTTP, in the format OpenAI's clients speak. A plugin
//! turns it on: a route of its API (`crate::plugin_api`) with `"use": "openai.models"`,
//! `"openai.model"`, `"openai.chat_completions"`, `"openai.responses"` or
//! `"openai.embeddings"` is answered here, not by a server of the plugin, so answers
//! stream and no provider key leaves the control plane.
//!
//! A model is named `<provider>/<model>`, or `rule/<name>` for a model rule, which then
//! moves on to its next model as it does for agents. Limits on a provider hold here too,
//! and calls count toward its usage.
mod responses;

use crate::{
    runtime::{
        self, compact,
        harness::Harness,
        limits, mcp,
        models::{Choice, Lineup},
        route,
        throttle::{self, Permit},
    },
    state::AppState,
};
use axum::{
    http::{header, HeaderValue, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    Json,
};
use futures::StreamExt;
use gx_llm::{
    AnswerFormat, ChatOptions, ChatRequest, ContentBlock, EmbedTask, EventStream, LlmError, Message, Provider,
    ProviderKind, Role, Sampling, StopReason, StreamEvent, ToolChoice, ToolResultPart, ToolSpec, Usage,
    INVALID_JSON_KEY,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::VecDeque, convert::Infallible, time::Duration};
use uuid::Uuid;

/// What a plugin's route may have Genesis X answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Use {
    /// `GET /v1/models`
    #[serde(rename = "openai.models")]
    Models,
    /// `GET /v1/models/{*model}`
    #[serde(rename = "openai.model")]
    Model,
    /// `POST /v1/chat/completions`
    #[serde(rename = "openai.chat_completions")]
    ChatCompletions,
    /// `POST /v1/responses`
    #[serde(rename = "openai.responses")]
    Responses,
    /// `POST /v1/embeddings`
    #[serde(rename = "openai.embeddings")]
    Embeddings,
}

impl Use {
    pub const NAMES: &str =
        "openai.models, openai.model, openai.chat_completions, openai.responses or openai.embeddings";

    pub fn method(self) -> &'static str {
        match self {
            Use::Models | Use::Model => "GET",
            Use::ChatCompletions | Use::Responses | Use::Embeddings => "POST",
        }
    }

    /// Whether the route's path has to name something.
    pub fn needs_param(self) -> bool {
        self == Use::Model
    }
}

/// Model rules are named under this, as if it were a provider.
const RULE: &str = "rule/";

#[derive(Debug)]
struct Error {
    status: StatusCode,
    message: String,
    code: Option<&'static str>,
}

impl Error {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self { status, message: message.into(), code: None }
    }

    fn json(&self) -> Value {
        let kind = match self.status.as_u16() {
            400..=499 if self.status != StatusCode::TOO_MANY_REQUESTS => "invalid_request_error",
            429 => "rate_limit_error",
            _ => "api_error",
        };
        json!({ "error": { "message": self.message, "type": kind, "param": null, "code": self.code } })
    }
}

fn bad(message: impl Into<String>) -> Error {
    Error::new(StatusCode::BAD_REQUEST, message)
}

fn unknown(name: &str) -> Error {
    let message =
        format!("there is no model {name:?}; use <provider>/<model> or rule/<name>, as the model list has them");
    Error { code: Some("model_not_found"), ..Error::new(StatusCode::NOT_FOUND, message) }
}

impl From<sqlx::Error> for Error {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!("model gateway: {e:#}");
        Error::new(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
    }
}

impl From<LlmError> for Error {
    fn from(e: LlmError) -> Self {
        // A provider refusing its key is not the caller's key being wrong.
        let status = match &e {
            LlmError::Api { status: 400 | 413 | 422, .. } => StatusCode::BAD_REQUEST,
            LlmError::Api { status: 429, .. } => StatusCode::TOO_MANY_REQUESTS,
            _ => StatusCode::BAD_GATEWAY,
        };
        Error::new(status, e.to_string())
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.status, Json(self.json())).into_response()
    }
}

/// Answer a request of someone in the organization `org`. `param` is what the path names.
pub async fn answer(st: &AppState, org: Uuid, user: Uuid, what: Use, param: &str, body: &[u8]) -> Response {
    let r = match what {
        Use::Models => list(st, org).await,
        Use::Model => one(st, org, param).await,
        Use::ChatCompletions => chat(st, org, user, body).await,
        Use::Responses => respond(st, org, user, body).await,
        Use::Embeddings => embed(st, org, body).await,
    };
    r.unwrap_or_else(IntoResponse::into_response)
}

struct Offer {
    id: Uuid,
    name: String,
    kind: ProviderKind,
    models: Vec<String>,
}

/// The organization's providers, oldest first.
async fn providers(st: &AppState, org: Uuid) -> sqlx::Result<Vec<Offer>> {
    let rows: Vec<(Uuid, String, String, Vec<String>)> = sqlx::query_as(&format!(
        "SELECT id, name, kind, {} FROM provider_credentials WHERE org_id = $1 ORDER BY created_at, id",
        limits::MENU
    ))
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, name, kind, models)| Some(Offer { id, name, kind: ProviderKind::parse(&kind)?, models }))
        .collect())
}

/// Those with models to chat with.
async fn chatting(st: &AppState, org: Uuid) -> sqlx::Result<Vec<Offer>> {
    let mut all = providers(st, org).await?;
    all.retain(|p| p.kind.chats());
    Ok(all)
}

/// The organization's own embedding model, which memories are searched with.
async fn embedding_model(st: &AppState, org: Uuid) -> sqlx::Result<Option<Choice>> {
    let row: Option<(Option<Uuid>, Option<String>)> =
        sqlx::query_as("SELECT embedding_credential_id, embedding_model FROM organizations WHERE id = $1")
            .bind(org)
            .fetch_optional(&st.db)
            .await?;
    Ok(row.and_then(|(c, m)| Some(Choice { credential: Some(c?), model: m? })))
}

fn model_json(id: &str, by: &str) -> Value {
    json!({ "id": id, "object": "model", "created": 0, "owned_by": by })
}

async fn list(st: &AppState, org: Uuid) -> Result<Response, Error> {
    let rules: Vec<String> = sqlx::query_scalar("SELECT name FROM model_rules WHERE org_id = $1 ORDER BY name")
        .bind(org)
        .fetch_all(&st.db)
        .await?;
    let mut data: Vec<Value> = rules.iter().map(|r| model_json(&format!("{RULE}{r}"), "rule")).collect();
    let all = providers(st, org).await?;
    for p in all.iter().filter(|p| p.kind.chats()) {
        for m in p.models.iter().filter(|m| p.kind.chats_with(m)) {
            data.push(model_json(&format!("{}/{m}", p.name), &p.name));
        }
    }
    if let Some(e) = embedding_model(st, org).await? {
        if let Some(p) = all.iter().find(|p| Some(p.id) == e.credential) {
            let id = format!("{}/{}", p.name, e.model);
            if !data.iter().any(|d| d["id"] == id.as_str()) {
                data.push(model_json(&id, &p.name));
            }
        }
    }
    Ok(Json(json!({ "object": "list", "data": data })).into_response())
}

async fn one(st: &AppState, org: Uuid, name: &str) -> Result<Response, Error> {
    if let Some(rule) = name.strip_prefix(RULE) {
        let there: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM model_rules WHERE org_id = $1 AND name = $2)")
                .bind(org)
                .bind(rule)
                .fetch_one(&st.db)
                .await?;
        if there {
            return Ok(Json(model_json(name, "rule")).into_response());
        }
    }
    let all = providers(st, org).await?;
    let c = pick(&all, name).ok_or_else(|| unknown(name))?;
    let by = all.iter().find(|p| Some(p.id) == c.credential).map_or("", |p| &p.name);
    Ok(Json(model_json(name, by)).into_response())
}

/// The provider and model `name` stands for: `<provider>/<model>`, or a model id alone
/// when a provider lists it.
fn pick(providers: &[Offer], name: &str) -> Option<Choice> {
    // Provider names may hold a slash: the longest that fits is meant.
    let named = providers
        .iter()
        .filter_map(|p| {
            let model = name.strip_prefix(p.name.as_str())?.strip_prefix('/')?.trim();
            (!model.is_empty()).then_some((p, model))
        })
        .min_by_key(|(_, model)| model.len());
    let listed = || providers.iter().find(|p| p.models.iter().any(|m| m == name)).map(|p| (p, name));
    named.or_else(listed).map(|(p, model)| Choice { credential: Some(p.id), model: model.into() })
}

async fn lineup(st: &AppState, org: Uuid, name: &str, key: Uuid, asked: &Asked) -> Result<Lineup, Error> {
    if let Some(rule) = name.strip_prefix(RULE) {
        let graph: Option<Value> = sqlx::query_scalar("SELECT graph FROM model_rules WHERE org_id = $1 AND name = $2")
            .bind(org)
            .bind(rule)
            .fetch_optional(&st.db)
            .await?;
        if let Some(g) = graph {
            let said: Vec<(i64, Message)> = asked.messages.iter().map(|m| (0, m.clone())).collect();
            return Lineup::of_rule(st, g, key, route::conversation(&said, None))
                .await
                .ok_or_else(|| Error::new(StatusCode::SERVICE_UNAVAILABLE, format!("{name} has no models left")));
        }
    }
    pick(&chatting(st, org).await?, name).map(Lineup::of_model).ok_or_else(|| unknown(name))
}

#[derive(Deserialize)]
struct Body {
    model: String,
    messages: Vec<Value>,
    #[serde(default)]
    tools: Option<Vec<Value>>,
    #[serde(default)]
    tool_choice: Option<Value>,
    #[serde(default)]
    max_tokens: Option<u32>,
    #[serde(default)]
    max_completion_tokens: Option<u32>,
    #[serde(default)]
    reasoning_effort: Option<String>,
    #[serde(default)]
    response_format: Option<Value>,
    #[serde(default)]
    stop: Option<Value>,
    #[serde(default)]
    parallel_tool_calls: Option<bool>,
    #[serde(default)]
    temperature: Option<f64>,
    #[serde(default)]
    top_p: Option<f64>,
    #[serde(default)]
    frequency_penalty: Option<f64>,
    #[serde(default)]
    presence_penalty: Option<f64>,
    #[serde(default)]
    seed: Option<i64>,
    #[serde(default)]
    n: Option<u32>,
    #[serde(default)]
    stream: Option<bool>,
    #[serde(default)]
    stream_options: Option<Value>,
}

/// A request in Genesis X's terms.
#[derive(Debug, PartialEq)]
struct Asked {
    system: String,
    messages: Vec<Message>,
    tools: Vec<(String, String, Value)>,
    max_tokens: Option<u32>,
    effort: Option<String>,
    options: ChatOptions,
}

/// Text of a message's `content`: a string, or parts of text.
fn plain(content: &Value) -> Result<String, Error> {
    match content {
        Value::Null => Ok(String::new()),
        Value::String(s) => Ok(s.clone()),
        Value::Array(parts) => parts
            .iter()
            .map(|p| p["text"].as_str().or(p["refusal"].as_str()).ok_or_else(|| bad("this message takes only text")))
            .collect::<Result<Vec<_>, _>>()
            .map(|t| t.join("\n")),
        _ => Err(bad("`content` must be a string or a list of parts")),
    }
}

fn user_blocks(content: &Value) -> Result<Vec<ContentBlock>, Error> {
    let Value::Array(parts) = content else {
        return Ok(vec![ContentBlock::Text { text: plain(content)? }]);
    };
    parts
        .iter()
        .map(|p| match p["type"].as_str() {
            Some("text" | "input_text" | "output_text") => {
                Ok(ContentBlock::Text { text: p["text"].as_str().unwrap_or("").into() })
            }
            Some("image_url" | "input_image") => {
                // By web address, `inline_pictures` has fetched it.
                let url = p["image_url"]["url"].as_str().or(p["image_url"].as_str()).unwrap_or("");
                let (media_type, data) =
                    url.strip_prefix("data:").and_then(|d| d.split_once(";base64,")).ok_or_else(|| {
                        bad("send pictures as data: URLs (data:image/png;base64,…) or by their web address")
                    })?;
                Ok(ContentBlock::Image { media_type: media_type.into(), data: data.into(), file: None })
            }
            other => Err(bad(format!("content of the type {} is not supported", other.unwrap_or("(none)")))),
        })
        .collect()
}

/// A call as a model made it earlier.
fn call(id: &Value, name: &Value, arguments: &Value) -> Result<ContentBlock, Error> {
    let (Some(id), Some(name)) = (id.as_str(), name.as_str()) else {
        return Err(bad("a tool call needs an id and a function name"));
    };
    let raw = arguments.as_str().unwrap_or("");
    let input = match serde_json::from_str::<Value>(raw) {
        Ok(v) if v.is_object() => v,
        _ if raw.trim().is_empty() => json!({}),
        // As a model wrote it.
        _ => json!({ INVALID_JSON_KEY: raw }),
    };
    Ok(ContentBlock::ToolUse { id: id.into(), name: name.into(), input })
}

/// A conversation as it is read.
#[derive(Default)]
struct Talk {
    system: Vec<String>,
    messages: Vec<Message>,
}

impl Talk {
    fn add(&mut self, role: Role, blocks: Vec<ContentBlock>) {
        // Providers refuse empty text.
        let blocks = blocks.into_iter().filter(|b| !matches!(b, ContentBlock::Text { text } if text.is_empty()));
        // The results of one turn's calls, and what the person adds, are one message.
        match self.messages.last_mut().filter(|l| l.role == role) {
            Some(l) => l.content.extend(blocks),
            None => self.messages.push(Message { role, content: blocks.collect() }),
        }
    }

    fn done(mut self, field: &str) -> Result<(String, Vec<Message>), Error> {
        self.messages.retain(|m| !m.content.is_empty());
        if self.messages.is_empty() {
            return Err(bad(format!("`{field}` has nothing to answer")));
        }
        Ok((self.system.join("\n\n"), self.messages))
    }
}

fn effort(e: Option<&str>) -> Result<Option<String>, Error> {
    Ok(match e {
        None | Some("none") => None,
        Some("minimal") => Some("low".to_string()),
        Some(e @ ("low" | "medium" | "high" | "xhigh" | "max")) => Some(e.into()),
        Some(e) => return Err(bad(format!("unknown reasoning effort {e:?}"))),
    })
}

type Tools = Vec<(String, String, Value)>;

/// The tools and which must be called. Chat Completions nests a function's fields under
/// `function`; the Responses API does not.
fn read_tools(tools: Option<&[Value]>, choice: Option<&Value>) -> Result<(Tools, ToolChoice), Error> {
    let nested = |v: &Value| if v["function"].is_object() { v["function"].clone() } else { v.clone() };
    let choice = match choice {
        None | Some(Value::Null) => ToolChoice::Auto,
        Some(c) if c == "auto" => ToolChoice::Auto,
        Some(c) if c == "none" => return Ok((Vec::new(), ToolChoice::Auto)),
        Some(c) if c == "required" => ToolChoice::Required,
        Some(c) => match nested(c)["name"].as_str().filter(|_| c["type"] == "function") {
            Some(n) => ToolChoice::Named(n.into()),
            None => return Err(bad("`tool_choice` must be auto, none, required or a function")),
        },
    };
    let mut out = Vec::new();
    for t in tools.into_iter().flatten() {
        let f = nested(t);
        let name =
            f["name"].as_str().filter(|_| t["type"] == "function").ok_or_else(|| bad("tools must be functions"))?;
        let schema = f.get("parameters").filter(|p| p.is_object()).cloned();
        out.push((
            name.to_string(),
            f["description"].as_str().unwrap_or("").to_string(),
            schema.unwrap_or_else(|| json!({ "type": "object", "properties": {} })),
        ));
    }
    match &choice {
        ToolChoice::Required if out.is_empty() => Err(bad("`tool_choice` is required, but there are no tools")),
        ToolChoice::Named(n) if !out.iter().any(|(name, ..)| name == n) => {
            Err(bad(format!("`tool_choice` names {n}, which is not among the tools")))
        }
        _ => Ok((out, choice)),
    }
}

/// The answer's format `f`, whose schema and name are in `spec`.
fn format(f: &Value, spec: &Value) -> Result<Option<AnswerFormat>, Error> {
    match f["type"].as_str() {
        None if f.is_null() => Ok(None),
        Some("text") => Ok(None),
        Some("json_object") => Ok(Some(AnswerFormat::Json)),
        Some("json_schema") => {
            let schema =
                spec.get("schema").filter(|s| s.is_object()).ok_or_else(|| bad("json_schema needs a schema"))?;
            Ok(Some(AnswerFormat::Schema {
                name: spec["name"].as_str().unwrap_or("answer").into(),
                description: spec["description"].as_str().map(String::from),
                schema: schema.clone(),
                strict: spec["strict"].as_bool(),
            }))
        }
        _ => Err(bad("the answer's format must be text, json_object or json_schema")),
    }
}

/// Most texts that may end an answer, as in OpenAI's API.
const MAX_STOPS: usize = 4;

fn stops(v: Option<&Value>) -> Result<Vec<String>, Error> {
    let list = match v {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(s)) => vec![s.clone()],
        Some(v) => {
            serde_json::from_value(v.clone()).map_err(|_| bad("`stop` must be a string or a list of strings"))?
        }
    };
    if list.len() > MAX_STOPS || list.iter().any(String::is_empty) {
        return Err(bad(format!("`stop` takes up to {MAX_STOPS} texts, none empty")));
    }
    Ok(list)
}

fn read(b: &Body) -> Result<Asked, Error> {
    if b.n.is_some_and(|n| n != 1) {
        return Err(bad("`n` must be 1"));
    }
    let mut talk = Talk::default();
    for m in &b.messages {
        match m["role"].as_str() {
            Some("system" | "developer") => talk.system.push(plain(&m["content"])?),
            Some("user") => talk.add(Role::User, user_blocks(&m["content"])?),
            Some("assistant") => {
                let mut blocks = vec![ContentBlock::Text { text: plain(&m["content"])? }];
                for c in m["tool_calls"].as_array().into_iter().flatten() {
                    blocks.push(call(&c["id"], &c["function"]["name"], &c["function"]["arguments"])?);
                }
                talk.add(Role::Assistant, blocks);
            }
            Some("tool") => {
                let id = m["tool_call_id"].as_str().ok_or_else(|| bad("a tool message needs a tool_call_id"))?;
                let content = vec![ToolResultPart::Text { text: plain(&m["content"])? }];
                let result = ContentBlock::ToolResult { tool_use_id: id.into(), content, is_error: false };
                talk.add(Role::User, vec![result]);
            }
            other => return Err(bad(format!("unknown message role {}", other.unwrap_or("(none)")))),
        }
    }
    let (system, messages) = talk.done("messages")?;
    let (tools, tool_choice) = read_tools(b.tools.as_deref(), b.tool_choice.as_ref())?;
    let f = b.response_format.as_ref().unwrap_or(&Value::Null);
    Ok(Asked {
        system,
        messages,
        tools,
        max_tokens: b.max_completion_tokens.or(b.max_tokens),
        effort: effort(b.reasoning_effort.as_deref())?,
        options: ChatOptions {
            sampling: Sampling {
                temperature: b.temperature,
                top_p: b.top_p,
                frequency_penalty: b.frequency_penalty,
                presence_penalty: b.presence_penalty,
                seed: b.seed,
            },
            stop: stops(b.stop.as_ref())?,
            tool_choice,
            parallel_tool_calls: b.parallel_tool_calls,
            format: format(f, &f["json_schema"])?,
        },
    })
}

/// Pictures a request may name by web address, and how large each may be.
const MAX_PICTURES: usize = 20;
const MAX_PICTURE: usize = 20 << 20;

/// Fetch the pictures a request names by web address and put them in as data: URLs, which
/// is what every provider takes.
async fn inline_pictures(body: &mut Value) -> Result<(), Error> {
    let mut urls: Vec<&mut Value> = Vec::new();
    for (list, items) in body.as_object_mut().into_iter().flatten() {
        let Some(items) = items.as_array_mut().filter(|_| list == "messages" || list == "input") else { continue };
        for part in items
            .iter_mut()
            .filter_map(Value::as_object_mut)
            .flat_map(|m| m.iter_mut().filter(|(k, _)| *k == "content" || *k == "output"))
            .filter_map(|(_, v)| v.as_array_mut())
            .flatten()
        {
            let Some(url) = part.get_mut("image_url") else { continue };
            let url = if url.is_object() { &mut url["url"] } else { url };
            if url.as_str().is_some_and(|u| u.starts_with("http://") || u.starts_with("https://")) {
                urls.push(url);
            }
        }
    }
    if urls.len() > MAX_PICTURES {
        return Err(bad(format!("a request may name at most {MAX_PICTURES} pictures by web address")));
    }
    let fetched = futures::future::try_join_all(urls.iter().map(|u| picture(u.as_str().unwrap_or("")))).await?;
    for (url, data) in urls.into_iter().zip(fetched) {
        *url = data.into();
    }
    Ok(())
}

async fn picture(url: &str) -> Result<String, Error> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let failed = |why: String| bad(format!("the picture at {url} could not be fetched: {why}"));
    let r = tokio::time::timeout(Duration::from_secs(30), mcp::fetch_public(url, MAX_PICTURE))
        .await
        .map_err(|_| failed("it took too long".into()))?;
    let (kind, bytes) = r.map_err(failed)?;
    if !matches!(kind.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp") {
        return Err(failed("it is not a PNG, JPEG, GIF or WebP picture".into()));
    }
    Ok(format!("data:{kind};base64,{}", STANDARD.encode(bytes)))
}

/// Cuts an answer at the texts that end it. Providers that know them stop by themselves;
/// for the others this does.
#[derive(Default)]
struct Cutter {
    stops: Vec<String>,
    /// Text not passed on yet: it may be the start of a stop.
    held: String,
    /// All text passed on.
    said: String,
    over: bool,
}

impl Cutter {
    fn feed(&mut self, e: StreamEvent) -> Vec<StreamEvent> {
        if self.stops.is_empty() {
            return vec![e];
        }
        match e {
            StreamEvent::TextDelta(t) => {
                if self.over {
                    return Vec::new();
                }
                self.held.push_str(&t);
                let upto = match self.stops.iter().filter_map(|s| self.held.find(s.as_str())).min() {
                    Some(at) => {
                        self.over = true;
                        at
                    }
                    None => (0..self.held.len())
                        .filter(|i| self.held.is_char_boundary(*i))
                        .find(|i| self.stops.iter().any(|s| s.starts_with(&self.held[*i..])))
                        .unwrap_or(self.held.len()),
                };
                let rest = self.held.split_off(upto);
                let out = std::mem::replace(&mut self.held, rest);
                self.pass(out)
            }
            StreamEvent::ToolUseStart { .. } if self.over => Vec::new(),
            StreamEvent::Done { mut content, mut stop_reason, usage } => {
                let mut out = Vec::new();
                if self.over {
                    content.retain(|b| matches!(b, ContentBlock::Opaque { .. }));
                    content.push(ContentBlock::Text { text: self.said.clone() });
                    stop_reason = StopReason::EndTurn;
                } else {
                    let rest = std::mem::take(&mut self.held);
                    out = self.pass(rest);
                }
                out.push(StreamEvent::Done { content, stop_reason, usage });
                out
            }
            e => vec![e],
        }
    }

    fn pass(&mut self, text: String) -> Vec<StreamEvent> {
        self.said.push_str(&text);
        if text.is_empty() {
            Vec::new()
        } else {
            vec![StreamEvent::TextDelta(text)]
        }
    }
}

/// What to ask instead when a model refused a setting, going by its error: without the
/// sampling settings, or with the format asked for in words. None when it is about
/// something else.
fn milder(o: &ChatOptions, system: &str, error: &LlmError) -> Option<(ChatOptions, String)> {
    let LlmError::Api { status: 400 | 422, message } = error else { return None };
    let m = message.to_ascii_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| m.contains(w));
    let mut o = o.clone();
    if o.sampling != Sampling::default() && says(&["temperature", "top_p", "topp", "penalty", "seed", "sampling"]) {
        o.sampling = Sampling::default();
        return Some((o, system.into()));
    }
    if !o.stop.is_empty() && says(&["stop"]) {
        o.stop.clear();
        return Some((o, system.into()));
    }
    if says(&[
        "schema",
        "response_format",
        "response format",
        "output_config",
        "output_format",
        "additionalproperties",
        "json",
    ]) {
        let words = o.format.take()?.instruction();
        return Some((o, if system.is_empty() { words } else { format!("{system}\n\n{words}") }));
    }
    None
}

/// A model that has begun to answer.
struct Answer {
    events: EventStream,
    first: Option<StreamEvent>,
    cutter: Cutter,
    served: Choice,
    permit: Option<Permit>,
}

impl Answer {
    /// The next events; the last batch ends with `Done`, whose tokens are counted.
    async fn next(&mut self, st: &AppState) -> Result<Vec<StreamEvent>, LlmError> {
        let e = match self.first.take() {
            Some(e) => e,
            None => {
                self.events.next().await.unwrap_or_else(|| Err(LlmError::Protocol("the answer broke off".into())))?
            }
        };
        if let StreamEvent::Done { usage, .. } = &e {
            count(st, &self.served, &self.permit, usage).await;
            self.permit = None;
        }
        Ok(self.cutter.feed(e))
    }
}

async fn begin(provider: &Provider, req: ChatRequest) -> Result<(StreamEvent, EventStream), LlmError> {
    let mut events = provider.stream(req).await?;
    match events.next().await {
        Some(e) => Ok((e?, events)),
        None => Err(LlmError::Protocol("the model answered nothing".into())),
    }
}

/// Have the first model that can answer.
async fn open(st: &AppState, mut lineup: Lineup, a: &Asked, session: Uuid) -> Result<Answer, Error> {
    let tools: Vec<ToolSpec> = a
        .tools
        .iter()
        .map(|(name, description, schema)| ToolSpec {
            name: name.clone(),
            description: description.clone(),
            input_schema: schema.clone(),
        })
        .collect();
    let tokens = compact::request_tokens(&a.system, &tools, &a.messages);
    loop {
        let full = |e: runtime::RunError| Error::new(StatusCode::TOO_MANY_REQUESTS, e.to_string());
        let permit = lineup.enter(st, tokens, |_| {}).await.map_err(full)?;
        let entered = lineup.active();
        let provider = lineup.open(st).await.map_err(|e| Error::new(StatusCode::SERVICE_UNAVAILABLE, e.to_string()))?;
        if lineup.active() != entered {
            continue; // Its provider is gone; the next one needs room of its own.
        }
        let served = lineup.current().clone();
        let cap = limits::for_run(st, served.credential, &served.model, &Harness::default()).await.max_output;
        let cap = cap.map_or(runtime::MAX_TOKENS, |m| u32::try_from(m).unwrap_or(u32::MAX));
        let max_tokens = a.max_tokens.map_or(cap.min(runtime::MAX_TOKENS), |m| m.clamp(1, cap.max(1)));
        let effort = a.effort.clone().or_else(|| provider.kind.default_effort(&served.model).map(String::from));
        let (mut options, mut system) = (a.options.clone(), a.system.clone());
        // Until something came, another model may take over.
        let begun = loop {
            let req = ChatRequest {
                model: served.model.clone(),
                system: system.clone(),
                messages: a.messages.clone(),
                tools: tools.clone(),
                max_tokens,
                effort: effort.clone(),
                session_id: Some(session.to_string()),
                long_cache: false,
                options: options.clone(),
            };
            match begin(&provider, req).await {
                Err(e) => match milder(&options, &system, &e) {
                    Some(m) => {
                        tracing::debug!("{} refused a setting, asking without it: {e}", served.model);
                        (options, system) = m;
                    }
                    None => break Err(e),
                },
                ok => break ok,
            }
        };
        match begun {
            Ok((first, events)) => {
                let cutter = Cutter { stops: a.options.stop.clone(), ..Default::default() };
                return Ok(Answer { events, first: Some(first), cutter, served, permit });
            }
            Err(e) if e.can_fall_back() && lineup.fail() => {
                tracing::warn!("{} failed, falling back to {}: {e}", served.model, lineup.current().model);
            }
            Err(e) => return Err(e.into()),
        }
    }
}

fn finish_reason(s: &StopReason) -> &'static str {
    match s {
        StopReason::ToolUse => "tool_calls",
        // Cut off, one way or the other.
        StopReason::MaxTokens | StopReason::PauseTurn => "length",
        StopReason::Refusal => "content_filter",
        StopReason::EndTurn | StopReason::Other(_) => "stop",
    }
}

fn tool_calls(content: &[ContentBlock]) -> Vec<Value> {
    content
        .iter()
        .filter_map(|b| match b {
            ContentBlock::ToolUse { id, name, input } => {
                let raw = input.get(INVALID_JSON_KEY).and_then(Value::as_str).map(String::from);
                let arguments = raw.unwrap_or_else(|| input.to_string());
                Some(json!({ "id": id, "type": "function", "function": { "name": name, "arguments": arguments } }))
            }
            _ => None,
        })
        .collect()
}

fn usage_json(u: &Usage) -> Value {
    json!({
        "prompt_tokens": u.input_tokens,
        "completion_tokens": u.output_tokens,
        "total_tokens": u.input_tokens + u.output_tokens,
        "prompt_tokens_details": { "cached_tokens": u.cache_read_tokens },
    })
}

async fn count(st: &AppState, served: &Choice, permit: &Option<Permit>, usage: &Usage) {
    if let Some(p) = permit {
        p.settle(usage);
    }
    runtime::add_api_usage(st, served.credential, &served.model, usage).await;
}

/// The conversation a request goes on with: a rule keeps it on one model, and providers
/// find its prompt cache.
fn conversation(user: Uuid, a: &Asked) -> Uuid {
    let mut h = Sha256::new();
    h.update(user.as_bytes());
    h.update(a.system.as_bytes());
    h.update(serde_json::to_vec(&a.messages[0]).unwrap_or_default());
    Uuid::from_slice(&h.finalize()[..16]).expect("16 bytes")
}

/// Read a request's body, with its pictures.
async fn parse<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Error> {
    let not = |e: serde_json::Error| bad(format!("the body is not such a request: {e}"));
    let mut v: Value = serde_json::from_slice(body).map_err(not)?;
    inline_pictures(&mut v).await?;
    serde_json::from_value(v).map_err(not)
}

async fn chat(st: &AppState, org: Uuid, user: Uuid, body: &[u8]) -> Result<Response, Error> {
    let b: Body = parse(body).await?;
    let asked = read(&b)?;
    let key = conversation(user, &asked);
    let answer = open(st, lineup(st, org, b.model.trim(), key, &asked).await?, &asked, key).await?;
    let made = Made {
        id: format!("chatcmpl-{}", Uuid::new_v4().simple()),
        created: chrono::Utc::now().timestamp(),
        model: b.model,
    };
    let by = served_by(&answer);
    let r = if b.stream == Some(true) {
        let with_usage = b.stream_options.as_ref().is_some_and(|o| o["include_usage"] == true);
        stream(st.clone(), answer, Writer::Chat { made, with_usage })
    } else {
        whole(st, answer, &made).await?
    };
    Ok(named(r, by))
}

async fn respond(st: &AppState, org: Uuid, user: Uuid, body: &[u8]) -> Result<Response, Error> {
    let b: responses::Body = parse(body).await?;
    let asked = responses::read(&b)?;
    let key = conversation(user, &asked);
    let mut answer = open(st, lineup(st, org, b.model.trim(), key, &asked).await?, &asked, key).await?;
    let by = served_by(&answer);
    let streamed = b.stream == Some(true);
    let mut w = responses::Writer::new(b);
    if streamed {
        return Ok(named(stream(st.clone(), answer, Writer::Responses(Box::new(w))), by));
    }
    loop {
        for e in answer.next(st).await? {
            w.feed(&e);
            if matches!(e, StreamEvent::Done { .. }) {
                return Ok(named(Json(w.whole()).into_response(), by));
            }
        }
    }
}

/// Which model it was, for rules.
fn served_by(a: &Answer) -> Option<HeaderValue> {
    HeaderValue::from_str(&a.served.model).ok()
}

fn named(mut r: Response, by: Option<HeaderValue>) -> Response {
    if let Some(by) = by {
        r.headers_mut().insert("x-gx-model", by);
    }
    r
}

#[derive(Deserialize)]
struct EmbedBody {
    model: String,
    input: Value,
    #[serde(default)]
    encoding_format: Option<String>,
    #[serde(default)]
    dimensions: Option<usize>,
}

/// Most texts in one request, as in OpenAI's API.
const MAX_TEXTS: usize = 2048;

fn texts(input: &Value) -> Result<Vec<String>, Error> {
    let list = match input {
        Value::String(s) => vec![s.clone()],
        v => serde_json::from_value(v.clone())
            .map_err(|_| bad("`input` must be a text or a list of texts; lists of tokens are not supported"))?,
    };
    if list.is_empty() || list.len() > MAX_TEXTS || list.iter().any(String::is_empty) {
        return Err(bad(format!("`input` takes 1 to {MAX_TEXTS} texts, none empty")));
    }
    Ok(list)
}

fn vector_json(v: &[f32], base64: bool) -> Value {
    use base64::{engine::general_purpose::STANDARD, Engine};
    if base64 {
        json!(STANDARD.encode(v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>()))
    } else {
        json!(v)
    }
}

async fn embed(st: &AppState, org: Uuid, body: &[u8]) -> Result<Response, Error> {
    let b: EmbedBody =
        serde_json::from_slice(body).map_err(|e| bad(format!("the body is not an embeddings request: {e}")))?;
    let base64 = match b.encoding_format.as_deref() {
        None | Some("float") => false,
        Some("base64") => true,
        Some(f) => return Err(bad(format!("unknown encoding_format {f:?}"))),
    };
    let texts = texts(&b.input)?;
    let name = b.model.trim();
    if name.starts_with(RULE) {
        return Err(bad("model rules are for chat models; name an embedding model as <provider>/<model>"));
    }
    let mut all = providers(st, org).await?;
    all.retain(|p| p.kind.embeds());
    let own = embedding_model(st, org).await?.filter(|c| c.model == name);
    let choice = own.or_else(|| pick(&all, name)).ok_or_else(|| unknown(name))?;
    let credential = choice.credential.ok_or_else(|| unknown(name))?;
    // Providers do not all say how many tokens it was: about four characters each.
    let tokens = (texts.iter().map(|t| t.chars().count() as u64).sum::<u64>()).div_ceil(4);
    let permit = throttle::enter(st, credential, tokens, None)
        .await
        .map_err(|e| Error::new(StatusCode::TOO_MANY_REQUESTS, e.to_string()))?;
    let provider = runtime::provider_for(st, Some(credential))
        .await
        .map_err(|e| Error::new(StatusCode::SERVICE_UNAVAILABLE, e.to_string()))?;
    let vectors = provider.embed(&choice.model, EmbedTask::Document, &texts).await?;
    count(st, &choice, &Some(permit), &Usage { input_tokens: tokens, ..Default::default() }).await;
    if let (Some(want), Some(got)) = (b.dimensions, vectors.first().map(Vec::len)) {
        if want != got {
            return Err(bad(format!("`dimensions` cannot be set: {name} answers with {got}")));
        }
    }
    let data: Vec<Value> = vectors
        .iter()
        .enumerate()
        .map(|(i, v)| json!({ "object": "embedding", "index": i, "embedding": vector_json(v, base64) }))
        .collect();
    let usage = json!({ "prompt_tokens": tokens, "total_tokens": tokens });
    let r = Json(json!({ "object": "list", "data": data, "model": b.model, "usage": usage })).into_response();
    Ok(named(r, HeaderValue::from_str(&choice.model).ok()))
}

/// What every part of one answer carries.
struct Made {
    id: String,
    created: i64,
    model: String,
}

impl Made {
    fn json(&self, object: &str, choices: Value) -> Value {
        json!({ "id": self.id, "object": object, "created": self.created, "model": self.model, "choices": choices })
    }

    fn chunk(&self, delta: Value, finish: Option<&str>) -> Value {
        self.json("chat.completion.chunk", json!([{ "index": 0, "delta": delta, "finish_reason": finish }]))
    }
}

async fn whole(st: &AppState, mut a: Answer, made: &Made) -> Result<Response, Error> {
    let mut thinking = String::new();
    loop {
        for e in a.next(st).await? {
            match e {
                StreamEvent::ThinkingDelta(t) => thinking.push_str(&t),
                StreamEvent::Done { content, stop_reason, usage } => {
                    let calls = tool_calls(&content);
                    let text = Message { role: Role::Assistant, content }.text();
                    let mut m = json!({ "role": "assistant", "content": text });
                    if text.is_empty() && !calls.is_empty() {
                        m["content"] = Value::Null;
                    }
                    if !calls.is_empty() {
                        m["tool_calls"] = json!(calls);
                    }
                    if !thinking.is_empty() {
                        m["reasoning_content"] = json!(thinking);
                    }
                    let choice = json!([{ "index": 0, "message": m, "finish_reason": finish_reason(&stop_reason) }]);
                    let mut v = made.json("chat.completion", choice);
                    v["usage"] = usage_json(&usage);
                    return Ok(Json(v).into_response());
                }
                _ => {}
            }
        }
    }
}

/// The parts sent for one event.
fn chunks(made: &Made, e: &StreamEvent, with_usage: bool) -> Vec<Value> {
    match e {
        StreamEvent::TextDelta(t) => vec![made.chunk(json!({ "content": t }), None)],
        StreamEvent::ThinkingDelta(t) => vec![made.chunk(json!({ "reasoning_content": t }), None)],
        // Sent whole once its arguments are known.
        StreamEvent::ToolUseStart { .. } => Vec::new(),
        StreamEvent::Done { content, stop_reason, usage } => {
            let mut out = Vec::new();
            for (i, mut c) in tool_calls(content).into_iter().enumerate() {
                c["index"] = json!(i);
                out.push(made.chunk(json!({ "tool_calls": [c] }), None));
            }
            out.push(made.chunk(json!({}), Some(finish_reason(stop_reason))));
            if with_usage {
                let mut v = made.json("chat.completion.chunk", json!([]));
                v["usage"] = usage_json(usage);
                out.push(v);
            }
            out
        }
    }
}

/// The format an answer is streamed in.
enum Writer {
    Chat { made: Made, with_usage: bool },
    Responses(Box<responses::Writer>),
}

impl Writer {
    fn begin(&mut self) -> Vec<Event> {
        match self {
            Writer::Chat { made, .. } => {
                let role = made.chunk(json!({ "role": "assistant", "content": "" }), None);
                vec![Event::default().data(role.to_string())]
            }
            Writer::Responses(w) => w.begin().iter().map(typed).collect(),
        }
    }

    fn feed(&mut self, e: &StreamEvent) -> Vec<Event> {
        match self {
            Writer::Chat { made, with_usage } => {
                let mut out: Vec<Event> =
                    chunks(made, e, *with_usage).iter().map(|c| Event::default().data(c.to_string())).collect();
                if matches!(e, StreamEvent::Done { .. }) {
                    out.push(Event::default().data("[DONE]"));
                }
                out
            }
            Writer::Responses(w) => w.feed(e).iter().map(typed).collect(),
        }
    }

    fn fail(&mut self, e: &Error) -> Event {
        match self {
            Writer::Chat { .. } => Event::default().data(e.json().to_string()),
            Writer::Responses(w) => typed(&w.fail(e)),
        }
    }
}

/// An event named by its `type`, as the Responses API sends them.
fn typed(v: &Value) -> Event {
    Event::default().event(v["type"].as_str().unwrap_or("message")).data(v.to_string())
}

struct Streaming {
    st: AppState,
    writer: Writer,
    answer: Answer,
    ready: VecDeque<Event>,
    over: bool,
}

impl Streaming {
    async fn next(mut self) -> Option<(Result<Event, Infallible>, Self)> {
        loop {
            if let Some(e) = self.ready.pop_front() {
                return Some((Ok(e), self));
            }
            if self.over {
                return None;
            }
            match self.answer.next(&self.st).await {
                Ok(events) => {
                    for e in &events {
                        self.ready.extend(self.writer.feed(e));
                        self.over |= matches!(e, StreamEvent::Done { .. });
                    }
                }
                Err(e) => {
                    tracing::warn!("{} broke off: {e}", self.answer.served.model);
                    self.ready.push_back(self.writer.fail(&e.into()));
                    self.over = true;
                }
            }
        }
    }
}

fn stream(st: AppState, answer: Answer, mut writer: Writer) -> Response {
    let ready = writer.begin().into();
    let s = Streaming { st, writer, answer, ready, over: false };
    let events = futures::stream::unfold(s, Streaming::next);
    let mut r = Sse::new(events).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))).into_response();
    // nginx would hold the answer back until it is complete.
    r.headers_mut().insert("x-accel-buffering", HeaderValue::from_static("no"));
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(v: Value) -> Result<Asked, Error> {
        read(&serde_json::from_value(v).unwrap())
    }

    #[test]
    fn reads_a_conversation() {
        let a = ask(json!({
            "model": "m", "max_tokens": 5, "max_completion_tokens": 9, "reasoning_effort": "minimal", "temperature": 0.2,
            "messages": [
                { "role": "system", "content": "Be brief." },
                { "role": "user", "content": [{ "type": "text", "text": "Look" }, { "type": "image_url", "image_url": { "url": "data:image/png;base64,AAA" } }] },
                { "role": "assistant", "content": null, "tool_calls": [
                    { "id": "1", "type": "function", "function": { "name": "f", "arguments": "{\"a\":1}" } },
                    { "id": "2", "type": "function", "function": { "name": "f", "arguments": "{\"a\"" } }] },
                { "role": "tool", "tool_call_id": "1", "content": "one" },
                { "role": "tool", "tool_call_id": "2", "content": [{ "type": "text", "text": "two" }] },
                { "role": "user", "content": "Go on" },
            ],
            "tools": [{ "type": "function", "function": { "name": "f" } }],
        }))
        .unwrap();
        assert_eq!((a.system.as_str(), a.max_tokens, a.effort.as_deref()), ("Be brief.", Some(9), Some("low")));
        assert_eq!(
            a.messages.iter().map(|m| (m.role, m.content.len())).collect::<Vec<_>>(),
            [(Role::User, 2), (Role::Assistant, 2), (Role::User, 3)]
        );
        // Broken arguments go back out as they came in.
        assert_eq!(tool_calls(&a.messages[1].content)[1]["function"]["arguments"], "{\"a\"");
        assert_eq!(a.tools[0].2["type"], "object");
    }

    #[test]
    fn refuses_what_it_cannot_do() {
        let with = |k: &str, v: Value| {
            let mut b = json!({ "model": "m", "messages": [{ "role": "user", "content": "hi" }] });
            b[k] = v;
            ask(b)
        };
        assert!(with("stop", json!([])).is_ok() && with("tool_choice", json!("none")).is_ok());
        assert_eq!(with("stop", json!("x")).unwrap().options.stop, ["x"]);
        assert_eq!(
            with("response_format", json!({ "type": "json_object" })).unwrap().options.format,
            Some(AnswerFormat::Json)
        );
        assert!(with("response_format", json!({ "type": "text" })).is_ok());
        for (k, v) in [
            ("n", json!(2)),
            ("stop", json!(["a", "b", "c", "d", "e"])),
            ("stop", json!("")),
            ("response_format", json!({ "type": "json_schema", "json_schema": { "name": "x" } })),
            ("response_format", json!({ "type": "grammar" })),
            ("tool_choice", json!("required")),
            ("tool_choice", json!({ "type": "function", "function": { "name": "gone" } })),
            ("reasoning_effort", json!("lots")),
            ("messages", json!([])),
            ("messages", json!([{ "role": "user", "content": "" }])),
            (
                "messages",
                json!([{ "role": "user", "content": [{ "type": "image_url", "image_url": { "url": "http://10.0.0.1/a.png" } }] }]),
            ),
            ("tools", json!([{ "type": "web_search" }])),
        ] {
            assert_eq!(with(k, v.clone()).unwrap_err().status, StatusCode::BAD_REQUEST, "{k} {v}");
        }
    }

    #[test]
    fn picks_models_by_name() {
        let p = |n: &str, models: &[&str]| Offer {
            id: Uuid::new_v4(),
            name: n.into(),
            kind: ProviderKind::Echo,
            models: models.iter().map(|m| m.to_string()).collect(),
        };
        let all = [p("OR", &["x/y"]), p("OR/eu", &["z"]), p("Main", &["gpt-6"])];
        let got =
            |n: &str| pick(&all, n).map(|c| (all.iter().position(|p| Some(p.id) == c.credential).unwrap(), c.model));
        assert_eq!(got("OR/x/y"), Some((0, "x/y".into())));
        assert_eq!(got("OR/eu/z"), Some((1, "z".into())));
        // Not in its list, but its provider may have it.
        assert_eq!(got("Main/other"), Some((2, "other".into())));
        assert_eq!(got("gpt-6"), Some((2, "gpt-6".into())));
        assert_eq!((got("nope"), got("Main/"), got("Mainx/a")), (None, None, None));
    }

    #[test]
    fn writes_chunks() {
        let m = Made { id: "c".into(), created: 1, model: "m".into() };
        let done = StreamEvent::Done {
            content: vec![
                ContentBlock::Text { text: "hi".into() },
                ContentBlock::ToolUse { id: "1".into(), name: "f".into(), input: json!({ "a": 1 }) },
            ],
            stop_reason: StopReason::ToolUse,
            usage: Usage { input_tokens: 3, output_tokens: 2, cache_read_tokens: 1, cache_write_tokens: 0 },
        };
        let c = chunks(&m, &done, true);
        assert_eq!(c[0]["choices"][0]["delta"]["tool_calls"][0]["function"]["arguments"], "{\"a\":1}");
        assert_eq!(c[0]["choices"][0]["delta"]["tool_calls"][0]["index"], 0);
        assert_eq!(c[1]["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!((&c[2]["choices"], &c[2]["usage"]["total_tokens"]), (&json!([]), &json!(5)));
        assert_eq!(chunks(&m, &done, false).len(), 2);
    }

    #[test]
    fn cuts_at_stops() {
        let run = |parts: &[&str], stops: &[&str]| {
            let mut c = Cutter { stops: stops.iter().map(|s| s.to_string()).collect(), ..Default::default() };
            let mut events: Vec<StreamEvent> =
                parts.iter().flat_map(|p| c.feed(StreamEvent::TextDelta(p.to_string()))).collect();
            events.extend(c.feed(StreamEvent::Done {
                content: vec![ContentBlock::Text { text: parts.concat() }],
                stop_reason: StopReason::MaxTokens,
                usage: Usage::default(),
            }));
            let Some(StreamEvent::Done { content, stop_reason, .. }) = events.pop() else { panic!() };
            let said: String = events
                .iter()
                .map(|e| match e {
                    StreamEvent::TextDelta(t) => t.as_str(),
                    _ => "",
                })
                .collect();
            assert_eq!(said, Message { role: Role::Assistant, content }.text());
            (said, stop_reason)
        };
        assert_eq!(run(&["one E", "N", "D two", "END"], &["END"]), ("one ".into(), StopReason::EndTurn));
        assert_eq!(run(&["한국", "어 끝"], &["어 끝", "zz"]), ("한국".into(), StopReason::EndTurn));
        // What only looked like the start of one is passed on after all.
        assert_eq!(run(&["one EN", " two E"], &["END"]), ("one EN two E".into(), StopReason::MaxTokens));
        assert_eq!(run(&["a", "b"], &[]), ("ab".into(), StopReason::MaxTokens));
    }

    #[test]
    fn asks_again_without_what_was_refused() {
        let o = ChatOptions {
            sampling: Sampling { temperature: Some(0.2), ..Default::default() },
            format: Some(AnswerFormat::Json),
            ..Default::default()
        };
        let api = |status, m: &str| LlmError::Api { status, message: m.into() };
        let (a, s) = milder(&o, "sys", &api(400, "Unsupported parameter: 'temperature'")).unwrap();
        assert_eq!((a.sampling, a.format.is_some(), s.as_str()), (Sampling::default(), true, "sys"));
        let (b, s) = milder(&o, "sys", &api(422, "response_format is unavailable")).unwrap();
        assert!(b.format.is_none() && s.starts_with("sys\n\nAnswer with one JSON value"));
        assert!(milder(&b, &s, &api(400, "response_format is unavailable")).is_none());
        assert!(milder(&o, "", &api(400, "prompt too long")).is_none());
        assert!(milder(&o, "", &api(500, "temperature")).is_none());
    }

    #[test]
    fn reads_texts_and_writes_vectors() {
        assert_eq!(texts(&json!("a")).unwrap(), ["a"]);
        assert_eq!(texts(&json!(["a", "b"])).unwrap().len(), 2);
        for bad in [json!([]), json!(""), json!(["a", ""]), json!([1, 2]), json!(null)] {
            assert!(texts(&bad).is_err(), "{bad}");
        }
        assert_eq!(vector_json(&[1.0, -2.0], true), "AACAPwAAAMA=");
        assert_eq!(vector_json(&[1.0], false), json!([1.0]));
    }

    #[tokio::test]
    async fn fetches_no_pictures_from_its_own_network() {
        for (list, part) in [
            ("messages", json!({ "type": "image_url", "image_url": { "url": "http://127.0.0.1:1/a.png" } })),
            ("input", json!({ "type": "input_image", "image_url": "http://[::1]/a.png" })),
        ] {
            let mut b = json!({ list: [{ "role": "user", "content": [part] }] });
            let e = inline_pictures(&mut b).await.unwrap_err();
            assert!(e.message.contains("not a public address"), "{}", e.message);
        }
        let mut b = json!({ "messages": [{ "role": "user", "content": [{ "type": "image_url", "image_url": { "url": "data:image/png;base64,AA" } }] }] });
        let before = b.clone();
        inline_pictures(&mut b).await.unwrap();
        assert_eq!(b, before);
    }

    #[test]
    fn provider_errors_are_not_the_callers() {
        let status = |s| Error::from(LlmError::Api { status: s, message: String::new() }).status.as_u16();
        assert_eq!((status(401), status(429), status(400), status(529)), (502, 429, 400, 502));
    }
}
