//! Read the Claude Code SDK /usage projection from the process running the turn.

use owlspace_types::runtime_accounts::{
    RuntimeQuotaBucket, RuntimeQuotaWindow, RuntimeUsage, RuntimeUsageStatus,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{Stdio, observed::Sink, reset_timestamp};

pub(in crate::daemon::runtime) struct Reader {
    init: Uuid,
    usage: Uuid,
    account: Option<[u8; 32]>,
    sink: Sink,
}

impl Reader {
    pub(in crate::daemon::runtime) async fn start(io: &mut Stdio, sink: Sink) -> Option<Self> {
        if !sink.begin() {
            return None;
        }
        let init = Uuid::new_v4();
        let usage = Uuid::new_v4();
        // initialize and get_usage are control frames, not inference or a
        // permission reply. Keep ordinary input on its existing path.
        io.send(
            &json!({"type":"control_request","request_id":init,"request":{"subtype":"initialize"}}),
        )
        .await
        .ok()?;
        Some(Self {
            init,
            usage,
            account: None,
            sink,
        })
    }

    pub(in crate::daemon::runtime) async fn observe(&mut self, io: &mut Stdio, frame: &Value) {
        if frame["type"] != "control_response" {
            return;
        }
        let response = &frame["response"];
        if response["subtype"] != "success" {
            return;
        }
        let request = response["request_id"]
            .as_str()
            .and_then(|id| Uuid::parse_str(id).ok());
        let payload = &response["response"];
        if request == Some(self.init) && self.account.is_none() {
            if let Some(identity) = identity(&payload["account"]) {
                self.account = Some(identity);
                let _ = io.send(&json!({"type":"control_request","request_id":self.usage,"request":{"subtype":"get_usage","skip_behaviors":true}})).await;
            }
        } else if request == Some(self.usage)
            && let Some(identity) = self.account.take()
            && let Some(usage) = normalize(payload)
        {
            self.sink.record(identity, usage);
        }
    }
}

fn identity(account: &Value) -> Option<[u8; 32]> {
    if account["apiProvider"] != "firstParty" {
        return None;
    }
    let email = account["email"]
        .as_str()
        .filter(|value| !value.is_empty() && value.len() <= 254)?;
    let organization = account["organization"].as_str().unwrap_or_default();
    // Account and organization names stay process-local and are never serialized.
    let mut digest = Sha256::new();
    digest.update(email.as_bytes());
    digest.update([0]);
    digest.update(organization.as_bytes());
    Some(digest.finalize().into())
}

fn normalize(payload: &Value) -> Option<RuntimeUsage> {
    if payload["rate_limits_available"] != true || payload["subscription_type"].as_str().is_none() {
        return None;
    }
    let data = &payload["rate_limits"];
    let windows: Vec<_> = [
        ("five_hour", RuntimeQuotaBucket::ClaudePlan, 300),
        ("seven_day", RuntimeQuotaBucket::ClaudePlan, 10_080),
        ("seven_day_opus", RuntimeQuotaBucket::ClaudeOpus, 10_080),
        ("seven_day_sonnet", RuntimeQuotaBucket::ClaudeSonnet, 10_080),
        (
            "seven_day_oauth_apps",
            RuntimeQuotaBucket::ClaudeApps,
            10_080,
        ),
    ]
    .into_iter()
    .filter_map(|(name, bucket, duration)| {
        let window = &data[name];
        let used_percent = window["utilization_precise"]
            .as_f64()
            .or_else(|| window["utilization"].as_f64())
            .filter(|n| (0.0..=100.0).contains(n))?;
        Some(RuntimeQuotaWindow {
            bucket: Some(bucket),
            duration_minutes: Some(duration),
            used_percent: Some(used_percent),
            resets_at: window["resets_at"].as_str().and_then(reset_timestamp),
        })
    })
    .collect();
    (!windows.is_empty()).then_some(RuntimeUsage {
        status: RuntimeUsageStatus::Available,
        windows,
        balance: None,
        credits: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_windows_exclude_session_cost_and_add_on_spending() {
        let reply = json!({"rate_limits_available":true,"subscription_type":"max","rate_limits":{
            "five_hour":{"utilization":19,"utilization_precise":19.2,"resets_at":"2026-12-20T02:00:00Z"},
            "seven_day_opus":{"utilization":11},"seven_day_sonnet":{"utilization":151},
            "extra_usage":{"is_enabled":true,"used_credits":27,"currency":"USD"}
        },"session":{"total_cost_usd":74.4}});
        let data = normalize(&reply).unwrap();
        assert_eq!(data.windows.len(), 2);
        assert_eq!(data.windows[0].used_percent, Some(19.2));
        assert_eq!(data.windows[1].bucket, Some(RuntimeQuotaBucket::ClaudeOpus));
        assert!(data.balance.is_none() && data.credits.is_none());
        let mut external = reply;
        external["rate_limits_available"] = json!(false);
        assert!(normalize(&external).is_none());
    }
}
