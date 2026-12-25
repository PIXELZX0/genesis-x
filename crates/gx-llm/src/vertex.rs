//! Google Cloud Vertex AI. Gemini models use generateContent; `claude-*` models use
//! Anthropic on Vertex (`streamRawPredict`, Messages API body).
//!
//! The secret is a service-account key JSON or a gcloud `authorized_user` JSON (project
//! from `project_id`/`quota_project_id`), or a Vertex express-mode API key (Gemini only).
//! The region is the Vertex location; `global` by default.
use crate::google_auth::{access_token, Credentials};
use crate::*;

pub(crate) enum Auth {
    Cloud { token: String, project: String },
    ApiKey(String),
}

pub(crate) fn region(p: &Provider) -> String {
    p.region.as_deref().map(str::trim).filter(|r| !r.is_empty()).unwrap_or("global").to_string()
}

pub(crate) fn host(p: &Provider, region: &str) -> String {
    if let Some(b) = p.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
        return b.trim_end_matches('/').to_string();
    }
    if region == "global" {
        "https://aiplatform.googleapis.com".into()
    } else {
        format!("https://{region}-aiplatform.googleapis.com")
    }
}

pub(crate) async fn auth(http: &reqwest::Client, p: &Provider) -> Result<Auth, LlmError> {
    let secret = p.key().ok_or_else(|| LlmError::Config("Vertex AI credentials missing".into()))?;
    if !secret.starts_with('{') {
        return Ok(Auth::ApiKey(secret.to_string()));
    }
    let c = Credentials::parse(secret)?;
    let project = c
        .project()
        .ok_or_else(|| LlmError::Config("the credentials JSON has no project_id (or quota_project_id)".into()))?
        .to_string();
    Ok(Auth::Cloud { token: access_token(http, &c).await?, project })
}

pub(crate) fn hint(secret: &str) -> Option<String> {
    Credentials::parse(secret).ok().map(|c| c.label())
}

pub(crate) async fn stream(http: &reqwest::Client, p: &Provider, req: ChatRequest) -> Result<EventStream, LlmError> {
    let region = region(p);
    let host = host(p, &region);
    let claude = req.model.starts_with("claude-");
    match auth(http, p).await? {
        Auth::Cloud { token, project } => {
            let base = format!("{host}/v1/projects/{project}/locations/{region}/publishers");
            let ep =
                |url: String| Endpoint::new(url).bearer(Some(&token)).header("x-goog-user-project", project.clone());
            if claude {
                let ep = ep(format!("{base}/anthropic/models/{}:streamRawPredict", req.model));
                anthropic::stream(http, &ep, anthropic::Flavor::Vertex, req).await
            } else {
                let ep = ep(format!("{base}/google/models/{}:streamGenerateContent?alt=sse", req.model));
                gemini::stream(http, &ep, req).await
            }
        }
        Auth::ApiKey(key) => {
            if claude {
                return Err(LlmError::Config(
                    "Claude on Vertex AI needs service-account credentials, not an API key".into(),
                ));
            }
            let ep = Endpoint::new(format!(
                "{host}/v1/publishers/google/models/{}:streamGenerateContent?alt=sse",
                req.model
            ))
            .header("x-goog-api-key", key);
            gemini::stream(http, &ep, req).await
        }
    }
}

/// Google's publisher catalog, models that do not chat included.
pub(crate) async fn model_list(http: &reqwest::Client, p: &Provider) -> Result<serde_json::Value, LlmError> {
    let region = region(p);
    let host = host(p, &region);
    let ep = Endpoint::new(format!("{host}/v1beta1/publishers/google/models?pageSize=200"));
    let ep = match auth(http, p).await? {
        Auth::Cloud { token, project } => ep.bearer(Some(&token)).header("x-goog-user-project", project),
        Auth::ApiKey(key) => ep.header("x-goog-api-key", key),
    };
    crate::json_body(crate::send_with_retry(ep.get(http)).await?).await
}

pub(crate) async fn list_models(http: &reqwest::Client, p: &Provider) -> Result<Vec<crate::ModelInfo>, LlmError> {
    let v = model_list(http, p).await?;
    // The publisher catalog also lists image, embedding and tuning-only models.
    Ok(gemini::generative_ids(&v, "publisherModels").into_iter().filter(|m| m.id.starts_with("gemini-")).collect())
}
