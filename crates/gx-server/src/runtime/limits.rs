//! Model limits: the context window a run plans compaction around, and the most output
//! tokens it asks for. The agent's harness setting comes first, then what the provider's
//! model list reports (kept per provider), then a guess from the model id.
//!
//! The ids of that list are kept too (`provider_credentials.listed_models`): they are the
//! provider's model menu, unless an admin typed one.
use super::harness::{guess_window, Harness};
use crate::state::AppState;
use chrono::{DateTime, Duration, Utc};
use gx_llm::ModelInfo;
use serde_json::{json, Map, Value};
use uuid::Uuid;

/// How long to wait for a provider's model list during a run.
const ASK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The agent's Context window setting.
    Harness,
    /// The provider's model list.
    Provider,
    /// Guessed from the model id.
    Guess,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Harness => "harness",
            Self::Provider => "provider",
            Self::Guess => "guess",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub context_window: u64,
    pub source: Source,
    /// The provider's output cap for the model, when it reports one.
    pub max_output: Option<u64>,
}

/// The model menu of a provider in a query on `provider_credentials`: the models an admin
/// typed, or else those the provider lists.
pub const MENU: &str = "CASE WHEN cardinality(models) > 0 THEN models ELSE listed_models END";

/// How often to look for lists to read again.
const LOOK: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Read the model lists that menus come from again when they are a day old, or an hour
/// after one could not be read.
pub fn spawn(st: AppState) {
    tokio::spawn(async move {
        loop {
            loop {
                // Taken by one server at a time, and not asked again at once if it fails.
                let next: sqlx::Result<Option<Uuid>> = sqlx::query_scalar(
                    "UPDATE provider_credentials SET model_limits_at = now() WHERE id = (
                        SELECT id FROM provider_credentials
                        WHERE models = '{}' AND (model_limits_at IS NULL
                            OR model_limits_at < now() - interval '1 day'
                            OR (listed_models = '{}' AND model_limits_at < now() - interval '1 hour'))
                        ORDER BY model_limits_at NULLS FIRST LIMIT 1 FOR UPDATE SKIP LOCKED)
                     RETURNING id",
                )
                .fetch_optional(&st.db)
                .await;
                match next {
                    Ok(Some(id)) => {
                        if let Err(e) = refresh(&st, id).await {
                            tracing::debug!(%id, "could not read the model list: {e}");
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        tracing::warn!("could not look for model lists to read: {e}");
                        break;
                    }
                }
            }
            tokio::time::sleep(LOOK).await;
        }
    });
}

/// Keep what a provider's model list says: its models, and their limits.
pub async fn store(st: &AppState, credential: Uuid, models: &[ModelInfo]) -> anyhow::Result<()> {
    let map: Map<String, Value> = models
        .iter()
        .filter(|m| m.context_window.is_some() || m.max_output.is_some())
        .map(|m| (m.id.clone(), json!({ "context_window": m.context_window, "max_output": m.max_output })))
        .collect();
    let mut ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    sqlx::query(
        "UPDATE provider_credentials SET model_limits = $2, listed_models = $3, model_limits_at = now() WHERE id = $1",
    )
    .bind(credential)
    .bind(Value::Object(map))
    .bind(ids)
    .execute(&st.db)
    .await?;
    Ok(())
}

/// Read the provider's model list again and keep its limits.
pub async fn refresh(st: &AppState, credential: Uuid) -> Result<(), String> {
    let p = super::provider_for(st, Some(credential)).await.map_err(|e| e.0)?;
    let models = match tokio::time::timeout(ASK_TIMEOUT, p.model_info()).await {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => {
            mark_asked(st, credential).await;
            return Err(e.to_string());
        }
        Err(_) => {
            mark_asked(st, credential).await;
            return Err("the model list did not come in time".into());
        }
    };
    store(st, credential, &models).await.map_err(|e| e.to_string())
}

/// Note an attempt that failed, so runs do not ask again for an hour.
async fn mark_asked(st: &AppState, credential: Uuid) {
    let _ = sqlx::query("UPDATE provider_credentials SET model_limits_at = now() WHERE id = $1")
        .bind(credential)
        .execute(&st.db)
        .await;
}

/// The entry for a model: by its exact id, else ignoring case.
fn entry<'a>(map: &'a Value, model: &str) -> Option<&'a Value> {
    let m = map.as_object()?;
    m.get(model).or_else(|| m.iter().find(|(k, _)| k.eq_ignore_ascii_case(model)).map(|(_, v)| v))
}

/// What the provider reported for a model, without asking it: (window, output cap,
/// when the list was last read).
pub async fn stored(
    st: &AppState,
    credential: Option<Uuid>,
    model: &str,
) -> (Option<u64>, Option<u64>, Option<DateTime<Utc>>) {
    let Some(cred) = credential else { return (None, None, None) };
    let row: Option<(Value, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT model_limits, model_limits_at FROM provider_credentials WHERE id = $1")
            .bind(cred)
            .fetch_optional(&st.db)
            .await
            .ok()
            .flatten();
    let Some((map, at)) = row else { return (None, None, None) };
    let (window, max_output) = reported(&map, model);
    (window, max_output, at)
}

/// A model's window and output cap in the list kept of a provider's models.
fn reported(map: &Value, model: &str) -> (Option<u64>, Option<u64>) {
    let e = entry(map, model);
    let n = |k: &str| e.and_then(|e| e[k].as_u64()).filter(|n| *n > 0);
    (n("context_window"), n("max_output"))
}

fn pick(harness: &Harness, model: &str, window: Option<u64>, max_output: Option<u64>) -> Limits {
    let (context_window, source) = match (harness.context_window, window) {
        (Some(w), _) => (u64::from(w), Source::Harness),
        (None, Some(w)) => (w, Source::Provider),
        (None, None) => (guess_window(model), Source::Guess),
    };
    Limits { context_window, source, max_output }
}

/// The limits for a model without asking the provider (for showing them), from the list
/// kept of its models (`provider_credentials.model_limits`).
pub fn known(map: Option<&Value>, model: &str, harness: &Harness) -> Limits {
    let (w, o) = map.map(|m| reported(m, model)).unwrap_or_default();
    pick(harness, model, w, o)
}

/// The limits for a run. When the provider's list has nothing for the model and was not
/// read in the last hour, it is read now (for at most 10 seconds); a list older than a
/// week is read again in the background.
pub async fn for_run(st: &AppState, credential: Option<Uuid>, model: &str, harness: &Harness) -> Limits {
    let (mut w, mut o, at) = stored(st, credential, model).await;
    if let Some(cred) = credential {
        let now = Utc::now();
        let missing = w.is_none() && o.is_none();
        if missing && at.is_none_or(|t| now - t > Duration::hours(1)) {
            match refresh(st, cred).await {
                Ok(()) => (w, o, _) = stored(st, credential, model).await,
                Err(e) => tracing::debug!(%cred, "could not read the model list: {e}"),
            }
        } else if at.is_some_and(|t| now - t > Duration::days(7)) {
            let st = st.clone();
            tokio::spawn(async move {
                if let Err(e) = refresh(&st, cred).await {
                    tracing::debug!(%cred, "could not read the model list: {e}");
                }
            });
        }
    }
    pick(harness, model, w, o)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harness_then_provider_then_guess() {
        let h = Harness::default();
        assert_eq!(pick(&h, "claude-haiku-4-5", Some(200_000), Some(64_000)).source, Source::Provider);
        let l = pick(&h, "llama-4", None, None);
        assert_eq!((l.context_window, l.source), (128_000, Source::Guess));
        let h = Harness { context_window: Some(50_000), ..Default::default() };
        let l = pick(&h, "claude-opus-5-5", Some(1_000_000), Some(128_000));
        assert_eq!((l.context_window, l.source, l.max_output), (50_000, Source::Harness, Some(128_000)));
    }

    #[test]
    fn entries_by_id() {
        let map = json!({ "Qwen/Qwen3-Coder": { "context_window": 262_144 } });
        assert!(entry(&map, "qwen/qwen3-coder").is_some());
        assert!(entry(&map, "qwen3").is_none());
    }
}
