//! Decision models over the System One protocol (`POST /v1/systemone`): they read a state
//! and answer typed questions about it with probabilities, and write no text. It is
//! TypeSafe's protocol (Jev); gateways pass it on, for Jev and for models of other makers
//! (Cloudflare's Clef on Coral Bricks and Venice, Google's and OpenAI's decision models on
//! OpenCode Zen), and Ollama and other servers behind an OpenAI-compatible base URL speak
//! it for models of their own.
//!
//! Of the question types only `choice` is asked: a model rule's routers need no other.
use crate::*;
use serde::{Serialize, Serializer};
use serde_json::{json, Value};

/// Which of some options fits the state best.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename = "choice")]
pub struct Question {
    pub instructions: String,
    /// Names with what each stands for (may be empty). They are sent in this order, which
    /// can change an answer.
    #[serde(rename = "criteria", serialize_with = "in_order")]
    pub options: Vec<(String, String)>,
}

/// An object with its keys as they come; `serde_json`'s own sorts them.
fn in_order<S: Serializer>(options: &[(String, String)], s: S) -> Result<S::Ok, S::Error> {
    s.collect_map(options.iter().map(|(name, what)| (name, (!what.is_empty()).then_some(what))))
}

#[derive(Serialize)]
struct Request<'a> {
    model: &'a str,
    state: &'a Value,
    questions: std::collections::BTreeMap<String, &'a Question>,
}

fn key(i: usize) -> String {
    format!("q{i}")
}

/// Whether a model's name is that of a System One model: TypeSafe's Jev (its Jev Router
/// chats), Nimble, Cloudflare's Clef (`clef`, `clef-2`, `clef-flash`, …), and those called
/// decision models or deciders.
pub(crate) fn named(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    let name = id.rsplit('/').next().unwrap_or(&id);
    let family = name.split([':', '-']).next().unwrap_or(name);
    (family == "jev" && !name.starts_with("jev-router"))
        || family == "clef"
        || name.split(':').next() == Some("nimble")
        || name.contains("decision")
        || name.contains("decider")
}

/// How likely each option of a question is, in the question's order.
fn probabilities(q: &Question, answer: &Value) -> Result<Vec<f64>, LlmError> {
    let picked = answer["choice"].as_str();
    let all = &answer["probabilities"];
    let list: Vec<f64> = q
        .options
        .iter()
        .map(|(name, _)| match all.get(name).and_then(Value::as_f64) {
            Some(p) => p,
            // A server that only says what it picked.
            None if !all.is_object() && picked == Some(name) => 1.0,
            None => 0.0,
        })
        .collect();
    if list.iter().all(|p| *p <= 0.0) {
        return Err(LlmError::Protocol(match answer["type"].as_str() {
            Some("refusal") => "the model refused to decide".into(),
            _ => "the answer names none of the options".into(),
        }));
    }
    Ok(list)
}

/// TypeSafe's list of models, with their entries. Aliases such as `jev-latest` are listed;
/// versions (`jev-1.14.0`) work whether they are or not.
pub(crate) async fn typesafe_list(http: &reqwest::Client, p: &Provider) -> Result<Vec<(String, Value)>, LlmError> {
    let g = gateway(ProviderKind::Typesafe).expect("a gateway");
    let ep = Endpoint::new(format!("{}{}", p.root(&g)?, g.models)).bearer(p.key());
    let v = json_body(send_with_retry(ep.get(http)).await?).await?;
    let list = v["models"].as_array().or(v["data"].as_array()).or(v.as_array());
    let id = |m: &Value| m["name"].as_str().or(m["id"].as_str()).map(String::from);
    Ok(list.map(|l| l.iter().filter_map(|m| Some((id(m)?, m.clone()))).collect()).unwrap_or_default())
}

pub(crate) async fn typesafe_models(http: &reqwest::Client, p: &Provider) -> Result<Vec<ModelInfo>, LlmError> {
    Ok(typesafe_list(http, p).await?.into_iter().map(|(id, _)| ModelInfo::bare(id)).collect())
}

/// The echo provider's decision: the options whose name the state mentions, or all alike.
/// The model `unavailable` fails, as it does in chats.
fn echo(model: &str, state: &Value, q: &Question) -> Result<Vec<f64>, LlmError> {
    if model == "unavailable" {
        return Err(LlmError::Api { status: 503, message: "echo model 'unavailable' is down".into() });
    }
    let text = state.to_string().to_lowercase();
    let weights: Vec<f64> =
        q.options.iter().map(|(name, _)| if text.contains(&name.to_lowercase()) { 9.0 } else { 1.0 }).collect();
    let sum: f64 = weights.iter().sum();
    Ok(weights.into_iter().map(|w| w / sum).collect())
}

impl ProviderKind {
    /// Whether the provider serves System One models.
    pub fn decides(&self) -> bool {
        matches!(self, Self::OpenaiCompat) || self.default_decision_model().is_some()
    }
    /// A sensible System One model, shown as the default. A server of your own has the
    /// ones you put there.
    pub fn default_decision_model(&self) -> Option<&'static str> {
        Some(match self {
            Self::Typesafe | Self::Venice | Self::Experiential => "jev-latest",
            Self::Openrouter | Self::Orcarouter => "typesafe/jev-1.13",
            Self::Vercel => "typesafe-ai/jev",
            Self::OpencodeZen | Self::OpencodeGo => "jev-1.16",
            Self::Coralbricks => "clef-2",
            Self::Echo => "echo",
            _ => return None,
        })
    }
}

/// Where a gateway answers the protocol, under its root.
fn path(kind: ProviderKind, g: &Gateway) -> String {
    match kind {
        ProviderKind::OpencodeZen | ProviderKind::OpencodeGo => "/systemone/v1/systemone".into(),
        // Its own decisions API has questions of another shape.
        ProviderKind::Vercel => "/typesafe/v1/systemone".into(),
        _ => format!("{}/systemone", g.chat),
    }
}

impl Provider {
    /// Ask a System One model `questions` about `state` in one request. Answers with how
    /// likely each option of each question is, in the order they were given.
    pub async fn decide(
        &self,
        model: &str,
        state: &Value,
        questions: &[Question],
    ) -> Result<(Vec<Vec<f64>>, Usage), LlmError> {
        if !self.kind.decides() {
            return Err(LlmError::Config(format!("{} has no System One models", self.kind.as_str())));
        }
        if self.kind == ProviderKind::Echo {
            let answers = questions.iter().map(|q| echo(model, state, q)).collect::<Result<_, _>>()?;
            let read = json!([state, questions]).to_string().len() as u64 / 4;
            return Ok((answers, Usage { input_tokens: read, ..Default::default() }));
        }
        let g = gateway(self.kind).expect("remaining kinds are gateways");
        let ep = Endpoint::new(format!("{}{}", self.root(&g)?, path(self.kind, &g))).bearer(self.key());
        let ep = self.gateway_headers(ep, None);
        let body =
            Request { model, state, questions: questions.iter().enumerate().map(|(i, q)| (key(i), q)).collect() };
        let v = json_body(send_with_retry(ep.post(&Self::http()).json(&body)).await?).await?;
        let answers = questions
            .iter()
            .enumerate()
            .map(|(i, q)| probabilities(q, &v["answers"][key(i)]))
            .collect::<Result<_, _>>()?;
        let count = |k: &str| v["usage"][k].as_u64().unwrap_or(0);
        let usage =
            Usage { input_tokens: count("input_tokens"), output_tokens: count("output_tokens"), ..Default::default() };
        Ok((answers, usage))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embed::tests::serve_once;

    fn question(options: &[(&str, &str)]) -> Question {
        Question {
            instructions: "Which fits?".into(),
            options: options.iter().map(|(n, d)| (n.to_string(), d.to_string())).collect(),
        }
    }

    fn provider(kind: ProviderKind, base: Option<String>) -> Provider {
        Provider { kind, base_url: base, api_key: Some("k-test".into()), region: None, custom: None }
    }

    #[tokio::test]
    async fn asks_every_provider_at_its_address() {
        for (kind, base, path) in [
            (ProviderKind::Typesafe, "", "POST /v1/systemone "),
            (ProviderKind::Openrouter, "/api", "POST /api/v1/systemone "),
            (ProviderKind::Orcarouter, "", "POST /v1/systemone "),
            (ProviderKind::OpenaiCompat, "/v1", "POST /v1/systemone "),
            (ProviderKind::Coralbricks, "", "POST /v1/systemone "),
            (ProviderKind::Experiential, "", "POST /v1/systemone "),
            (ProviderKind::Venice, "/api", "POST /api/v1/systemone "),
            (ProviderKind::Vercel, "", "POST /typesafe/v1/systemone "),
            (ProviderKind::OpencodeZen, "/inference", "POST /inference/systemone/v1/systemone "),
            (ProviderKind::OpencodeGo, "/inference/go", "POST /inference/go/systemone/v1/systemone "),
        ] {
            let (url, req) = serve_once(
                r#"{"model":"jev-1.14.0","answers":{"q0":{"type":"choice","choice":"zebra","confidence":0.7,"probabilities":{"apple":0.2,"zebra":0.8}}},"usage":{"input_tokens":120,"output_tokens":3}}"#,
            )
            .await;
            let q = question(&[("zebra", "striped"), ("apple", "")]);
            let (answers, usage) = provider(kind, Some(format!("{url}{base}")))
                .decide("jev-latest", &json!({ "request": "hi" }), &[q])
                .await
                .unwrap();
            assert_eq!(answers, [vec![0.8, 0.2]]);
            assert_eq!((usage.input_tokens, usage.output_tokens), (120, 3));
            let req = req.await.unwrap();
            assert!(req.starts_with(path), "{req}");
            assert!(req.to_ascii_lowercase().contains("authorization: bearer k-test"), "{req}");
            // The options keep their order, and one without a description has none.
            assert!(
                req.ends_with(r#"{"model":"jev-latest","state":{"request":"hi"},"questions":{"q0":{"type":"choice","instructions":"Which fits?","criteria":{"zebra":"striped","apple":null}}}}"#),
                "{req}"
            );
        }
        let e = provider(ProviderKind::Groq, None).decide("m", &json!(""), &[]).await.unwrap_err();
        assert!(e.to_string().contains("no System One models"), "{e}");
    }

    #[test]
    fn reads_answers() {
        let q = question(&[("a", ""), ("b", "")]);
        assert_eq!(probabilities(&q, &json!({ "type": "choice", "choice": "b" })).unwrap(), [0.0, 1.0]);
        // An option the server left out of the list.
        let some = json!({ "choice": "a", "probabilities": { "a": 0.9 } });
        assert_eq!(probabilities(&q, &some).unwrap(), [0.9, 0.0]);
        let e = probabilities(&q, &json!({ "type": "refusal" })).unwrap_err();
        assert!(e.to_string().contains("refused"), "{e}");
        assert!(probabilities(&q, &Value::Null).is_err());
    }

    #[tokio::test]
    async fn lists_typesafes_models() {
        for body in [
            r#"{"models":[{"name":"jev-latest","description":"…","release_date":"2026-09-15"},{"name":"jev-preview"}]}"#,
            r#"[{"name":"jev-latest"},{"name":"jev-preview"}]"#,
        ] {
            let (url, req) = serve_once(body).await;
            assert_eq!(
                provider(ProviderKind::Typesafe, Some(url)).list_models().await.unwrap(),
                ["jev-latest", "jev-preview"]
            );
            assert!(req.await.unwrap().starts_with("GET /v1/models "));
        }
    }

    #[tokio::test]
    async fn echo_goes_by_the_names() {
        let p = provider(ProviderKind::Echo, None);
        let q = question(&[("code", ""), ("chat", "")]);
        let (a, _) = p.decide("echo", &json!({ "request": "some Code" }), std::slice::from_ref(&q)).await.unwrap();
        assert_eq!(a, [vec![0.9, 0.1]]);
        let (a, _) = p.decide("echo", &json!("hm"), std::slice::from_ref(&q)).await.unwrap();
        assert_eq!(a, [vec![0.5, 0.5]]);
        assert!(p.decide("unavailable", &json!("hm"), &[q]).await.is_err());
    }
}
