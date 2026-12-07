//! Provider-neutral chat types and streaming clients.
//!
//! The agent runtime only sees [`Message`], [`ContentBlock`] and [`StreamEvent`]; each
//! provider module converts to and from its own wire format.

mod anthropic;
mod echo;
mod openai;
mod types;

pub use types::*;

use futures::stream::BoxStream;

pub type EventStream = BoxStream<'static, Result<StreamEvent, LlmError>>;

/// Where and how to reach a model.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Anthropic,
    OpenaiCompat,
    /// Offline provider for development and tests: echoes text and turns `run: <cmd>`
    /// into a `bash` tool call. Never talks to the network.
    Echo,
}

impl ProviderKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "anthropic" => Some(Self::Anthropic),
            "openai_compat" => Some(Self::OpenaiCompat),
            "echo" => Some(Self::Echo),
            _ => None,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenaiCompat => "openai_compat",
            Self::Echo => "echo",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Provider {
    pub kind: ProviderKind,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
}

impl Provider {
    fn http() -> reqwest::Client {
        reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(15)).build().expect("http client")
    }

    /// Start a streaming completion.
    pub async fn stream(&self, req: ChatRequest) -> Result<EventStream, LlmError> {
        match self.kind {
            ProviderKind::Anthropic => anthropic::stream(&Self::http(), self, req).await,
            ProviderKind::OpenaiCompat => openai::stream(&Self::http(), self, req).await,
            ProviderKind::Echo => Ok(echo::stream(req)),
        }
    }

    /// List model ids the endpoint offers (used by "Test connection").
    pub async fn list_models(&self) -> Result<Vec<String>, LlmError> {
        match self.kind {
            ProviderKind::Anthropic => anthropic::list_models(&Self::http(), self).await,
            ProviderKind::OpenaiCompat => openai::list_models(&Self::http(), self).await,
            ProviderKind::Echo => Ok(vec!["echo".into()]),
        }
    }

    /// Run a request to completion and return the final assistant content.
    pub async fn complete(&self, req: ChatRequest) -> Result<(Vec<ContentBlock>, StopReason, Usage), LlmError> {
        use futures::StreamExt;
        let mut s = self.stream(req).await?;
        while let Some(ev) = s.next().await {
            if let StreamEvent::Done { content, stop_reason, usage } = ev? {
                return Ok((content, stop_reason, usage));
            }
        }
        Err(LlmError::Protocol("stream ended without a final message".into()))
    }
}

/// Retry transient HTTP failures (429, 5xx, 529) before any bytes are streamed.
async fn send_with_retry(builder: reqwest::RequestBuilder) -> Result<reqwest::Response, LlmError> {
    let mut delay = std::time::Duration::from_millis(800);
    for attempt in 0..4 {
        let req = builder.try_clone().ok_or_else(|| LlmError::Protocol("request not cloneable".into()))?;
        match req.send().await {
            Ok(resp) if resp.status().is_success() => return Ok(resp),
            Ok(resp) => {
                let status = resp.status().as_u16();
                let retry_after =
                    resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
                let body = resp.text().await.unwrap_or_default();
                let transient = status == 429 || status == 529 || status >= 500;
                if transient && attempt < 3 {
                    let wait = retry_after.map(std::time::Duration::from_secs).unwrap_or(delay);
                    tracing::warn!(status, "LLM request failed, retrying in {:?}", wait);
                    tokio::time::sleep(wait.min(std::time::Duration::from_secs(30))).await;
                    delay *= 2;
                    continue;
                }
                return Err(LlmError::Api { status, message: api_error_message(&body) });
            }
            Err(e) if attempt < 3 && (e.is_connect() || e.is_timeout()) => {
                tracing::warn!("LLM connection error, retrying: {e}");
                tokio::time::sleep(delay).await;
                delay *= 2;
            }
            Err(e) => return Err(LlmError::Http(e.to_string())),
        }
    }
    unreachable!()
}

fn api_error_message(body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
        .unwrap_or_else(|| body.chars().take(500).collect())
}
