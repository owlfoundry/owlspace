//! TRAE app-server's generated schema distinguishes native personal and employee quotas.

use std::{env, io, path::PathBuf};

use owlspace_types::runtime_accounts::{
    RuntimeQuotaBucket, RuntimeQuotaWindow, RuntimeUsage, RuntimeUsageStatus,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{process::Command, time};

use super::{PROBE, initialize, invalid, observed::Sink, read_credits, scrub};
use crate::daemon::runtime::{rpc::Rpc, stdio::Stdio};

pub(in crate::daemon::runtime) fn observe(program: PathBuf, cwd: PathBuf, sink: Sink) {
    if !sink.begin()
        || [
            "TRAECLI_PERSONAL_ACCESS_TOKEN",
            "TRAECLI_API_KEY",
            "TRAECLI_BASE_URL",
            "OPENAI_BASE_URL",
            "OPENAI_API_KEY",
            "CODEX_API_KEY",
        ]
        .iter()
        .any(|name| env::var_os(name).is_some())
    {
        return;
    }
    tokio::spawn(async move {
        if let Ok(Ok((identity, usage))) = time::timeout(PROBE, inspect(program, cwd)).await {
            sink.record(identity, usage);
        }
    });
}

async fn read(rpc: &mut Rpc, method: &str, params: Value) -> io::Result<Value> {
    let id = rpc.request(method, params).await?;
    rpc.reply(id, |_| None).await
}

async fn inspect(program: PathBuf, cwd: PathBuf) -> io::Result<([u8; 32], RuntimeUsage)> {
    let mut command = Command::new(program);
    scrub(&mut command);
    command.current_dir(&cwd).args([
        "app-server",
        "--listen",
        "stdio://",
        "--session-source",
        "acp",
    ]);
    let mut rpc = Rpc::new(Stdio::spawn(command)?, false);
    initialize(&mut rpc, false).await?;
    let config = read(
        &mut rpc,
        "config/read",
        json!({"cwd":cwd.to_str().ok_or_else(invalid)?,"includeLayers":false}),
    )
    .await?;
    let config = config["config"].as_object().ok_or_else(invalid)?;
    if !config
        .get("model_provider")
        .is_some_and(|value| value.is_null() || value == "trae")
        || [
            "openai_base_url",
            "chatgpt_base_url",
            "trae_login_base_url",
            "trae_backend",
            "model_catalog_json",
        ]
        .iter()
        .any(|key| config.get(*key).is_some_and(|value| !value.is_null()))
        || config.get("model_providers").is_some_and(|value| {
            !value.is_null() && !value.as_object().is_some_and(serde_json::Map::is_empty)
        })
    {
        return Err(invalid());
    }
    let account = read(&mut rpc, "account/read", json!({"refreshToken":false})).await?;
    let (kind, identity) = identity(&account).ok_or_else(invalid)?;
    let result = read(&mut rpc, "account/rateLimits/read", json!({})).await?;
    let confirm = read(&mut rpc, "account/read", json!({"refreshToken":false})).await?;
    if self::identity(&confirm) != Some((kind, identity)) {
        return Err(invalid());
    }
    let usage = normalize(kind, &result).ok_or_else(invalid)?;
    rpc.finish().await;
    Ok((identity, usage))
}

fn identity(reply: &Value) -> Option<(&str, [u8; 32])> {
    let account = &reply["account"];
    if account["type"] != "trae" {
        return None;
    }
    let kind = account["accountKind"].as_str()?;
    if !matches!(kind, "personal" | "employee") {
        return None;
    }
    let identity = account["userId"]
        .as_str()
        .filter(|value| !value.is_empty() && value.len() <= 128)?;
    let mut hash = Sha256::new();
    hash.update(kind.as_bytes());
    hash.update([0]);
    hash.update(identity.as_bytes());
    Some((kind, hash.finalize().into()))
}

fn normalize(kind: &str, result: &Value) -> Option<RuntimeUsage> {
    let (bucket, percent, reset, credits) = if kind == "personal" {
        let plan = &result["personalPlan"];
        if plan["type"] != "active" {
            return None;
        }
        let percent = plan["remainingPercent"]
            .as_u64()
            .filter(|percent| *percent <= 100)
            .and_then(|percent| u8::try_from(percent).ok())
            .map(|percent| 100.0 - f64::from(percent));
        // This plan field describes entitlement; it says nothing about wallet currency.
        (
            RuntimeQuotaBucket::TraePersonalPlan,
            percent,
            &plan["endsAt"],
            None,
        )
    } else {
        let plan = &result["agentPlan"];
        let period = &plan["currentPeriod"];
        let percent = period["used"]
            .as_f64()
            .zip(period["quota"].as_f64())
            .filter(|(used, cap)| *cap > 0.0 && (0.0..=*cap).contains(used))
            .map(|(used, cap)| (used / cap) * 100.0);
        let credits = plan["addonRemainingAfp"]
            .as_number()
            .and_then(|amount| read_credits(&Value::String(amount.to_string())));
        (
            RuntimeQuotaBucket::TraeEmployeePlan,
            percent,
            &period["resetsAt"],
            credits,
        )
    };
    let window = percent.map(|percent| RuntimeQuotaWindow {
        bucket: Some(bucket),
        used_percent: Some(percent),
        duration_minutes: None,
        resets_at: reset
            .as_i64()
            .filter(|value| (1..=253_402_300_799).contains(value)),
    });
    (window.is_some() || credits.is_some()).then(|| RuntimeUsage {
        status: RuntimeUsageStatus::Available,
        windows: window.into_iter().collect(),
        balance: None,
        credits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::runtime::protocol_tests::fixture_bin;

    #[tokio::test]
    async fn reads_current_native_plan_without_exporting_identity_or_legacy_pools() {
        let project = tempfile::tempdir().unwrap();
        let (_, usage) = inspect(
            fixture_bin().to_path_buf(),
            project.path().canonicalize().unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(usage.windows[0].used_percent, Some(18.0));
        assert_eq!(
            usage.windows[0].bucket,
            Some(RuntimeQuotaBucket::TraePersonalPlan)
        );
        assert!(usage.credits.is_none() && usage.balance.is_none());
        assert!(
            !serde_json::to_string(&usage)
                .unwrap()
                .contains("private-trae")
        );
        let employee = normalize(
            "employee",
            &json!({"agentPlan": {
                "currentPeriod":{"quota":40,"used":20}, "addonRemainingAfp":4.5
            }}),
        )
        .unwrap();
        assert_eq!(employee.windows[0].used_percent, Some(50.0));
        assert_eq!(employee.credits.as_deref(), Some("4.5"));
        assert!(employee.balance.is_none());
    }
}
