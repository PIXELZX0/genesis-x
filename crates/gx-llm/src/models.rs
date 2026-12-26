//! What a provider says about the models it serves: their context window and the most
//! output tokens a request may ask for, where the provider's model list reports them.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    /// Input tokens the model takes: its context window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// The most tokens one response may have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output: Option<u64>,
}

/// A positive whole number, written as a number or a string (`"8192"`, `"128k"`, `"1M"`).
fn count(v: &Value) -> Option<u64> {
    let n = match v {
        Value::Number(n) => n.as_u64().or_else(|| n.as_f64().filter(|f| *f >= 1.0).map(|f| f as u64)),
        Value::String(s) => {
            let s = s.trim().to_ascii_lowercase();
            let (digits, scale) = match (s.strip_suffix('k'), s.strip_suffix('m')) {
                (Some(d), _) => (d, 1_000),
                (_, Some(d)) => (d, 1_000_000),
                _ => (s.as_str(), 1),
            };
            digits.trim().parse::<u64>().ok().and_then(|n| n.checked_mul(scale))
        }
        _ => None,
    }?;
    (n > 0).then_some(n)
}

fn first(m: &Value, paths: &[&[&str]]) -> Option<u64> {
    paths.iter().find_map(|p| count(p.iter().fold(m, |v, k| &v[*k])))
}

impl ModelInfo {
    pub fn bare(id: impl Into<String>) -> Self {
        Self { id: id.into(), ..Default::default() }
    }

    /// Read the limits from one entry of a model list, whichever server wrote it:
    /// - Anthropic: `max_input_tokens`, `max_tokens`
    /// - Gemini: `inputTokenLimit`, `outputTokenLimit`
    /// - OpenRouter: `context_length`, `top_provider.context_length` / `.max_completion_tokens`
    /// - vLLM: `max_model_len`; LM Studio: `max_context_length`
    /// - OpenCode Zen/Go (models.dev): `limit.input` (else `limit.context`), `limit.output`
    /// - Venice: `context_length`, `model_spec.availableContextTokens` / `.maxCompletionTokens`
    /// - Vercel AI Gateway: `context_window`, `max_tokens`
    /// - Canopy Wave: `context_size`, `max_output_tokens`, as numbers or `"128k"`
    /// - Experiential: `context_window_tokens`, `maximum_output_tokens`
    /// - others: `context_window`, `max_output_tokens`, `max_completion_tokens`
    pub fn from_entry(id: impl Into<String>, m: &Value) -> Self {
        let context_window = first(
            m,
            &[
                &["max_input_tokens"],
                &["inputTokenLimit"],
                &["context_length"],
                &["top_provider", "context_length"],
                &["context_window"],
                &["context_window_tokens"],
                &["max_context_window"],
                &["max_model_len"],
                &["max_context_length"],
                &["context_size"],
                &["limits", "context"],
                &["limit", "input"],
                &["limit", "context"],
                &["model_spec", "availableContextTokens"],
            ],
        );
        let mut max_output = first(
            m,
            &[
                &["outputTokenLimit"],
                &["max_output_tokens"],
                &["maximum_output_tokens"],
                &["max_completion_tokens"],
                &["top_provider", "max_completion_tokens"],
                &["limits", "output"],
                &["limit", "output"],
                &["model_spec", "maxCompletionTokens"],
            ],
        );
        // `max_tokens` is the output cap where the list also gives `max_input_tokens`
        // (Anthropic) or `context_window` (Vercel); elsewhere it can mean the whole
        // window, so it is not read.
        if max_output.is_none() && (m.get("max_input_tokens").is_some() || count(&m["context_window"]).is_some()) {
            max_output = count(&m["max_tokens"]);
        }
        Self { id: id.into(), context_window, max_output }
    }
}

/// The entries of an OpenAI-style `{"data": [...]}` list (or a bare array), with limits.
/// Entries the list marks as another kind of model (`"type": "embedding"`, `"image"`, …)
/// are left out: agents can only chat with a model. Canopy Wave marks them with a
/// `model_type`, and lists `completion` among the `endpoints` of those that chat.
pub(crate) fn from_list(v: &Value) -> Vec<ModelInfo> {
    let chat = |m: &Value| {
        let completes = |e: &Vec<Value>| e.iter().filter_map(|e| e.as_str()).any(|e| e.contains("completion"));
        m["type"].as_str().is_none_or(|t| matches!(t, "chat" | "llm" | "language" | "text"))
            && (m["model_type"].is_null() || m["endpoints"].as_array().is_none_or(completes))
    };
    v["data"]
        .as_array()
        .or(v.as_array())
        .map(|a| {
            a.iter().filter(|m| chat(m)).filter_map(|m| Some(ModelInfo::from_entry(m["id"].as_str()?, m))).collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_every_servers_fields() {
        let anthropic = json!({ "id": "claude-opus-5-5", "max_input_tokens": 1_000_000, "max_tokens": 128_000 });
        assert_eq!(
            ModelInfo::from_entry("claude-opus-5-5", &anthropic),
            ModelInfo { id: "claude-opus-5-5".into(), context_window: Some(1_000_000), max_output: Some(128_000) }
        );
        let gemini = json!({ "name": "models/gemini-3-pro", "inputTokenLimit": 1_048_576, "outputTokenLimit": 65_536 });
        let g = ModelInfo::from_entry("gemini-3-pro", &gemini);
        assert_eq!((g.context_window, g.max_output), (Some(1_048_576), Some(65_536)));
        let openrouter = json!({ "id": "x/y", "context_length": 262_144, "top_provider": { "context_length": 262_144, "max_completion_tokens": null } });
        let o = ModelInfo::from_entry("x/y", &openrouter);
        assert_eq!((o.context_window, o.max_output), (Some(262_144), None));
        let vllm = json!({ "id": "qwen", "max_model_len": 32_768 });
        assert_eq!(ModelInfo::from_entry("qwen", &vllm).context_window, Some(32_768));
        let lmstudio = json!({ "id": "m", "max_context_length": "8192" });
        assert_eq!(ModelInfo::from_entry("m", &lmstudio).context_window, Some(8_192));
        // A bare `max_tokens` is not taken as the output cap.
        let openai = json!({ "id": "gpt-x", "max_tokens": 4096, "context_window": 0 });
        assert_eq!(ModelInfo::from_entry("gpt-x", &openai), ModelInfo::bare("gpt-x"));
        // OpenCode Zen and Go: `limit`, with `input` below `context` when output shares it.
        let go = json!({ "id": "glm-5.3", "limit": { "context": 1_000_000, "output": 131_072 } });
        let g = ModelInfo::from_entry("glm-5.3", &go);
        assert_eq!((g.context_window, g.max_output), (Some(1_000_000), Some(131_072)));
        let venice = json!({ "id": "zai-org-glm-5", "type": "text", "model_spec": { "availableContextTokens": 202_752, "maxCompletionTokens": 32_768 } });
        let v = ModelInfo::from_entry("zai-org-glm-5", &venice);
        assert_eq!((v.context_window, v.max_output), (Some(202_752), Some(32_768)));
        let list = json!({ "data": [venice, { "id": "flux", "type": "image" }] });
        assert_eq!(from_list(&list).iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["zai-org-glm-5"]);
        let vercel = json!({ "id": "anthropic/claude-sonnet-5", "type": "language", "context_window": 1_000_000, "max_tokens": 128_000 });
        let v = ModelInfo::from_entry("anthropic/claude-sonnet-5", &vercel);
        assert_eq!((v.context_window, v.max_output), (Some(1_000_000), Some(128_000)));
        let deepseek = json!({ "id": "deepseek-flash", "context_window": 1_048_576, "max_output_tokens": 393_216 });
        let d = ModelInfo::from_entry("deepseek-flash", &deepseek);
        assert_eq!((d.context_window, d.max_output), (Some(1_048_576), Some(393_216)));
        let canopy = json!({ "id": "zai/glm-4.6", "context_size": "200k", "max_output_tokens": "1M" });
        let c = ModelInfo::from_entry("zai/glm-4.6", &canopy);
        assert_eq!((c.context_window, c.max_output), (Some(200_000), Some(1_000_000)));
        let exp = json!({ "id": "gpt-6-luna", "context_window_tokens": 1_050_000, "maximum_output_tokens": 128_000 });
        let e = ModelInfo::from_entry("gpt-6-luna", &exp);
        assert_eq!((e.context_window, e.max_output), (Some(1_050_000), Some(128_000)));
        let zen = json!({ "id": "gpt-5.5", "limit": { "context": 1_050_000, "input": 922_000, "output": 128_000 } });
        assert_eq!(ModelInfo::from_entry("gpt-5.5", &zen).context_window, Some(922_000));
    }

    #[test]
    fn lists() {
        let v = json!({ "data": [{ "id": "a", "context_length": 100 }, { "id": "b" }, { "object": "model" }] });
        let l = from_list(&v);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].context_window, Some(100));
        assert_eq!(l[1], ModelInfo::bare("b"));
        let v = json!({ "data": [{ "id": "a", "type": "chat" }, { "id": "e", "type": "embedding" }, { "id": "i", "type": "image" }] });
        assert_eq!(from_list(&v), vec![ModelInfo::bare("a")]);
        // Canopy Wave.
        let v = json!({ "data": [
            { "id": "a", "model_type": "chat", "endpoints": ["completion"] },
            { "id": "v", "model_type": "vision", "endpoints": ["completion"] },
            { "id": "i", "model_type": "image", "endpoints": ["image"] }
        ] });
        assert_eq!(from_list(&v), vec![ModelInfo::bare("a"), ModelInfo::bare("v")]);
    }
}
