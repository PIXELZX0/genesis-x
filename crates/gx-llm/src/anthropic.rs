//! Anthropic Messages API (raw HTTP + SSE).
use crate::*;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use serde_json::{json, Value};

pub(crate) const DEFAULT_BASE: &str = "https://api.anthropic.com";
pub(crate) const API_VERSION: &str = "2026-10-21";
const VERTEX_VERSION: &str = "vertex-2023-10-16";
/// Server-side refusal fallback; sent for models that support it on the first-party API.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

fn base(p: &Provider) -> String {
    p.base_url
        .clone()
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| DEFAULT_BASE.into())
        .trim_end_matches('/')
        .to_string()
}

fn supports_fallbacks(model: &str) -> bool {
    ["claude-opus-5-5", "claude-sonnet-5-5", "claude-opus-5", "claude-fable-5-1", "claude-fable-5-2"].contains(&model)
}

fn block_to_wire(b: &ContentBlock) -> Option<Value> {
    Some(match b {
        ContentBlock::Text { text } if text.is_empty() => return None,
        ContentBlock::Text { text } => json!({ "type": "text", "text": text }),
        ContentBlock::Image { media_type, data, .. } => {
            json!({ "type": "image", "source": { "type": "base64", "media_type": media_type, "data": data } })
        }
        ContentBlock::ToolUse { id, name, input } => {
            json!({ "type": "tool_use", "id": id, "name": name, "input": input })
        }
        ContentBlock::ToolResult { tool_use_id, content, is_error } => {
            let parts: Vec<Value> = content
                .iter()
                .filter_map(|p| match p {
                    ToolResultPart::Text { text } if text.is_empty() => None,
                    ToolResultPart::Text { text } => Some(json!({ "type": "text", "text": text })),
                    ToolResultPart::Image { media_type, data } => Some(
                        json!({ "type": "image", "source": { "type": "base64", "media_type": media_type, "data": data } }),
                    ),
                    ToolResultPart::File { .. } => None,
                })
                .collect();
            let mut v = json!({ "type": "tool_result", "tool_use_id": tool_use_id, "content": parts });
            if *is_error {
                v["is_error"] = json!(true);
            }
            v
        }
        ContentBlock::File { .. } => json!({ "type": "text", "text": b.file_note()? }),
        ContentBlock::Opaque { provider, raw } if provider == "anthropic" => raw.clone(),
        ContentBlock::Opaque { .. } => return None,
    })
}

pub(crate) fn request_body(req: &ChatRequest) -> Value {
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|m| {
            json!({
                "role": match m.role { Role::User => "user", Role::Assistant => "assistant" },
                "content": m.content.iter().filter_map(block_to_wire).collect::<Vec<_>>(),
            })
        })
        .collect();
    let tools: Vec<Value> = req
        .tools
        .iter()
        .map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.input_schema, "eager_input_streaming": true }))
        .collect();
    let mut body = json!({
        "model": req.model,
        "max_tokens": req.max_tokens,
        "stream": true,
        "messages": messages,
    });
    // Prompt caching: an explicit breakpoint on the static system prompt plus top-level
    // automatic caching, which follows the growing conversation tail.
    // The 1-hour lifetime goes on both markers: a longer entry may not follow a shorter one.
    let marker =
        if req.long_cache { json!({ "type": "ephemeral", "ttl": "1h" }) } else { json!({ "type": "ephemeral" }) };
    body["cache_control"] = marker.clone();
    // It takes schemas, but has no setting for just any JSON.
    let system =
        if req.options.format == Some(AnswerFormat::Json) { req.system_with_format() } else { req.system.clone() };
    if !system.is_empty() {
        body["system"] = json!([{ "type": "text", "text": system, "cache_control": marker }]);
    }
    if !tools.is_empty() {
        body["tools"] = json!(tools);
        let mut choice = match &req.options.tool_choice {
            ToolChoice::Auto => json!({ "type": "auto" }),
            ToolChoice::Required => json!({ "type": "any" }),
            ToolChoice::Named(n) => json!({ "type": "tool", "name": n }),
        };
        if req.options.parallel_tool_calls == Some(false) {
            choice["disable_parallel_tool_use"] = json!(true);
        }
        if choice != json!({ "type": "auto" }) {
            body["tool_choice"] = choice;
        }
    }
    if let Some(e) = &req.effort {
        body["output_config"] = json!({ "effort": e });
    }
    if let Some(AnswerFormat::Schema { schema, .. }) = &req.options.format {
        body["output_config"]["format"] = json!({ "type": "json_schema", "schema": schema });
    }
    put(&mut body, "temperature", &req.options.sampling.temperature);
    put(&mut body, "top_p", &req.options.sampling.top_p);
    if !req.options.stop.is_empty() {
        body["stop_sequences"] = json!(req.options.stop);
    }
    if supports_fallbacks(&req.model) {
        body["fallbacks"] = json!("default");
    }
    body
}

/// Who serves the Messages API: some request features only exist on the first-party API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flavor {
    FirstParty,
    /// A proxy or gateway speaking the Messages API.
    Gateway,
    /// Anthropic on Vertex AI: the model is in the URL and `anthropic_version` in the body.
    Vertex,
}

pub(crate) fn body_for(req: &ChatRequest, flavor: Flavor) -> Value {
    let mut body = request_body(req);
    let obj = body.as_object_mut().expect("object");
    if flavor != Flavor::FirstParty {
        // Automatic (top-level) caching and fallbacks are first-party features; keep the
        // explicit cache marker on the system prompt, which gateways and clouds accept.
        obj.remove("cache_control");
        obj.remove("fallbacks");
    }
    if flavor == Flavor::Vertex {
        obj.remove("model");
        obj.insert("anthropic_version".into(), json!(VERTEX_VERSION));
    }
    body
}

pub(crate) async fn stream(
    http: &reqwest::Client,
    ep: &Endpoint,
    flavor: Flavor,
    req: ChatRequest,
) -> Result<EventStream, LlmError> {
    let body = body_for(&req, flavor);
    let mut builder = ep.post(http).header("content-type", "application/json");
    if flavor != Flavor::Vertex {
        builder = builder.header("anthropic-version", API_VERSION);
    }
    if flavor == Flavor::FirstParty && body.get("fallbacks").is_some() {
        builder = builder.header("anthropic-beta", FALLBACK_BETA);
    }
    let resp = crate::send_with_retry(builder.json(&body)).await?;
    let events = Box::pin(resp.bytes_stream().eventsource());
    let mut acc = Accumulator::default();
    let s = async_stream(events, move |data: &str| acc.feed(data));
    Ok(s)
}

/// Marker fed to a parser when the HTTP stream ends.
pub(crate) const END_OF_STREAM: &str = "\u{0}eos";

/// Turn an SSE event stream into our events with a stateful parser. When the stream
/// ends before the parser produced `Done`, the parser receives [`END_OF_STREAM`].
pub(crate) fn async_stream<S, F>(events: S, parse: F) -> EventStream
where
    S: futures::Stream<Item = Result<eventsource_stream::Event, eventsource_stream::EventStreamError<reqwest::Error>>>
        + Send
        + Unpin
        + 'static,
    F: FnMut(&str) -> Result<Vec<StreamEvent>, LlmError> + Send + 'static,
{
    struct St<S, F> {
        /// None once the message is complete or failed.
        events: Option<S>,
        parse: F,
    }
    futures::stream::unfold(St { events: Some(events), parse }, |mut st| async move {
        let mut events = st.events.take()?;
        let next = events.next().await;
        let ended = next.is_none();
        let batch: Vec<Result<StreamEvent, LlmError>> = match next {
            Some(Ok(ev)) => match (st.parse)(&ev.data) {
                Ok(evs) => evs.into_iter().map(Ok).collect(),
                Err(e) => vec![Err(e)],
            },
            Some(Err(e)) => vec![Err(LlmError::Http(e.to_string()))],
            None => match (st.parse)(END_OF_STREAM) {
                Ok(evs) if !evs.is_empty() => evs.into_iter().map(Ok).collect(),
                Ok(_) => vec![Err(LlmError::Protocol("stream ended before the message was complete".into()))],
                Err(e) => vec![Err(e)],
            },
        };
        let done = batch.iter().any(|e| matches!(e, Ok(StreamEvent::Done { .. })));
        if done && !ended {
            read_to_end(events);
        } else if !done && batch.iter().all(Result::is_ok) {
            st.events = Some(events);
        }
        Some((futures::stream::iter(batch), st))
    })
    .flatten()
    .boxed()
}

/// Read what is left of a response after its last event: only the mark of its end. The
/// connection takes the next call once the response was read to there, and is closed if not.
pub(crate) fn read_to_end<S: futures::Stream + Send + Unpin + 'static>(mut events: S) {
    tokio::spawn(tokio::time::timeout(std::time::Duration::from_secs(5), async move {
        while events.next().await.is_some() {}
    }));
}

#[derive(Default)]
pub(crate) struct Accumulator {
    blocks: Vec<Value>,
    partial: Vec<String>,
    usage: Usage,
    stop: Option<StopReason>,
}

impl Accumulator {
    pub(crate) fn feed(&mut self, data: &str) -> Result<Vec<StreamEvent>, LlmError> {
        if data == END_OF_STREAM {
            return Ok(vec![]);
        }
        let v: Value = serde_json::from_str(data).map_err(|e| LlmError::Protocol(format!("bad SSE JSON: {e}")))?;
        let mut out = Vec::new();
        match v["type"].as_str().unwrap_or("") {
            "message_start" => {
                let u = &v["message"]["usage"];
                self.usage.cache_read_tokens = u["cache_read_input_tokens"].as_u64().unwrap_or(0);
                self.usage.cache_write_tokens = u["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                self.usage.input_tokens = u["input_tokens"].as_u64().unwrap_or(0)
                    + self.usage.cache_read_tokens
                    + self.usage.cache_write_tokens;
            }
            "content_block_start" => {
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                if self.blocks.len() <= i {
                    self.blocks.resize(i + 1, Value::Null);
                    self.partial.resize(i + 1, String::new());
                }
                let block = v["content_block"].clone();
                if block["type"] == "tool_use" {
                    out.push(StreamEvent::ToolUseStart {
                        id: block["id"].as_str().unwrap_or_default().into(),
                        name: block["name"].as_str().unwrap_or_default().into(),
                    });
                }
                self.blocks[i] = block;
            }
            "content_block_delta" => {
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                let Some(block) = self.blocks.get_mut(i) else { return Ok(out) };
                let d = &v["delta"];
                // In place: a long answer comes in thousands of pieces.
                let append = |block: &mut Value, key: &str, s: &str| match &mut block[key] {
                    Value::String(cur) => cur.push_str(s),
                    empty => *empty = s.into(),
                };
                match d["type"].as_str().unwrap_or("") {
                    "text_delta" => {
                        let t = d["text"].as_str().unwrap_or("");
                        append(block, "text", t);
                        out.push(StreamEvent::TextDelta(t.to_string()));
                    }
                    "thinking_delta" => {
                        let t = d["thinking"].as_str().unwrap_or("");
                        append(block, "thinking", t);
                        if !t.is_empty() {
                            out.push(StreamEvent::ThinkingDelta(t.to_string()));
                        }
                    }
                    "signature_delta" => append(block, "signature", d["signature"].as_str().unwrap_or("")),
                    "input_json_delta" => self.partial[i].push_str(d["partial_json"].as_str().unwrap_or("")),
                    "citations_delta" => {
                        if !block["citations"].is_array() {
                            block["citations"] = Value::Array(vec![]);
                        }
                        block["citations"].as_array_mut().expect("array").push(d["citation"].clone());
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                if let Some(block) = self.blocks.get_mut(i) {
                    if block["type"] == "tool_use" || block["type"] == "server_tool_use" {
                        let raw = std::mem::take(&mut self.partial[i]);
                        block["input"] = if raw.trim().is_empty() {
                            serde_json::json!({})
                        } else {
                            serde_json::from_str(&raw).unwrap_or_else(|_| serde_json::json!({ INVALID_JSON_KEY: raw }))
                        };
                    }
                }
            }
            "message_delta" => {
                if let Some(r) = v["delta"]["stop_reason"].as_str() {
                    self.stop = Some(match r {
                        "end_turn" | "stop_sequence" => StopReason::EndTurn,
                        "tool_use" => StopReason::ToolUse,
                        "max_tokens" => StopReason::MaxTokens,
                        "refusal" => StopReason::Refusal,
                        "pause_turn" => StopReason::PauseTurn,
                        o => StopReason::Other(o.into()),
                    });
                }
                if let Some(o) = v["usage"]["output_tokens"].as_u64() {
                    self.usage.output_tokens = o;
                }
            }
            "message_stop" => {
                let content = std::mem::take(&mut self.blocks)
                    .into_iter()
                    .filter(|b| !b.is_null())
                    .map(|b| match b["type"].as_str() {
                        Some("text") if b.get("citations").is_none() => {
                            ContentBlock::Text { text: b["text"].as_str().unwrap_or("").into() }
                        }
                        Some("tool_use") => ContentBlock::ToolUse {
                            id: b["id"].as_str().unwrap_or("").into(),
                            name: b["name"].as_str().unwrap_or("").into(),
                            input: b["input"].clone(),
                        },
                        _ => ContentBlock::Opaque { provider: "anthropic".into(), raw: b },
                    })
                    .collect();
                out.push(StreamEvent::Done {
                    content,
                    stop_reason: self.stop.take().unwrap_or(StopReason::EndTurn),
                    usage: self.usage,
                });
            }
            "error" => {
                return Err(LlmError::Api {
                    status: 0,
                    message: v["error"]["message"].as_str().unwrap_or("stream error").to_string(),
                })
            }
            _ => {}
        }
        Ok(out)
    }
}

pub(crate) async fn list_models(http: &reqwest::Client, p: &Provider) -> Result<Vec<crate::ModelInfo>, LlmError> {
    let key = p.api_key.clone().ok_or_else(|| LlmError::Config("Anthropic API key missing".into()))?;
    let b = http
        .get(format!("{}/v1/models?limit=100", base(p)))
        .header("x-api-key", key)
        .header("anthropic-version", API_VERSION);
    let v: Value = crate::send_with_retry(b).await?.json().await.map_err(|e| LlmError::Protocol(e.to_string()))?;
    Ok(crate::models::from_list(&v))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SSE: &[&str] = &[
        r#"{"type":"message_start","message":{"id":"msg_1","usage":{"input_tokens":12}}}"#,
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}}"#,
        r#"{"type":"content_block_stop","index":0}"#,
        r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Let me "}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"check."}}"#,
        r#"{"type":"content_block_stop","index":1}"#,
        r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_1","name":"bash","input":{}}}"#,
        r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"command\": \"ls"}}"#,
        r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":" -la\"}"}}"#,
        r#"{"type":"content_block_stop","index":2}"#,
        r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":30}}"#,
        r#"{"type":"message_stop"}"#,
    ];

    #[test]
    fn parses_stream_with_thinking_text_and_tool_use() {
        let mut acc = Accumulator::default();
        let mut events = Vec::new();
        for line in SSE {
            events.extend(acc.feed(line).unwrap());
        }
        assert_eq!(events[0], StreamEvent::TextDelta("Let me ".into()));
        assert!(events.contains(&StreamEvent::ToolUseStart { id: "toolu_1".into(), name: "bash".into() }));
        let StreamEvent::Done { content, stop_reason, usage } = events.last().unwrap().clone() else { panic!() };
        assert_eq!(stop_reason, StopReason::ToolUse);
        assert_eq!(usage, Usage { input_tokens: 12, output_tokens: 30, ..Default::default() });
        assert_eq!(content.len(), 3);
        assert!(matches!(&content[0], ContentBlock::Opaque { raw, .. } if raw["signature"] == "sig"));
        assert_eq!(content[1], ContentBlock::Text { text: "Let me check.".into() });
        assert_eq!(
            content[2],
            ContentBlock::ToolUse { id: "toolu_1".into(), name: "bash".into(), input: json!({"command": "ls -la"}) }
        );
    }

    #[test]
    fn invalid_tool_json_is_flagged() {
        let mut acc = Accumulator::default();
        for l in [
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t","name":"bash","input":{}}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"command\": \"l"}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
        ] {
            acc.feed(l).unwrap();
        }
        let evs = acc.feed(r#"{"type":"message_stop"}"#).unwrap();
        let StreamEvent::Done { content, .. } = &evs[0] else { panic!() };
        let ContentBlock::ToolUse { input, .. } = &content[0] else { panic!() };
        assert!(input.get(INVALID_JSON_KEY).is_some());
    }

    #[test]
    fn vertex_and_gateway_bodies() {
        let req = ChatRequest {
            model: "claude-opus-5-5".into(),
            system: "sys".into(),
            messages: vec![Message::user_text("hi")],
            tools: vec![],
            max_tokens: 10,
            effort: None,
            session_id: None,
            long_cache: false,
            options: Default::default(),
        };
        let first = body_for(&req, Flavor::FirstParty);
        assert!(first.get("cache_control").is_some() && first.get("fallbacks").is_some());
        let gw = body_for(&req, Flavor::Gateway);
        assert!(gw.get("cache_control").is_none() && gw.get("fallbacks").is_none());
        assert_eq!(gw["model"], "claude-opus-5-5");
        let v = body_for(&req, Flavor::Vertex);
        assert!(v.get("model").is_none());
        assert_eq!(v["anthropic_version"], VERTEX_VERSION);
    }

    #[test]
    fn request_body_shapes() {
        let req = ChatRequest {
            model: "claude-opus-5-5".into(),
            system: "sys".into(),
            messages: vec![
                Message::user_text("hi"),
                Message {
                    role: Role::Assistant,
                    content: vec![
                        ContentBlock::Opaque {
                            provider: "anthropic".into(),
                            raw: json!({"type":"thinking","thinking":"","signature":"s"}),
                        },
                        ContentBlock::Opaque { provider: "other".into(), raw: json!({"x":1}) },
                        ContentBlock::ToolUse { id: "t".into(), name: "bash".into(), input: json!({}) },
                    ],
                },
                Message {
                    role: Role::User,
                    content: vec![ContentBlock::ToolResult {
                        tool_use_id: "t".into(),
                        content: vec![ToolResultPart::Text { text: "ok".into() }],
                        is_error: true,
                    }],
                },
            ],
            tools: vec![ToolSpec {
                name: "bash".into(),
                description: "d".into(),
                input_schema: json!({"type":"object"}),
            }],
            max_tokens: 64000,
            effort: Some("high".into()),
            session_id: None,
            long_cache: false,
            options: Default::default(),
        };
        let b = request_body(&req);
        assert_eq!(b["messages"][1]["content"].as_array().unwrap().len(), 2, "foreign opaque block dropped");
        assert_eq!(b["messages"][2]["content"][0]["is_error"], true);
        assert_eq!(b["tools"][0]["eager_input_streaming"], true);
        assert_eq!(b["output_config"]["effort"], "high");
        assert_eq!(b["fallbacks"], "default");
        assert_eq!(b["cache_control"]["type"], "ephemeral");
        assert_eq!(b["system"][0]["cache_control"]["type"], "ephemeral");
        assert!(b["cache_control"].get("ttl").is_none());
        // An hour on both markers: a longer entry may not follow a shorter one.
        let b = request_body(&ChatRequest { long_cache: true, ..req });
        assert_eq!(b["cache_control"]["ttl"], "1h");
        assert_eq!(b["system"][0]["cache_control"]["ttl"], "1h");
    }
}
