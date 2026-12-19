//! Qoder's native status and SDK control stream, with no prompt submitted.

use std::{io, path::Path};

use owlspace_types::runtime_accounts::{
    RuntimeQuotaBucket, RuntimeQuotaWindow, RuntimeUsage, RuntimeUsageStatus,
};
use serde_json::{Value, json};
use tokio::{process::Command, time};

use super::{PROBE, invalid, native_json, scrub, unavailable};
use crate::daemon::runtime::stdio::Stdio;

pub(super) async fn usage(program: &Path) -> io::Result<RuntimeUsage> {
    time::timeout(PROBE, async {
        let cwd = tempfile::tempdir()?;
        let mut command = Command::new(program);
        scrub(&mut command);
        command
            .current_dir(cwd.path())
            .args(["status", "--output", "json"]);
        let state = native_json(command).await?;
        if state["logged_in"] != true || state["allow_byok"] != 0 {
            return Ok(unavailable());
        }
        let mut stream = Command::new(program);
        scrub(&mut stream);
        stream.current_dir(cwd.path()).args([
            "--print",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--no-session-persistence",
        ]);
        let mut io = Stdio::spawn(stream)?;
        exchange(&mut io, "account-init", "initialize").await?;
        let response = exchange(&mut io, "account-quota", "get_usage_info").await?;
        io.finish().await;
        Ok(normalize(&response["usage"]))
    })
    .await?
}

async fn exchange(io: &mut Stdio, request_id: &str, method: &str) -> io::Result<Value> {
    io.send(&json!({"type":"control_request","request_id":request_id,"request":{"type":method,"subtype":method}})).await?;
    for _ in 0..16 {
        let Some(mut frame) = io.next::<Value>().await? else {
            break;
        };
        if frame["type"] == "control_request" {
            return Err(invalid());
        }
        if frame["type"] == "control_response" && frame["response"]["request_id"] == request_id {
            if frame["response"]["subtype"] != "success" {
                return Err(invalid());
            }
            return Ok(frame["response"]["response"].take());
        }
    }
    Err(invalid())
}

fn quota(usage: &Value, bucket: RuntimeQuotaBucket) -> Option<RuntimeQuotaWindow> {
    let used = usage["used"].as_f64()?;
    let total = usage["total"].as_f64()?;
    if total <= 0.0 || !(0.0..=total).contains(&used) {
        return None;
    }
    Some(RuntimeQuotaWindow {
        bucket: Some(bucket),
        used_percent: Some((used / total) * 100.0),
        duration_minutes: None,
        resets_at: None,
    })
}

fn normalize(usage: &Value) -> RuntimeUsage {
    let windows: Vec<_> = [
        quota(&usage["userQuota"], RuntimeQuotaBucket::QoderPlan),
        quota(&usage["addOnQuota"], RuntimeQuotaBucket::QoderAddOn),
    ]
    .into_iter()
    .flatten()
    .collect();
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

    #[test]
    fn qoder_reads_quota_buckets_without_session_or_personal_fields() {
        let usage = normalize(
            &json!({"userId":"identity","expiresAt":123,"userQuota":{"used":360,"total":800},
            "addOnQuota":{"used":0,"total":0},"session":{"total_credits":99}}),
        );
        assert_eq!(usage.status, RuntimeUsageStatus::Available);
        assert_eq!(usage.windows.len(), 1);
        assert_eq!(usage.windows[0].bucket, Some(RuntimeQuotaBucket::QoderPlan));
        assert!((usage.windows[0].used_percent.unwrap() - 45.0).abs() < f64::EPSILON);
        assert_eq!(usage.windows[0].resets_at, None);
        assert_eq!(
            normalize(&json!({"session":{"total_credits":480}})).status,
            RuntimeUsageStatus::Unavailable
        );
    }
}
