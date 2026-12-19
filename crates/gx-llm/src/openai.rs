//! OpenAI-compatible Chat Completions (OpenAI, vLLM, Ollama, OpenRouter, gateways, ...).
use crate::*;
use eventsource_stream::Eventsource;
use serde_json::{json, Value};

fn data_url(media_type: &str, data: &str) -> String {
    format!("data:{media_type};base64,{data}")
}

pub(crate) fn request_body(req: &ChatRequest) -> Value {
    let mut msgs = Vec::new();
    let model = req.model.to_ascii_lowercase();
    if !req.system.is_empty() {
        if model.contains("claude") {
            // Claude through a gateway caches only where marked: mark the system prompt.
            let ttl = if req.long_cache {
                json!({ "type": "ephemeral", "ttl": "1h" })
            } else {
                json!({ "type": "ephemeral" })
            };
            msgs.push(
                json!({ "role": "system", "content": [{ "type": "text", "text": req.system, "cache_control": ttl }] }),
            );
        } else {
            msgs.push(json!({ "role": "system", "content": req.system }));
        }
    }
    for m in &req.messages {
        match m.role {
            Role::Assistant => {
                let text = m.text();
                let calls: Vec<Value> = m
                    .content
                    .iter()
                    .filter_map(|b| match b {
                        ContentBlock::ToolUse { id, name, input } => Some(json!({
                            "id": id, "type": "function",
                            "function": { "name": name, "arguments": input.to_string() }
                        })),
                        _ => None,
                    })
                    .collect();
                let mut v =
                    json!({ "role": "assistant", "content": if text.is_empty() { Value::Null } else { json!(text) } });
                if !calls.is_empty() {
                    v["tool_calls"] = json!(calls);
                }
                msgs.push(v);
            }
            Role::User => {
                // Tool results become `tool` messages; images inside them follow as a user message.
                let mut result_images = Vec::new();
                for b in &m.content {
                    if let ContentBlock::ToolResult { tool_use_id, content, is_error } = b {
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
                                result_images.push(
                                    json!({ "type": "image_url", "image_url": { "url": data_url(media_type, data) } }),
                                );
                                text.push_str("\n[image attached in the next message]");
                            }
                        }
                        if *is_error {
                            text = format!("ERROR: {text}");
                        }
                        msgs.push(json!({ "role": "tool", "tool_call_id": tool_use_id, "content": text }));
                    }
                }
                let mut parts: Vec<Value> = m
                    .content
                    .iter()
                    .filter_map(|b| match b {
                        ContentBlock::Text { text } if !text.is_empty() => {
                            Some(json!({ "type": "text", "text": text }))
                        }
                        ContentBlock::Image { media_type, data } => {
                            Some(json!({ "type": "image_url", "image_url": { "url": data_url(media_type, data) } }))
                        }
                        ContentBlock::File { .. } => Some(json!({ "type": "text", "text": b.file_note()? })),
                        _ => None,
                    })
                    .collect();
                parts.extend(result_images);
                if parts.is_empty() {
                    continue;
                }
                let only_text = parts.iter().all(|p| p["type"] == "text");
                if only_text {
                    let t: Vec<&str> = parts.iter().filter_map(|p| p["text"].as_str()).collect();
                    msgs.push(json!({ "role": "user", "content": t.join("\n") }));
                } else {
                    msgs.push(json!({ "role": "user", "content": parts }));
                }
            }
        }
    }
    let mut body = json!({
        "model": req.model,
        "messages": msgs,
        "stream": true,
        "stream_options": { "include_usage": true },
        "max_tokens": req.max_tokens,
    });
    // OpenAI models: requests with the same key share a cache machine.
    if let Some(s) = req.session_id.as_ref().filter(|_| model.contains("gpt") || model.starts_with("openai/")) {
        body["prompt_cache_key"] = json!(s);
    }
    if !req.tools.is_empty() {
        body["tools"] = json!(req
            .tools
            .iter()
            .map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.input_schema } }))
            .collect::<Vec<_>>());
    }
    body
}

#[derive(Default)]
pub(crate) struct Accumulator {
    text: String,
    calls: Vec<(String, String, String)>,
    finish: Option<StopReason>,
    usage: Usage,
    done: bool,
}

impl Accumulator {
    fn finish_event(&mut self) -> StreamEvent {
        self.done = true;
        let mut content = Vec::new();
        if !self.text.is_empty() {
            content.push(ContentBlock::Text { text: std::mem::take(&mut self.text) });
        }
        for (id, name, args) in std::mem::take(&mut self.calls) {
            let input = if args.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&args).unwrap_or_else(|_| json!({ INVALID_JSON_KEY: args }))
            };
            content.push(ContentBlock::ToolUse { id, name, input });
        }
        let has_calls = content.iter().any(|c| matches!(c, ContentBlock::ToolUse { .. }));
        let stop = match self.finish.take() {
            Some(StopReason::EndTurn) if has_calls => StopReason::ToolUse,
            Some(s) => s,
            None if has_calls => StopReason::ToolUse,
            None => StopReason::EndTurn,
        };
        StreamEvent::Done { content, stop_reason: stop, usage: self.usage }
    }

    pub(crate) fn feed(&mut self, data: &str) -> Result<Vec<StreamEvent>, LlmError> {
        if self.done {
            return Ok(vec![]);
        }
        if data.trim() == "[DONE]" || data == crate::anthropic::END_OF_STREAM {
            return Ok(vec![self.finish_event()]);
        }
        let v: Value = serde_json::from_str(data).map_err(|e| LlmError::Protocol(format!("bad SSE JSON: {e}")))?;
        if let Some(err) = v.get("error") {
            return Err(LlmError::Api { status: 0, message: err["message"].as_str().unwrap_or("stream error").into() });
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            self.usage.input_tokens = u["prompt_tokens"].as_u64().unwrap_or(self.usage.input_tokens);
            self.usage.output_tokens = u["completion_tokens"].as_u64().unwrap_or(self.usage.output_tokens);
            self.usage.cache_read_tokens =
                u["prompt_tokens_details"]["cached_tokens"].as_u64().unwrap_or(self.usage.cache_read_tokens);
            self.usage.cache_write_tokens =
                u["prompt_tokens_details"]["cache_write_tokens"].as_u64().unwrap_or(self.usage.cache_write_tokens);
        }
        let mut out = Vec::new();
        let Some(choice) = v["choices"].get(0) else { return Ok(out) };
        let d = &choice["delta"];
        if let Some(t) = d["content"].as_str() {
            if !t.is_empty() {
                self.text.push_str(t);
                out.push(StreamEvent::TextDelta(t.into()));
            }
        }
        if let Some(calls) = d["tool_calls"].as_array() {
            for c in calls {
                let i = c["index"].as_u64().unwrap_or(self.calls.len() as u64) as usize;
                while self.calls.len() <= i {
                    self.calls.push(Default::default());
                }
                let slot = &mut self.calls[i];
                if let Some(id) = c["id"].as_str() {
                    slot.0 = id.into();
                }
                if let Some(n) = c["function"]["name"].as_str() {
                    slot.1.push_str(n);
                    out.push(StreamEvent::ToolUseStart { id: slot.0.clone(), name: slot.1.clone() });
                }
                if let Some(a) = c["function"]["arguments"].as_str() {
                    slot.2.push_str(a);
                }
            }
        }
        if let Some(f) = choice["finish_reason"].as_str() {
            self.finish = Some(match f {
                "stop" => StopReason::EndTurn,
                "tool_calls" | "function_call" => StopReason::ToolUse,
                "length" => StopReason::MaxTokens,
                "content_filter" => StopReason::Refusal,
                o => StopReason::Other(o.into()),
            });
        }
        // Give tool calls without ids a stable id.
        for (n, c) in self.calls.iter_mut().enumerate() {
            if c.0.is_empty() && !c.1.is_empty() {
                c.0 = format!("call_{n}");
            }
        }
        Ok(out)
    }
}

/// Stream a Chat Completions request, with `extra`'s fields (an object, or null) added
/// to the body.
pub(crate) async fn stream_with(
    http: &reqwest::Client,
    ep: &Endpoint,
    req: ChatRequest,
    extra: Value,
) -> Result<EventStream, LlmError> {
    let mut body = request_body(&req);
    if let (Value::Object(b), Value::Object(x)) = (&mut body, extra) {
        b.extend(x);
    }
    let resp = crate::send_with_retry(ep.post(http).json(&body)).await?;
    let mut acc = Accumulator::default();
    let events = Box::pin(resp.bytes_stream().eventsource());
    let main = crate::anthropic::async_stream(events, move |data| acc.feed(data));
    Ok(main)
}

pub(crate) async fn list_models(http: &reqwest::Client, ep: &Endpoint) -> Result<Vec<crate::ModelInfo>, LlmError> {
    let v = crate::json_body(crate::send_with_retry(ep.get(http)).await?).await?;
    Ok(crate::models::from_list(&v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_text_and_tool_calls() {
        let mut acc = Accumulator::default();
        let mut evs = Vec::new();
        for l in [
            r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"Hi"}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"bash","arguments":"{\"comm"}}]}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"and\":\"pwd\"}"}}]}}]}"#,
            r#"{"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}"#,
            r#"{"choices":[],"usage":{"prompt_tokens":5,"completion_tokens":7}}"#,
            "[DONE]",
        ] {
            evs.extend(acc.feed(l).unwrap());
        }
        let StreamEvent::Done { content, stop_reason, usage } = evs.last().unwrap() else { panic!() };
        assert_eq!(*stop_reason, StopReason::ToolUse);
        assert_eq!(usage.output_tokens, 7);
        assert_eq!(content[0], ContentBlock::Text { text: "Hi".into() });
        assert_eq!(
            content[1],
            ContentBlock::ToolUse { id: "call_a".into(), name: "bash".into(), input: json!({"command":"pwd"}) }
        );
    }

    #[test]
    fn tool_results_become_tool_messages() {
        let req = ChatRequest {
            model: "m".into(),
            system: "s".into(),
            messages: vec![
                Message {
                    role: Role::Assistant,
                    content: vec![ContentBlock::ToolUse { id: "c1".into(), name: "computer".into(), input: json!({}) }],
                },
                Message {
                    role: Role::User,
                    content: vec![ContentBlock::ToolResult {
                        tool_use_id: "c1".into(),
                        content: vec![
                            ToolResultPart::Text { text: "shot".into() },
                            ToolResultPart::Image { media_type: "image/png".into(), data: "AAA".into() },
                        ],
                        is_error: false,
                    }],
                },
            ],
            tools: vec![],
            max_tokens: 100,
            effort: None,
            session_id: None,
            long_cache: false,
        };
        let b = request_body(&req);
        let m = b["messages"].as_array().unwrap();
        assert_eq!(m[0]["role"], "system");
        assert_eq!(m[1]["tool_calls"][0]["function"]["arguments"], "{}");
        assert_eq!(m[2]["role"], "tool");
        assert_eq!(m[3]["role"], "user");
        assert_eq!(m[3]["content"][0]["image_url"]["url"], "data:image/png;base64,AAA");
    }
}
