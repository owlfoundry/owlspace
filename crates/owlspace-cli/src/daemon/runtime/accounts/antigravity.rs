//! Antigravity's installed CLI exposes quota snapshots through `usage --json`.

use std::{io, path::Path};

use owlspace_types::runtime_accounts::{
    RuntimeQuotaBucket, RuntimeQuotaWindow, RuntimeUsage, RuntimeUsageStatus,
};
use serde_json::Value;
use tokio::time;

use super::{PROBE, native_json, probe_command, reset_timestamp, unavailable};

fn antigravity_windows(frame: &Value) -> RuntimeUsage {
    let mut windows = Vec::new();
    let Some(groups) = frame["command"]["data"]["groups"].as_array() else {
        return unavailable();
    };
    for bucket in groups
        .iter()
        .filter_map(|group| group["buckets"].as_array())
        .flatten()
    {
        let (kind, duration_minutes) = match bucket["id"].as_str() {
            Some("gemini-5h") => (RuntimeQuotaBucket::Gemini, 300),
            Some("gemini-weekly") => (RuntimeQuotaBucket::Gemini, 10_080),
            Some("3p-5h") => (RuntimeQuotaBucket::ClaudeAndGpt, 300),
            Some("3p-weekly") => (RuntimeQuotaBucket::ClaudeAndGpt, 10_080),
            Some("gemini-argon-5h") => (RuntimeQuotaBucket::GeminiArgon, 300),
            Some("gemini-argon-weekly") => (RuntimeQuotaBucket::GeminiArgon, 10_080),
            _ => continue,
        };
        if bucket["disabled"] == true
            || windows.iter().any(|w: &RuntimeQuotaWindow| {
                w.bucket == Some(kind) && w.duration_minutes == Some(duration_minutes)
            })
        {
            continue;
        }
        let Some(fraction) = bucket["remaining_fraction"]
            .as_f64()
            .filter(|f| (0.0..=1.0).contains(f))
        else {
            continue;
        };
        windows.push(RuntimeQuotaWindow {
            bucket: Some(kind),
            duration_minutes: Some(duration_minutes),
            used_percent: Some((1.0 - fraction) * 100.0),
            resets_at: bucket["reset_time"].as_str().and_then(reset_timestamp),
        });
    }
    let mut usage = unavailable();
    if !windows.is_empty() {
        usage.status = RuntimeUsageStatus::Available;
        usage.windows = windows;
    }
    usage
}

pub(super) async fn usage(program: &Path) -> io::Result<RuntimeUsage> {
    let mut command = probe_command(program)?;
    command.args(["usage", "--json"]);
    Ok(antigravity_windows(
        &time::timeout(PROBE, native_json(command)).await??,
    ))
}
