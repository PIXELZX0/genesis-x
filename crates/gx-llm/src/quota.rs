//! What a provider says is left of a subscription's limits or a prepaid balance.
//!
//! - ChatGPT (Codex): the 5-hour and weekly windows of the plan, from
//!   `backend-api/wham/usage` (what the Codex CLI reads; not a published API).
//! - OpenCode Go: the rolling 5-hour, weekly and monthly limits, from `/v1/usage`
//!   under the Go root (<https://opencode.ai/docs/console/go/#usage>).
//! - Venice: the USD, DIEM and bundled-credit balances of the key, from
//!   `/api/v1/api_keys/rate_limits`; DIEM resets at each epoch.
//! - DeepSeek: the key's balance per currency, from `/user/balance`.
//! - Moonshot (Kimi): the available USD balance, from `/v1/users/me/balance`.
//! - Coral Bricks: the prepaid USD balance less pending spend, from `/v1/quota`.
//!
//! Every other provider has no such endpoint: [`Provider::quota`] gives `None`.
use crate::{codex, Endpoint, LlmError, Provider, ProviderKind};
use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Quota {
    /// Usage windows, shortest first.
    pub windows: Vec<QuotaWindow>,
    pub balances: Vec<Balance>,
    /// The plan, when the provider names it (`plus`, `pro`, …).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum WindowKind {
    FiveHour,
    Daily,
    Weekly,
    Monthly,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QuotaWindow {
    pub kind: WindowKind,
    /// Length of the window, when the provider says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u64>,
    /// 0–100.
    pub used_percent: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<DateTime<Utc>>,
    /// The provider refuses requests until the window resets.
    pub limited: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Balance {
    /// `USD`, `DIEM`, `BUNDLED_CREDITS`.
    pub currency: String,
    pub amount: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<DateTime<Utc>>,
}

impl ProviderKind {
    /// Whether [`Provider::quota`] can ask this provider about its limits.
    pub fn reports_quota(self) -> bool {
        matches!(
            self,
            ProviderKind::ChatgptCodex
                | ProviderKind::OpencodeGo
                | ProviderKind::Venice
                | ProviderKind::Deepseek
                | ProviderKind::Moonshot
                | ProviderKind::Coralbricks
        )
    }
}

impl Provider {
    /// The provider's own account of its limits, or `None` when it has no way to say.
    pub async fn quota(&self) -> Result<Option<Quota>, LlmError> {
        let ep = match self.kind {
            ProviderKind::ChatgptCodex => codex::usage_endpoint(self)?,
            ProviderKind::OpencodeGo => {
                let root = self
                    .base_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|b| !b.is_empty())
                    .unwrap_or("https://opencode.ai/inference/go");
                Endpoint::new(format!("{}/v1/usage", root.trim_end_matches('/'))).bearer(self.key())
            }
            ProviderKind::Venice => {
                let root = self
                    .base_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|b| !b.is_empty())
                    .unwrap_or("https://api.venice.ai/api");
                Endpoint::new(format!("{}/v1/api_keys/rate_limits", root.trim_end_matches('/'))).bearer(self.key())
            }
            ProviderKind::Deepseek => {
                Endpoint::new(format!("{}/user/balance", root(self, "https://api.deepseek.com"))).bearer(self.key())
            }
            ProviderKind::Moonshot => {
                Endpoint::new(format!("{}/v1/users/me/balance", root(self, "https://api.moonshot.ai")))
                    .bearer(self.key())
            }
            ProviderKind::Coralbricks => {
                Endpoint::new(format!("{}/v1/quota", root(self, "https://inference.coralbricks.ai"))).bearer(self.key())
            }
            _ => return Ok(None),
        };
        let http = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .expect("http client");
        let resp = ep.get(&http).send().await.map_err(|e| LlmError::Http(e.to_string()))?;
        let status = resp.status();
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let msg = body["error"]["message"]
                .as_str()
                .or(body["error"].as_str())
                .or(body["message"].as_str())
                .or(body["detail"].as_str())
                .unwrap_or("request failed");
            return Err(LlmError::Api { status: status.as_u16(), message: msg.to_string() });
        }
        Ok(Some(match self.kind {
            ProviderKind::ChatgptCodex => parse_codex(&body),
            ProviderKind::OpencodeGo => parse_opencode_go(&body),
            ProviderKind::Deepseek => parse_deepseek(&body),
            ProviderKind::Moonshot => parse_moonshot(&body),
            ProviderKind::Coralbricks => parse_coralbricks(&body),
            _ => parse_venice(&body),
        }))
    }
}

fn kind_of(minutes: Option<u64>) -> WindowKind {
    match minutes {
        Some(m) if (290..=310).contains(&m) => WindowKind::FiveHour,
        Some(m) if (1_430..=1_450).contains(&m) => WindowKind::Daily,
        Some(m) if (10_000..=10_200).contains(&m) => WindowKind::Weekly,
        Some(m) if (40_000..=45_000).contains(&m) => WindowKind::Monthly,
        _ => WindowKind::Other,
    }
}

fn percent(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0).clamp(0.0, 100.0)
}

/// An epoch-seconds number or an RFC 3339 string.
fn time(v: &Value) -> Option<DateTime<Utc>> {
    match v {
        Value::Number(n) => n.as_i64().and_then(|s| Utc.timestamp_opt(s, 0).single()),
        Value::String(s) => DateTime::parse_from_rfc3339(s).ok().map(|t| t.with_timezone(&Utc)),
        _ => None,
    }
}

fn field<'a>(v: &'a Value, names: &[&str]) -> &'a Value {
    names.iter().map(|n| &v[*n]).find(|x| !x.is_null()).unwrap_or(&Value::Null)
}

/// `{ plan_type, rate_limit: { primary_window, secondary_window } }`, each window
/// `{ used_percent, limit_window_seconds, reset_at | reset_after_seconds }`.
fn parse_codex(body: &Value) -> Quota {
    let rl = field(body, &["rate_limit", "rateLimit"]);
    let limited = rl["limit_reached"].as_bool().unwrap_or(false) || rl["allowed"].as_bool() == Some(false);
    let mut windows = Vec::new();
    for name in [["primary_window", "primaryWindow"], ["secondary_window", "secondaryWindow"]] {
        let w = field(rl, &name);
        if !w.is_object() {
            continue;
        }
        let minutes = field(w, &["limit_window_seconds", "limitWindowSeconds"]).as_u64().map(|s| s.div_ceil(60));
        let used = percent(field(w, &["used_percent", "usedPercent"]));
        let resets_at = time(field(w, &["reset_at", "resetAt", "resets_at"])).or_else(|| {
            field(w, &["reset_after_seconds", "resetAfterSeconds"])
                .as_i64()
                .map(|s| Utc::now() + chrono::Duration::seconds(s))
        });
        windows.push(QuotaWindow {
            kind: kind_of(minutes),
            minutes,
            used_percent: used,
            resets_at,
            limited: limited && used >= 100.0,
        });
    }
    windows.sort_by_key(|w| w.minutes.unwrap_or(u64::MAX));
    Quota { windows, balances: Vec::new(), plan: body["plan_type"].as_str().map(String::from) }
}

/// `{ usage: { rolling, weekly, monthly } }`, each `{ status, percent, resetsAt }`.
fn parse_opencode_go(body: &Value) -> Quota {
    let u = &body["usage"];
    let windows = [
        ("rolling", WindowKind::FiveHour, 300),
        ("weekly", WindowKind::Weekly, 10_080),
        ("monthly", WindowKind::Monthly, 43_200),
    ]
    .into_iter()
    .filter(|(n, _, _)| u[*n].is_object())
    .map(|(n, kind, minutes)| QuotaWindow {
        kind,
        minutes: Some(minutes),
        used_percent: percent(&u[n]["percent"]),
        resets_at: time(&u[n]["resetsAt"]),
        limited: u[n]["status"].as_str().is_some_and(|s| s != "ok"),
    })
    .collect();
    Quota { windows, balances: Vec::new(), plan: None }
}

/// The provider's custom endpoint, else `default`, without a trailing slash.
fn root<'a>(p: &'a Provider, default: &'a str) -> &'a str {
    p.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()).unwrap_or(default).trim_end_matches('/')
}

/// `{ is_available, balance_infos: [{ currency, total_balance, … }] }`, amounts as strings.
fn parse_deepseek(body: &Value) -> Quota {
    let balances = body["balance_infos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| {
            let amount = b["total_balance"].as_str().and_then(|a| a.parse().ok()).or(b["total_balance"].as_f64())?;
            Some(Balance { currency: b["currency"].as_str()?.into(), amount, resets_at: None })
        })
        .collect();
    Quota { windows: Vec::new(), balances, plan: None }
}

/// `{ code: 0, data: { available_balance, voucher_balance, cash_balance } }`, in USD.
fn parse_moonshot(body: &Value) -> Quota {
    let balances = body["data"]["available_balance"]
        .as_f64()
        .map(|amount| Balance { currency: "USD".into(), amount, resets_at: None })
        .into_iter()
        .collect();
    Quota { windows: Vec::new(), balances, plan: None }
}

/// `{ object: "credits", currency: "USD", balance, balance_cents, pending_charge_cents }`.
fn parse_coralbricks(body: &Value) -> Quota {
    let currency = body["currency"].as_str().unwrap_or("USD");
    let balances = body["balance"]
        .as_f64()
        .map(|amount| Balance { currency: currency.into(), amount, resets_at: None })
        .into_iter()
        .collect();
    Quota { windows: Vec::new(), balances, plan: None }
}

/// `{ data: { balances: { USD, DIEM, BUNDLED_CREDITS }, nextEpochBegins, apiTier } }`.
fn parse_venice(body: &Value) -> Quota {
    let d = &body["data"];
    let epoch = time(&d["nextEpochBegins"]);
    let mut balances = Vec::new();
    for c in ["USD", "DIEM", "BUNDLED_CREDITS"] {
        let Some(amount) = d["balances"][c].as_f64() else { continue };
        // Bundled credits are 0 on plans without them: not worth a line.
        if c == "BUNDLED_CREDITS" && amount == 0.0 {
            continue;
        }
        balances.push(Balance { currency: c.into(), amount, resets_at: if c == "DIEM" { epoch } else { None } });
    }
    Quota { windows: Vec::new(), balances, plan: d["apiTier"]["id"].as_str().map(String::from) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn deepseek_and_moonshot_balances() {
        let q = parse_deepseek(&json!({ "is_available": true, "balance_infos": [
            { "currency": "USD", "total_balance": "12.50", "granted_balance": "0.00", "topped_up_balance": "12.50" }
        ]}));
        assert_eq!(q.balances.len(), 1);
        assert_eq!((q.balances[0].currency.as_str(), q.balances[0].amount), ("USD", 12.5));
        let q = parse_moonshot(
            &json!({ "code": 0, "data": { "available_balance": 49.58, "voucher_balance": 0, "cash_balance": 49.58 } }),
        );
        assert_eq!(q.balances[0].amount, 49.58);
        assert!(ProviderKind::Deepseek.reports_quota() && ProviderKind::Moonshot.reports_quota());
    }

    #[test]
    fn coralbricks_balance_leaves_out_pending_spend() {
        let q = parse_coralbricks(&json!({
            "object": "credits", "currency": "USD", "balance": 0.4, "balance_cents": 100, "pending_charge_cents": 60
        }));
        assert_eq!(q.balances, [Balance { currency: "USD".into(), amount: 0.4, resets_at: None }]);
        assert!(ProviderKind::Coralbricks.reports_quota() && !ProviderKind::Canopywave.reports_quota());
    }

    #[test]
    fn codex_windows() {
        let q = parse_codex(&json!({
            "plan_type": "plus",
            "rate_limit": {
                "secondary_window": { "used_percent": 41.5, "limit_window_seconds": 604800, "reset_at": 1_800_000_000 },
                "primary_window": { "used_percent": 12, "limit_window_seconds": 18000, "reset_after_seconds": 3600 }
            }
        }));
        assert_eq!(q.plan.as_deref(), Some("plus"));
        assert_eq!(q.windows.len(), 2);
        assert_eq!(q.windows[0].kind, WindowKind::FiveHour);
        assert_eq!(q.windows[0].minutes, Some(300));
        assert_eq!(q.windows[0].used_percent, 12.0);
        assert!(q.windows[0].resets_at.unwrap() > Utc::now());
        assert_eq!(q.windows[1].kind, WindowKind::Weekly);
        assert_eq!(q.windows[1].resets_at, Utc.timestamp_opt(1_800_000_000, 0).single());
        assert!(!q.windows[1].limited);
    }

    #[test]
    fn opencode_go_meters() {
        let q = parse_opencode_go(&json!({ "usage": {
            "rolling": { "status": "ok", "percent": 30, "resetsAt": "2026-11-21T15:00:00.000Z" },
            "weekly": { "status": "rate-limited", "percent": 100, "resetsAt": "2026-11-23T00:00:00.000Z" },
            "monthly": { "status": "ok", "percent": 50, "resetsAt": "2026-12-01T00:00:00.000Z" }
        }}));
        let kinds: Vec<_> = q.windows.iter().map(|w| w.kind).collect();
        assert_eq!(kinds, [WindowKind::FiveHour, WindowKind::Weekly, WindowKind::Monthly]);
        assert!(q.windows[1].limited && !q.windows[0].limited);
        assert_eq!(q.windows[2].used_percent, 50.0);
        assert_eq!(q.windows[0].resets_at.unwrap().to_rfc3339(), "2026-11-21T15:00:00+00:00");
    }

    #[test]
    fn venice_balances() {
        let q = parse_venice(&json!({ "data": {
            "accessPermitted": true, "apiTier": { "id": "paid", "isCharged": true },
            "balances": { "USD": 50.23, "DIEM": 100.023, "BUNDLED_CREDITS": 0 },
            "nextEpochBegins": "2025-05-07T00:00:00.000Z", "rateLimits": []
        }}));
        assert_eq!(q.plan.as_deref(), Some("paid"));
        assert_eq!(q.balances.len(), 2);
        assert_eq!(q.balances[0].currency, "USD");
        assert!(q.balances[0].resets_at.is_none());
        assert_eq!(q.balances[1].currency, "DIEM");
        assert!(q.balances[1].resets_at.is_some());
        assert!(q.windows.is_empty());
    }

    #[test]
    fn only_three_providers_report() {
        assert!(ProviderKind::Venice.reports_quota());
        assert!(!ProviderKind::Anthropic.reports_quota());
    }
}
