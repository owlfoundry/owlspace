//! Read the Kiro CLI account's allowance over the native v3 ACP extension.

use std::{env, io, path::Path, time::Duration};

use owlspace_types::runtime_accounts::{
    RuntimeQuotaBucket, RuntimeQuotaWindow, RuntimeUsage, RuntimeUsageStatus,
};
use serde_json::{Value, json};
use tokio::{process::Command, time};

use super::{Rpc, Stdio, invalid, scrub, unavailable};

pub(super) async fn usage(program: &Path) -> io::Result<RuntimeUsage> {
    if env::var_os("KIRO_API_KEY").is_some() {
        return Ok(unavailable());
    }
    let cwd = tempfile::tempdir()?;
    let mut command = Command::new(program);
    command.current_dir(cwd.path()).args([
        "acp",
        "--agent-engine",
        "v3",
        "--auth-method",
        "cli",
        "--workspace-trust",
        "untrusted",
    ]);
    scrub(&mut command);
    let mut rpc = Rpc::new(Stdio::spawn(command)?, true);
    time::timeout(Duration::from_secs(12), async {
        let id = rpc.request("initialize", json!({"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"owlspace","version":env!("CARGO_PKG_VERSION")}})).await?;
        let initialized = rpc.reply(id, |_| None).await?;
        if initialized["protocolVersion"] != 1 {
            return Err(invalid());
        }
        let id = rpc.request("_kiro/account/getUsage", json!({})).await?;
        let result = rpc.reply(id, |_| None).await?;
        Ok(normalize(&result))
    }).await?
}

fn window(used: &Value, limit: &Value, bucket: RuntimeQuotaBucket) -> Option<RuntimeQuotaWindow> {
    let used = used.as_f64()?;
    let limit = limit.as_f64()?;
    (used >= 0.0 && limit > 0.0).then_some(RuntimeQuotaWindow {
        bucket: Some(bucket),
        used_percent: Some(((used / limit) * 100.0).min(100.0)),
        duration_minutes: None,
        // Kiro projects a date, not the timestamp at which the window resets.
        resets_at: None,
    })
}

fn normalize(result: &Value) -> RuntimeUsage {
    let data = &result["data"];
    if result["success"] != true || data["isEnterprise"].as_bool().is_none() {
        return unavailable();
    }
    let plan = data["usageBreakdowns"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|row| {
            (row["resourceType"] == "CREDIT" && row["hasLimit"] == true)
                .then(|| window(&row["used"], &row["limit"], RuntimeQuotaBucket::KiroPlan))
                .flatten()
        });
    let add_on = data["addOnCredits"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|row| {
            (row["isActive"] == true)
                .then(|| window(&row["used"], &row["total"], RuntimeQuotaBucket::KiroAddOn))
                .flatten()
        });
    let windows: Vec<_> = plan.into_iter().chain(add_on).collect();
    if windows.is_empty() {
        return unavailable();
    }
    RuntimeUsage {
        status: RuntimeUsageStatus::Available,
        windows,
        balance: None,
        credits: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn native_extension_projects_signed_in_plan_and_active_add_on() {
        use crate::daemon::runtime::protocol_tests::fixture_bin;

        let usage = usage(fixture_bin()).await.unwrap();
        assert_eq!(usage.status, RuntimeUsageStatus::Available);
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[0].bucket, Some(RuntimeQuotaBucket::KiroPlan));
        assert!((usage.windows[0].used_percent.unwrap() - 28.75).abs() < 1e-10);
        assert_eq!(usage.windows[1].bucket, Some(RuntimeQuotaBucket::KiroAddOn));
        assert!(usage.windows[0].resets_at.is_none());
        assert!(usage.balance.is_none() && usage.credits.is_none());
    }

    #[test]
    fn admin_managed_or_failed_responses_do_not_invent_allowance() {
        let usage = normalize(&json!({"success":true,"message":"Your plan is managed by admin"}));
        assert_eq!(usage.status, RuntimeUsageStatus::Unavailable);
        let usage = normalize(&json!({"success":false,"data":{"planName":"fake"}}));
        assert_eq!(usage.status, RuntimeUsageStatus::Unavailable);
    }
}
