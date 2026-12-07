//! Text embeddings: Gemini (AI Studio and Vertex AI), Bedrock (Titan and Cohere),
//! OpenAI-compatible `/embeddings` on gateways, and a deterministic offline model for
//! the echo provider.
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
        !matches!(self, Self::Anthropic | Self::ChatgptCodex)
    }
    /// A sensible embedding model for the provider, shown as the default.
    pub fn default_embedding_model(&self) -> Option<&'static str> {
        Some(match self {
            Self::Gemini | Self::Vertex => "gemini-embedding-001",
            Self::Bedrock => "amazon.titan-embed-text-v2:0",
            Self::Openrouter => "openai/text-embedding-3-small",
            Self::OpenaiCompat => "text-embedding-3-small",
            Self::Echo => "echo",
            _ => return None,
        })
    }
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
mod tests {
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
        let anthropic = Provider { kind: ProviderKind::Anthropic, ..p };
        assert!(anthropic.embed("x", EmbedTask::Query, &["a".into()]).await.is_err());
    }
}
