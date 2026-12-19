//! Grok Build's ACP extension returns its signed-in coding-credit allowance.

use std::{env, io, path::Path, time::Duration};

use owlspace_types::runtime_accounts::{
    RuntimeQuotaBucket, RuntimeQuotaWindow, RuntimeUsage, RuntimeUsageStatus,
};
use serde_json::{Value, json};
use tokio::{process::Command, time};

use super::{AccountTarget, Rpc, Stdio, invalid, reset_timestamp, scrub, unavailable};

pub(super) async fn usage<'a>(
    program: &Path,
    targets: &'a [AccountTarget],
) -> io::Result<(RuntimeUsage, Vec<&'a AccountTarget>)> {
    if !cfg!(unix)
        || ["XAI_API_KEY", "GROK_CODE_XAI_API_KEY"]
            .iter()
            .any(|key| env::var_os(key).is_some_and(|value| !value.is_empty()))
    {
        return Ok((unavailable(), Vec::new()));
    }
    // Use a private leader socket, but retain the native Grok credential home.
    // Cleanup of this one read must not disturb a leader owned by a turn.
    let directory = tempfile::tempdir()?;
    let mut command = Command::new(program);
    command
        .args(["agent", "stdio", "--leader-socket"])
        .arg(directory.path().join("agent.sock"))
        .current_dir(directory.path());
    scrub(&mut command);
    let mut rpc = Rpc::new(Stdio::spawn(command)?, true);
    time::timeout(Duration::from_secs(20), async {
        let id = rpc
            .request(
                "initialize",
                json!({"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"owlspace","version":env!("CARGO_PKG_VERSION")}}),
            )
            .await?;
        let initialized = rpc.reply(id, |_| None).await?;
        if initialized["protocolVersion"] != 1 {
            return Err(invalid());
        }
        let state = &initialized["_meta"]["modelState"];
        let model = state["currentModelId"].as_str().ok_or_else(invalid)?;
        if !state["availableModels"].as_array().is_some_and(|models| {
            models.iter().any(|entry| {
                entry["modelId"] == model && entry["_meta"]["agentType"] == "grok-build-plan"
            })
        }) {
            return Ok((unavailable(), Vec::new()));
        }
        let linked: Vec<_> = targets
            .iter()
            .filter(|target| target.model.as_deref().is_none_or(|model_id| model_id == model))
            .collect();
        if linked.is_empty() {
            return Ok((unavailable(), linked));
        }
        let id = rpc.request("_x.ai/auth/info", json!({})).await?;
        let auth = rpc.reply(id, |_| None).await?;
        if auth["methodId"] != "grok.com" || !auth["userBlockedReason"].is_null() {
            return Ok((unavailable(), Vec::new()));
        }
        let id = rpc.request("_x.ai/billing", json!({})).await?;
        let response = rpc.reply(id, |_| None).await?;
        Ok((normalize(&response), linked))
    })
    .await?
}

fn cents(value: &Value) -> Option<u64> {
    match value.as_object()?.get("val") {
        // A zero-valued proto3 wrapper serializes as an empty object.
        None if value.as_object()?.is_empty() => Some(0),
        Some(value) => value.as_u64().filter(|n| *n <= 99_999_999_999_999),
        None => None,
    }
}

#[allow(clippy::cast_precision_loss)] // Cents are bounded below 2^53.
fn normalize(response: &Value) -> RuntimeUsage {
    let config = &response["config"];
    let period = &config["currentPeriod"];
    let modern = config["creditUsagePercent"].as_f64();
    let used_percent = match modern {
        Some(percent) if (0.0..=100.0).contains(&percent) => Some(percent),
        None => cents(&config["monthlyLimit"])
            .zip(cents(&config["used"]))
            .filter(|(limit, _)| *limit > 0)
            .map(|(limit, used)| (100.0 * used as f64 / limit as f64).min(100.0)),
        _ => None,
    };
    let window = used_percent.map(|used_percent| {
        let kind = period["type"].as_str();
        let (bucket, duration_minutes) = match kind {
            Some("USAGE_PERIOD_TYPE_WEEKLY") => (RuntimeQuotaBucket::GrokPlan, Some(10_080)),
            None if modern.is_none() => (RuntimeQuotaBucket::GrokMonthly, None),
            Some("USAGE_PERIOD_TYPE_MONTHLY") => (RuntimeQuotaBucket::GrokMonthly, None),
            _ => (RuntimeQuotaBucket::GrokPlan, None),
        };
        RuntimeQuotaWindow {
            bucket: Some(bucket),
            duration_minutes,
            used_percent: Some(used_percent),
            resets_at: period["end"]
                .as_str()
                .or_else(|| config["billingPeriodEnd"].as_str())
                .and_then(reset_timestamp),
        }
    });
    // Grok bills prepaid coding credits in USD cents. These are consumable
    // provider credits, not a withdrawable cash balance.
    let credits = cents(&config["prepaidBalance"]).map(|n| format!("{}.{:02}", n / 100, n % 100));
    if window.is_none() && credits.is_none() {
        return unavailable();
    }
    RuntimeUsage {
        status: RuntimeUsageStatus::Available,
        windows: window.into_iter().collect(),
        balance: None,
        credits,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn grok_native_probe_links_only_a_qualified_model() {
        use crate::daemon::runtime::protocol_tests::fixture_bin;
        use uuid::Uuid;

        let targets = [None, Some("different-model".into())].map(|model| AccountTarget {
            workspace_id: Uuid::new_v4(),
            agent_id: Uuid::new_v4(),
            slot_id: None,
            program: fixture_bin().to_path_buf(),
            runtime_identity: "fixture".into(),
            model,
        });
        let (usage, linked) = usage(fixture_bin(), &targets).await.unwrap();
        assert_eq!(usage.windows[0].used_percent, Some(40.5));
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].agent_id, targets[0].agent_id);
    }

    #[test]
    fn grok_uses_plan_credits_not_billing_or_session_spend() {
        let response = json!({"subscriptionTier":"test-private","config":{
            "currentPeriod":{"type":"USAGE_PERIOD_TYPE_WEEKLY","end":"2026-12-27T03:00:00Z"},
            "creditUsagePercent":24.25,"prepaidBalance":{"val":1325},
            "onDemandCap":{"val":5000},"used":{"val":456},"history":[{"private":"fixture"}]
        }});
        let value = normalize(&response);
        assert_eq!(value.windows[0].duration_minutes, Some(10_080));
        assert_eq!(value.windows[0].used_percent, Some(24.25));
        assert!(value.windows[0].resets_at.is_some());
        assert_eq!(value.credits.as_deref(), Some("13.25"));
        assert!(value.balance.is_none());
        assert!(!serde_json::to_string(&value).unwrap().contains("private"));
        let legacy = normalize(&json!({"config":{"monthlyLimit":{"val":100},"used":{}}}));
        assert_eq!(
            legacy.windows[0].bucket,
            Some(RuntimeQuotaBucket::GrokMonthly)
        );
        assert_eq!(legacy.windows[0].used_percent, Some(0.0));
        assert_eq!(
            normalize(&json!({"config":{"used":{"val":100}}})),
            unavailable()
        );
    }
}
