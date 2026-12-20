//! GitHub Copilot CLI's SDK transport reads entitlement using its own login.

use std::{env, io, path::Path};

use owlspace_types::runtime_accounts::{
    RuntimeQuotaBucket, RuntimeQuotaWindow, RuntimeUsage, RuntimeUsageStatus,
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdin, ChildStdout, Command},
    time,
};

use super::{PROBE, invalid, reset_timestamp, scrub, unavailable};
use crate::daemon::runtime::process::Tree;

const FRAME_LIMIT: usize = 128 * 1024;

pub(super) async fn usage(program: &Path) -> io::Result<RuntimeUsage> {
    if env::vars_os().any(|(key, _)| {
        key.to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("COPILOT_PROVIDER_")
    }) {
        // The ACP turn can use BYOK. An unrelated Copilot entitlement is not its quota.
        return Ok(unavailable());
    }
    time::timeout(PROBE, async {
        let mut command = Command::new(program);
        let cwd = tempfile::tempdir()?;
        scrub(&mut command);
        command
            .current_dir(cwd.path())
            .args(["--headless", "--no-auto-update", "--stdio"]);
        let mut tree = Tree::spawn(command, true)?;
        let (mut stdin, stdout, mut stderr) = tree.pipes();
        let mut stdout = BufReader::new(stdout);
        let response = async {
            let hello = call(&mut stdin, &mut stdout, 1, "connect").await?;
            if hello["ok"] != true || hello["protocolVersion"] != 4 {
                return Err(invalid());
            }
            let auth = call(&mut stdin, &mut stdout, 2, "auth.getStatus").await?;
            if auth["isAuthenticated"] != true {
                return Ok(unavailable());
            }
            let result = call(&mut stdin, &mut stdout, 3, "account.getQuota").await?;
            Ok(normalize(&result))
        };
        let sink = async {
            tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await?;
            std::future::pending::<io::Result<RuntimeUsage>>().await
        };
        tokio::select! { result = response => result, result = sink => result }
    })
    .await?
}

async fn call(
    stdin: &mut ChildStdin,
    stdout: &mut BufReader<ChildStdout>,
    id: i32,
    method: &str,
) -> io::Result<Value> {
    let body = serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":{}}))
        .map_err(|_| invalid())?;
    stdin
        .write_all(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes())
        .await?;
    stdin.write_all(&body).await?;
    stdin.flush().await?;
    for _ in 0..16 {
        let mut header = Vec::new();
        let mut length = None;
        for _ in 0..4 {
            header.clear();
            let count = (&mut *stdout)
                .take(1025)
                .read_until(b'\n', &mut header)
                .await?;
            if count == 0 || count > 1024 {
                return Err(invalid());
            }
            if header == b"\r\n" {
                break;
            }
            let raw = std::str::from_utf8(&header).map_err(|_| invalid())?;
            let (name, value) = raw.split_once(':').ok_or_else(invalid)?;
            if name.eq_ignore_ascii_case("content-length") {
                if length.is_some() {
                    return Err(invalid());
                }
                length = Some(value.trim().parse::<usize>().map_err(|_| invalid())?);
            }
        }
        let size = length
            .filter(|n| header == b"\r\n" && (1..=FRAME_LIMIT).contains(n))
            .ok_or_else(invalid)?;
        let mut buffer = vec![0; size];
        stdout.read_exact(&mut buffer).await?;
        let mut frame: Value = serde_json::from_slice(&buffer).map_err(|_| invalid())?;
        if frame["jsonrpc"] != "2.0"
            || frame
                .get("method")
                .is_some_and(|_| frame.get("id").is_some())
        {
            return Err(invalid());
        }
        if frame["id"] == id {
            return frame.get_mut("result").map(Value::take).ok_or_else(invalid);
        }
    }
    Err(invalid())
}

fn normalize(result: &Value) -> RuntimeUsage {
    let snapshots = &result["quotaSnapshots"];
    let windows: Vec<_> = [
        ("premium_interactions", RuntimeQuotaBucket::CopilotPremium),
        ("chat", RuntimeQuotaBucket::CopilotChat),
        ("completions", RuntimeQuotaBucket::CopilotCompletions),
    ]
    .into_iter()
    .filter_map(|(key, bucket)| {
        let quota = &snapshots[key];
        if quota["isUnlimitedEntitlement"] == true || quota["entitlementRequests"].as_f64()? <= 0.0
        {
            return None;
        }
        let remaining = quota["remainingPercentage"]
            .as_f64()
            .filter(|p| (0.0..=100.0).contains(p))?;
        Some(RuntimeQuotaWindow {
            bucket: Some(bucket),
            duration_minutes: None,
            used_percent: Some(100.0 - remaining),
            resets_at: quota["resetDate"].as_str().and_then(reset_timestamp),
        })
    })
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
    fn copilot_keeps_limited_entitlements_and_discards_unknown_quota_keys() {
        let usage = normalize(&json!({"quotaSnapshots":{
            "premium_interactions":{"entitlementRequests":2000,"remainingPercentage":51.5,"resetDate":"2027-01-01T00:00:00Z"},
            "chat":{"entitlementRequests":-1,"remainingPercentage":100},
            "completions":{"entitlementRequests":1,"remainingPercentage":105},
            "private-workspace-id":{"entitlementRequests":100,"remainingPercentage":80}
        }}));
        assert_eq!(usage.windows.len(), 1);
        assert_eq!(
            usage.windows[0].bucket,
            Some(RuntimeQuotaBucket::CopilotPremium)
        );
        assert!((usage.windows[0].used_percent.unwrap() - 48.5).abs() < f64::EPSILON);
        assert!(usage.windows[0].resets_at.is_some());
        assert_eq!(
            normalize(&json!({"quotaSnapshots": {}})).status,
            RuntimeUsageStatus::Unavailable
        );
    }
}
