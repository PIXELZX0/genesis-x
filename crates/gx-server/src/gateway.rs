//! The organization's models over HTTP, in the format OpenAI's clients speak. A plugin
//! turns it on: a route of its API (`crate::plugin_api`) with `"use": "openai.models"` or
//! `"use": "openai.chat_completions"` is answered here, not by a server of the plugin, so
//! answers stream and no provider key leaves the control plane.
//!
//! A model is named `<provider>/<model>`, or `rule/<name>` for a model rule, which then
//! moves on to its next model as it does for agents. Limits on a provider hold here too,
//! and calls count toward its usage.
use crate::{
    runtime::{
        self, compact,
        harness::Harness,
        limits,
        models::{Choice, Lineup},
        route,
        throttle::Permit,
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
    ChatRequest, ContentBlock, EventStream, LlmError, Message, ProviderKind, Role, StopReason, StreamEvent,
    ToolResultPart, ToolSpec, Usage, INVALID_JSON_KEY,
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
    /// `POST /v1/chat/completions`
    #[serde(rename = "openai.chat_completions")]
    ChatCompletions,
}

impl Use {
    pub fn method(self) -> &'static str {
        match self {
            Use::Models => "GET",
            Use::ChatCompletions => "POST",
        }
    }
}

/// Model rules are named under this, as if it were a provider.
const RULE: &str = "rule/";

#[derive(Debug)]
struct Error {
    status: StatusCode,
    message: String,
}

impl Error {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self { status, message: message.into() }
    }

    fn json(&self) -> Value {
        let kind = match self.status.as_u16() {
            400..=499 if self.status != StatusCode::TOO_MANY_REQUESTS => "invalid_request_error",
            429 => "rate_limit_error",
            _ => "api_error",
        };
        json!({ "error": { "message": self.message, "type": kind, "param": null, "code": null } })
    }
}

fn bad(message: impl Into<String>) -> Error {
    Error::new(StatusCode::BAD_REQUEST, message)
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

/// Answer a request of someone in the organization `org`.
pub async fn answer(st: &AppState, org: Uuid, user: Uuid, what: Use, body: &[u8]) -> Response {
    let r = match what {
        Use::Models => list(st, org).await,
        Use::ChatCompletions => chat(st, org, user, body).await,
    };
    r.unwrap_or_else(IntoResponse::into_response)
}

struct Offer {
    id: Uuid,
    name: String,
    kind: ProviderKind,
    models: Vec<String>,
}

/// The providers with models to chat with, oldest first.
async fn providers(st: &AppState, org: Uuid) -> sqlx::Result<Vec<Offer>> {
    let rows: Vec<(Uuid, String, String, Vec<String>)> = sqlx::query_as(&format!(
        "SELECT id, name, kind, {} FROM provider_credentials WHERE org_id = $1 ORDER BY created_at, id",
        crate::runtime::limits::MENU
    ))
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, name, kind, models)| {
            Some(Offer { id, name, kind: ProviderKind::parse(&kind).filter(ProviderKind::chats)?, models })
        })
        .collect())
}

async fn list(st: &AppState, org: Uuid) -> Result<Response, Error> {
    let rules: Vec<String> = sqlx::query_scalar("SELECT name FROM model_rules WHERE org_id = $1 ORDER BY name")
        .bind(org)
        .fetch_all(&st.db)
        .await?;
    let model = |id: String, by: &str| json!({ "id": id, "object": "model", "created": 0, "owned_by": by });
    let mut data: Vec<Value> = rules.iter().map(|r| model(format!("{RULE}{r}"), "rule")).collect();
    for p in providers(st, org).await? {
        for m in p.models.iter().filter(|m| p.kind.chats_with(m)) {
            data.push(model(format!("{}/{m}", p.name), &p.name));
        }
    }
    Ok(Json(json!({ "object": "list", "data": data })).into_response())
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
    match pick(&providers(st, org).await?, name) {
        Some(c) => Ok(Lineup::of_model(c)),
        None => Err(Error::new(
            StatusCode::NOT_FOUND,
            format!("there is no model {name:?}; use <provider>/<model> or rule/<name>, as the model list has them"),
        )),
    }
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
            Some("text") => Ok(ContentBlock::Text { text: p["text"].as_str().unwrap_or("").into() }),
            Some("image_url") => {
                let url = p["image_url"]["url"].as_str().or(p["image_url"].as_str()).unwrap_or("");
                // Fetching an address a caller names would reach into the server's own network.
                let (media_type, data) = url
                    .strip_prefix("data:")
                    .and_then(|d| d.split_once(";base64,"))
                    .ok_or_else(|| bad("send pictures as data: URLs (data:image/png;base64,…)"))?;
                Ok(ContentBlock::Image { media_type: media_type.into(), data: data.into(), file: None })
            }
            other => Err(bad(format!("content of the type {} is not supported", other.unwrap_or("(none)")))),
        })
        .collect()
}

fn read(b: &Body) -> Result<Asked, Error> {
    // What the providers here cannot all do is refused, not quietly left out: the answer
    // would not be what was asked for. Sampling settings only shade it and are ignored.
    if b.n.is_some_and(|n| n != 1) {
        return Err(bad("`n` must be 1"));
    }
    if b.stop.as_ref().is_some_and(|s| !s.is_null() && s.as_array().is_none_or(|a| !a.is_empty())) {
        return Err(bad("`stop` is not supported"));
    }
    if let Some(f) = b.response_format.as_ref().filter(|f| !f.is_null() && f["type"] != "text") {
        return Err(bad(format!("the response_format {} is not supported; ask for JSON in the prompt", f["type"])));
    }
    let with_tools = match &b.tool_choice {
        None | Some(Value::Null) => true,
        Some(c) if c == "auto" => true,
        Some(c) if c == "none" => false,
        Some(_) => return Err(bad("`tool_choice` must be auto or none")),
    };
    let effort = match b.reasoning_effort.as_deref() {
        None | Some("none") => None,
        Some("minimal") => Some("low".to_string()),
        Some(e @ ("low" | "medium" | "high" | "xhigh" | "max")) => Some(e.into()),
        Some(e) => return Err(bad(format!("unknown reasoning_effort {e:?}"))),
    };

    let mut system: Vec<String> = Vec::new();
    let mut messages: Vec<Message> = Vec::new();
    for m in &b.messages {
        let (role, blocks) = match m["role"].as_str() {
            Some("system" | "developer") => {
                system.push(plain(&m["content"])?);
                continue;
            }
            Some("user") => (Role::User, user_blocks(&m["content"])?),
            Some("assistant") => {
                let mut blocks = vec![ContentBlock::Text { text: plain(&m["content"])? }];
                for c in m["tool_calls"].as_array().into_iter().flatten() {
                    let (Some(id), Some(name)) = (c["id"].as_str(), c["function"]["name"].as_str()) else {
                        return Err(bad("a tool call needs an id and a function name"));
                    };
                    let raw = c["function"]["arguments"].as_str().unwrap_or("");
                    let input = match serde_json::from_str::<Value>(raw) {
                        Ok(v) if v.is_object() => v,
                        _ if raw.trim().is_empty() => json!({}),
                        // As a model wrote it.
                        _ => json!({ INVALID_JSON_KEY: raw }),
                    };
                    blocks.push(ContentBlock::ToolUse { id: id.into(), name: name.into(), input });
                }
                (Role::Assistant, blocks)
            }
            Some("tool") => {
                let id = m["tool_call_id"].as_str().ok_or_else(|| bad("a tool message needs a tool_call_id"))?;
                let content = vec![ToolResultPart::Text { text: plain(&m["content"])? }];
                (Role::User, vec![ContentBlock::ToolResult { tool_use_id: id.into(), content, is_error: false }])
            }
            other => return Err(bad(format!("unknown message role {}", other.unwrap_or("(none)")))),
        };
        // Providers refuse empty text.
        let blocks = blocks.into_iter().filter(|b| !matches!(b, ContentBlock::Text { text } if text.is_empty()));
        // The results of one turn's calls, and what the person adds, are one message.
        match messages.last_mut().filter(|l| l.role == role) {
            Some(l) => l.content.extend(blocks),
            None => messages.push(Message { role, content: blocks.collect() }),
        }
    }
    messages.retain(|m| !m.content.is_empty());
    if messages.is_empty() {
        return Err(bad("`messages` has nothing to answer"));
    }
    let mut tools = Vec::new();
    for t in b.tools.iter().flatten().filter(|_| with_tools) {
        let f = &t["function"];
        let name =
            f["name"].as_str().filter(|_| t["type"] == "function").ok_or_else(|| bad("tools must be functions"))?;
        let schema = f.get("parameters").filter(|p| p.is_object()).cloned();
        tools.push((
            name.to_string(),
            f["description"].as_str().unwrap_or("").to_string(),
            schema.unwrap_or_else(|| json!({ "type": "object", "properties": {} })),
        ));
    }
    Ok(Asked {
        system: system.join("\n\n"),
        messages,
        tools,
        max_tokens: b.max_completion_tokens.or(b.max_tokens),
        effort,
    })
}

/// A model that has begun to answer.
struct Answer {
    events: EventStream,
    first: StreamEvent,
    served: Choice,
    permit: Option<Permit>,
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
        let req = ChatRequest {
            model: served.model.clone(),
            system: a.system.clone(),
            messages: a.messages.clone(),
            tools: tools.clone(),
            max_tokens: a.max_tokens.map_or(cap.min(runtime::MAX_TOKENS), |m| m.clamp(1, cap.max(1))),
            effort: a.effort.clone().or_else(|| provider.kind.default_effort(&served.model).map(String::from)),
            session_id: Some(session.to_string()),
            long_cache: false,
        };
        // Until something came, another model may take over.
        let begun = async {
            let mut events = provider.stream(req).await?;
            match events.next().await {
                Some(e) => Ok((e?, events)),
                None => Err(LlmError::Protocol("the model answered nothing".into())),
            }
        };
        match begun.await {
            Ok((first, events)) => return Ok(Answer { events, first, served, permit }),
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

async fn chat(st: &AppState, org: Uuid, user: Uuid, body: &[u8]) -> Result<Response, Error> {
    let b: Body = serde_json::from_slice(body).map_err(|e| bad(format!("the body is not a chat request: {e}")))?;
    let asked = read(&b)?;
    let key = conversation(user, &asked);
    let answer = open(st, lineup(st, org, b.model.trim(), key, &asked).await?, &asked, key).await?;
    let made = Made {
        id: format!("chatcmpl-{}", Uuid::new_v4().simple()),
        created: chrono::Utc::now().timestamp(),
        model: b.model,
    };
    // Which model it was, for rules.
    let by = HeaderValue::from_str(&answer.served.model).ok();
    let mut r = if b.stream == Some(true) {
        let with_usage = b.stream_options.as_ref().is_some_and(|o| o["include_usage"] == true);
        stream(st.clone(), answer, made, with_usage)
    } else {
        whole(st, answer, &made).await?
    };
    if let Some(by) = by {
        r.headers_mut().insert("x-gx-model", by);
    }
    Ok(r)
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

async fn whole(st: &AppState, a: Answer, made: &Made) -> Result<Response, Error> {
    let Answer { mut events, first, served, permit } = a;
    let mut next = Some(first);
    let mut thinking = String::new();
    while let Some(e) = next {
        match e {
            StreamEvent::ThinkingDelta(t) => thinking.push_str(&t),
            StreamEvent::Done { content, stop_reason, usage } => {
                count(st, &served, &permit, &usage).await;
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
        next = events.next().await.transpose()?;
    }
    Err(LlmError::Protocol("the answer broke off".into()).into())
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

struct Streaming {
    st: AppState,
    made: Made,
    with_usage: bool,
    events: EventStream,
    served: Choice,
    permit: Option<Permit>,
    /// The event to go on with; None asks for the next.
    next: Option<StreamEvent>,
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
            let event = match self.next.take() {
                Some(e) => Ok(e),
                None => match self.events.next().await {
                    Some(e) => e,
                    None => Err(LlmError::Protocol("the answer broke off".into())),
                },
            };
            match event {
                Ok(e) => {
                    self.ready.extend(
                        chunks(&self.made, &e, self.with_usage).iter().map(|c| Event::default().data(c.to_string())),
                    );
                    if let StreamEvent::Done { usage, .. } = &e {
                        count(&self.st, &self.served, &self.permit, usage).await;
                        self.permit = None;
                        self.ready.push_back(Event::default().data("[DONE]"));
                        self.over = true;
                    }
                }
                Err(e) => {
                    tracing::warn!("{} broke off: {e}", self.served.model);
                    self.ready.push_back(Event::default().data(Error::from(e).json().to_string()));
                    self.over = true;
                }
            }
        }
    }
}

fn stream(st: AppState, a: Answer, made: Made, with_usage: bool) -> Response {
    let role = Event::default().data(made.chunk(json!({ "role": "assistant", "content": "" }), None).to_string());
    let s = Streaming {
        st,
        made,
        with_usage,
        events: a.events,
        served: a.served,
        permit: a.permit,
        next: Some(a.first),
        ready: VecDeque::from([role]),
        over: false,
    };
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
        assert!(with("response_format", json!({ "type": "text" })).is_ok());
        for (k, v) in [
            ("n", json!(2)),
            ("stop", json!("x")),
            ("response_format", json!({ "type": "json_object" })),
            ("tool_choice", json!("required")),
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
    fn provider_errors_are_not_the_callers() {
        let status = |s| Error::from(LlmError::Api { status: s, message: String::new() }).status.as_u16();
        assert_eq!((status(401), status(429), status(400), status(529)), (502, 429, 400, 502));
    }
}
