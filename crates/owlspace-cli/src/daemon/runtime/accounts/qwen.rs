//! Observe Qwen's structured subscription-quota exhaustion on an actual ACP turn.

use owlspace_types::runtime_accounts::{
    RuntimeQuotaBucket, RuntimeQuotaWindow, RuntimeUsage, RuntimeUsageStatus,
};
use serde_json::Value;

pub(in crate::daemon::runtime) fn subscription_model(model: Option<&str>) -> bool {
    model.is_some_and(|model| {
        model
            .strip_suffix("(qwen-subscription)")
            .is_some_and(|id| !id.is_empty())
    })
}

pub(in crate::daemon::runtime) fn quota(error: &Value) -> Option<RuntimeUsage> {
    // Only ACP's typed subscription-gateway response establishes exhaustion.
    // Neither the generic rate-limit error nor its human-readable message does.
    let quota = &error["data"]["subscriptionQuota"];
    if error["code"] != -32603 || quota["type"] != "subscription_quota" {
        return None;
    }
    let weekly = matches!(quota["memberType"].as_str(), Some("lite" | "plus" | "pro"));
    Some(RuntimeUsage {
        status: RuntimeUsageStatus::Available,
        windows: vec![RuntimeQuotaWindow {
            bucket: Some(RuntimeQuotaBucket::QwenPlan),
            used_percent: None,
            duration_minutes: weekly.then_some(10_080),
            resets_at: quota["resetAt"]
                .as_i64()
                .filter(|value| (1..=253_402_300_799).contains(value)),
        }],
        balance: None,
        credits: None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn accepts_only_the_subscription_model_and_typed_exhaustion() {
        assert!(subscription_model(Some("qwen3.7(qwen-subscription)")));
        assert!(!subscription_model(Some("qwen3.7(openai)")));
        assert!(!subscription_model(Some("route:opaque")));
        assert!(quota(&json!({"code": -32603, "message": "Rate limit exceeded"})).is_none());
        let usage = quota(&json!({"code": -32603, "data": {"subscriptionQuota": {
            "type": "subscription_quota", "memberType": "plus", "resetAt": 1_900_000_000,
            "requestId": "private-native-request"
        }}}))
        .unwrap();
        let window = &usage.windows[0];
        assert_eq!(window.duration_minutes, Some(10_080));
        assert_eq!(window.resets_at, Some(1_900_000_000));
        assert_eq!(window.used_percent, None);
        assert!(usage.credits.is_none() && usage.balance.is_none());
        assert!(
            !serde_json::to_string(&usage)
                .unwrap()
                .contains("private-native-request")
        );
    }
}
