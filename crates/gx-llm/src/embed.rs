//! Text embeddings: Gemini (AI Studio and Vertex AI), Bedrock (Titan and Cohere),
//! Voyage AI, OpenAI-compatible `/embeddings` on gateways (OpenCode Zen and Go serve
//! theirs under `/openai/v1`), and a deterministic offline model for the echo provider.
use crate::*;
use futures::StreamExt;
use serde_json::{json, Value};

/// What a text is embedded for. Models that distinguish documents from queries
/// (Gemini, Cohere) embed them differently; the rest ignore it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbedTask {
    Document,
    Query,
}

impl ProviderKind {
    /// Whether the provider offers an embeddings API.
    pub fn embeds(&self) -> bool {
        !matches!(
            self,
            Self::Anthropic
                | Self::ChatgptCodex
                | Self::Elevenlabs
                | Self::Subq
                | Self::Groq
                | Self::Cerebras
                | Self::Deepseek
                | Self::Moonshot
                | Self::Zai
                | Self::Canopywave
                | Self::Coralbricks
        )
    }
    /// A sensible embedding model for the provider, shown as the default.
    pub fn default_embedding_model(&self) -> Option<&'static str> {
        Some(match self {
            Self::Gemini | Self::Vertex => "gemini-embedding-001",
            Self::Bedrock => "amazon.titan-embed-text-v2:0",
            Self::Openrouter | Self::Vercel => "openai/text-embedding-3-small",
            Self::OpenaiCompat | Self::Openai => "text-embedding-3-small",
            Self::Voyage => "voyage-4",
            // Multilingual, and served by both.
            Self::OpencodeZen | Self::OpencodeGo => "qwen3-embedding-8b",
            Self::Venice => "text-embedding-bge-m3",
            Self::Echo => "echo",
            _ => return None,
        })
    }
}

/// Voyage AI's API root.
pub(crate) const VOYAGE_BASE: &str = "https://api.voyageai.com";

/// Voyage AI's current text embedding models (it has no model list endpoint).
const VOYAGE_MODELS: &[&str] = &[
    "voyage-4-large",
    "voyage-4",
    "voyage-4-lite",
    "voyage-code-4",
    "voyage-3.5",
    "voyage-3.5-lite",
    "voyage-3-large",
    "voyage-code-3",
    "voyage-finance-2",
    "voyage-law-2",
    "voyage-multilingual-2",
];

/// Voyage AI's model menu. It has no list endpoint, so this embeds one word with the
/// smallest model to check the key, then returns the known models.
pub(crate) async fn voyage_models(http: &reqwest::Client, p: &Provider) -> Result<Vec<ModelInfo>, LlmError> {
    p.embed_voyage(http, "voyage-4-lite", EmbedTask::Query, &["ping".into()]).await?;
    Ok(VOYAGE_MODELS.iter().map(|m| ModelInfo::bare(*m)).collect())
}

/// Requests in flight at once for providers that take one text per request.
const PARALLEL: usize = 8;

fn floats(v: &Value) -> Result<Vec<f32>, LlmError> {
    v.as_array()
        .filter(|a| !a.is_empty())
        .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect())
        .ok_or_else(|| LlmError::Protocol("response has no embedding".into()))
}

async fn post_json(b: reqwest::RequestBuilder) -> Result<Value, LlmError> {
    json_body(send_with_retry(b).await?).await
}

impl Provider {
    /// Embed `inputs` with `model`, one vector per input, in order.
    pub async fn embed(&self, model: &str, task: EmbedTask, inputs: &[String]) -> Result<Vec<Vec<f32>>, LlmError> {
        if inputs.is_empty() {
            return Ok(Vec::new());
        }
        if !self.kind.embeds() {
            return Err(LlmError::Config(format!("{} does not offer embeddings", self.kind.as_str())));
        }
        let http = Self::http();
        let out = match self.kind {
            ProviderKind::Echo => inputs.iter().map(|t| echo_embedding(t)).collect(),
            ProviderKind::Gemini => self.embed_gemini(&http, model, task, inputs).await?,
            ProviderKind::Vertex => self.embed_vertex(&http, model, task, inputs).await?,
            ProviderKind::Bedrock => self.embed_bedrock(&http, model, task, inputs).await?,
            ProviderKind::Voyage => self.embed_voyage(&http, model, task, inputs).await?,
            kind => {
                let g = gateway(kind).expect("remaining kinds are gateways");
                let ep = Endpoint::new(format!("{}{}/embeddings", self.root(&g)?, g.chat)).bearer(self.key());
                let ep = self.gateway_headers(ep, None);
                let mut out = Vec::with_capacity(inputs.len());
                for chunk in inputs.chunks(256) {
                    let v = post_json(ep.post(&http).json(&json!({ "model": model, "input": chunk }))).await?;
                    let mut data: Vec<&Value> = v["data"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
                    data.sort_by_key(|d| d["index"].as_u64().unwrap_or(0));
                    for d in data {
                        out.push(floats(&d["embedding"])?);
                    }
                }
                out
            }
        };
        if out.len() != inputs.len() {
            return Err(LlmError::Protocol(format!("asked for {} embeddings, got {}", inputs.len(), out.len())));
        }
        Ok(out)
    }

    /// The embedding models the provider offers, for the panel's suggestions: Voyage
    /// AI's known models, the `"type": "embedding"` entries of OpenCode Zen's and Go's
    /// model lists, Venice's `?type=embedding` list and Vercel's, and OpenAI's current
    /// models. Empty where the provider does not say.
    pub async fn embedding_models(&self) -> Result<Vec<String>, LlmError> {
        let http = Self::http();
        Ok(match self.kind {
            ProviderKind::Echo => vec!["echo".into()],
            ProviderKind::Voyage => VOYAGE_MODELS.iter().map(|m| m.to_string()).collect(),
            ProviderKind::Openai => {
                ["text-embedding-3-small", "text-embedding-3-large"].iter().map(|m| m.to_string()).collect()
            }
            ProviderKind::OpencodeZen | ProviderKind::OpencodeGo | ProviderKind::Vercel => {
                let g = gateway(self.kind).expect("OpenCode kinds and Vercel are gateways");
                let ep = Endpoint::new(format!("{}{}", self.root(&g)?, g.models)).bearer(self.key());
                let ep = self.gateway_headers(ep, None);
                let v = post_json(ep.get(&http)).await?;
                typed_ids(&v, "embedding")
            }
            ProviderKind::Venice => {
                let g = gateway(self.kind).expect("Venice is a gateway");
                let ep = Endpoint::new(format!("{}{}?type=embedding", self.root(&g)?, g.models)).bearer(self.key());
                typed_ids(&post_json(ep.get(&http)).await?, "embedding")
            }
            kind => kind.default_embedding_model().map(|m| vec![m.to_string()]).unwrap_or_default(),
        })
    }

    async fn embed_voyage(
        &self,
        http: &reqwest::Client,
        model: &str,
        task: EmbedTask,
        inputs: &[String],
    ) -> Result<Vec<Vec<f32>>, LlmError> {
        let key = self.key().ok_or_else(|| LlmError::Config("Voyage AI API key missing".into()))?;
        let root = self.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()).unwrap_or(VOYAGE_BASE);
        let ep = Endpoint::new(format!("{}/v1/embeddings", root.trim_end_matches('/'))).bearer(Some(key));
        let input_type = match task {
            EmbedTask::Document => "document",
            EmbedTask::Query => "query",
        };
        let mut out = Vec::with_capacity(inputs.len());
        // Voyage takes up to 1,000 texts and 120K–1M tokens per request; memos are short.
        for chunk in inputs.chunks(128) {
            let body = json!({ "model": model, "input": chunk, "input_type": input_type, "truncation": true });
            let v = post_json(ep.post(http).json(&body)).await?;
            let mut data: Vec<&Value> = v["data"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
            data.sort_by_key(|d| d["index"].as_u64().unwrap_or(0));
            for d in data {
                out.push(floats(&d["embedding"])?);
            }
        }
        Ok(out)
    }

    async fn embed_gemini(
        &self,
        http: &reqwest::Client,
        model: &str,
        task: EmbedTask,
        inputs: &[String],
    ) -> Result<Vec<Vec<f32>>, LlmError> {
        let key = self.key().ok_or_else(|| LlmError::Config("Gemini API key missing".into()))?;
        let model = model.trim_start_matches("models/");
        let ep = Endpoint::new(format!("{}/models/{model}:batchEmbedContents", gemini::base(self)))
            .header("x-goog-api-key", key);
        let mut out = Vec::with_capacity(inputs.len());
        for chunk in inputs.chunks(100) {
            let requests: Vec<Value> = chunk
                .iter()
                .map(|t| {
                    json!({ "model": format!("models/{model}"), "content": { "parts": [{ "text": t }] }, "taskType": google_task(task) })
                })
                .collect();
            let v = post_json(ep.post(http).json(&json!({ "requests": requests }))).await?;
            for e in v["embeddings"].as_array().into_iter().flatten() {
                out.push(floats(&e["values"])?);
            }
        }
        Ok(out)
    }

    async fn embed_vertex(
        &self,
        http: &reqwest::Client,
        model: &str,
        task: EmbedTask,
        inputs: &[String],
    ) -> Result<Vec<Vec<f32>>, LlmError> {
        let region = vertex::region(self);
        let host = vertex::host(self, &region);
        let ep = match vertex::auth(http, self).await? {
            vertex::Auth::Cloud { token, project } => Endpoint::new(format!(
                "{host}/v1/projects/{project}/locations/{region}/publishers/google/models/{model}:predict"
            ))
            .bearer(Some(&token))
            .header("x-goog-user-project", project),
            vertex::Auth::ApiKey(key) => Endpoint::new(format!("{host}/v1/publishers/google/models/{model}:predict"))
                .header("x-goog-api-key", key),
        };
        // gemini-embedding-001 takes one instance per request.
        let calls: Vec<_> = inputs
            .iter()
            .map(|t| {
                let (http, ep) = (http.clone(), ep.clone());
                let body = json!({ "instances": [{ "content": t, "task_type": google_task(task) }] });
                async move {
                    floats(&post_json(ep.post(&http).json(&body)).await?["predictions"][0]["embeddings"]["values"])
                }
            })
            .collect();
        all(calls).await
    }

    async fn embed_bedrock(
        &self,
        http: &reqwest::Client,
        model: &str,
        task: EmbedTask,
        inputs: &[String],
    ) -> Result<Vec<Vec<f32>>, LlmError> {
        let host = format!("bedrock-runtime.{}.amazonaws.com", bedrock::region(self));
        let path = format!("/model/{}/invoke", bedrock::uri_encode(model));
        let call = |body: Value| {
            let (http, p, host, path) = (http.clone(), self.clone(), host.clone(), path.clone());
            async move {
                let body = serde_json::to_vec(&body).map_err(|e| LlmError::Protocol(e.to_string()))?;
                post_json(bedrock::request(&http, &p, reqwest::Method::POST, &host, &path, "", body)?).await
            }
        };
        if model.starts_with("cohere.") {
            let input_type = if task == EmbedTask::Query { "search_query" } else { "search_document" };
            let mut out = Vec::with_capacity(inputs.len());
            for chunk in inputs.chunks(96) {
                let v = call(json!({ "texts": chunk, "input_type": input_type, "truncate": "END" })).await?;
                // Cohere v3 returns a list; v4 returns { "float": [...] }.
                let list = if v["embeddings"].is_array() { &v["embeddings"] } else { &v["embeddings"]["float"] };
                for e in list.as_array().into_iter().flatten() {
                    out.push(floats(e)?);
                }
            }
            return Ok(out);
        }
        // Titan takes one text per request.
        let calls: Vec<_> = inputs
            .iter()
            .map(|t| {
                let f = call(json!({ "inputText": t }));
                async move { floats(&f.await?["embedding"]) }
            })
            .collect();
        all(calls).await
    }
}

/// Run one-text requests a few at a time, keeping their order.
async fn all<F>(calls: Vec<F>) -> Result<Vec<Vec<f32>>, LlmError>
where
    F: std::future::Future<Output = Result<Vec<f32>, LlmError>>,
{
    futures::stream::iter(calls).buffered(PARALLEL).collect::<Vec<_>>().await.into_iter().collect()
}

/// Ids of the entries of an OpenAI-style model list whose `type` is `kind`.
pub(crate) fn typed_ids(v: &Value, kind: &str) -> Vec<String> {
    v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["type"].as_str() == Some(kind))
        .filter_map(|m| m["id"].as_str().map(String::from))
        .collect()
}

fn google_task(task: EmbedTask) -> &'static str {
    match task {
        EmbedTask::Document => "RETRIEVAL_DOCUMENT",
        EmbedTask::Query => "RETRIEVAL_QUERY",
    }
}

/// Dimensions of the offline echo embedding.
pub const ECHO_DIMS: usize = 256;

/// A deterministic bag-of-words embedding: lowercase words, plus character bigrams of
/// non-ASCII words (so Korean text matches on shared syllables), hashed into
/// [`ECHO_DIMS`] buckets and L2-normalised. Texts sharing words land close together.
pub fn echo_embedding(text: &str) -> Vec<f32> {
    fn bucket(s: &str) -> usize {
        // FNV-1a
        let mut h: u64 = 0xcbf29ce484222325;
        for b in s.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        (h % ECHO_DIMS as u64) as usize
    }
    let mut v = vec![0f32; ECHO_DIMS];
    for word in text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        let w = word.to_lowercase();
        v[bucket(&w)] += 1.0;
        if !w.is_ascii() {
            let chars: Vec<char> = w.chars().collect();
            for pair in chars.windows(2) {
                v[bucket(&pair.iter().collect::<String>())] += 0.5;
            }
        }
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
    v
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn cos(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(x, y)| x * y).sum()
    }

    #[test]
    fn echo_embeddings_match_shared_words() {
        let a = echo_embedding("Deploy to Railway on Fridays");
        let b = echo_embedding("where do we deploy?");
        let c = echo_embedding("favourite colour is green");
        assert_eq!(a.len(), ECHO_DIMS);
        assert!(cos(&a, &b) > cos(&a, &c));
        let k1 = echo_embedding("사용자는 한국어 답변을 선호");
        let k2 = echo_embedding("한국어로 답변");
        assert!(cos(&k1, &k2) > 0.2);
        assert_eq!(echo_embedding(""), vec![0f32; ECHO_DIMS]);
    }

    #[tokio::test]
    async fn echo_provider_embeds_in_order() {
        let p = Provider { kind: ProviderKind::Echo, base_url: None, api_key: None, region: None };
        let v = p.embed("echo", EmbedTask::Document, &["a".into(), "b c".into()]).await.unwrap();
        assert_eq!(v, vec![echo_embedding("a"), echo_embedding("b c")]);
        let anthropic = Provider { kind: ProviderKind::Anthropic, ..p.clone() };
        assert!(anthropic.embed("x", EmbedTask::Query, &["a".into()]).await.is_err());
        let eleven = Provider { kind: ProviderKind::Elevenlabs, ..p };
        assert!(eleven.embed("x", EmbedTask::Query, &["a".into()]).await.is_err());
    }

    #[test]
    fn defaults_and_typed_lists() {
        assert_eq!(ProviderKind::Voyage.default_embedding_model(), Some("voyage-4"));
        assert_eq!(ProviderKind::OpencodeGo.default_embedding_model(), Some("qwen3-embedding-8b"));
        assert!(ProviderKind::Voyage.embeds() && !ProviderKind::Voyage.chats());
        let v = json!({ "data": [
            { "id": "glm-5.3", "type": "chat" },
            { "id": "qwen3-embedding-8b", "type": "embedding" },
            { "id": "gpt-transcribe", "type": "transcription" },
        ] });
        assert_eq!(typed_ids(&v, "embedding"), vec!["qwen3-embedding-8b"]);
        assert_eq!(typed_ids(&v, "transcription"), vec!["gpt-transcribe"]);
    }

    /// A one-shot HTTP server: answers the first request with `body` and hands back
    /// what it received.
    pub(crate) async fn serve_once(body: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let h = tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let n = s.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let len = text[..end]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if buf.len() >= end + 4 + len || n == 0 {
                        break;
                    }
                }
            }
            let resp = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            s.write_all(resp.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&buf).to_string()
        });
        (url, h)
    }

    #[tokio::test]
    async fn voyage_request_and_order() {
        let (url, req) = serve_once(r#"{"object":"list","data":[{"embedding":[0.0,1.0],"index":1},{"embedding":[1.0,0.0],"index":0}],"model":"voyage-4"}"#).await;
        let p =
            Provider { kind: ProviderKind::Voyage, base_url: Some(url), api_key: Some("pa-test".into()), region: None };
        let v = p.embed("voyage-4", EmbedTask::Query, &["a".into(), "b".into()]).await.unwrap();
        assert_eq!(v, vec![vec![1.0, 0.0], vec![0.0, 1.0]]);
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /v1/embeddings"), "{req}");
        assert!(req.to_ascii_lowercase().contains("authorization: bearer pa-test"));
        assert!(req.contains(r#""input_type":"query""#) && req.contains(r#""model":"voyage-4""#));
    }

    fn chat(model: &str, effort: Option<&str>) -> crate::ChatRequest {
        crate::ChatRequest {
            model: model.into(),
            system: "You are an agent.".into(),
            messages: vec![],
            tools: vec![],
            max_tokens: 100,
            effort: effort.map(String::from),
            session_id: None,
            long_cache: false,
        }
    }

    /// Where a provider kind sends a chat, and what it puts in the body.
    async fn sent(kind: ProviderKind, path: &str, model: &str, effort: Option<&str>) -> String {
        let (url, req) = serve_once(r#"{}"#).await;
        let p = Provider { kind, base_url: Some(format!("{url}{path}")), api_key: Some("k-test".into()), region: None };
        let _ = p.complete(chat(model, effort)).await;
        let req = req.await.unwrap();
        assert!(req.to_ascii_lowercase().contains("authorization: bearer k-test"), "{req}");
        req
    }

    #[tokio::test]
    async fn new_gateways_reach_their_endpoints() {
        let r = sent(ProviderKind::Openai, "", "o4-mini", Some("max")).await;
        assert!(r.starts_with("POST /v1/responses"), "{r}");
        assert!(r.contains(r#""effort":"xhigh""#), "{r}");
        let r = sent(ProviderKind::Vercel, "", "anthropic/claude-sonnet-5", Some("high")).await;
        assert!(r.starts_with("POST /v1/chat/completions") && !r.contains("reasoning_effort"), "{r}");
        let r = sent(ProviderKind::Subq, "", "subq-savant-1.4", Some("max")).await;
        assert!(r.starts_with("POST /v1/chat/completions") && r.contains(r#""reasoning_effort":"max""#), "{r}");
        let r = sent(ProviderKind::Groq, "/openai", "openai/gpt-oss-120b", Some("high")).await;
        assert!(r.starts_with("POST /openai/v1/chat/completions") && !r.contains("reasoning_effort"), "{r}");
        let r = sent(ProviderKind::Cerebras, "", "gpt-oss-120b", None).await;
        assert!(r.starts_with("POST /v1/chat/completions"), "{r}");
        let r = sent(ProviderKind::Deepseek, "", "deepseek-flash", Some("xhigh")).await;
        assert!(r.starts_with("POST /chat/completions") && r.contains(r#""reasoning_effort":"xhigh""#), "{r}");
        let r = sent(ProviderKind::Moonshot, "", "kimi-k3.1-pro", Some("medium")).await;
        assert!(r.starts_with("POST /v1/chat/completions") && r.contains(r#""reasoning_effort":"high""#), "{r}");
        let r = sent(ProviderKind::Zai, "/api/coding/paas/v4", "glm-5.4", Some("xhigh")).await;
        assert!(
            r.starts_with("POST /api/coding/paas/v4/chat/completions") && r.contains(r#""reasoning_effort":"max""#),
            "{r}"
        );
        let r = sent(ProviderKind::Canopywave, "", "moonshotai/kimi-k2.6", Some("high")).await;
        assert!(r.starts_with("POST /v1/chat/completions") && !r.contains("reasoning_effort"), "{r}");
        let r = sent(ProviderKind::Coralbricks, "", "coralbricks/deepseek-v4.1-flash", Some("medium")).await;
        assert!(r.starts_with("POST /v1/chat/completions") && r.contains(r#""reasoning_effort":"high""#), "{r}");
        let r = sent(ProviderKind::Coralbricks, "", "coralbricks/deepseek-v4.1-flash", None).await;
        assert!(!r.contains("reasoning_effort"), "{r}");
        // Its DeepSeek reasons in agents' turns without an effort set; the rest reason anyway.
        assert_eq!(ProviderKind::Coralbricks.default_effort("coralbricks/deepseek-v4.1-flash"), Some("high"));
        assert_eq!(ProviderKind::Coralbricks.default_effort("coralbricks/qwen4-35b-a3b"), None);
        assert_eq!(ProviderKind::Deepseek.default_effort("deepseek-flash"), None);
        // Ergo takes no other effort than high.
        let r = sent(ProviderKind::Coralbricks, "", "coralbricks/amazon-ergo-1.0", Some("low")).await;
        assert!(r.contains(r#""reasoning_effort":"high""#), "{r}");
        for (k, base) in [
            (ProviderKind::Openai, "https://api.openai.com"),
            (ProviderKind::Vercel, "https://ai-gateway.vercel.sh"),
            (ProviderKind::Subq, "https://api.subq.ai"),
            (ProviderKind::Groq, "https://api.groq.com/openai"),
            (ProviderKind::Cerebras, "https://api.cerebras.ai"),
            (ProviderKind::Deepseek, "https://api.deepseek.com"),
            (ProviderKind::Moonshot, "https://api.moonshot.ai"),
            (ProviderKind::Zai, "https://api.z.ai/api/paas/v4"),
            (ProviderKind::Canopywave, "https://inference.canopywave.io"),
            (ProviderKind::Coralbricks, "https://inference.coralbricks.ai"),
        ] {
            assert_eq!(super::default_base_url(k), Some(base));
            assert_eq!(ProviderKind::parse(k.as_str()), Some(k));
            assert!(k.chats() && k.needs_secret() && !k.needs_base_url());
        }
        assert!(ProviderKind::Openai.embeds() && ProviderKind::Vercel.embeds() && !ProviderKind::Deepseek.embeds());
        assert!(!ProviderKind::Canopywave.embeds() && !ProviderKind::Coralbricks.embeds());
    }

    #[test]
    fn non_chat_models_are_left_out_of_openai_groq_and_subq() {
        for m in
            ["text-embedding-3-small", "whisper-1", "gpt-image-1", "tts-1", "omni-moderation-latest", "gpt-realtime"]
        {
            assert!(!ProviderKind::Openai.chats_with(m), "{m}");
        }
        assert!(ProviderKind::Openai.chats_with("gpt-6.2-sol") && ProviderKind::Openai.chats_with("o4-mini"));
        assert!(!ProviderKind::Groq.chats_with("meta-llama/llama-prompt-guard-2-86m"));
        assert!(!ProviderKind::Groq.chats_with("whisper-large-v3-turbo"));
        assert!(ProviderKind::Groq.chats_with("openai/gpt-oss-120b"));
        assert!(!ProviderKind::Subq.chats_with("subq-snap-1.3") && ProviderKind::Subq.chats_with("subq-savant-1.4"));
        assert!(ProviderKind::Openrouter.chats_with("openai/gpt-audio"));
    }

    #[tokio::test]
    async fn venice_chat_turns_off_its_system_prompt() {
        let (url, req) = serve_once(r#"{}"#).await;
        let p = Provider {
            kind: ProviderKind::Venice,
            base_url: Some(format!("{url}/api")),
            api_key: Some("vk-test".into()),
            region: None,
        };
        let r = crate::ChatRequest {
            model: "zai-org-glm-5".into(),
            system: "You are an agent.".into(),
            messages: vec![],
            tools: vec![],
            max_tokens: 100,
            effort: None,
            session_id: None,
            long_cache: false,
        };
        let _ = p.complete(r).await;
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /api/v1/chat/completions"), "{req}");
        assert!(req.to_ascii_lowercase().contains("authorization: bearer vk-test"));
        assert!(req.contains(r#""venice_parameters":{"include_venice_system_prompt":false}"#), "{req}");
        assert_eq!(super::default_base_url(ProviderKind::Venice), Some("https://api.venice.ai/api"));
        assert_eq!(ProviderKind::parse("venice"), Some(ProviderKind::Venice));
    }
}
