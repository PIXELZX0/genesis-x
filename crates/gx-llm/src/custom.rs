//! Providers a plugin declares: a model API in one of the wire formats this crate speaks,
//! described by data alone. A plugin says where the API is, which format it uses, how the
//! key is sent and what else differs; no code of the plugin runs.
use crate::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// The placeholder in a header's value that stands for the key.
pub const KEY_PLACEHOLDER: &str = "${API_KEY}";
/// Longest list of models a declaration may carry.
const MAX_MODELS: usize = 200;
/// Headers the request itself sets.
const RESERVED_HEADERS: &[&str] = &["host", "content-length", "content-type", "transfer-encoding", "connection"];
/// Fields of a Chat Completions or Responses body that `body` may not replace.
const RESERVED_BODY: &[&str] = &["model", "messages", "input", "instructions", "tools", "stream", "stream_options"];
const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// The wire format of a declared provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CustomWire {
    /// OpenAI Chat Completions: `{base_url}/chat/completions`.
    #[default]
    Chat,
    /// OpenAI Responses: `{base_url}/responses`.
    Responses,
    /// Anthropic Messages: `{base_url}/v1/messages`.
    Anthropic,
    /// Google generateContent: `{base_url}/models/{model}:streamGenerateContent`.
    Gemini,
}

/// How the key is asked for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomKey {
    pub label: Option<String>,
    pub placeholder: Option<String>,
    pub help: Option<String>,
    pub required: bool,
}

impl Default for CustomKey {
    fn default() -> Self {
        Self { label: None, placeholder: None, help: None, required: true }
    }
}

/// A model the declaration names, with the limits the API's own list does not give.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "ModelEntry")]
pub struct CustomModel {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_output: Option<u64>,
}

/// A model as people write it: its id, or an object.
#[derive(Deserialize)]
#[serde(untagged)]
enum ModelEntry {
    Id(String),
    Full { id: String, context_window: Option<u64>, max_output: Option<u64> },
}

impl From<ModelEntry> for CustomModel {
    fn from(e: ModelEntry) -> Self {
        match e {
            ModelEntry::Id(id) => Self { id, context_window: None, max_output: None },
            ModelEntry::Full { id, context_window, max_output } => Self { id, context_window, max_output },
        }
    }
}

/// `models_path`: where the model list is under the base URL, or `false` for none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ModelsPath {
    Listed(bool),
    At(String),
}

/// `effort`: whether an agent's effort is sent as `reasoning_effort` (Chat Completions),
/// as it is or translated. An effort the translation leaves out is not sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CustomEffort {
    Sent(bool),
    Map(BTreeMap<String, String>),
}

/// A provider a plugin declares.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomApi {
    /// `<plugin>:<provider>`: tags the reasoning kept for replay, and names it in errors.
    /// Set by whoever loads the declaration, never by the declaration.
    #[serde(skip)]
    pub id: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub api: CustomWire,
    /// None when every customer has an address of their own: then it is asked for.
    pub base_url: Option<String>,
    /// Sent with every request; `${API_KEY}` stands for the key. When a header has it,
    /// the key is not also sent the way the format usually does.
    pub headers: BTreeMap<String, String>,
    pub key: CustomKey,
    pub models: Vec<CustomModel>,
    pub models_path: Option<ModelsPath>,
    /// Chat Completions: the field earlier reasoning goes back in, `reasoning_content`
    /// or `reasoning`.
    pub reasoning: Option<String>,
    pub effort: Option<CustomEffort>,
    /// Fields added to every Chat Completions or Responses body.
    pub body: Map<String, Value>,
}

fn http_url(u: &str) -> bool {
    reqwest::Url::parse(u).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
}

impl CustomApi {
    /// Read and check a declaration; the error says what to fix.
    pub fn parse(v: &Value) -> Result<Self, String> {
        let mut c: Self = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
        let tidy = |s: &mut Option<String>| *s = s.take().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        for s in [&mut c.title, &mut c.description, &mut c.base_url, &mut c.reasoning] {
            tidy(s);
        }
        for s in [&mut c.key.label, &mut c.key.placeholder, &mut c.key.help] {
            tidy(s);
        }
        if let Some(b) = &mut c.base_url {
            if !http_url(b) {
                return Err(format!("base_url {b:?} is not an http(s) URL"));
            }
            b.truncate(b.trim_end_matches('/').len());
        }
        for (name, value) in &c.headers {
            let lower = name.to_ascii_lowercase();
            if reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_err() || RESERVED_HEADERS.contains(&&*lower)
            {
                return Err(format!("the header {name:?} cannot be set"));
            }
            if value.replace(KEY_PLACEHOLDER, "").contains("${") {
                return Err(format!("the header {name:?} may use only the placeholder {KEY_PLACEHOLDER}"));
            }
            if reqwest::header::HeaderValue::from_str(value).is_err() {
                return Err(format!("the value of the header {name:?} is not valid"));
            }
        }
        for m in &mut c.models {
            m.id = m.id.trim().to_string();
        }
        c.models.retain(|m| !m.id.is_empty());
        if c.models.len() > MAX_MODELS {
            return Err(format!("models lists more than {MAX_MODELS} models"));
        }
        if let Some(ModelsPath::At(p)) = &c.models_path {
            if !p.starts_with('/') {
                return Err("models_path starts with a slash, or is false when the API has no model list".into());
            }
        }
        if c.reasoning.is_some() && c.replay().is_none() {
            return Err("reasoning is \"reasoning_content\" or \"reasoning\"".into());
        }
        if let Some(CustomEffort::Map(m)) = &c.effort {
            if let Some(k) = m.keys().find(|k| !EFFORTS.contains(&k.as_str())) {
                return Err(format!("effort has {k:?}; the efforts are {}", EFFORTS.join(", ")));
            }
        }
        if let Some(k) = c.body.keys().find(|k| RESERVED_BODY.contains(&k.as_str())) {
            return Err(format!("body cannot set {k:?}"));
        }
        Ok(c)
    }

    fn replay(&self) -> Option<&'static str> {
        match self.reasoning.as_deref() {
            Some("reasoning_content") => Some("reasoning_content"),
            Some("reasoning") => Some("reasoning"),
            _ => None,
        }
    }

    /// Whether the API has a model list to ask for.
    pub fn lists_models(&self) -> bool {
        self.models_path != Some(ModelsPath::Listed(false))
    }

    /// The models the declaration names.
    pub fn known_models(&self) -> Vec<ModelInfo> {
        self.models
            .iter()
            .map(|m| ModelInfo { id: m.id.clone(), context_window: m.context_window, max_output: m.max_output })
            .collect()
    }

    fn chat_opts(&self, effort: Option<&str>) -> openai::ChatOpts {
        let mut extra = self.body.clone();
        let effort = effort.and_then(|e| match &self.effort {
            Some(CustomEffort::Sent(true)) => Some(e),
            Some(CustomEffort::Map(m)) => m.get(e).map(String::as_str),
            _ => None,
        });
        if let Some(e) = effort {
            extra.insert("reasoning_effort".into(), json!(e));
        }
        openai::ChatOpts {
            kind: format!("plugin:{}", self.id).into(),
            extra: Value::Object(extra),
            replay: self.replay(),
            hidden_reasoning: false,
        }
    }
}

impl Provider {
    fn custom_api(&self) -> Result<&CustomApi, LlmError> {
        self.custom.as_deref().ok_or_else(|| LlmError::Config("the plugin of this provider is not there".into()))
    }

    /// The base URL set on the provider, else the declaration's.
    fn custom_root<'a>(&'a self, c: &'a CustomApi) -> Result<&'a str, LlmError> {
        let own = self.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty());
        own.or(c.base_url.as_deref())
            .map(|b| b.trim_end_matches('/'))
            .ok_or_else(|| LlmError::Config("this provider needs a base URL".into()))
    }

    /// `url` with the key and the declared headers.
    fn custom_endpoint(&self, c: &CustomApi, url: String) -> Result<Endpoint, LlmError> {
        let key = self.key();
        if key.is_none() && c.key.required {
            return Err(LlmError::Config("API key missing".into()));
        }
        let mut ep = Endpoint::new(url);
        let mut placed = false;
        for (name, value) in &c.headers {
            if !value.contains(KEY_PLACEHOLDER) {
                ep = ep.header(name.clone(), value.clone());
                continue;
            }
            placed = true;
            // Without a key the header would be half empty: leave it out.
            if let Some(k) = key {
                ep = ep.header(name.clone(), value.replace(KEY_PLACEHOLDER, k));
            }
        }
        Ok(match (key, c.api) {
            (Some(k), _) if placed || k.is_empty() => ep,
            (Some(k), CustomWire::Chat | CustomWire::Responses) => ep.bearer(Some(k)),
            (Some(k), CustomWire::Anthropic) => ep.header("x-api-key", k),
            (Some(k), CustomWire::Gemini) => ep.header("x-goog-api-key", k),
            (None, _) => ep,
        })
    }

    pub(crate) async fn stream_custom(
        &self,
        http: &reqwest::Client,
        req: ChatRequest,
    ) -> Result<EventStream, LlmError> {
        let c = self.custom_api()?;
        let root = self.custom_root(c)?;
        match c.api {
            CustomWire::Chat => {
                let ep = self.custom_endpoint(c, format!("{root}/chat/completions"))?;
                let opts = c.chat_opts(req.effort.as_deref());
                openai::stream_with(http, &ep, req, opts).await
            }
            CustomWire::Responses => {
                let ep = self.custom_endpoint(c, format!("{root}/responses"))?;
                let mut body = responses::request_body(&req, responses::Flavor::Api);
                if let Value::Object(b) = &mut body {
                    b.extend(c.body.clone());
                }
                responses::stream(http, &ep, body).await
            }
            CustomWire::Anthropic => {
                let ep = self.custom_endpoint(c, format!("{root}/v1/messages"))?;
                anthropic::stream(http, &ep, anthropic::Flavor::Gateway, req).await
            }
            CustomWire::Gemini => {
                let url = format!("{root}/models/{}:streamGenerateContent?alt=sse", req.model);
                let ep = self.custom_endpoint(c, url)?;
                gemini::stream(http, &ep, req).await
            }
        }
    }

    /// The API's model list, with limits from the declaration where the list has none.
    /// Models only the declaration names come after it.
    pub(crate) async fn custom_models(&self, http: &reqwest::Client) -> Result<Vec<ModelInfo>, LlmError> {
        let c = self.custom_api()?;
        let known = c.known_models();
        if !c.lists_models() {
            return Ok(known);
        }
        let path = match (&c.models_path, c.api) {
            (Some(ModelsPath::At(p)), _) => p.as_str(),
            (_, CustomWire::Chat | CustomWire::Responses) => "/models",
            (_, CustomWire::Anthropic) => "/v1/models?limit=100",
            (_, CustomWire::Gemini) => "/models?pageSize=1000",
        };
        let ep = self.custom_endpoint(c, format!("{}{path}", self.custom_root(c)?))?;
        let mut b = ep.get(http);
        if c.api == CustomWire::Anthropic {
            b = b.header("anthropic-version", anthropic::API_VERSION);
        }
        let v = json_body(send_with_retry(b).await?).await?;
        let mut models = match c.api {
            CustomWire::Gemini => gemini::generative_ids(&v, "models"),
            _ => models::from_list(&v),
        };
        for k in known {
            match models.iter_mut().find(|m| m.id == k.id) {
                Some(m) => {
                    m.context_window = m.context_window.or(k.context_window);
                    m.max_output = m.max_output.or(k.max_output);
                }
                None => models.push(k),
            }
        }
        Ok(models)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embed::tests::serve_once;

    fn provider(decl: Value, url: &str, key: Option<&str>) -> Provider {
        let mut c = CustomApi::parse(&decl).unwrap();
        c.id = "acme:cloud".into();
        Provider {
            kind: ProviderKind::Plugin,
            base_url: Some(url.into()),
            api_key: key.map(String::from),
            region: None,
            custom: Some(c.into()),
        }
    }

    fn ask(effort: Option<&str>) -> ChatRequest {
        ChatRequest {
            model: "m-1".into(),
            system: "Be brief.".into(),
            messages: vec![Message::user_text("hi")],
            tools: vec![],
            max_tokens: 64,
            effort: effort.map(String::from),
            session_id: None,
            long_cache: false,
            options: Default::default(),
        }
    }

    fn sent_body(req: &str) -> Value {
        serde_json::from_str(req.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    #[test]
    fn declarations_are_checked() {
        let bad = |v: Value| CustomApi::parse(&v).unwrap_err();
        assert!(bad(json!({ "base_url": "api.acme.ai" })).contains("base_url"));
        assert!(bad(json!({ "base_url": "file:///etc/passwd" })).contains("base_url"));
        assert!(bad(json!({ "api": "soap" })).contains("soap"));
        assert!(bad(json!({ "headers": { "Host": "x" } })).contains("Host"));
        assert!(bad(json!({ "headers": { "X-A": "a\nb" } })).contains("X-A"));
        assert!(bad(json!({ "headers": { "X-A": "${ORG_ID}" } })).contains("${API_KEY}"));
        assert!(bad(json!({ "models_path": "models" })).contains("models_path"));
        assert!(bad(json!({ "reasoning": "thoughts" })).contains("reasoning"));
        assert!(bad(json!({ "effort": { "huge": "x" } })).contains("huge"));
        assert!(bad(json!({ "body": { "messages": [] } })).contains("messages"));
        let c = CustomApi::parse(&json!({
            "id": "spoofed", "base_url": " https://api.acme.ai/v1/ ",
            "models": ["a", { "id": "b", "context_window": 1000 }, " "],
        }))
        .unwrap();
        assert_eq!((c.id.as_str(), c.base_url.as_deref()), ("", Some("https://api.acme.ai/v1")));
        assert_eq!(
            c.models.iter().map(|m| (m.id.as_str(), m.context_window)).collect::<Vec<_>>(),
            [("a", None), ("b", Some(1000))]
        );
        assert!(c.key.required && c.lists_models() && c.api == CustomWire::Chat);
        // What is stored reads back the same.
        assert_eq!(CustomApi::parse(&serde_json::to_value(&c).unwrap()).unwrap(), c);
    }

    #[tokio::test]
    async fn chat_request_as_declared() {
        let (url, req) = serve_once("data: [DONE]\n\n").await;
        let decl = json!({
            "headers": { "api-key": "${API_KEY}", "X-App": "gx" },
            "effort": { "low": "low", "max": "high" },
            "body": { "safe": false },
        });
        let p = provider(decl, &format!("{url}/v1/"), Some("k-test"));
        let _ = p.complete(ask(Some("max"))).await;
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /v1/chat/completions "), "{req}");
        let head = req.to_ascii_lowercase();
        assert!(head.contains("api-key: k-test") && head.contains("x-app: gx"), "{req}");
        assert!(!head.contains("authorization:"), "the key goes only where the plugin puts it");
        let b = sent_body(&req);
        assert_eq!((&b["reasoning_effort"], &b["safe"], &b["model"]), (&json!("high"), &json!(false), &json!("m-1")));
    }

    #[tokio::test]
    async fn every_format_has_its_path_and_key() {
        for (api, path, auth) in [
            ("chat", "POST /x/chat/completions ", "authorization: bearer k-test"),
            ("responses", "POST /x/responses ", "authorization: bearer k-test"),
            ("anthropic", "POST /x/v1/messages ", "x-api-key: k-test"),
            ("gemini", "POST /x/models/m-1:streamGenerateContent?alt=sse ", "x-goog-api-key: k-test"),
        ] {
            let (url, req) = serve_once("data: {}\n\n").await;
            let _ = provider(json!({ "api": api }), &format!("{url}/x"), Some("k-test")).complete(ask(None)).await;
            let req = req.await.unwrap();
            assert!(req.starts_with(path), "{req}");
            assert!(req.to_ascii_lowercase().contains(auth), "{req}");
        }
    }

    #[tokio::test]
    async fn models_take_declared_limits() {
        let (url, req) = serve_once(r#"{"data":[{"id":"a","context_length":10},{"id":"b"}]}"#).await;
        let decl = json!({
            "models_path": "/catalog",
            "models": [{ "id": "a", "context_window": 99, "max_output": 5 }, { "id": "c", "context_window": 7 }],
        });
        let m = provider(decl, &url, Some("k")).model_info().await.unwrap();
        assert!(req.await.unwrap().starts_with("GET /catalog "));
        let got: Vec<_> = m.iter().map(|m| (m.id.as_str(), m.context_window, m.max_output)).collect();
        assert_eq!(got, [("a", Some(10), Some(5)), ("b", None, None), ("c", Some(7), None)]);
        // No list: only what the declaration names, without a request.
        let p = provider(json!({ "models_path": false, "models": ["a"] }), "http://127.0.0.1:1", Some("k"));
        assert!(!p.lists_models());
        assert_eq!(p.list_models().await.unwrap(), ["a"]);
    }

    #[tokio::test]
    async fn keys_and_addresses_that_are_missing() {
        let p = provider(json!({}), "http://127.0.0.1:1", None);
        assert!(p.complete(ask(None)).await.unwrap_err().to_string().contains("API key missing"));
        let p = Provider { base_url: None, ..provider(json!({ "key": { "required": false } }), "", None) };
        assert!(p.complete(ask(None)).await.unwrap_err().to_string().contains("base URL"));
        // An optional key that is not set leaves its header out.
        let (url, req) = serve_once(r#"{"data":[]}"#).await;
        let decl = json!({ "key": { "required": false }, "headers": { "X-Key": "Key ${API_KEY}" } });
        provider(decl, &url, None).model_info().await.unwrap();
        assert!(!req.await.unwrap().to_ascii_lowercase().contains("x-key"));
        assert!(Provider { custom: None, ..p }.complete(ask(None)).await.is_err());
    }
}
