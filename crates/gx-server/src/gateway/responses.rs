//! OpenAI's Responses API on the organization's models. Nothing is stored: a conversation
//! is sent whole each time. What a provider wants back with it (signed or encrypted
//! reasoning) travels in the `encrypted_content` of a reasoning item, as OpenAI's own does
//! when nothing is stored.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};

/// Marks an `encrypted_content` as ours, before the base64 of a list of blocks.
const KEPT: &str = "gx1.";

#[derive(Deserialize)]
pub(super) struct Body {
    pub model: String,
    #[serde(default)]
    input: Value,
    #[serde(default)]
    instructions: Option<String>,
    #[serde(default)]
    tools: Option<Vec<Value>>,
    #[serde(default)]
    tool_choice: Option<Value>,
    #[serde(default)]
    parallel_tool_calls: Option<bool>,
    #[serde(default)]
    max_output_tokens: Option<u32>,
    #[serde(default)]
    reasoning: Option<Value>,
    #[serde(default)]
    text: Option<Value>,
    #[serde(default)]
    temperature: Option<f64>,
    #[serde(default)]
    top_p: Option<f64>,
    #[serde(default)]
    include: Option<Vec<String>>,
    #[serde(default)]
    metadata: Option<Value>,
    #[serde(default)]
    previous_response_id: Option<String>,
    #[serde(default)]
    conversation: Option<Value>,
    #[serde(default)]
    background: Option<bool>,
    #[serde(default)]
    pub stream: Option<bool>,
}

fn unpack(item: &Value) -> Vec<ContentBlock> {
    let blocks = || {
        let raw = STANDARD.decode(item["encrypted_content"].as_str()?.strip_prefix(KEPT)?).ok()?;
        serde_json::from_slice::<Vec<ContentBlock>>(&raw).ok()
    };
    // Someone else's reasoning (OpenAI's own, say) means nothing to the models here.
    blocks().unwrap_or_default().into_iter().filter(|b| matches!(b, ContentBlock::Opaque { .. })).collect()
}

pub(super) fn read(b: &Body) -> Result<Asked, Error> {
    if b.previous_response_id.is_some() || b.conversation.as_ref().is_some_and(|c| !c.is_null()) {
        return Err(bad("responses are not stored here: send the whole conversation in `input`"));
    }
    if b.background == Some(true) {
        return Err(bad("`background` is not supported"));
    }
    let mut talk = Talk::default();
    talk.system.extend(b.instructions.clone().filter(|i| !i.is_empty()));
    match &b.input {
        Value::String(s) => talk.add(Role::User, vec![ContentBlock::Text { text: s.clone() }]),
        Value::Array(items) => {
            for i in items {
                item(&mut talk, i)?;
            }
        }
        _ => return Err(bad("`input` must be a string or a list of items")),
    }
    let (system, messages) = talk.done("input")?;
    let (tools, tool_choice) = read_tools(b.tools.as_deref(), b.tool_choice.as_ref())?;
    let text = b.text.as_ref().unwrap_or(&Value::Null);
    Ok(Asked {
        system,
        messages,
        tools,
        max_tokens: b.max_output_tokens,
        effort: effort(b.reasoning.as_ref().and_then(|r| r["effort"].as_str()))?,
        options: ChatOptions {
            sampling: Sampling { temperature: b.temperature, top_p: b.top_p, ..Default::default() },
            stop: Vec::new(),
            tool_choice,
            parallel_tool_calls: b.parallel_tool_calls,
            format: format(&text["format"], &text["format"])?,
        },
    })
}

fn item(talk: &mut Talk, i: &Value) -> Result<(), Error> {
    match i["type"].as_str() {
        None | Some("message") => match i["role"].as_str() {
            Some("system" | "developer") => talk.system.push(plain(&i["content"])?),
            Some("user") => talk.add(Role::User, user_blocks(&i["content"])?),
            Some("assistant") => talk.add(Role::Assistant, vec![ContentBlock::Text { text: plain(&i["content"])? }]),
            other => return Err(bad(format!("unknown message role {}", other.unwrap_or("(none)")))),
        },
        Some("function_call") => talk.add(Role::Assistant, vec![call(&i["call_id"], &i["name"], &i["arguments"])?]),
        Some("function_call_output") => {
            let id = i["call_id"].as_str().ok_or_else(|| bad("a function_call_output needs a call_id"))?;
            let content = user_blocks(&i["output"])?
                .into_iter()
                .filter_map(|b| match b {
                    ContentBlock::Text { text } => Some(ToolResultPart::Text { text }),
                    ContentBlock::Image { media_type, data, .. } => Some(ToolResultPart::Image { media_type, data }),
                    _ => None,
                })
                .collect();
            talk.add(Role::User, vec![ContentBlock::ToolResult { tool_use_id: id.into(), content, is_error: false }]);
        }
        Some("reasoning") => {
            // Reasoning comes before what followed from it, wherever its item was.
            let kept = unpack(i);
            match talk.messages.last_mut().filter(|m| m.role == Role::Assistant) {
                Some(m) => {
                    let at = m.content.iter().take_while(|b| matches!(b, ContentBlock::Opaque { .. })).count();
                    m.content.splice(at..at, kept);
                }
                None => talk.add(Role::Assistant, kept),
            }
        }
        Some("item_reference") => return Err(bad("responses are not stored here: send items whole, not by reference")),
        Some(t) => return Err(bad(format!("input items of the type {t} are not supported"))),
    }
    Ok(())
}

/// Writes one response, as the events of a stream. The last one holds it whole.
pub(super) struct Writer {
    /// The response object, its output filled in at the end.
    response: Value,
    id: String,
    keep_reasoning: bool,
    seq: u64,
    /// Places in the output of the reasoning and the message, once begun.
    reasoning: Option<usize>,
    message: Option<usize>,
    begun: usize,
    thinking: String,
    text: String,
}

impl Writer {
    pub fn new(b: Body) -> Self {
        let id = Uuid::new_v4().simple().to_string();
        let format = b.text.as_ref().map(|t| t["format"].clone()).filter(|f| !f.is_null());
        let reasoning = b.reasoning.unwrap_or(Value::Null);
        let response = json!({
            "id": format!("resp_{id}"),
            "object": "response",
            "created_at": chrono::Utc::now().timestamp(),
            "status": "in_progress",
            "background": false,
            "error": null,
            "incomplete_details": null,
            "instructions": b.instructions,
            "max_output_tokens": b.max_output_tokens,
            "metadata": b.metadata.unwrap_or_else(|| json!({})),
            "model": b.model,
            "output": [],
            "parallel_tool_calls": b.parallel_tool_calls.unwrap_or(true),
            "previous_response_id": null,
            "reasoning": { "effort": reasoning["effort"], "summary": reasoning["summary"] },
            "store": false,
            "temperature": b.temperature,
            "text": { "format": format.unwrap_or_else(|| json!({ "type": "text" })) },
            "tool_choice": b.tool_choice.unwrap_or_else(|| json!("auto")),
            "tools": b.tools.unwrap_or_default(),
            "top_p": b.top_p,
            "truncation": "disabled",
            "usage": null,
        });
        Self {
            response,
            id,
            keep_reasoning: b.include.iter().flatten().any(|i| i == "reasoning.encrypted_content"),
            seq: 0,
            reasoning: None,
            message: None,
            begun: 0,
            thinking: String::new(),
            text: String::new(),
        }
    }

    fn event(&mut self, kind: &str, mut v: Value) -> Value {
        v["type"] = json!(kind);
        v["sequence_number"] = json!(self.seq);
        self.seq += 1;
        v
    }

    fn place(&mut self) -> usize {
        self.begun += 1;
        self.begun - 1
    }

    pub fn begin(&mut self) -> Vec<Value> {
        let r = json!({ "response": self.response });
        vec![self.event("response.created", r.clone()), self.event("response.in_progress", r)]
    }

    fn reasoning_item(&self, kept: &[&ContentBlock]) -> Value {
        let summary = if self.thinking.is_empty() {
            json!([])
        } else {
            json!([{ "type": "summary_text", "text": self.thinking }])
        };
        let mut v = json!({ "type": "reasoning", "id": format!("rs_{}", self.id), "summary": summary });
        if self.keep_reasoning && !kept.is_empty() {
            let raw = serde_json::to_vec(kept).unwrap_or_default();
            v["encrypted_content"] = json!(format!("{KEPT}{}", STANDARD.encode(raw)));
        }
        v
    }

    fn message_item(&self, status: &str, content: Value) -> Value {
        json!({ "type": "message", "id": format!("msg_{}", self.id), "status": status, "role": "assistant", "content": content })
    }

    pub fn feed(&mut self, e: &StreamEvent) -> Vec<Value> {
        let mut out = Vec::new();
        match e {
            StreamEvent::ThinkingDelta(t) => {
                let id = format!("rs_{}", self.id);
                let at = match self.reasoning {
                    Some(at) => at,
                    None => {
                        let at = self.place();
                        self.reasoning = Some(at);
                        let item = self.reasoning_item(&[]);
                        out.push(self.event("response.output_item.added", json!({ "output_index": at, "item": item })));
                        out.push(self.event(
                            "response.reasoning_summary_part.added",
                            json!({ "item_id": id, "output_index": at, "summary_index": 0, "part": { "type": "summary_text", "text": "" } }),
                        ));
                        at
                    }
                };
                self.thinking.push_str(t);
                out.push(self.event(
                    "response.reasoning_summary_text.delta",
                    json!({ "item_id": id, "output_index": at, "summary_index": 0, "delta": t }),
                ));
            }
            StreamEvent::TextDelta(t) => {
                let id = format!("msg_{}", self.id);
                let at = match self.message {
                    Some(at) => at,
                    None => {
                        let at = self.place();
                        self.message = Some(at);
                        let item = self.message_item("in_progress", json!([]));
                        out.push(self.event("response.output_item.added", json!({ "output_index": at, "item": item })));
                        out.push(self.event(
                            "response.content_part.added",
                            json!({ "item_id": id, "output_index": at, "content_index": 0, "part": text_part("") }),
                        ));
                        at
                    }
                };
                self.text.push_str(t);
                out.push(self.event(
                    "response.output_text.delta",
                    json!({ "item_id": id, "output_index": at, "content_index": 0, "delta": t, "logprobs": [] }),
                ));
            }
            // Sent whole once its arguments are known.
            StreamEvent::ToolUseStart { .. } => {}
            StreamEvent::Done { content, stop_reason, usage } => self.finish(content, stop_reason, usage, &mut out),
        }
        out
    }

    /// Everything still open ends here: only now is it known what goes with the reasoning.
    fn finish(&mut self, content: &[ContentBlock], stop: &StopReason, usage: &Usage, out: &mut Vec<Value>) {
        let kept: Vec<&ContentBlock> = content.iter().filter(|b| matches!(b, ContentBlock::Opaque { .. })).collect();
        let cut = match stop {
            StopReason::MaxTokens | StopReason::PauseTurn => Some("max_output_tokens"),
            StopReason::Refusal => Some("content_filter"),
            _ => None,
        };
        let status = if cut.is_some() { "incomplete" } else { "completed" };
        // A text no delta announced.
        if self.message.is_none() {
            let text = Message { role: Role::Assistant, content: content.to_vec() }.text();
            if !text.is_empty() {
                out.extend(self.feed(&StreamEvent::TextDelta(text)));
            }
        }
        let mut output: Vec<(usize, Value)> = Vec::new();
        let item = self.reasoning_item(&kept);
        match self.reasoning {
            Some(at) => {
                let (id, text) = (item["id"].clone(), self.thinking.clone());
                let place = json!({ "item_id": id, "output_index": at, "summary_index": 0 });
                let mut done = place.clone();
                done["text"] = json!(text);
                out.push(self.event("response.reasoning_summary_text.done", done));
                let mut done = place;
                done["part"] = json!({ "type": "summary_text", "text": text });
                out.push(self.event("response.reasoning_summary_part.done", done));
                output.push((at, item));
            }
            // It thought without showing it, but wants it back.
            None if item.get("encrypted_content").is_some() => {
                let at = self.place();
                out.push(self.event("response.output_item.added", json!({ "output_index": at, "item": item })));
                output.push((at, item));
            }
            None => {}
        }
        if let Some(at) = self.message {
            let place = json!({ "item_id": format!("msg_{}", self.id), "output_index": at, "content_index": 0 });
            let mut done = place.clone();
            done["text"] = json!(self.text);
            done["logprobs"] = json!([]);
            out.push(self.event("response.output_text.done", done));
            let mut done = place;
            done["part"] = text_part(&self.text);
            out.push(self.event("response.content_part.done", done));
            output.push((at, self.message_item(status, json!([text_part(&self.text)]))));
        }
        for (i, c) in tool_calls(content).into_iter().enumerate() {
            let (at, id, args) = (self.place(), format!("fc_{}_{i}", self.id), c["function"]["arguments"].clone());
            let item = |status: &str, args: Value| json!({ "type": "function_call", "id": id, "call_id": c["id"], "name": c["function"]["name"], "arguments": args, "status": status });
            let place = |k: &str| json!({ "item_id": id, "output_index": at, k: args });
            out.push(self.event(
                "response.output_item.added",
                json!({ "output_index": at, "item": item("in_progress", json!("")) }),
            ));
            out.push(self.event("response.function_call_arguments.delta", place("delta")));
            let mut done = place("arguments");
            done["name"] = c["function"]["name"].clone();
            out.push(self.event("response.function_call_arguments.done", done));
            output.push((at, item("completed", args.clone())));
        }
        output.sort_by_key(|(at, _)| *at);
        for (at, item) in &output {
            out.push(self.event("response.output_item.done", json!({ "output_index": at, "item": item })));
        }
        let r = &mut self.response;
        r["status"] = json!(status);
        r["output"] = output.into_iter().map(|(_, i)| i).collect();
        if let Some(why) = cut {
            r["incomplete_details"] = json!({ "reason": why });
        }
        r["usage"] = json!({
            "input_tokens": usage.input_tokens,
            "input_tokens_details": { "cached_tokens": usage.cache_read_tokens },
            "output_tokens": usage.output_tokens,
            "output_tokens_details": { "reasoning_tokens": 0 },
            "total_tokens": usage.input_tokens + usage.output_tokens,
        });
        let r = json!({ "response": r });
        out.push(self.event(&format!("response.{status}"), r));
    }

    pub fn fail(&mut self, e: &Error) -> Value {
        self.response["status"] = json!("failed");
        let code = if e.status == StatusCode::TOO_MANY_REQUESTS { "rate_limit_exceeded" } else { "server_error" };
        self.response["error"] = json!({ "code": code, "message": e.message });
        let r = json!({ "response": self.response });
        self.event("response.failed", r)
    }

    /// The finished response.
    pub fn whole(self) -> Value {
        self.response
    }
}

fn text_part(text: &str) -> Value {
    json!({ "type": "output_text", "text": text, "annotations": [], "logprobs": [] })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(v: Value) -> Body {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn reads_items_and_gives_reasoning_back() {
        let signed = ContentBlock::Opaque { provider: "anthropic".into(), raw: json!({ "type": "thinking" }) };
        let done = StreamEvent::Done {
            content: vec![
                signed.clone(),
                ContentBlock::Text { text: "Let me look.".into() },
                ContentBlock::ToolUse { id: "c1".into(), name: "f".into(), input: json!({ "a": 1 }) },
            ],
            stop_reason: StopReason::ToolUse,
            usage: Usage { input_tokens: 3, output_tokens: 2, ..Default::default() },
        };
        let mut w = Writer::new(body(json!({ "model": "m", "include": ["reasoning.encrypted_content"] })));
        let mut events = w.begin();
        events.extend(w.feed(&StreamEvent::TextDelta("Let me look.".into())));
        events.extend(w.feed(&done));
        assert!(events.iter().enumerate().all(|(i, e)| e["sequence_number"] == i));
        assert_eq!(events.last().unwrap()["type"], "response.completed");
        let r = w.whole();
        let kinds: Vec<_> = r["output"].as_array().unwrap().iter().map(|i| i["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["message", "reasoning", "function_call"]);

        // Sent back, the reasoning is in front of what it led to.
        let mut input = vec![json!({ "role": "user", "content": [{ "type": "input_text", "text": "Go" }] })];
        input.extend(r["output"].as_array().unwrap().iter().cloned());
        input.push(json!({ "type": "function_call_output", "call_id": "c1", "output": "ok" }));
        let a = read(&body(json!({ "model": "m", "instructions": "Be brief.", "input": input,
            "tools": [{ "type": "function", "name": "f", "parameters": { "type": "object" } }],
            "tool_choice": { "type": "function", "name": "f" },
            "text": { "format": { "type": "json_schema", "name": "x", "schema": {} } } })))
        .unwrap();
        assert_eq!((a.system.as_str(), a.messages.len(), a.tools[0].0.as_str()), ("Be brief.", 3, "f"));
        assert_eq!((&a.messages[1].content[0], a.messages[1].content.len()), (&signed, 3));
        assert_eq!(a.options.tool_choice, ToolChoice::Named("f".into()));
        assert!(matches!(a.options.format, Some(AnswerFormat::Schema { .. })));
    }

    #[test]
    fn refuses_what_needs_a_store() {
        for (k, v) in [
            ("previous_response_id", json!("resp_1")),
            ("background", json!(true)),
            ("input", json!([{ "type": "item_reference", "id": "x" }])),
            ("input", json!([])),
            ("tools", json!([{ "type": "web_search" }])),
        ] {
            let mut b = json!({ "model": "m", "input": "hi" });
            b[k] = v;
            assert_eq!(read(&body(b)).unwrap_err().status, StatusCode::BAD_REQUEST, "{k}");
        }
    }

    #[test]
    fn says_why_an_answer_ended() {
        let mut w = Writer::new(body(json!({ "model": "m", "input": "hi" })));
        w.feed(&StreamEvent::ThinkingDelta("hm".into()));
        w.feed(&StreamEvent::TextDelta("cut".into()));
        let e =
            w.feed(&StreamEvent::Done { content: vec![], stop_reason: StopReason::MaxTokens, usage: Usage::default() });
        assert_eq!(e.last().unwrap()["type"], "response.incomplete");
        let r = w.whole();
        assert_eq!(r["incomplete_details"]["reason"], "max_output_tokens");
        assert_eq!(
            (&r["output"][0]["type"], &r["output"][1]["content"][0]["text"]),
            (&json!("reasoning"), &json!("cut"))
        );
        assert!(r["output"][0].get("encrypted_content").is_none());
    }
}
