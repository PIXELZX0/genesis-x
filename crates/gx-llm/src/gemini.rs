//! Google Gemini `streamGenerateContent` (AI Studio, Vertex AI and gateways that serve it).
use crate::*;
use eventsource_stream::Eventsource;
use serde_json::{json, Value};
use std::collections::HashMap;

pub(crate) const AI_STUDIO_BASE: &str = "https://generativelanguage.googleapis.com/v1beta";
/// Opaque-block provider tag: `{ "call_id", "thought_signature" }` for a function call.
const OPAQUE: &str = "gemini";
/// Prefix of ids we invent for function calls that came without one (not sent back).
const LOCAL_ID: &str = "gxcall_";
/// Documented stand-in signature for function calls that have no real one (history from
/// another provider), accepted by models that validate signatures.
const SKIP_SIGNATURE: &str = "skip_thought_signature_validator";

/// An id unique across the conversation for a call the model sent without one.
fn local_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{LOCAL_ID}{nanos:x}{}", N.fetch_add(1, Ordering::Relaxed))
}

pub(crate) fn ai_studio(p: &Provider, model: &str) -> Result<Endpoint, LlmError> {
    let key = p.key().ok_or_else(|| LlmError::Config("Gemini API key missing".into()))?;
    Ok(Endpoint::new(format!("{}/models/{model}:streamGenerateContent?alt=sse", base(p))).header("x-goog-api-key", key))
}

pub(crate) fn base(p: &Provider) -> String {
    p.base_url
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .unwrap_or(AI_STUDIO_BASE)
        .trim_end_matches('/')
        .to_string()
}

/// Models before Gemini 3 have no signature validation and may reject the stand-in.
fn validates_signatures(model: &str) -> bool {
    !(model.contains("gemini-1") || model.contains("gemini-2"))
}

fn thinking_level(effort: &str) -> &'static str {
    match effort {
        "low" => "low",
        "medium" => "medium",
        _ => "high",
    }
}

pub(crate) fn request_body(req: &ChatRequest) -> Value {
    let mut names: HashMap<&str, &str> = HashMap::new();
    let mut signatures: HashMap<&str, &str> = HashMap::new();
    for m in &req.messages {
        for b in &m.content {
            match b {
                ContentBlock::ToolUse { id, name, .. } => {
                    names.insert(id, name);
                }
                ContentBlock::Opaque { provider, raw } if provider == OPAQUE => {
                    if let (Some(id), Some(sig)) = (raw["call_id"].as_str(), raw["thought_signature"].as_str()) {
                        signatures.insert(id, sig);
                    }
                }
                _ => {}
            }
        }
    }
    let stand_in = validates_signatures(&req.model);
    let mut contents = Vec::new();
    for m in &req.messages {
        let mut parts = Vec::new();
        let mut trailing = Vec::new();
        for b in &m.content {
            match b {
                ContentBlock::Text { text } if !text.is_empty() => parts.push(json!({ "text": text })),
                ContentBlock::File { .. } => parts.push(json!({ "text": b.file_note().unwrap_or_default() })),
                ContentBlock::Image { media_type, data, .. } => {
                    parts.push(json!({ "inlineData": { "mimeType": media_type, "data": data } }))
                }
                ContentBlock::ToolUse { id, name, input } => {
                    let mut call =
                        json!({ "name": name, "args": if input.is_object() { input.clone() } else { json!({}) } });
                    if !id.starts_with(LOCAL_ID) {
                        call["id"] = json!(id);
                    }
                    let mut part = json!({ "functionCall": call });
                    match signatures.get(id.as_str()) {
                        Some(sig) => part["thoughtSignature"] = json!(sig),
                        None if stand_in => part["thoughtSignature"] = json!(SKIP_SIGNATURE),
                        None => {}
                    }
                    parts.push(part);
                }
                ContentBlock::ToolResult { tool_use_id, content, is_error } => {
                    let text: String = content
                        .iter()
                        .filter_map(|p| match p {
                            ToolResultPart::Text { text } => Some(text.as_str()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    for p in content {
                        if let ToolResultPart::Image { media_type, data } = p {
                            trailing.push(json!({ "inlineData": { "mimeType": media_type, "data": data } }));
                        }
                    }
                    let mut resp = json!({
                        "name": names.get(tool_use_id.as_str()).copied().unwrap_or("tool"),
                        "response": if *is_error { json!({ "error": text }) } else { json!({ "output": text }) },
                    });
                    if !tool_use_id.starts_with(LOCAL_ID) {
                        resp["id"] = json!(tool_use_id);
                    }
                    parts.push(json!({ "functionResponse": resp }));
                }
                _ => {}
            }
        }
        // Images returned by tools follow the function responses in the same turn.
        parts.extend(trailing);
        if parts.is_empty() {
            continue;
        }
        let role = match m.role {
            Role::User => "user",
            Role::Assistant => "model",
        };
        contents.push(json!({ "role": role, "parts": parts }));
    }
    let mut config = json!({ "maxOutputTokens": req.max_tokens });
    if let Some(e) = &req.effort {
        if validates_signatures(&req.model) {
            config["thinkingConfig"] = json!({ "thinkingLevel": thinking_level(e) });
        }
    }
    let s = &req.options.sampling;
    put(&mut config, "temperature", &s.temperature);
    put(&mut config, "topP", &s.top_p);
    put(&mut config, "frequencyPenalty", &s.frequency_penalty);
    put(&mut config, "presencePenalty", &s.presence_penalty);
    put(&mut config, "seed", &s.seed);
    if !req.options.stop.is_empty() {
        config["stopSequences"] = json!(req.options.stop);
    }
    if let Some(f) = &req.options.format {
        config["responseMimeType"] = json!("application/json");
        if let AnswerFormat::Schema { schema, .. } = f {
            config["responseJsonSchema"] = schema.clone();
        }
    }
    let mut body = json!({ "contents": contents, "generationConfig": config });
    if !req.system.is_empty() {
        body["systemInstruction"] = json!({ "parts": [{ "text": req.system }] });
    }
    if !req.tools.is_empty() {
        body["tools"] = json!([{ "functionDeclarations": req
            .tools
            .iter()
            .map(|t| json!({ "name": t.name, "description": t.description, "parametersJsonSchema": t.input_schema }))
            .collect::<Vec<_>>() }]);
        match &req.options.tool_choice {
            ToolChoice::Auto => {}
            ToolChoice::Required => body["toolConfig"] = json!({ "functionCallingConfig": { "mode": "ANY" } }),
            ToolChoice::Named(n) => {
                body["toolConfig"] = json!({ "functionCallingConfig": { "mode": "ANY", "allowedFunctionNames": [n] } })
            }
        }
    }
    body
}

#[derive(Default)]
pub(crate) struct Accumulator {
    text: String,
    /// (id, name, args, thought signature)
    calls: Vec<(String, String, Value, Option<String>)>,
    finish: Option<String>,
    blocked: Option<String>,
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
        for (id, name, input, sig) in std::mem::take(&mut self.calls) {
            if let Some(sig) = sig {
                content.push(ContentBlock::Opaque {
                    provider: OPAQUE.into(),
                    raw: json!({ "call_id": id, "thought_signature": sig }),
                });
            }
            content.push(ContentBlock::ToolUse { id, name, input });
        }
        let has_calls = content.iter().any(|c| matches!(c, ContentBlock::ToolUse { .. }));
        let stop = if has_calls {
            StopReason::ToolUse
        } else if self.blocked.is_some() {
            StopReason::Refusal
        } else {
            match self.finish.take().as_deref() {
                None | Some("STOP") | Some("FINISH_REASON_UNSPECIFIED") => StopReason::EndTurn,
                Some("MAX_TOKENS") => StopReason::MaxTokens,
                Some("SAFETY" | "RECITATION" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII" | "IMAGE_SAFETY") => {
                    StopReason::Refusal
                }
                Some(o) => StopReason::Other(o.to_lowercase()),
            }
        };
        StreamEvent::Done { content, stop_reason: stop, usage: self.usage }
    }

    pub(crate) fn feed(&mut self, data: &str) -> Result<Vec<StreamEvent>, LlmError> {
        if self.done {
            return Ok(vec![]);
        }
        if data == crate::anthropic::END_OF_STREAM {
            return Ok(vec![self.finish_event()]);
        }
        let v: Value = serde_json::from_str(data).map_err(|e| LlmError::Protocol(format!("bad SSE JSON: {e}")))?;
        let v = if v.is_array() { v[0].clone() } else { v };
        if let Some(err) = v.get("error") {
            return Err(LlmError::Api {
                status: err["code"].as_u64().unwrap_or(0) as u16,
                message: err["message"].as_str().unwrap_or("stream error").into(),
            });
        }
        if let Some(u) = v.get("usageMetadata") {
            self.usage.input_tokens = u["promptTokenCount"].as_u64().unwrap_or(self.usage.input_tokens);
            self.usage.cache_read_tokens =
                u["cachedContentTokenCount"].as_u64().unwrap_or(self.usage.cache_read_tokens);
            let out = u["candidatesTokenCount"].as_u64().unwrap_or(0) + u["thoughtsTokenCount"].as_u64().unwrap_or(0);
            if out > 0 {
                self.usage.output_tokens = out;
            }
        }
        if let Some(r) = v["promptFeedback"]["blockReason"].as_str() {
            self.blocked = Some(r.into());
        }
        let mut out = Vec::new();
        let cand = &v["candidates"][0];
        for part in cand["content"]["parts"].as_array().into_iter().flatten() {
            if part["thought"] == true {
                continue;
            }
            if let Some(t) = part["text"].as_str() {
                if !t.is_empty() {
                    self.text.push_str(t);
                    out.push(StreamEvent::TextDelta(t.into()));
                }
            }
            if let Some(fc) = part.get("functionCall") {
                let id = fc["id"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(local_id);
                let name = fc["name"].as_str().unwrap_or_default().to_string();
                out.push(StreamEvent::ToolUseStart { id: id.clone(), name: name.clone() });
                let args = if fc["args"].is_object() { fc["args"].clone() } else { json!({}) };
                self.calls.push((id, name, args, part["thoughtSignature"].as_str().map(String::from)));
            }
        }
        if let Some(f) = cand["finishReason"].as_str() {
            self.finish = Some(f.into());
        }
        Ok(out)
    }
}

pub(crate) async fn stream(http: &reqwest::Client, ep: &Endpoint, req: ChatRequest) -> Result<EventStream, LlmError> {
    let b = ep.post(http).json(&request_body(&req));
    let resp = crate::send_with_retry(b).await?;
    let mut acc = Accumulator::default();
    let events = Box::pin(resp.bytes_stream().eventsource());
    Ok(crate::anthropic::async_stream(events, move |data| acc.feed(data)))
}

/// Model ids from a `models` listing that can generate content.
/// The models of a Google model list that generate content, by bare id, with the
/// token limits each lists.
pub(crate) fn generative_ids(v: &Value, list_key: &str) -> Vec<crate::ModelInfo> {
    v[list_key]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|m| {
                    m["supportedGenerationMethods"].as_array().is_none_or(|g| g.iter().any(|x| x == "generateContent"))
                })
                .filter_map(|m| {
                    let n = m["name"].as_str()?;
                    Some(crate::ModelInfo::from_entry(n.rsplit('/').next().unwrap_or(n), m))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The whole model list as Google writes it, models that do not chat included.
pub(crate) async fn model_list(http: &reqwest::Client, p: &Provider) -> Result<Value, LlmError> {
    let key = p.key().ok_or_else(|| LlmError::Config("Gemini API key missing".into()))?;
    let ep = Endpoint::new(format!("{}/models?pageSize=1000", base(p))).header("x-goog-api-key", key);
    crate::json_body(crate::send_with_retry(ep.get(http)).await?).await
}

pub(crate) async fn list_models(http: &reqwest::Client, p: &Provider) -> Result<Vec<crate::ModelInfo>, LlmError> {
    Ok(generative_ids(&model_list(http, p).await?, "models"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_text_and_signed_calls() {
        let mut acc = Accumulator::default();
        let mut evs = Vec::new();
        for l in [
            r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"Let me "}]}}]}"#,
            r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"look."},{"functionCall":{"name":"bash","args":{"command":"ls"}},"thoughtSignature":"SIG"}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":11,"candidatesTokenCount":5,"thoughtsTokenCount":2}}"#,
            crate::anthropic::END_OF_STREAM,
        ] {
            evs.extend(acc.feed(l).unwrap());
        }
        assert_eq!(evs[0], StreamEvent::TextDelta("Let me ".into()));
        let StreamEvent::Done { content, stop_reason, usage } = evs.last().unwrap() else { panic!() };
        assert_eq!(*stop_reason, StopReason::ToolUse);
        assert_eq!(*usage, Usage { input_tokens: 11, output_tokens: 7, ..Default::default() });
        assert_eq!(content[0], ContentBlock::Text { text: "Let me look.".into() });
        assert!(matches!(&content[1], ContentBlock::Opaque { raw, .. } if raw["thought_signature"] == "SIG"));
        assert!(matches!(&content[2], ContentBlock::ToolUse { id, .. } if id.starts_with(LOCAL_ID)));
    }

    #[test]
    fn body_replays_signatures_and_names_results() {
        let mut acc = Accumulator::default();
        acc.feed(r#"{"candidates":[{"content":{"parts":[{"functionCall":{"name":"bash","args":{}}, "thoughtSignature":"S1"}]}}]}"#)
            .unwrap();
        let StreamEvent::Done { content, .. } = acc.feed(crate::anthropic::END_OF_STREAM).unwrap().remove(0) else {
            panic!()
        };
        let ContentBlock::ToolUse { id, .. } = &content[1] else { panic!() };
        let req = ChatRequest {
            model: "gemini-3.5-flash".into(),
            system: "sys".into(),
            messages: vec![
                Message::user_text("hi"),
                Message { role: Role::Assistant, content: content.clone() },
                Message {
                    role: Role::User,
                    content: vec![ContentBlock::ToolResult {
                        tool_use_id: id.clone(),
                        content: vec![
                            ToolResultPart::Text { text: "out".into() },
                            ToolResultPart::Image { media_type: "image/png".into(), data: "AAA".into() },
                        ],
                        is_error: false,
                    }],
                },
                Message {
                    role: Role::Assistant,
                    content: vec![ContentBlock::ToolUse {
                        id: "toolu_x".into(),
                        name: "bash".into(),
                        input: json!({}),
                    }],
                },
            ],
            tools: vec![ToolSpec {
                name: "bash".into(),
                description: "d".into(),
                input_schema: json!({"type":"object"}),
            }],
            max_tokens: 100,
            effort: Some("xhigh".into()),
            session_id: None,
            long_cache: false,
            options: Default::default(),
        };
        let b = request_body(&req);
        let c = b["contents"].as_array().unwrap();
        assert_eq!(c[1]["role"], "model");
        assert_eq!(c[1]["parts"][0]["thoughtSignature"], "S1");
        assert!(c[1]["parts"][0]["functionCall"].get("id").is_none());
        assert_eq!(c[2]["parts"][0]["functionResponse"]["name"], "bash");
        assert_eq!(c[2]["parts"][0]["functionResponse"]["response"]["output"], "out");
        assert_eq!(c[2]["parts"][1]["inlineData"]["data"], "AAA");
        assert_eq!(c[3]["parts"][0]["thoughtSignature"], SKIP_SIGNATURE);
        assert_eq!(c[3]["parts"][0]["functionCall"]["id"], "toolu_x");
        assert_eq!(b["generationConfig"]["thinkingConfig"]["thinkingLevel"], "high");
        assert_eq!(b["systemInstruction"]["parts"][0]["text"], "sys");
        assert_eq!(b["tools"][0]["functionDeclarations"][0]["name"], "bash");
    }
}
