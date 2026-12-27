//! Amazon Bedrock Converse API (`converse-stream`, AWS event-stream framing).
//!
//! The secret is either a Bedrock API key (sent as a bearer token) or AWS access keys,
//! as `ACCESS_KEY_ID:SECRET_ACCESS_KEY[:SESSION_TOKEN]` or a JSON object with
//! `access_key_id`, `secret_access_key` and optional `session_token` (signed with SigV4).
use crate::*;
use futures::StreamExt;
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// Opaque-block provider tag for `reasoningContent` blocks.
const OPAQUE: &str = "bedrock";
const SERVICE: &str = "bedrock";

#[derive(Debug, Clone, PartialEq)]
enum Auth {
    ApiKey(String),
    Keys { id: String, secret: String, token: Option<String> },
}

fn parse_auth(secret: &str) -> Auth {
    let s = secret.trim();
    if s.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<Value>(s) {
            let get = |k: &[&str]| k.iter().find_map(|k| v[*k].as_str()).map(String::from);
            if let (Some(id), Some(secret)) = (
                get(&["access_key_id", "aws_access_key_id", "AccessKeyId"]),
                get(&["secret_access_key", "aws_secret_access_key", "SecretAccessKey"]),
            ) {
                return Auth::Keys { id, secret, token: get(&["session_token", "aws_session_token", "SessionToken"]) };
            }
        }
    }
    let parts: Vec<&str> = s.splitn(3, ':').collect();
    if parts.len() >= 2 && (parts[0].starts_with("AKIA") || parts[0].starts_with("ASIA")) {
        return Auth::Keys { id: parts[0].into(), secret: parts[1].into(), token: parts.get(2).map(|t| t.to_string()) };
    }
    Auth::ApiKey(s.into())
}

pub(crate) fn hint(secret: &str) -> Option<String> {
    match parse_auth(secret) {
        Auth::Keys { id, .. } => Some(id),
        Auth::ApiKey(_) => None,
    }
}

pub(crate) fn region(p: &Provider) -> String {
    p.region.as_deref().map(str::trim).filter(|r| !r.is_empty()).unwrap_or("us-east-1").to_string()
}

/// RFC 3986 unreserved characters stay; everything else is %XX (uppercase).
pub(crate) fn uri_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).expect("any key length");
    m.update(data.as_bytes());
    m.finalize().into_bytes().to_vec()
}

/// SigV4 headers for a request. `path` is the already-encoded request path; AWS
/// services other than S3 encode each segment once more for the canonical request.
#[allow(clippy::too_many_arguments)]
fn sign(
    method: &str,
    host: &str,
    path: &str,
    query: &str,
    body: &[u8],
    region: &str,
    id: &str,
    secret: &str,
    token: Option<&str>,
    now: chrono::DateTime<chrono::Utc>,
) -> Vec<(&'static str, String)> {
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date = &amz_date[..8];
    let canonical_uri: String = path.split('/').map(uri_encode).collect::<Vec<_>>().join("/");
    let mut headers = vec![("host", host.to_string()), ("x-amz-date", amz_date.clone())];
    if let Some(t) = token {
        headers.push(("x-amz-security-token", t.to_string()));
    }
    let canonical_headers: String = headers.iter().map(|(k, v)| format!("{k}:{}\n", v.trim())).collect();
    let signed: String = headers.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(";");
    let payload = hex::encode(Sha256::digest(body));
    let canonical = format!("{method}\n{canonical_uri}\n{query}\n{canonical_headers}\n{signed}\n{payload}");
    let scope = format!("{date}/{region}/{SERVICE}/aws4_request");
    let to_sign =
        format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}", hex::encode(Sha256::digest(canonical.as_bytes())));
    let k = hmac(format!("AWS4{secret}").as_bytes(), date);
    let k = hmac(&k, region);
    let k = hmac(&k, SERVICE);
    let k = hmac(&k, "aws4_request");
    let sig = hex::encode(hmac(&k, &to_sign));
    let mut out: Vec<(&'static str, String)> = vec![
        ("x-amz-date", amz_date),
        ("authorization", format!("AWS4-HMAC-SHA256 Credential={id}/{scope}, SignedHeaders={signed}, Signature={sig}")),
    ];
    if let Some(t) = token {
        out.push(("x-amz-security-token", t.to_string()));
    }
    out
}

/// Build a signed (or bearer-authenticated) request with an exact body.
pub(crate) fn request(
    http: &reqwest::Client,
    p: &Provider,
    method: reqwest::Method,
    host: &str,
    path: &str,
    query: &str,
    body: Vec<u8>,
) -> Result<reqwest::RequestBuilder, LlmError> {
    let secret = p.key().ok_or_else(|| LlmError::Config("Bedrock credentials missing".into()))?;
    let url = if query.is_empty() { format!("https://{host}{path}") } else { format!("https://{host}{path}?{query}") };
    let mut b = http.request(method.clone(), url).header("content-type", "application/json");
    match parse_auth(secret) {
        Auth::ApiKey(k) => b = b.bearer_auth(k),
        Auth::Keys { id, secret, token } => {
            let headers = sign(
                method.as_str(),
                host,
                path,
                query,
                &body,
                &region(p),
                &id,
                &secret,
                token.as_deref(),
                chrono::Utc::now(),
            );
            for (k, v) in headers {
                b = b.header(k, v);
            }
        }
    }
    Ok(if body.is_empty() { b } else { b.body(body) })
}

fn image_format(media_type: &str) -> &str {
    media_type.rsplit('/').next().map(|f| if f == "jpg" { "jpeg" } else { f }).unwrap_or("png")
}

fn image(media_type: &str, data: &str) -> Value {
    json!({ "image": { "format": image_format(media_type), "source": { "bytes": data } } })
}

/// Models that accept `cachePoint` blocks: Claude and Nova. Others reject them.
fn caches(model: &str) -> bool {
    let m = model.to_ascii_lowercase();
    m.contains("anthropic.claude") || m.contains("amazon.nova")
}

pub(crate) fn request_body(req: &ChatRequest) -> Value {
    let mut messages = Vec::new();
    for m in &req.messages {
        let content: Vec<Value> = m
            .content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } if !text.trim().is_empty() => Some(json!({ "text": text })),
                ContentBlock::Image { media_type, data, .. } => Some(image(media_type, data)),
                ContentBlock::File { .. } => Some(json!({ "text": b.file_note()? })),
                ContentBlock::ToolUse { id, name, input } => Some(json!({
                    "toolUse": { "toolUseId": id, "name": name, "input": if input.is_object() { input.clone() } else { json!({}) } }
                })),
                ContentBlock::ToolResult { tool_use_id, content, is_error } => {
                    let mut parts: Vec<Value> = content
                        .iter()
                        .filter_map(|p| match p {
                            ToolResultPart::Text { text } if !text.is_empty() => Some(json!({ "text": text })),
                            ToolResultPart::Image { media_type, data } => Some(image(media_type, data)),
                            _ => None,
                        })
                        .collect();
                    if parts.is_empty() {
                        parts.push(json!({ "text": "(no output)" }));
                    }
                    Some(json!({ "toolResult": {
                        "toolUseId": tool_use_id, "content": parts,
                        "status": if *is_error { "error" } else { "success" },
                    } }))
                }
                ContentBlock::Opaque { provider, raw } if provider == OPAQUE => Some(raw.clone()),
                _ => None,
            })
            .collect();
        if content.is_empty() {
            continue;
        }
        let role = match m.role {
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        messages.push(json!({ "role": role, "content": content }));
    }
    // Prompt caching on models that take cache points: one after the system prompt (and
    // the tools before it), one after the latest message for the growing conversation.
    let cache = caches(&req.model);
    if cache {
        if let Some(last) = messages.last_mut().and_then(|m| m["content"].as_array_mut()) {
            last.push(json!({ "cachePoint": { "type": "default" } }));
        }
    }
    let mut body = json!({ "messages": messages, "inferenceConfig": { "maxTokens": req.max_tokens } });
    put(&mut body["inferenceConfig"], "temperature", &req.options.sampling.temperature);
    put(&mut body["inferenceConfig"], "topP", &req.options.sampling.top_p);
    if !req.options.stop.is_empty() {
        body["inferenceConfig"]["stopSequences"] = json!(req.options.stop);
    }
    // Not every model there takes a schema: ask in words.
    let system = req.system_with_format();
    if !system.is_empty() {
        body["system"] = if cache {
            json!([{ "text": system }, { "cachePoint": { "type": "default" } }])
        } else {
            json!([{ "text": system }])
        };
    }
    if !req.tools.is_empty() {
        body["toolConfig"] = json!({ "tools": req
            .tools
            .iter()
            .map(|t| json!({ "toolSpec": { "name": t.name, "description": t.description, "inputSchema": { "json": t.input_schema } } }))
            .collect::<Vec<_>>() });
        match &req.options.tool_choice {
            ToolChoice::Auto => {}
            ToolChoice::Required => body["toolConfig"]["toolChoice"] = json!({ "any": {} }),
            ToolChoice::Named(n) => body["toolConfig"]["toolChoice"] = json!({ "tool": { "name": n } }),
        }
    }
    body
}

/// One decoded event-stream message.
#[derive(Debug, PartialEq)]
struct Frame {
    headers: Vec<(String, String)>,
    payload: Vec<u8>,
}

impl Frame {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// Split complete event-stream messages off the front of `buf`.
/// Layout: total len (4) | headers len (4) | prelude crc (4) | headers | payload | crc (4).
fn decode_frames(buf: &mut Vec<u8>) -> Result<Vec<Frame>, LlmError> {
    let mut out = Vec::new();
    loop {
        if buf.len() < 12 {
            return Ok(out);
        }
        let total = u32::from_be_bytes(buf[0..4].try_into().expect("4 bytes")) as usize;
        let hlen = u32::from_be_bytes(buf[4..8].try_into().expect("4 bytes")) as usize;
        if total < 16 + hlen || total > 64 << 20 {
            return Err(LlmError::Protocol("malformed event-stream frame".into()));
        }
        if buf.len() < total {
            return Ok(out);
        }
        let msg: Vec<u8> = buf.drain(..total).collect();
        let mut headers = Vec::new();
        let h = &msg[12..12 + hlen];
        let mut i = 0;
        while i < h.len() {
            let nlen = h[i] as usize;
            let name = String::from_utf8_lossy(&h[i + 1..i + 1 + nlen]).to_string();
            i += 1 + nlen;
            let ty = h[i];
            i += 1;
            let value = match ty {
                0 => "true".to_string(),
                1 => "false".to_string(),
                2 => {
                    i += 1;
                    String::new()
                }
                3 => {
                    i += 2;
                    String::new()
                }
                4 => {
                    i += 4;
                    String::new()
                }
                5 | 8 => {
                    i += 8;
                    String::new()
                }
                9 => {
                    i += 16;
                    String::new()
                }
                6 | 7 => {
                    let len = u16::from_be_bytes([h[i], h[i + 1]]) as usize;
                    let v = String::from_utf8_lossy(&h[i + 2..i + 2 + len]).to_string();
                    i += 2 + len;
                    if ty == 7 {
                        v
                    } else {
                        String::new()
                    }
                }
                _ => return Err(LlmError::Protocol("unknown event-stream header type".into())),
            };
            headers.push((name, value));
        }
        out.push(Frame { headers, payload: msg[12 + hlen..total - 4].to_vec() });
    }
}

#[derive(Default)]
struct Accumulator {
    /// Per content block index: kind and accumulated data.
    blocks: Vec<Value>,
    partial: Vec<String>,
    stop: Option<StopReason>,
    usage: Usage,
    stopped: bool,
    done: bool,
}

impl Accumulator {
    fn slot(&mut self, i: usize) -> &mut Value {
        if self.blocks.len() <= i {
            self.blocks.resize(i + 1, Value::Null);
            self.partial.resize(i + 1, String::new());
        }
        &mut self.blocks[i]
    }

    fn finish(&mut self) -> StreamEvent {
        self.done = true;
        let mut content = Vec::new();
        for (b, raw) in std::mem::take(&mut self.blocks).into_iter().zip(std::mem::take(&mut self.partial)) {
            match b["kind"].as_str() {
                Some("text") => {
                    let t = b["text"].as_str().unwrap_or("");
                    if !t.is_empty() {
                        content.push(ContentBlock::Text { text: t.into() });
                    }
                }
                Some("tool") => {
                    let input = if raw.trim().is_empty() {
                        json!({})
                    } else {
                        serde_json::from_str(&raw).unwrap_or_else(|_| json!({ INVALID_JSON_KEY: raw }))
                    };
                    content.push(ContentBlock::ToolUse {
                        id: b["id"].as_str().unwrap_or_default().into(),
                        name: b["name"].as_str().unwrap_or_default().into(),
                        input,
                    });
                }
                Some("reasoning") => {
                    let raw = if let Some(r) = b["redacted"].as_str() {
                        json!({ "reasoningContent": { "redactedContent": r } })
                    } else {
                        let mut rt = json!({ "text": b["text"].as_str().unwrap_or("") });
                        if let Some(s) = b["signature"].as_str() {
                            rt["signature"] = json!(s);
                        }
                        json!({ "reasoningContent": { "reasoningText": rt } })
                    };
                    content.push(ContentBlock::Opaque { provider: OPAQUE.into(), raw });
                }
                _ => {}
            }
        }
        let has_calls = content.iter().any(|c| matches!(c, ContentBlock::ToolUse { .. }));
        let stop = match self.stop.take() {
            Some(StopReason::EndTurn) | None if has_calls => StopReason::ToolUse,
            Some(s) => s,
            None => StopReason::EndTurn,
        };
        StreamEvent::Done { content, stop_reason: stop, usage: self.usage }
    }

    fn feed(&mut self, f: &Frame) -> Result<Vec<StreamEvent>, LlmError> {
        let v: Value = serde_json::from_slice(&f.payload).unwrap_or(Value::Null);
        if f.header(":message-type") == Some("exception") || f.header(":message-type") == Some("error") {
            let kind = f.header(":exception-type").or(f.header(":error-code")).unwrap_or("error");
            let msg = v["message"].as_str().or(v["Message"].as_str()).unwrap_or("stream error");
            return Err(LlmError::Api { status: 0, message: format!("{kind}: {msg}") });
        }
        let mut out = Vec::new();
        let i = v["contentBlockIndex"].as_u64().unwrap_or(0) as usize;
        match f.header(":event-type").unwrap_or("") {
            "contentBlockStart" => {
                if let Some(t) = v["start"].get("toolUse") {
                    let (id, name) = (t["toolUseId"].as_str().unwrap_or(""), t["name"].as_str().unwrap_or(""));
                    *self.slot(i) = json!({ "kind": "tool", "id": id, "name": name });
                    out.push(StreamEvent::ToolUseStart { id: id.into(), name: name.into() });
                }
            }
            "contentBlockDelta" => {
                let d = &v["delta"];
                let append = |b: &mut Value, k: &str, s: &str| match &mut b[k] {
                    Value::String(cur) => cur.push_str(s),
                    empty => *empty = s.into(),
                };
                if let Some(t) = d["text"].as_str() {
                    let b = self.slot(i);
                    if b.is_null() {
                        *b = json!({ "kind": "text" });
                    }
                    append(b, "text", t);
                    out.push(StreamEvent::TextDelta(t.into()));
                } else if let Some(t) = d["toolUse"]["input"].as_str() {
                    self.slot(i);
                    self.partial[i].push_str(t);
                } else if let Some(r) = d.get("reasoningContent") {
                    let b = self.slot(i);
                    if b.is_null() {
                        *b = json!({ "kind": "reasoning" });
                    }
                    if let Some(t) = r["text"].as_str() {
                        append(b, "text", t);
                        if !t.is_empty() {
                            out.push(StreamEvent::ThinkingDelta(t.into()));
                        }
                    }
                    if let Some(s) = r["signature"].as_str() {
                        append(b, "signature", s);
                    }
                    if let Some(x) = r["redactedContent"].as_str() {
                        b["redacted"] = json!(x);
                    }
                }
            }
            "messageStop" => {
                self.stopped = true;
                self.stop = Some(match v["stopReason"].as_str().unwrap_or("end_turn") {
                    "end_turn" | "stop_sequence" => StopReason::EndTurn,
                    "tool_use" => StopReason::ToolUse,
                    "max_tokens" | "model_context_window_exceeded" => StopReason::MaxTokens,
                    "guardrail_intervened" | "content_filtered" => StopReason::Refusal,
                    o => StopReason::Other(o.into()),
                });
            }
            "metadata" => {
                self.usage.cache_read_tokens = v["usage"]["cacheReadInputTokens"].as_u64().unwrap_or(0);
                self.usage.cache_write_tokens = v["usage"]["cacheWriteInputTokens"].as_u64().unwrap_or(0);
                self.usage.input_tokens = v["usage"]["inputTokens"].as_u64().unwrap_or(0)
                    + self.usage.cache_read_tokens
                    + self.usage.cache_write_tokens;
                self.usage.output_tokens = v["usage"]["outputTokens"].as_u64().unwrap_or(0);
                out.push(self.finish());
            }
            _ => {}
        }
        Ok(out)
    }
}

pub(crate) async fn stream(http: &reqwest::Client, p: &Provider, req: ChatRequest) -> Result<EventStream, LlmError> {
    let host = format!("bedrock-runtime.{}.amazonaws.com", region(p));
    let path = format!("/model/{}/converse-stream", uri_encode(&req.model));
    let body = serde_json::to_vec(&request_body(&req)).map_err(|e| LlmError::Protocol(e.to_string()))?;
    let b = request(http, p, reqwest::Method::POST, &host, &path, "", body)?
        .header("accept", "application/vnd.amazon.eventstream");
    let resp = crate::send_with_retry(b).await?;

    struct St {
        bytes: futures::stream::BoxStream<'static, reqwest::Result<bytes::Bytes>>,
        buf: Vec<u8>,
        acc: Accumulator,
        finished: bool,
    }
    let st = St { bytes: resp.bytes_stream().boxed(), buf: Vec::new(), acc: Accumulator::default(), finished: false };
    let s = futures::stream::unfold(st, |mut st| async move {
        if st.finished {
            return None;
        }
        let batch: Vec<Result<StreamEvent, LlmError>> = match st.bytes.next().await {
            Some(Ok(chunk)) => {
                st.buf.extend_from_slice(&chunk);
                match decode_frames(&mut st.buf) {
                    Ok(frames) => {
                        let mut evs = Vec::new();
                        for f in frames {
                            match st.acc.feed(&f) {
                                Ok(e) => evs.extend(e.into_iter().map(Ok)),
                                Err(e) => {
                                    evs.push(Err(e));
                                    break;
                                }
                            }
                        }
                        evs
                    }
                    Err(e) => vec![Err(e)],
                }
            }
            Some(Err(e)) => vec![Err(LlmError::Http(e.to_string()))],
            // Metadata normally closes the message; accept a stream that ends after messageStop.
            None if st.acc.stopped && !st.acc.done => vec![Ok(st.acc.finish())],
            None => vec![Err(LlmError::Protocol("stream ended before the message was complete".into()))],
        };
        if batch.iter().any(|e| matches!(e, Err(_) | Ok(StreamEvent::Done { .. }))) {
            st.finished = true;
            if st.acc.done {
                crate::anthropic::read_to_end(std::mem::replace(&mut st.bytes, futures::stream::empty().boxed()));
            }
        }
        Some((futures::stream::iter(batch), st))
    })
    .flatten()
    .boxed();
    Ok(s)
}

/// The region's foundation models, those `query` asks for.
pub(crate) async fn model_list(http: &reqwest::Client, p: &Provider, query: &str) -> Result<Value, LlmError> {
    let host = format!("bedrock.{}.amazonaws.com", region(p));
    let b = request(http, p, reqwest::Method::GET, &host, "/foundation-models", query, Vec::new())?;
    crate::json_body(crate::send_with_retry(b).await?).await
}

pub(crate) async fn list_models(http: &reqwest::Client, p: &Provider) -> Result<Vec<crate::ModelInfo>, LlmError> {
    let v = model_list(http, p, "byOutputModality=TEXT").await?;
    Ok(v["modelSummaries"]
        .as_array()
        .map(|a| {
            // The rest are called through an inference profile, whose id is another
            // (`us.anthropic.…`): those are typed in.
            let direct =
                |m: &&Value| m["inferenceTypesSupported"].as_array().is_none_or(|t| t.iter().any(|t| t == "ON_DEMAND"));
            a.iter().filter(direct).filter_map(|m| m["modelId"].as_str().map(crate::ModelInfo::bare)).collect()
        })
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_points_only_for_models_that_take_them() {
        let req = |model: &str| ChatRequest {
            model: model.into(),
            system: "sys".into(),
            messages: vec![Message::user_text("hi")],
            tools: Vec::new(),
            max_tokens: 100,
            effort: None,
            session_id: None,
            long_cache: false,
            options: Default::default(),
        };
        let b = request_body(&req("us.anthropic.claude-opus-5-5"));
        assert_eq!(b["system"][1]["cachePoint"]["type"], "default");
        assert_eq!(b["messages"][0]["content"].as_array().unwrap().last().unwrap()["cachePoint"]["type"], "default");
        let b = request_body(&req("meta.llama4-maverick"));
        assert_eq!(b["system"].as_array().unwrap().len(), 1);
        assert!(b.to_string().find("cachePoint").is_none());
    }

    fn frame(event: &str, payload: &str) -> Vec<u8> {
        let mut h = Vec::new();
        for (k, v) in [(":event-type", event), (":content-type", "application/json"), (":message-type", "event")] {
            h.push(k.len() as u8);
            h.extend_from_slice(k.as_bytes());
            h.push(7);
            h.extend_from_slice(&(v.len() as u16).to_be_bytes());
            h.extend_from_slice(v.as_bytes());
        }
        let total = 12 + h.len() + payload.len() + 4;
        let mut out = Vec::new();
        out.extend_from_slice(&(total as u32).to_be_bytes());
        out.extend_from_slice(&(h.len() as u32).to_be_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&h);
        out.extend_from_slice(payload.as_bytes());
        out.extend_from_slice(&[0; 4]);
        out
    }

    #[test]
    fn decodes_frames_and_converse_events() {
        let mut buf = Vec::new();
        for (e, p) in [
            ("messageStart", r#"{"role":"assistant"}"#),
            ("contentBlockDelta", r#"{"contentBlockIndex":0,"delta":{"reasoningContent":{"text":"hmm"}}}"#),
            ("contentBlockDelta", r#"{"contentBlockIndex":0,"delta":{"reasoningContent":{"signature":"sig"}}}"#),
            ("contentBlockDelta", r#"{"contentBlockIndex":1,"delta":{"text":"Hi"}}"#),
            ("contentBlockStart", r#"{"contentBlockIndex":2,"start":{"toolUse":{"toolUseId":"t1","name":"bash"}}}"#),
            ("contentBlockDelta", r#"{"contentBlockIndex":2,"delta":{"toolUse":{"input":"{\"command\":"}}}"#),
            ("contentBlockDelta", r#"{"contentBlockIndex":2,"delta":{"toolUse":{"input":"\"ls\"}"}}}"#),
            ("messageStop", r#"{"stopReason":"tool_use"}"#),
            ("metadata", r#"{"usage":{"inputTokens":3,"outputTokens":4}}"#),
        ] {
            buf.extend(frame(e, p));
        }
        // Feed in two pieces to exercise partial frames.
        let tail = buf.split_off(37);
        let mut acc = Accumulator::default();
        let mut evs = Vec::new();
        let mut pending = buf;
        for f in decode_frames(&mut pending).unwrap() {
            evs.extend(acc.feed(&f).unwrap());
        }
        pending.extend(tail);
        for f in decode_frames(&mut pending).unwrap() {
            evs.extend(acc.feed(&f).unwrap());
        }
        assert!(pending.is_empty());
        assert_eq!(evs[0], StreamEvent::ThinkingDelta("hmm".into()));
        assert_eq!(evs[1], StreamEvent::TextDelta("Hi".into()));
        let StreamEvent::Done { content, stop_reason, usage } = evs.last().unwrap() else { panic!() };
        assert_eq!(*stop_reason, StopReason::ToolUse);
        assert_eq!(usage.output_tokens, 4);
        assert!(matches!(&content[0], ContentBlock::Opaque { raw, .. }
            if raw["reasoningContent"]["reasoningText"]["signature"] == "sig"));
        assert_eq!(content[1], ContentBlock::Text { text: "Hi".into() });
        assert_eq!(
            content[2],
            ContentBlock::ToolUse { id: "t1".into(), name: "bash".into(), input: json!({"command":"ls"}) }
        );
    }

    #[test]
    fn exceptions_become_errors() {
        let mut buf = Vec::new();
        let p = r#"{"message":"Too many requests"}"#;
        let mut h = Vec::new();
        for (k, v) in [(":exception-type", "throttlingException"), (":message-type", "exception")] {
            h.push(k.len() as u8);
            h.extend_from_slice(k.as_bytes());
            h.push(7);
            h.extend_from_slice(&(v.len() as u16).to_be_bytes());
            h.extend_from_slice(v.as_bytes());
        }
        buf.extend_from_slice(&((16 + h.len() + p.len()) as u32).to_be_bytes());
        buf.extend_from_slice(&(h.len() as u32).to_be_bytes());
        buf.extend_from_slice(&[0; 4]);
        buf.extend_from_slice(&h);
        buf.extend_from_slice(p.as_bytes());
        buf.extend_from_slice(&[0; 4]);
        let f = decode_frames(&mut buf).unwrap().remove(0);
        let e = Accumulator::default().feed(&f).unwrap_err();
        assert!(e.to_string().contains("throttlingException: Too many requests"));
    }

    #[test]
    fn parses_credentials() {
        assert_eq!(parse_auth("ABSKabc=="), Auth::ApiKey("ABSKabc==".into()));
        assert_eq!(
            parse_auth("AKIAEXAMPLE:secret"),
            Auth::Keys { id: "AKIAEXAMPLE".into(), secret: "secret".into(), token: None }
        );
        assert_eq!(
            parse_auth(r#"{"access_key_id":"ASIAX","secret_access_key":"s","session_token":"t"}"#),
            Auth::Keys { id: "ASIAX".into(), secret: "s".into(), token: Some("t".into()) }
        );
    }

    /// AWS SigV4 test-suite vector "get-vanilla" (service and region from the suite).
    #[test]
    fn sigv4_matches_reference_vector() {
        let now = chrono::DateTime::parse_from_rfc3339("2015-08-30T12:36:00Z").unwrap().with_timezone(&chrono::Utc);
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date = &amz_date[..8];
        let canonical = format!(
            "GET\n/\n\nhost:example.amazonaws.com\nx-amz-date:{amz_date}\n\nhost;x-amz-date\n{}",
            hex::encode(Sha256::digest(b""))
        );
        let scope = format!("{date}/us-east-1/service/aws4_request");
        let to_sign =
            format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}", hex::encode(Sha256::digest(canonical.as_bytes())));
        let k = hmac(b"AWS4wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY", date);
        let k = hmac(&k, "us-east-1");
        let k = hmac(&k, "service");
        let k = hmac(&k, "aws4_request");
        assert_eq!(hex::encode(hmac(&k, &to_sign)), "5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31");
        // And the production path signs a Bedrock model path with a double-encoded colon.
        let h = sign("POST", "h", "/model/a%3Ab/converse-stream", "", b"{}", "us-east-1", "AKID", "S", None, now);
        assert!(h[1].1.starts_with("AWS4-HMAC-SHA256 Credential=AKID/20150830/us-east-1/bedrock/aws4_request"));
    }
}
