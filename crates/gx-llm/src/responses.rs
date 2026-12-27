//! OpenAI Responses API (stateless: `store: false`, reasoning replayed as encrypted items).
//! Used by the ChatGPT Codex backend and by gateways for `gpt-*` models.
use crate::*;
use eventsource_stream::Eventsource;
use serde_json::{json, Value};

/// Opaque-block provider tag for reasoning items.
const OPAQUE: &str = "openai_responses";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flavor {
    /// The public Responses API (or a gateway's copy of it).
    Api,
    /// The ChatGPT Codex backend: requires `instructions`, rejects `max_output_tokens`.
    Codex,
}

fn data_url(media_type: &str, data: &str) -> String {
    format!("data:{media_type};base64,{data}")
}

/// Map our effort levels onto `reasoning.effort`.
fn effort(e: &str) -> &str {
    match e {
        "max" => "xhigh",
        o => o,
    }
}

pub(crate) fn request_body(req: &ChatRequest, flavor: Flavor) -> Value {
    let mut input = Vec::new();
    for m in &req.messages {
        match m.role {
            Role::Assistant => {
                for b in &m.content {
                    match b {
                        ContentBlock::Text { text } if !text.is_empty() => input.push(json!({
                            "type": "message", "role": "assistant",
                            "content": [{ "type": "output_text", "text": text }],
                        })),
                        ContentBlock::ToolUse { id, name, input: args } => input.push(json!({
                            "type": "function_call", "call_id": id, "name": name, "arguments": args.to_string(),
                        })),
                        ContentBlock::Opaque { provider, raw } if provider == OPAQUE => {
                            // Items are not persisted with store=false, so never refer to them by id.
                            let mut item = raw.clone();
                            if let Some(o) = item.as_object_mut() {
                                o.remove("id");
                            }
                            input.push(item);
                        }
                        _ => {}
                    }
                }
            }
            Role::User => {
                let mut parts = Vec::new();
                for b in &m.content {
                    match b {
                        ContentBlock::ToolResult { tool_use_id, content, is_error } => {
                            let mut text: String = content
                                .iter()
                                .filter_map(|p| match p {
                                    ToolResultPart::Text { text } => Some(text.as_str()),
                                    _ => None,
                                })
                                .collect::<Vec<_>>()
                                .join("\n");
                            for p in content {
                                if let ToolResultPart::Image { media_type, data } = p {
                                    parts.push(
                                        json!({ "type": "input_image", "image_url": data_url(media_type, data) }),
                                    );
                                    text.push_str("\n[image attached in the next message]");
                                }
                            }
                            if *is_error {
                                text = format!("ERROR: {text}");
                            }
                            input.push(
                                json!({ "type": "function_call_output", "call_id": tool_use_id, "output": text }),
                            );
                        }
                        ContentBlock::Text { text } if !text.is_empty() => {
                            parts.push(json!({ "type": "input_text", "text": text }))
                        }
                        ContentBlock::Image { media_type, data, .. } => {
                            parts.push(json!({ "type": "input_image", "image_url": data_url(media_type, data) }))
                        }
                        ContentBlock::File { .. } => {
                            parts.push(json!({ "type": "input_text", "text": b.file_note().unwrap_or_default() }))
                        }
                        _ => {}
                    }
                }
                if !parts.is_empty() {
                    input.push(json!({ "type": "message", "role": "user", "content": parts }));
                }
            }
        }
    }
    let instructions = if req.system.is_empty() && flavor == Flavor::Codex {
        "You are a helpful assistant.".to_string()
    } else {
        req.system.clone()
    };
    let mut body = json!({
        "model": req.model,
        "input": input,
        "stream": true,
        "store": false,
        "include": ["reasoning.encrypted_content"],
    });
    if !instructions.is_empty() {
        body["instructions"] = json!(instructions);
    }
    if !req.tools.is_empty() {
        body["tools"] = json!(req
            .tools
            .iter()
            .map(|t| json!({ "type": "function", "name": t.name, "description": t.description, "parameters": t.input_schema, "strict": false }))
            .collect::<Vec<_>>());
        body["tool_choice"] = match &req.options.tool_choice {
            ToolChoice::Auto => json!("auto"),
            ToolChoice::Required => json!("required"),
            ToolChoice::Named(n) => json!({ "type": "function", "name": n }),
        };
        body["parallel_tool_calls"] = json!(req.options.parallel_tool_calls.unwrap_or(true));
    }
    if let Some(e) = &req.effort {
        body["reasoning"] = json!({ "effort": effort(e), "summary": "auto" });
    }
    if flavor == Flavor::Api {
        body["max_output_tokens"] = json!(req.max_tokens);
        put(&mut body, "temperature", &req.options.sampling.temperature);
        put(&mut body, "top_p", &req.options.sampling.top_p);
    }
    if let Some(f) = &req.options.format {
        body["text"] = json!({ "format": f.openai(false) });
    }
    // Requests with the same key go to the same cache: one key per conversation.
    if let Some(s) = &req.session_id {
        body["prompt_cache_key"] = json!(s);
    }
    body
}

#[derive(Default)]
pub(crate) struct Accumulator {
    /// Finished output items in order.
    items: Vec<Value>,
    usage: Usage,
    incomplete: Option<String>,
    done: bool,
}

impl Accumulator {
    fn finish(&mut self, response: &Value) -> StreamEvent {
        self.done = true;
        if self.items.is_empty() {
            if let Some(out) = response["output"].as_array() {
                self.items = out.clone();
            }
        }
        let mut content = Vec::new();
        for item in std::mem::take(&mut self.items) {
            match item["type"].as_str() {
                Some("message") => {
                    let text: String = item["content"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join(""))
                        .unwrap_or_default();
                    if !text.is_empty() {
                        content.push(ContentBlock::Text { text });
                    }
                }
                Some("function_call") => {
                    let args = item["arguments"].as_str().unwrap_or("");
                    let input = if args.trim().is_empty() {
                        json!({})
                    } else {
                        serde_json::from_str(args).unwrap_or_else(|_| json!({ INVALID_JSON_KEY: args }))
                    };
                    content.push(ContentBlock::ToolUse {
                        id: item["call_id"].as_str().unwrap_or_default().into(),
                        name: item["name"].as_str().unwrap_or_default().into(),
                        input,
                    });
                }
                Some("reasoning") if item.get("encrypted_content").is_some_and(|c| c.is_string()) => {
                    content.push(ContentBlock::Opaque { provider: OPAQUE.into(), raw: item });
                }
                _ => {}
            }
        }
        let has_calls = content.iter().any(|c| matches!(c, ContentBlock::ToolUse { .. }));
        let stop = if has_calls {
            StopReason::ToolUse
        } else {
            match self.incomplete.take().as_deref() {
                None => StopReason::EndTurn,
                Some("max_output_tokens") => StopReason::MaxTokens,
                Some("content_filter") => StopReason::Refusal,
                Some(o) => StopReason::Other(o.into()),
            }
        };
        StreamEvent::Done { content, stop_reason: stop, usage: self.usage }
    }

    pub(crate) fn feed(&mut self, data: &str) -> Result<Vec<StreamEvent>, LlmError> {
        if self.done || data.trim() == "[DONE]" {
            return Ok(vec![]);
        }
        if data == crate::anthropic::END_OF_STREAM {
            return Err(LlmError::Protocol("stream ended before the response completed".into()));
        }
        let v: Value = serde_json::from_str(data).map_err(|e| LlmError::Protocol(format!("bad SSE JSON: {e}")))?;
        let mut out = Vec::new();
        match v["type"].as_str().unwrap_or("") {
            "response.output_text.delta" => {
                if let Some(t) = v["delta"].as_str().filter(|t| !t.is_empty()) {
                    out.push(StreamEvent::TextDelta(t.into()));
                }
            }
            "response.reasoning_summary_text.delta" => {
                if let Some(t) = v["delta"].as_str().filter(|t| !t.is_empty()) {
                    out.push(StreamEvent::ThinkingDelta(t.into()));
                }
            }
            "response.reasoning_summary_part.added" if v["summary_index"].as_u64().unwrap_or(0) > 0 => {
                out.push(StreamEvent::ThinkingDelta("\n\n".into()));
            }
            "response.output_item.added" if v["item"]["type"] == "function_call" => {
                out.push(StreamEvent::ToolUseStart {
                    id: v["item"]["call_id"].as_str().unwrap_or_default().into(),
                    name: v["item"]["name"].as_str().unwrap_or_default().into(),
                });
            }
            "response.output_item.done" => self.items.push(v["item"].clone()),
            "response.completed" | "response.incomplete" => {
                let r = &v["response"];
                if let Some(u) = r.get("usage").filter(|u| u.is_object()) {
                    self.usage.input_tokens = u["input_tokens"].as_u64().unwrap_or(0);
                    self.usage.cache_read_tokens = u["input_tokens_details"]["cached_tokens"].as_u64().unwrap_or(0);
                    self.usage.output_tokens = u["output_tokens"].as_u64().unwrap_or(0);
                }
                if v["type"] == "response.incomplete" {
                    self.incomplete =
                        Some(r["incomplete_details"]["reason"].as_str().unwrap_or("incomplete").to_string());
                }
                out.push(self.finish(r));
            }
            "response.failed" => {
                let e = if v["response"]["error"].is_object() { &v["response"]["error"] } else { &v["error"] };
                return Err(LlmError::Api {
                    status: e["status_code"].as_u64().unwrap_or(0) as u16,
                    message: e["message"].as_str().unwrap_or("response failed").into(),
                });
            }
            "error" => {
                let e = if v["error"].is_object() { &v["error"] } else { &v };
                return Err(LlmError::Api {
                    status: 0,
                    message: e["message"].as_str().unwrap_or("stream error").into(),
                });
            }
            _ => {}
        }
        Ok(out)
    }
}

pub(crate) async fn stream(http: &reqwest::Client, ep: &Endpoint, body: Value) -> Result<EventStream, LlmError> {
    let b = ep.post(http).header("accept", "text/event-stream").json(&body);
    let resp = crate::send_with_retry(b).await?;
    let mut acc = Accumulator::default();
    let events = Box::pin(resp.bytes_stream().eventsource());
    Ok(crate::anthropic::async_stream(events, move |data| acc.feed(data)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_reasoning_text_and_calls() {
        let mut acc = Accumulator::default();
        let mut evs = Vec::new();
        for l in [
            r#"{"type":"response.created","response":{}}"#,
            r#"{"type":"response.output_item.done","item":{"type":"reasoning","id":"rs_1","summary":[],"encrypted_content":"enc"}}"#,
            r#"{"type":"response.output_text.delta","delta":"Hi"}"#,
            r#"{"type":"response.output_item.done","item":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Hi"}]}}"#,
            r#"{"type":"response.output_item.added","item":{"type":"function_call","call_id":"call_1","name":"bash","arguments":""}}"#,
            r#"{"type":"response.function_call_arguments.delta","delta":"{\"command\":"}"#,
            r#"{"type":"response.output_item.done","item":{"type":"function_call","call_id":"call_1","name":"bash","arguments":"{\"command\":\"ls\"}"}}"#,
            r#"{"type":"response.completed","response":{"usage":{"input_tokens":9,"output_tokens":4}}}"#,
        ] {
            evs.extend(acc.feed(l).unwrap());
        }
        assert_eq!(evs[0], StreamEvent::TextDelta("Hi".into()));
        assert_eq!(evs[1], StreamEvent::ToolUseStart { id: "call_1".into(), name: "bash".into() });
        let StreamEvent::Done { content, stop_reason, usage } = evs.last().unwrap() else { panic!() };
        assert_eq!(*stop_reason, StopReason::ToolUse);
        assert_eq!(usage.input_tokens, 9);
        assert!(matches!(&content[0], ContentBlock::Opaque { provider, .. } if provider == OPAQUE));
        assert_eq!(content[1], ContentBlock::Text { text: "Hi".into() });
        assert_eq!(
            content[2],
            ContentBlock::ToolUse { id: "call_1".into(), name: "bash".into(), input: json!({"command":"ls"}) }
        );
    }

    #[test]
    fn failures_become_errors() {
        let mut acc = Accumulator::default();
        let e = acc
            .feed(r#"{"type":"response.failed","response":{"error":{"message":"quota exhausted","status_code":402}}}"#)
            .unwrap_err();
        assert!(matches!(e, LlmError::Api { status: 402, .. }));
    }

    #[test]
    fn body_replays_reasoning_without_ids() {
        let req = ChatRequest {
            model: "gpt-5.5".into(),
            system: String::new(),
            messages: vec![
                Message::user_text("hi"),
                Message {
                    role: Role::Assistant,
                    content: vec![
                        ContentBlock::Opaque {
                            provider: OPAQUE.into(),
                            raw: json!({"type":"reasoning","id":"rs_1","encrypted_content":"e","summary":[]}),
                        },
                        ContentBlock::ToolUse { id: "c1".into(), name: "bash".into(), input: json!({"command":"ls"}) },
                    ],
                },
                Message {
                    role: Role::User,
                    content: vec![ContentBlock::ToolResult {
                        tool_use_id: "c1".into(),
                        content: vec![ToolResultPart::Text { text: "a".into() }],
                        is_error: true,
                    }],
                },
            ],
            tools: vec![],
            max_tokens: 10,
            effort: Some("max".into()),
            session_id: Some("s1".into()),
            long_cache: false,
            options: Default::default(),
        };
        let b = request_body(&req, Flavor::Codex);
        let input = b["input"].as_array().unwrap();
        assert_eq!(input[1]["type"], "reasoning");
        assert!(input[1].get("id").is_none());
        assert_eq!(input[2]["arguments"], r#"{"command":"ls"}"#);
        assert_eq!(input[3]["output"], "ERROR: a");
        assert_eq!(b["reasoning"]["effort"], "xhigh");
        assert!(b.get("max_output_tokens").is_none());
        assert_eq!(b["instructions"], "You are a helpful assistant.");
        assert_eq!(b["prompt_cache_key"], "s1");
        assert_eq!(request_body(&req, Flavor::Api)["max_output_tokens"], 10);
    }
}
