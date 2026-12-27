//! OpenAI-compatible Chat Completions (OpenAI, vLLM, Ollama, OpenRouter, gateways, ...).
use crate::*;
use eventsource_stream::Eventsource;
use serde_json::{json, Value};

fn data_url(media_type: &str, data: &str) -> String {
    format!("data:{media_type};base64,{data}")
}

/// Opaque-block provider tag for the reasoning of a Chat Completions reply:
/// `{ "kind": <provider kind>, "type": "thinking", "thinking": … }` (shown in the chat),
/// or `"type": "encrypted_reasoning", "data": …` where the provider encrypts it.
pub(crate) const OPAQUE: &str = "chat_reasoning";

/// How one gateway's Chat Completions differ from plain OpenAI.
#[derive(Debug, Default)]
pub(crate) struct ChatOpts {
    /// The provider kind, which tags the reasoning kept for replay.
    pub kind: std::borrow::Cow<'static, str>,
    /// Fields added to every body (an object, or null).
    pub extra: Value,
    /// The assistant-message field the provider wants its earlier reasoning back in
    /// (`reasoning_content`, or `reasoning`). Reasoning goes back only to the kind that
    /// wrote it; other servers can refuse unknown fields.
    pub replay: Option<&'static str>,
    /// The reasoning is encrypted (SubQ): keep it for replay, never show it.
    pub hidden_reasoning: bool,
}

pub(crate) fn request_body(req: &ChatRequest, opts: &ChatOpts) -> Value {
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
                if let Some(field) = opts.replay {
                    let kept = m.content.iter().find_map(|b| match b {
                        ContentBlock::Opaque { provider, raw } if provider == OPAQUE && raw["kind"] == *opts.kind => {
                            raw["thinking"].as_str().or(raw["data"].as_str())
                        }
                        _ => None,
                    });
                    match kept {
                        Some(r) => v[field] = json!(r),
                        // DeepSeek refuses an assistant message without it once tools are
                        // sent (replies from before, or from another provider, have none).
                        None if field == "reasoning_content" => v[field] = json!(""),
                        None => {}
                    }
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
                        ContentBlock::Image { media_type, data, .. } => {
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
        match &req.options.tool_choice {
            ToolChoice::Auto => {}
            ToolChoice::Required => body["tool_choice"] = json!("required"),
            ToolChoice::Named(n) => body["tool_choice"] = json!({ "type": "function", "function": { "name": n } }),
        }
        put(&mut body, "parallel_tool_calls", &req.options.parallel_tool_calls);
    }
    let s = &req.options.sampling;
    put(&mut body, "temperature", &s.temperature);
    put(&mut body, "top_p", &s.top_p);
    put(&mut body, "frequency_penalty", &s.frequency_penalty);
    put(&mut body, "presence_penalty", &s.presence_penalty);
    put(&mut body, "seed", &s.seed);
    if !req.options.stop.is_empty() {
        body["stop"] = json!(req.options.stop);
    }
    put(&mut body, "response_format", &req.options.format.as_ref().map(|f| f.openai(true)));
    body
}

#[derive(Default)]
pub(crate) struct Accumulator {
    /// Set to keep the reasoning as an [`OPAQUE`] block tagged with this kind.
    keep_reasoning: Option<std::borrow::Cow<'static, str>>,
    hide_reasoning: bool,
    reasoning: String,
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
        if let Some(kind) = self.keep_reasoning.as_ref().filter(|_| !self.reasoning.is_empty()) {
            let text = std::mem::take(&mut self.reasoning);
            let raw = if self.hide_reasoning {
                json!({ "kind": kind, "type": "encrypted_reasoning", "data": text })
            } else {
                json!({ "kind": kind, "type": "thinking", "thinking": text })
            };
            content.push(ContentBlock::Opaque { provider: OPAQUE.into(), raw });
        }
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
        // DeepSeek, Kimi and GLM stream `reasoning_content`; OpenRouter, Cerebras, Groq
        // and SubQ `reasoning`.
        if let Some(r) = d["reasoning_content"].as_str().or(d["reasoning"].as_str()).filter(|r| !r.is_empty()) {
            self.reasoning.push_str(r);
            if !self.hide_reasoning {
                out.push(StreamEvent::ThinkingDelta(r.into()));
            }
        }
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

/// Stream a Chat Completions request shaped by `opts`.
pub(crate) async fn stream_with(
    http: &reqwest::Client,
    ep: &Endpoint,
    req: ChatRequest,
    opts: ChatOpts,
) -> Result<EventStream, LlmError> {
    let mut body = request_body(&req, &opts);
    if let (Value::Object(b), Value::Object(x)) = (&mut body, opts.extra) {
        b.extend(x);
    }
    let resp = crate::send_with_retry(ep.post(http).json(&body)).await?;
    let mut acc = Accumulator {
        keep_reasoning: opts.replay.map(|_| opts.kind.clone()),
        hide_reasoning: opts.hidden_reasoning,
        ..Default::default()
    };
    let events = Box::pin(resp.bytes_stream().eventsource());
    let main = crate::anthropic::async_stream(events, move |data| acc.feed(data));
    Ok(main)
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

    fn assistant_with(content: Vec<ContentBlock>) -> ChatRequest {
        ChatRequest {
            model: "m".into(),
            system: String::new(),
            messages: vec![
                Message { role: Role::User, content: vec![ContentBlock::Text { text: "hi".into() }] },
                Message { role: Role::Assistant, content },
            ],
            tools: vec![],
            max_tokens: 10,
            effort: None,
            session_id: None,
            long_cache: false,
            options: Default::default(),
        }
    }

    #[test]
    fn reasoning_is_kept_and_goes_back_to_the_same_kind() {
        let mut acc = Accumulator { keep_reasoning: Some("deepseek".into()), ..Default::default() };
        let mut evs = Vec::new();
        for l in [
            r#"{"choices":[{"index":0,"delta":{"reasoning_content":"Think "}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"reasoning_content":"hard."}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"content":"Done"},"finish_reason":"stop"}]}"#,
            "[DONE]",
        ] {
            evs.extend(acc.feed(l).unwrap());
        }
        assert!(matches!(&evs[0], StreamEvent::ThinkingDelta(t) if t == "Think "));
        let StreamEvent::Done { content, .. } = evs.last().unwrap() else { panic!() };
        assert!(matches!(&content[0], ContentBlock::Opaque { provider, raw }
            if provider == OPAQUE && raw["thinking"] == "Think hard." && raw["kind"] == "deepseek" && raw["type"] == "thinking"));

        let deepseek = ChatOpts { kind: "deepseek".into(), replay: Some("reasoning_content"), ..Default::default() };
        let b = request_body(&assistant_with(content.clone()), &deepseek);
        assert_eq!(b["messages"][1]["reasoning_content"], "Think hard.");
        assert_eq!(b["messages"][1]["content"], "Done");
        // Another kind with the same field gets an empty one, not DeepSeek's text.
        let kimi = ChatOpts { kind: "moonshot".into(), replay: Some("reasoning_content"), ..Default::default() };
        assert_eq!(request_body(&assistant_with(content.clone()), &kimi)["messages"][1]["reasoning_content"], "");
        // Servers that are not asked to take it back never see the field.
        let b = request_body(&assistant_with(content.clone()), &ChatOpts::default());
        assert!(b["messages"][1].get("reasoning_content").is_none() && b["messages"][1].get("reasoning").is_none());
    }

    #[test]
    fn encrypted_reasoning_is_hidden_and_replayed_unchanged() {
        let mut acc = Accumulator { keep_reasoning: Some("subq".into()), hide_reasoning: true, ..Default::default() };
        let mut evs = Vec::new();
        for l in [
            r#"{"choices":[{"index":0,"delta":{"reasoning":null}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"reasoning":"rt1.abc"}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"content":"4"},"finish_reason":"stop"}]}"#,
            "[DONE]",
        ] {
            evs.extend(acc.feed(l).unwrap());
        }
        assert!(!evs.iter().any(|e| matches!(e, StreamEvent::ThinkingDelta(_))));
        let StreamEvent::Done { content, .. } = evs.last().unwrap() else { panic!() };
        assert!(
            matches!(&content[0], ContentBlock::Opaque { raw, .. } if raw["data"] == "rt1.abc" && raw.get("thinking").is_none())
        );
        let subq =
            ChatOpts { kind: "subq".into(), replay: Some("reasoning"), hidden_reasoning: true, ..Default::default() };
        let b = request_body(&assistant_with(content.clone()), &subq);
        assert_eq!(b["messages"][1]["reasoning"], "rt1.abc");
        // No made-up `reasoning` where SubQ wrote none: it must decrypt what it gets.
        let b = request_body(&assistant_with(vec![ContentBlock::Text { text: "x".into() }]), &subq);
        assert!(b["messages"][1].get("reasoning").is_none());
    }

    #[test]
    fn reasoning_is_shown_but_not_kept_where_not_replayed() {
        let mut acc = Accumulator::default();
        let mut evs = Vec::new();
        for l in [r#"{"choices":[{"index":0,"delta":{"reasoning":"hmm"}}]}"#, "[DONE]"] {
            evs.extend(acc.feed(l).unwrap());
        }
        assert!(matches!(&evs[0], StreamEvent::ThinkingDelta(t) if t == "hmm"));
        let StreamEvent::Done { content, .. } = evs.last().unwrap() else { panic!() };
        assert!(content.is_empty());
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
            options: Default::default(),
        };
        let b = request_body(&req, &ChatOpts::default());
        let m = b["messages"].as_array().unwrap();
        assert_eq!(m[0]["role"], "system");
        assert_eq!(m[1]["tool_calls"][0]["function"]["arguments"], "{}");
        assert_eq!(m[2]["role"], "tool");
        assert_eq!(m[3]["role"], "user");
        assert_eq!(m[3]["content"][0]["image_url"]["url"], "data:image/png;base64,AAA");
    }
}
